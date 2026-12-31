//! Moves projects and databases over from Laragon. Laragon's folder is only read: its databases are dumped from a copy.
use crate::{app::App, db, i18n::t, import::{self, Plan}, laravel::{self, Log}, packages::{self, version_in, version_key}, paths::{Paths, fwd}, php, quickapp, services, sites, webconf, win};
use anyhow::{Context, Result, bail};
use std::{collections::{BTreeMap, BTreeSet}, fs, io::{Read, Write}, os::windows::{fs::OpenOptionsExt, process::CommandExt}, path::{Path, PathBuf},
    process::{Child, Command, Stdio}, sync::atomic::{AtomicBool, Ordering::SeqCst}, time::{Duration, Instant}};

/// The php.ini values that can be taken over.
pub const PHP_KEYS: [&str; 4] = ["memory_limit", "upload_max_filesize", "post_max_size", "max_execution_time"];
/// Left on the drive besides what the copy and the dumps need.
const SPARE: u64 = 300 << 20;

#[derive(Clone, Debug, PartialEq)]
pub enum Link {
    None,
    /// A file that comes along with the project.
    Sqlite,
    /// Place in `Laragon::databases`.
    At(usize),
    /// Named in the settings, but Laragon has no such database.
    Missing(String),
    /// On another server, or not MySQL.
    Elsewhere(String),
}

#[derive(Clone, Debug)]
pub struct Project {
    /// Name of the folder in Laragon.
    pub name: String,
    pub dir: PathBuf,
    /// Free name here.
    pub target: String,
    /// Sunucuk already has a project of that name.
    pub taken: bool,
    pub size: u64,
    pub link: Link,
    /// The database only has the folder's name; no settings file names it.
    pub guess: bool,
    /// Nothing in it tells what it is.
    pub unknown: bool,
    /// Sub folder to serve, where the project is not at the top.
    serve: Option<String>,
    pub plan: Plan,
}

impl Project {
    /// Sub folder that holds a project whose settings have to be adapted; what lies next to it stays behind.
    pub fn part(&self) -> Option<&str> { Some(self.plan.part()).filter(|p| !p.is_empty()) }
}

/// A data folder and the server that belongs to it.
#[derive(Clone, Debug)]
pub struct Server {
    pub data: PathBuf,
    pub kind: &'static str,
    /// Package folder in Laragon's `bin`.
    pub dir: Option<PathBuf>,
    /// Bytes the copy takes.
    pub size: u64,
    pub running: bool,
    /// Settings from my.ini the data cannot be opened without.
    options: Vec<String>,
}

impl Server {
    pub fn version(&self) -> String { self.dir.as_deref().map(name_of).and_then(|n| version_in(&n)).unwrap_or_default() }
    pub fn title(&self) -> String { format!("{} {}", packages::kind(self.kind).map_or(self.kind, |k| k.title), self.version()).trim_end().into() }
}

#[derive(Clone, Debug)]
pub struct Database { pub server: usize, pub name: String, pub size: u64, pub projects: Vec<String>, /// The dump tool finds no name with other letters than English ones.
    pub readable: bool }

#[derive(Clone, Debug)]
pub struct Php { pub version: String, pub values: Vec<(&'static str, String)> }

#[derive(Clone, Debug)]
pub struct Laragon {
    pub root: PathBuf,
    roots: Vec<PathBuf>,
    pub projects: Vec<Project>,
    /// Empty folders.
    pub others: Vec<String>,
    pub servers: Vec<Server>,
    pub databases: Vec<Database>,
    pub php: Option<Php>,
    /// Values of the PHP versions installed here, by package.
    ours: BTreeMap<String, Vec<(&'static str, String)>>,
}

/// What the user ticked.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pick {
    /// Place in `Laragon::projects`, name here, with its database.
    pub projects: Vec<(usize, String, bool)>,
    pub databases: Vec<usize>,
    pub php: Vec<&'static str>,
    pub npm: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum State { Ok, Partly, Failed }

#[derive(Clone, Debug)]
pub struct Outcome { pub name: String, pub state: State, pub note: String, /// Its site here, when there is one.
    pub site: Option<String> }

fn name_of(p: &Path) -> String { p.file_name().unwrap_or_default().to_string_lossy().into_owned() }

// ---- Looking ------------------------------------------------------------------------------

fn is_root(d: &Path) -> bool { d.join("usr").join("laragon.ini").is_file() || d.join("laragon.exe").is_file() }

/// The Laragon a picked folder belongs to: people also choose its `www`.
pub fn root_of(picked: &Path) -> Option<PathBuf> { picked.ancestors().find(|d| is_root(d)).map(Path::to_path_buf) }

/// Laragon folders on this computer: where its installer says, else in the root of a drive.
pub fn find() -> Vec<PathBuf> {
    use winreg::{RegKey, enums::*};
    let key = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\Laragon_is1";
    let mut all: Vec<PathBuf> = [(HKEY_CURRENT_USER, KEY_WOW64_64KEY), (HKEY_LOCAL_MACHINE, KEY_WOW64_64KEY), (HKEY_LOCAL_MACHINE, KEY_WOW64_32KEY)].into_iter()
        .filter_map(|(hive, view)| RegKey::predef(hive).open_subkey_with_flags(key, KEY_READ | view).ok()?.get_value::<String, _>("InstallLocation").ok()).map(|p| PathBuf::from(p.trim_end_matches('\\'))).collect();
    all.extend(win::fixed_drives().into_iter().map(|d| d.join("laragon")));
    let mut seen = BTreeSet::new();
    all.retain(|d| seen.insert(d.to_string_lossy().to_lowercase()) && is_root(d));
    all
}

/// Value of `key` in `[section]`.
fn ini_get<'a>(text: &'a str, section: &str, key: &str) -> Option<&'a str> {
    let mut here = false;
    text.lines().map(str::trim).find_map(|l| {
        if let Some(s) = l.strip_prefix('[') { here = s.trim_end_matches(']').eq_ignore_ascii_case(section); return None; }
        l.split_once('=').filter(|(k, _)| here && !l.starts_with([';', '#']) && k.trim().eq_ignore_ascii_case(key)).map(|(_, v)| v.trim().trim_matches('"').trim()).filter(|v| !v.is_empty())
    })
}

/// Folders Laragon serves projects from. Paths in its settings go stale when its folder is moved.
fn roots(root: &Path, ini: &str) -> Vec<PathBuf> {
    let listed = ini_get(ini, "preferences", "DocumentRootList").into_iter().flat_map(|l| l.split('|')).chain(["apache", "nginx"].iter().filter_map(|s| ini_get(ini, s, "DocumentRoot")));
    let mut out: Vec<PathBuf> = vec![];
    for p in listed.map(str::trim).filter(|p| !p.is_empty()).map(PathBuf::from).chain([root.join("www")]) {
        if p.is_absolute() && p.is_dir() && !out.iter().any(|o| same_path(o, &p)) { out.push(p); }
    }
    out
}

fn same_path(a: &Path, b: &Path) -> bool { let n = |p: &Path| fwd(p).trim_end_matches('/').to_lowercase(); n(a) == n(b) }

/// Database a folder of a data folder stands for. MySQL writes other characters than letters, digits and _ as @ and their code.
fn folder_db(folder: &str) -> Option<String> {
    if folder.starts_with('#') || ["mysql", "performance_schema", "sys", "information_schema"].contains(&folder.to_lowercase().as_str()) { return None; }
    let (mut out, mut rest) = (String::new(), folder);
    while let Some(i) = rest.find('@') {
        out += &rest[..i];
        // Letters outside ASCII have a code of their own; such a name is shown as it is.
        let c = rest.get(i + 1..i + 5).filter(|h| h.starts_with("00")).and_then(|h| u8::from_str_radix(h, 16).ok()).filter(u8::is_ascii)?;
        out.push(c as char);
        rest = &rest[i + 5..];
    }
    Some(out + rest)
}

/// Name to show for a database the dump tool cannot reach; MySQL has its own signs for letters like these.
fn shown_db(folder: &str) -> String {
    let s = [("@0n", "ç"), ("@2n", "ğ"), ("@2w", "ı"), ("@1i", "ö"), ("@4g", "ş"), ("@1o", "ü"), ("@002d", "-"), ("@0020", " ")].iter().fold(folder.to_string(), |s, (a, b)| s.replace(a, b));
    if s.contains('@') { folder.into() } else { s }
}

/// Needed nowhere: binary logs, temporary space, and what belongs to a running server only.
fn left_out(name: &str) -> bool {
    let n = name.to_lowercase();
    n.starts_with("binlog.") || n.contains("-bin.") || n.contains("-relay") || n.starts_with("ibtmp") || n == "#innodb_temp" || n == "ib_buffer_pool" || n == "mysqld-auto.cnf" || n.ends_with(".err") || n.ends_with(".pid")
}

/// Bytes of a folder without what `skip` names. Links are not followed.
fn size(dir: &Path, skip: &dyn Fn(&str) -> bool) -> u64 {
    fs::read_dir(dir).into_iter().flatten().flatten().filter(|e| !skip(&e.file_name().to_string_lossy())).map(|e| match e.metadata() {
        Ok(m) if m.is_symlink() => 0,
        Ok(m) if m.is_dir() => size(&e.path(), skip),
        Ok(m) => m.len(),
        Err(_) => 0,
    }).sum()
}

/// Whether a server has the data folder open. Its files are opened for reading, asking for them alone.
fn in_use(data: &Path) -> bool {
    ["ibdata1", "mysql.ibd", "aria_log_control"].iter().any(|f| fs::OpenOptions::new().read(true).share_mode(0).open(data.join(f)).is_err_and(|e| matches!(e.raw_os_error(), Some(32 | 33))))
}

/// Settings that decide whether a server can open existing data at all.
fn data_options(ini: &str) -> Vec<String> {
    ["innodb_page_size", "innodb_data_file_path", "innodb_log_file_size", "innodb_log_files_in_group", "innodb_undo_tablespaces", "lower_case_table_names"].iter().filter_map(|k| {
        let v = [k.to_string(), k.replace('_', "-")].iter().find_map(|k| ini_get(ini, "mysqld", k))?.split('#').next()?.trim().to_string();
        v.bytes().all(|b| b.is_ascii_alphanumeric() || b"_.:;".contains(&b)).then(|| format!("--loose-{}={v}", k.replace('_', "-")))
    }).collect()
}

fn servers(root: &Path, data: &Path) -> Vec<Server> {
    // Package folders with the data folder their my.ini names, newest first: it is the one that wrote last.
    let mut bins: Vec<(&'static str, PathBuf, String)> = ["mysql", "mariadb"].into_iter().flat_map(|k| fs::read_dir(root.join("bin").join(k)).into_iter().flatten().flatten().map(move |e| (k, e.path())))
        .filter(|(_, d)| ["mysqld.exe", "mariadbd.exe"].iter().any(|e| d.join("bin").join(e).is_file()))
        .map(|(k, d)| { let ini = win::read_text(&d.join("my.ini")).unwrap_or_default(); (if name_of(&d).to_lowercase().contains("mariadb") { "mariadb" } else { k }, d, ini) }).collect();
    bins.sort_by_key(|b| std::cmp::Reverse(version_key(&name_of(&b.1))));
    let named = |b: &(&str, PathBuf, String)| ini_get(&b.2, "mysqld", "datadir").map(PathBuf::from);
    let mut dirs: Vec<PathBuf> = fs::read_dir(data).into_iter().flatten().flatten().map(|e| e.path()).collect();
    dirs.sort();
    for d in bins.iter().filter_map(named) { if !dirs.iter().any(|x| same_path(x, &d)) { dirs.push(d); } }
    dirs.into_iter().filter(|d| d.join("mysql").is_dir() && d.join("ibdata1").is_file()).map(|d| {
        let kind = if d.join("aria_log_control").is_file() { "mariadb" } else { "mysql" };
        let (name, of_kind) = (name_of(&d), || bins.iter().filter(|b| b.0 == kind));
        let by_ini = of_kind().find(|b| named(b).is_some_and(|n| same_path(&n, &d) || (!n.exists() && name_of(&n).eq_ignore_ascii_case(&name))));
        let want = version_key(&name);
        let bin = by_ini.or_else(|| of_kind().find(|b| !want.is_empty() && version_key(&name_of(&b.1)).starts_with(&want))).or_else(|| of_kind().next().filter(|_| want.is_empty() && of_kind().count() == 1));
        Server { size: size(&d, &left_out), running: in_use(&d), kind, dir: bin.map(|b| b.1.clone()), options: bin.map(|b| data_options(&b.2)).unwrap_or_default(), data: d }
    }).collect()
}

/// What a project's settings say about its database: name, and whether it is a MySQL one on this computer.
fn project_db(dir: &Path, framework: &str) -> Option<(String, bool)> {
    let read = |f: &str| win::read_text(&dir.join(f));
    let env = |text: String| { let name = sites::env_database(&text)?; let own = db::env_link(&text).filter(|l| !l.1); Some(match own { Some(l) => (l.0, true), None => (name, false) }) };
    // Laravel reads .env.local only when it is told to.
    let files: &[&str] = if framework == "Laravel" { &[".env"] } else { &[".env.local", ".env"] };
    files.iter().find_map(|f| read(f).and_then(env)).or_else(|| { let text = read("wp-config.php")?; Some(match db::wp_link(&text) { Some(l) => (l.0, true), None => (sites::wp_database(&text)?, false) }) })
}

fn php_values(ini: &str) -> Vec<(&'static str, String)> { PHP_KEYS.iter().filter_map(|k| Some((*k, php::directive(ini, k).filter(|v| php::valid_value(k, v))?))).collect() }

/// The PHP Laragon uses: from its settings, else from what it wrote for Apache, else the newest.
fn php_of(root: &Path, ini: &str) -> Option<Php> {
    let mut all: Vec<PathBuf> = fs::read_dir(root.join("bin").join("php")).ok()?.flatten().map(|e| e.path()).filter(|d| d.join("php.ini").is_file()).collect();
    all.sort_by_key(|d| std::cmp::Reverse(version_key(&name_of(d))));
    let apache = win::read_text(&root.join("etc").join("apache2").join("mod_php.conf")).unwrap_or_default().to_lowercase();
    let set = ["Version", "Use"].iter().find_map(|k| ini_get(ini, "php", k));
    let d = all.iter().find(|d| set.is_some_and(|s| s.eq_ignore_ascii_case(&name_of(d)))).or_else(|| all.iter().find(|d| apache.contains(&format!("/{}/", name_of(d).to_lowercase())))).or(all.first())?;
    Some(Php { version: version_in(&name_of(d)).unwrap_or_default(), values: php_values(&win::read_text(&d.join("php.ini"))?) })
}

/// Free project names here, in the order asked for, and whether the plain one was taken.
fn free_names(app: &App, want: impl Iterator<Item = String>) -> Vec<(String, bool)> {
    let www = app.config.www(&app.paths);
    let mut used: BTreeSet<String> = app.sites.iter().map(|s| sites::slug(&s.name)).collect();
    want.map(|w| {
        let base: String = sites::slug(&w).chars().take(46).collect::<String>().trim_matches('-').into();
        let base = if base.is_empty() { "proje".to_string() } else { base };
        let ours = used.contains(&base) || www.join(&base).exists();
        let n = (1..).map(|i| if i == 1 { base.clone() } else { format!("{base}-{i}") }).find(|n| !used.contains(n) && !www.join(n).exists()).unwrap_or_default();
        used.insert(n.clone());
        (n, ours)
    }).collect()
}

/// Projects whose settings `import` turns into ones for Sunucuk.
fn adapts(framework: &str) -> bool { ["Laravel", "WordPress"].contains(&framework) }

pub fn inspect(app: &App, picked: &Path) -> Result<Laragon> {
    let root = root_of(picked).with_context(|| format!("{}: {}", picked.display(), t("burada Laragon yok. İçinde laragon.exe olan klasörü seçin.", "there is no Laragon here. Choose the folder that contains laragon.exe.")))?;
    let ini = win::read_text(&root.join("usr").join("laragon.ini")).unwrap_or_default();
    let roots = roots(&root, &ini);
    let (mut found, mut others) = (vec![], vec![]);
    for r in &roots {
        let mut dirs: Vec<PathBuf> = fs::read_dir(r).with_context(|| r.display().to_string())?.flatten().filter(|e| e.path().is_dir() && !e.file_name().to_string_lossy().starts_with('.')).map(|e| e.path()).collect();
        dirs.sort_by_key(|d| name_of(d).to_lowercase());
        for d in dirs {
            match import::inspect(app, &d) {
                Ok(p) if p.part().is_empty() || adapts(p.framework) => found.push((d, p, None, false)),
                Ok(p) => { let serve = [format!("{}/public", p.part()), p.part().into()].into_iter().find(|s| d.join(s).join("index.php").is_file() || !s.ends_with("/public")); found.push((d, p.whole(), serve, false)); }
                Err(_) => match import::plain(&d) { Some(p) => found.push((d, p, None, true)), None => others.push(name_of(&d)) },
            }
        }
    }
    let data = ini_get(&ini, "preferences", "DataDir").map(PathBuf::from).filter(|d| d.is_dir()).unwrap_or_else(|| root.join("data"));
    let servers = servers(&root, &data);
    let mut databases: Vec<Database> = vec![];
    for (i, s) in servers.iter().enumerate() {
        let mut v: Vec<Database> = fs::read_dir(&s.data).into_iter().flatten().flatten().filter(|e| e.path().is_dir() && !left_out(&e.file_name().to_string_lossy())).filter_map(|e| {
            let folder = e.file_name().to_string_lossy().into_owned();
            let name = folder_db(&folder);
            let readable = name.is_some();
            Some(Database { server: i, name: name.or_else(|| folder.contains('@').then(|| shown_db(&folder)))?, size: size(&e.path(), &|_| false), projects: vec![], readable })
        }).collect();
        v.sort_by(|a, b| a.name.cmp(&b.name));
        databases.extend(v);
    }
    let names = free_names(app, found.iter().map(|f| name_of(&f.0)));
    let projects = found.into_iter().zip(names).map(|((dir, plan, serve, unknown), (target, taken))| {
        let name = name_of(&dir);
        let mut link = match project_db(&dir.join(plan.part()), plan.framework) {
            None => Link::None,
            Some((n, _)) if n == "SQLite" => Link::Sqlite,
            Some((n, false)) => Link::Elsewhere(n),
            // The same name in two servers: the bigger one is the one in use.
            Some((n, true)) => match databases.iter().enumerate().filter(|(_, d)| d.name.eq_ignore_ascii_case(&n)).max_by_key(|(_, d)| d.size).map(|(i, _)| i) {
                Some(i) => { databases[i].projects.push(name.clone()); Link::At(i) }
                None => Link::Missing(n),
            },
        };
        let plain = |s: &str| s.to_lowercase().replace(['-', '_', ' '], "");
        let same = databases.iter().position(|d| plain(&d.name) == plain(&name)).filter(|_| link == Link::None);
        if let Some(i) = same { databases[i].projects.push(name.clone()); link = Link::At(i); }
        Project { guess: same.is_some(), serve, unknown, size: size(&dir.join(plan.part()), &|n| n.eq_ignore_ascii_case("node_modules")), name, dir, target, taken, link, plan }
    }).collect();
    let ours = app.packages.iter().filter(|p| p.kind == "php").map(|p| (p.name.clone(), php_values(&php::ensure_ini(&app.paths, &app.config, p).ok().and_then(|f| fs::read_to_string(f).ok()).unwrap_or_default()))).collect();
    Ok(Laragon { php: php_of(&root, &ini), root, roots, projects, others, servers, databases, ours })
}

/// Bytes of a php.ini size, with -1 (and 0 where it means the same) as no limit.
fn amount(key: &str, v: &str) -> u64 {
    if v == "-1" || (v == "0" && key != "memory_limit") { return u64::MAX; }
    let (n, unit) = match v.char_indices().last() { Some((i, c)) if c.is_ascii_alphabetic() => (&v[..i], c.to_ascii_uppercase()), _ => (v, ' ') };
    n.parse::<u64>().unwrap_or(0) << match unit { 'K' => 10, 'M' => 20, 'G' => 30, _ => 0 }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PhpChange { pub key: &'static str, pub theirs: String, pub ours: String, /// Laragon allows more.
    pub higher: bool }

impl Laragon {
    /// php.ini values of Laragon that differ from those of the PHP the given projects will use.
    pub fn php_changes(&self, app: &App, projects: &[usize]) -> Vec<PhpChange> {
        let used: BTreeSet<&str> = projects.iter().filter_map(|i| self.projects[*i].plan.need.installed(app)).map(|p| p.name.as_str()).collect();
        self.php.iter().flat_map(|p| &p.values).filter_map(|(key, theirs)| {
            let ours: BTreeSet<&str> = used.iter().filter_map(|n| self.ours.get(*n)?.iter().find(|v| v.0 == *key)).map(|v| v.1.as_str()).collect();
            let differs = ours.iter().any(|o| amount(key, o) != amount(key, theirs));
            differs.then(|| PhpChange { key, theirs: theirs.clone(), ours: ours.iter().copied().collect::<Vec<_>>().join(" / "), higher: ours.iter().all(|o| amount(key, o) <= amount(key, theirs)) })
        }).collect()
    }

    /// Databases a choice brings along.
    pub fn picked(&self, pick: &Pick) -> BTreeSet<usize> {
        pick.projects.iter().filter(|p| p.2).filter_map(|p| match self.projects[p.0].link { Link::At(i) => Some(i), _ => None }).chain(pick.databases.iter().copied()).collect()
    }

    /// Servers whose data has to be copied for it.
    pub fn servers_of(&self, pick: &Pick) -> BTreeSet<usize> { self.picked(pick).into_iter().map(|d| self.databases[d].server).collect() }

    /// (stays on the drive, needed at the most while it runs), in bytes.
    pub fn room(&self, pick: &Pick) -> (u64, u64) {
        let dbs: u64 = self.picked(pick).iter().map(|d| self.databases[*d].size).sum();
        let copy = self.servers_of(pick).iter().map(|s| self.servers[*s].size).max().unwrap_or(0);
        let files: u64 = pick.projects.iter().map(|p| self.projects[p.0].size).sum();
        (files + dbs, (copy + dbs).max(files + 2 * dbs))
    }

    /// Why this choice cannot be moved right now.
    pub fn problem(&self, pick: &Pick) -> Option<String> {
        for i in self.servers_of(pick) {
            let s = &self.servers[i];
            if s.dir.is_none() { return Some(format!("{}: {}", s.data.display(), t("bu verinin MySQL sürümü Laragon'da kurulu değil, veritabanları okunamıyor.", "the MySQL version of this data is not installed in Laragon, so its databases cannot be read."))); }
            if in_use(&s.data) { return Some(format!("{} {}", s.title(), t("Laragon'da çalışıyor. Yarım kopya almamak için Laragon'da MySQL'i durdurun, sonra yeniden deneyin.", "is running in Laragon. Stop MySQL in Laragon so that the copy is complete, then try again."))); }
        }
        None
    }

    /// Laragon's own folders must not become the place things are copied to.
    fn guard(&self, app: &App) -> Result<()> {
        let real = |p: &Path| fs::canonicalize(p).unwrap_or(p.into());
        let mine = [real(&app.paths.root), real(&app.config.www(&app.paths))];
        if mine.iter().any(|m| std::iter::once(&self.root).chain(&self.roots).chain(self.servers.iter().map(|s| &s.data)).any(|l| m.starts_with(real(l)))) {
            bail!("{}", t("Sunucuk'un proje klasörü Laragon'ın içinde. Projeler zaten orada; taşımak için önce Ayarlar'dan başka bir proje klasörü seçin.", "Sunucuk's projects folder lies inside Laragon. The projects are already there; to move them, first choose another projects folder in Settings."));
        }
        Ok(())
    }
}

// ---- Moving -------------------------------------------------------------------------------

fn go_on(stop: &AtomicBool) -> Result<()> { if stop.load(SeqCst) { bail!("{}", t("Durduruldu", "Stopped")) } Ok(()) }

/// Folder for the copy and the dumps. The open lock tells `sweep` that it is in use; both are gone when it is dropped.
struct Work { dir: PathBuf, lock: Option<fs::File> }

fn lock(dir: &Path, new: bool) -> std::io::Result<fs::File> { fs::OpenOptions::new().write(true).create(new).share_mode(0).open(dir.join("lock")) }

impl Work {
    fn new(paths: &Paths) -> Result<Self> {
        let dir = paths.tmp().join(format!("laragon-{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_millis()));
        fs::create_dir_all(dir.join("dumps"))?;
        let lock = Some(lock(&dir, true)?);
        Ok(Self { dir, lock })
    }
}

impl Drop for Work {
    fn drop(&mut self) { self.lock = None; remove(&self.dir); }
}

/// Windows lets go of the files of an ended server a moment later.
fn remove(dir: &Path) { for _ in 0..40 { if fs::remove_dir_all(dir).is_ok() || !dir.exists() { return; } std::thread::sleep(Duration::from_millis(250)); } }

/// Removes copies a crash left behind.
pub fn sweep(paths: &Paths) {
    for e in fs::read_dir(paths.tmp()).into_iter().flatten().flatten().filter(|e| e.path().is_dir() && e.file_name().to_string_lossy().starts_with("laragon-")) {
        // Without a lock file it was made a moment ago or is half removed; the age tells which.
        let free = match lock(&e.path(), false) { Ok(_) => true, Err(x) if x.kind() == std::io::ErrorKind::NotFound => e.metadata().and_then(|m| m.modified()).ok().and_then(|m| m.elapsed().ok()).is_some_and(|a| a.as_secs() > 60), Err(_) => false };
        if free { let _ = fs::remove_dir_all(e.path()); }
    }
}

fn copy_data(from: &Path, to: &Path, total: u64, done: &mut u64, stop: &AtomicBool, log: Log) -> Result<()> {
    fs::create_dir_all(to)?;
    let mut buf = vec![0u8; 4 << 20];
    for e in fs::read_dir(from).with_context(|| from.display().to_string())? {
        let e = e?;
        if left_out(&e.file_name().to_string_lossy()) { continue; }
        let (kind, dest) = (e.file_type()?, to.join(e.file_name()));
        if kind.is_dir() { copy_data(&e.path(), &dest, total, done, stop, log)?; continue; }
        if !kind.is_file() { continue; }
        let mut r = fs::File::open(e.path()).with_context(|| e.path().display().to_string())?;
        let mut w = fs::File::create(&dest).with_context(|| dest.display().to_string())?;
        loop {
            go_on(stop)?;
            let n = r.read(&mut buf).with_context(|| e.path().display().to_string())?;
            if n == 0 { break; }
            w.write_all(&buf[..n])?;
            let part = |d: u64| d * 4 / total.max(1);
            let before = part(*done);
            *done += n as u64;
            if part(*done) != before && total > 64 << 20 { log(format!("{} / {} MB", *done >> 20, total >> 20)); }
        }
    }
    Ok(())
}

/// A server of Laragon that runs on a copy of its data. It ends with this value, and with this program.
struct Engine { child: Child, job: win::Job, port: u16, password: String, bin: PathBuf }

const USER: &str = "sunucuk_copy";

/// Makes an account for the copy, or gives it a new password when the server starts a second time. Root may use a login method the server no longer offers, so it is left alone.
fn account(kind: &str, version: &str, password: &str) -> String {
    let at = ["localhost", "127.0.0.1"];
    if kind == "mysql" && version_key(version) >= vec![5, 7, 6] {
        at.map(|h| format!("CREATE USER IF NOT EXISTS '{USER}'@'{h}' IDENTIFIED BY '{password}';\nALTER USER '{USER}'@'{h}' IDENTIFIED BY '{password}';\nGRANT ALL ON *.* TO '{USER}'@'{h}';\n")).concat()
    } else { at.map(|h| format!("GRANT ALL ON *.* TO '{USER}'@'{h}' IDENTIFIED BY '{password}';\n")).concat() }
}

impl Engine {
    fn start(s: &Server, dir: &Path, data: &Path, stop: &AtomicBool) -> Result<Self> {
        let pkg = win::ascii_path(s.dir.as_deref().context("mysqld")?);
        let bin = pkg.join("bin");
        let exe = ["mariadbd.exe", "mysqld.exe"].iter().map(|e| bin.join(e)).find(|e| e.is_file()).context("mysqld.exe")?;
        let password = format!("{}aA1!", quickapp::random_token(32)?);
        let port = std::net::TcpListener::bind("127.0.0.1:0")?.local_addr()?.port();
        let (init, errors, tmp) = (dir.join("init.sql"), dir.join("server.log"), dir.join("tmp"));
        fs::create_dir_all(&tmp)?;
        let _ = fs::remove_file(&errors);
        fs::write(&init, account(s.kind, &s.version(), &password))?;
        let path = |p: &Path| fwd(&win::ascii_path(p));
        let mut c = Command::new(exe);
        c.arg("--no-defaults").args(&s.options).args([format!("--basedir={}", path(&pkg)), format!("--datadir={}", path(data)), format!("--tmpdir={}", path(&tmp)), format!("--init-file={}/init.sql", path(dir)),
            format!("--log-error={}/server.log", path(dir)), format!("--pid-file={}/server.pid", path(dir)), format!("--port={port}")]);
        // Nothing of the user's runs by itself in the copy, and nothing outside this computer reaches it.
        c.args(["--bind-address=127.0.0.1", "--skip-log-bin", "--event-scheduler=OFF", "--max-allowed-packet=1G", "--loose-mysqlx=0", "--loose-skip-slave-start", "--loose-innodb-buffer-pool-load-at-startup=0", "--loose-innodb-buffer-pool-dump-at-shutdown=0"]);
        // MySQL 8 would start itself a second time, outside the job.
        if s.kind == "mysql" && version_key(&s.version()) >= vec![8, 0] { c.arg("--no-monitor"); }
        let job = win::Job::new()?;
        let child = c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).creation_flags(win::NO_WINDOW).spawn().with_context(|| s.title())?;
        job.add(&child)?;
        let mut me = Self { child, job, port, password, bin };
        let r = me.ready(stop);
        let _ = fs::remove_file(&init);
        r.map(|_| me).map_err(|e| {
            let text = win::read_text(&errors).unwrap_or_default();
            let why: Vec<String> = text.lines().filter(|l| l.contains("[ERROR]") && !l.contains(USER)).map(|l| l.split("[ERROR]").last().unwrap_or(l).trim().chars().take(240).collect()).collect();
            e.context(format!("{} {}\n{}", s.title(), t("verilerin kopyasıyla açılamadı", "could not open the copy of the data"), why[why.len().saturating_sub(4)..].join("\n")).trim_end().to_string())
        })
    }

    fn client(&self, names: &[&str]) -> Result<Command> {
        let exe = names.iter().map(|n| self.bin.join(format!("{n}.exe"))).find(|p| p.is_file()).with_context(|| format!("{}.exe", names[0]))?;
        let mut c = Command::new(exe);
        c.args(["--no-defaults", "-h127.0.0.1", &format!("-u{USER}"), &format!("-P{}", self.port), "--default-character-set=utf8mb4"]).env("MYSQL_PWD", &self.password).stdin(Stdio::null()).creation_flags(win::NO_WINDOW);
        Ok(c)
    }

    /// Waits until our account can log in; opening data after a crash can take a while.
    fn ready(&mut self, stop: &AtomicBool) -> Result<()> {
        let (until, mut refused) = (Instant::now() + Duration::from_secs(180), 0);
        loop {
            go_on(stop)?;
            if let Some(code) = self.child.try_wait()? { bail!("mysqld: {code}"); }
            if win::port_owner(self.port).is_some() {
                let o = self.client(&["mysql", "mariadb"])?.args(["-N", "-B", "-e", "SELECT 1"]).output()?;
                if o.status.success() { return Ok(()); }
                let said = String::from_utf8_lossy(&o.stderr).trim().to_string();
                refused += u32::from(said.contains("1045"));
                if refused > 5 { bail!("{said}"); }
            }
            if Instant::now() > until { bail!("{}", t("3 dakikada hazır olmadı", "was not ready within 3 minutes")); }
            std::thread::sleep(Duration::from_millis(200));
        }
    }

    /// Dumps one database. What could not be read comes back as text; the rest is in the file.
    fn dump(&self, db: &str, file: &Path, stop: &AtomicBool) -> Result<Option<String>> {
        let said = file.with_extension("err");
        let o = self.client(&["mysql", "mariadb"])?.args(["-N", "-B", "-e", &db::collation_query(db)]).output()?;
        let first = String::from_utf8_lossy(&o.stdout).trim().split_once('\t').map(|(a, b)| db::collation_line(a, b)).unwrap_or_default();
        let run = |force: bool| -> Result<(bool, String)> {
            let mut c = self.client(&["mysqldump", "mariadb-dump"])?;
            c.args(["--single-transaction", "--routines", "--events", "--triggers", "--hex-blob", "--max-allowed-packet=1G", "--loose-set-gtid-purged=OFF", "--loose-no-tablespaces"]);
            if force { c.arg("--force"); }
            let mut out = fs::File::create(file)?;
            out.write_all(first.as_bytes())?;
            c.args(["--", db]).stdout(out).stderr(fs::File::create(&said)?);
            let mut child = c.spawn()?;
            self.job.add(&child)?;
            let ok = loop {
                if let Some(st) = child.try_wait()? { break st.success(); }
                if let Err(e) = go_on(stop) { let _ = child.kill(); let _ = child.wait(); return Err(e); }
                std::thread::sleep(Duration::from_millis(50));
            };
            let text = win::read_text(&said).unwrap_or_default();
            let lines: Vec<&str> = text.lines().filter(|l| !l.contains("[Warning]") && !l.trim().is_empty()).collect();
            Ok((ok, lines[..lines.len().min(4)].join("\n")))
        };
        if run(false)?.0 { return Ok(None); }
        // One view over a missing table stops the whole dump; the rest is still worth having.
        let (_, why) = run(true)?;
        if services::tail(file, 5).contains("-- Dump completed") { Ok(Some(why)) } else { bail!("{why}") }
    }

    fn alive(&mut self) -> bool { self.child.try_wait().is_ok_and(|s| s.is_none()) }
}

impl Drop for Engine {
    // The data is a copy that goes away, so there is nothing to shut down gently.
    fn drop(&mut self) { self.job.end(); let _ = self.child.kill(); let _ = self.child.wait(); }
}

pub fn unreadable() -> &'static str { t("Adında Türkçe karakter olan veritabanını sunucunun yedek aracı okuyamıyor.", "The server's backup tool cannot read a database whose name has non-English letters.") }

type Dumped = Result<(PathBuf, Option<String>), String>;

fn dump_server(l: &Laragon, i: usize, dbs: &[usize], work: &Work, stop: &AtomicBool, log: Log, out: &mut BTreeMap<usize, Dumped>) -> Result<()> {
    let s = &l.servers[i];
    let data = work.dir.join("data");
    let stamp = || fs::metadata(s.data.join("ibdata1")).and_then(|m| m.modified()).ok();
    let before = stamp();
    log(format!("{} {} ({} MB)…", s.title(), t("verileri kopyalanıyor", "data is being copied"), (s.size >> 20).max(1)));
    let r = copy_data(&s.data, &data, s.size, &mut 0, stop, log).and_then(|_| {
        if in_use(&s.data) || stamp() != before { bail!("{}", t("Kopyalanırken Laragon'da MySQL başlatıldı. Durdurup yeniden deneyin.", "MySQL was started in Laragon during the copy. Stop it and try again.")); }
        log(format!("{} {}", s.title(), t("kopyanın üzerinde açılıyor…", "is opening the copy…")));
        let mut e = Engine::start(s, &work.dir, &data, stop)?;
        for d in dbs {
            let Database { name, readable, .. } = &l.databases[*d];
            if !readable { out.insert(*d, Err(unreadable().into())); continue; }
            log(format!("{} {name}", t("Döküm alınıyor:", "Dumping:")));
            let file = work.dir.join("dumps").join(format!("{d}-{}.sql", sites::slug(name)));
            let r = e.dump(name, &file, stop);
            go_on(stop)?;
            // MySQL ends itself when it reads a damaged table; the other databases get a fresh start.
            if !e.alive() {
                out.insert(*d, Err(t("Dosyaları hasarlı: MySQL bu veritabanını okurken kapandı.", "Its files are damaged: MySQL quit while reading this database.").into()));
                drop(e);
                e = Engine::start(s, &work.dir, &data, stop)?;
                continue;
            }
            out.insert(*d, r.map(|note| (file, note)).map_err(|e| format!("{e:#}")));
        }
        Ok(())
    });
    remove(&data);
    r
}

/// Turns Sunucuk's own MySQL or MariaDB on where it is off, now and with "Start all": the moved projects need it.
fn start_sql(app: &mut App, log: Log) -> Result<()> {
    let kinds = ["mysql", "mariadb"];
    let up = kinds.into_iter().find(|k| app.pid(k).is_some());
    let kind = up.or_else(|| kinds.into_iter().find(|k| app.config.is_enabled(k) && app.active(k).is_some())).or_else(|| kinds.into_iter().find(|k| app.active(k).is_some()))
        .with_context(|| t("Sunucuk'ta MySQL kurulu değil. Paketler sayfasından kurun ya da veritabanlarını almadan taşıyın.", "MySQL is not installed in Sunucuk. Get it from Packages, or move without the databases."))?;
    if up.is_none() {
        log(t("Sunucuk'un veritabanı sunucusu kapalı, başlatılıyor…", "Sunucuk's database server is off, starting it…").into());
        app.start(kind)?;
        log(app.started_line(kind));
    }
    if !app.config.is_enabled(kind) { app.config.set_enabled(kind, true); app.config.save(&app.paths)?; }
    db::of_family(app, false).and_then(|p| db::list_on(app, p)).map(|_| ()).with_context(|| t("Sunucuk'un veritabanı sunucusuna bağlanılamadı", "Could not connect to Sunucuk's database server"))
}

/// Name for a database here: allowed, and not taken.
fn free_db(name: &str, have: &[String]) -> String {
    let base: String = name.chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '_' }).take(58).collect::<String>().trim_start_matches('-').into();
    let base = if base.is_empty() { "db".to_string() } else { base };
    (1..).map(|i| if i == 1 { base.clone() } else { format!("{base}_{i}") }).find(|n| !have.iter().any(|h| h.eq_ignore_ascii_case(n))).unwrap_or_default()
}

pub fn check_room(app: &App, l: &Laragon, pick: &Pick) -> Result<()> {
    let www = app.config.www(&app.paths);
    let drive = |p: &Path| p.components().next().map(|c| c.as_os_str().to_ascii_lowercase());
    let files: u64 = pick.projects.iter().map(|p| l.projects[p.0].size).sum();
    let all = l.room(pick).1;
    let needs = if drive(&www) == drive(&app.paths.root) { vec![(app.paths.root.clone(), all)] } else { vec![(app.paths.root.clone(), l.room(&Pick { projects: vec![], databases: l.picked(pick).into_iter().collect(), ..Default::default() }).1), (www, files)] };
    for (p, need) in needs {
        if let Some((free, _)) = win::disk(&p) && free < need + SPARE { bail!("{}: {} {} MB, {} {} MB", p.display(), t("yer yetmiyor. Gereken:", "not enough space. Needed:"), (need + SPARE) >> 20, t("boş:", "free:"), free >> 20); }
    }
    Ok(())
}

/// Moves what was picked. An error means that nothing was done; what happened to each part is in the list.
pub fn run(app: &mut App, l: &Laragon, pick: &Pick, stop: &AtomicBool, log: Log) -> Result<Vec<Outcome>> {
    l.guard(app)?;
    if let Some(why) = l.problem(pick) { bail!("{why}"); }
    check_room(app, l, pick)?;
    sweep(&app.paths);
    let work = Work::new(&app.paths)?;
    let dbs = l.picked(pick);
    let mut dumps: BTreeMap<usize, Dumped> = BTreeMap::new();
    if !dbs.is_empty() {
        start_sql(app, log)?;
        for s in l.servers_of(pick) {
            let mine: Vec<usize> = dbs.iter().copied().filter(|d| l.databases[*d].server == s).collect();
            if let Err(e) = dump_server(l, s, &mine, &work, stop, log, &mut dumps) {
                log(format!("× {e:#}"));
                for d in mine { dumps.entry(d).or_insert_with(|| Err(format!("{e:#}"))); }
            }
        }
    }
    let mut out = vec![];
    for (i, target, with_db) in &pick.projects {
        let p = &l.projects[*i];
        let dump = match p.link { Link::At(d) if *with_db => dumps.get(&d), _ => None };
        log(format!("— {} → {target}", p.name));
        let r = go_on(stop).and_then(|_| project(app, p, target, dump, pick.npm, log));
        out.push(match r {
            Ok((state, note)) => Outcome { name: p.name.clone(), state, note, site: Some(target.clone()) },
            Err(e) => { log(format!("× {e:#}")); Outcome { name: p.name.clone(), state: State::Failed, note: format!("{e:#}"), site: None } }
        });
    }
    for d in &pick.databases {
        let name = &l.databases[*d].name;
        let r = go_on(stop).and_then(|_| database(app, name, &dumps[d], log));
        out.push(match r {
            Ok((state, note)) => Outcome { name: name.clone(), state, note, site: None },
            Err(e) => { log(format!("× {name}: {e:#}")); Outcome { name: name.clone(), state: State::Failed, note: format!("{e:#}"), site: None } }
        });
    }
    drop(work);
    if !pick.php.is_empty() && out.iter().any(|o| o.site.is_some()) { out.extend(take_php(app, l, pick, &out, log)); }
    if out.iter().any(|o| o.state != State::Failed) { app.config.laragon_hidden = true; app.config.save(&app.paths)?; }
    app.refresh();
    // The web server learns the new addresses, and PHP reads its settings again.
    if app.pid("nginx").is_some() || app.pid("apache").is_some() { if let Err(e) = app.reload(&|s| log(s)) { log(format!("× {e:#}")); } }
    Ok(out)
}

fn project(app: &mut App, p: &Project, target: &str, dump: Option<&Dumped>, npm: bool, log: Log) -> Result<(State, String)> {
    let mut notes = vec![];
    let mut state = State::Ok;
    let file = match dump {
        // Without its data the project would start with an empty database and look as if everything was lost.
        Some(Err(e)) => bail!("{} {e}", t("Veritabanı alınamadığı için proje taşınmadı. Yalnızca dosyaları almak için veritabanının işaretini kaldırın.", "The project was not moved because its database could not be read. Untick the database to bring only the files.")),
        Some(Ok((f, missing))) => {
            if let Some(m) = missing { state = State::Partly; notes.push(format!("{} {m}", t("Veritabanının bir kısmı okunamadı:", "Part of the database could not be read:"))); }
            Some(import::dump_file(f)?)
        }
        None => None,
    };
    let name = file.as_ref().map(|_| import::free_db(app, db::of_family(app, false)?, target)).transpose()?;
    if let Some(n) = &name {
        if adapts(p.plan.framework) { notes.push(format!("{} {n}", t("Veritabanı:", "Database:"))); }
        else { state = State::Partly; notes.push(format!("{} {n}. {} 127.0.0.1:{}, root", t("Veritabanı hazır:", "The database is ready:"), t("Projenin ayarına siz yazın:", "Put it into the project's settings yourself:"), app.config.ports.mysql)); }
    }
    // The dump's place in the temporary folder tells nobody anything.
    let dir = dump.and_then(|d| d.as_ref().ok()).and_then(|d| d.0.parent()).map(|d| format!("{}\\", d.display())).unwrap_or_else(|| "\0".into());
    if let Err(e) = import::run(app, &p.plan, target, file.as_ref(), npm && p.plan.npm && !p.plan.built, &|s| log(s.replace(&dir, ""))) {
        if !app.config.www(&app.paths).join(target).is_dir() { return Err(e); }
        log(format!("× {e:#}"));
        state = State::Partly;
        // The note about the database only stays when it did arrive.
        if !name.as_ref().is_some_and(|n| db::of_family(app, false).and_then(|p| db::list_on(app, p)).is_ok_and(|have| have.contains(n))) { notes.clear(); }
        notes.insert(0, format!("{e:#}"));
    } else if p.plan.framework == "Laravel" && p.plan.npm && !p.plan.built && !(npm && import::has_node(app)) { state = State::Partly; notes.push(import::no_front_end().into()); }
    else if p.plan.framework == "Laravel" && let Some(site) = app.sites.iter().find(|s| s.name == target) && laravel::check(app, site).iter().any(|c| c.fix == Some(laravel::Fix::Migrate)) {
        state = State::Partly;
        notes.push(t("Bekleyen migration var, sayfalar hata verebilir. Laravel sayfasından Migrate'i çalıştırın.", "There are pending migrations, so pages may fail. Run Migrate on the Laravel page.").into());
    }
    if let Some(s) = &p.serve { app.config.sites.entry(target.into()).or_default().root = Some(s.clone()); app.config.save(&app.paths)?; }
    Ok((state, notes.join("\n")))
}

fn database(app: &App, name: &str, dump: &Dumped, log: Log) -> Result<(State, String)> {
    let (file, missing) = match dump { Ok(d) => d, Err(e) => bail!("{e}") };
    let on = db::of_family(app, false)?;
    let new = free_db(name, &db::list_on(app, on)?);
    log(format!("{} {name} → {new}", t("Veritabanı aktarılıyor:", "Importing the database:")));
    db::restore(app, on, &new, file, false)?;
    let here = format!("{} {new}", t("Buradaki adı:", "Its name here:"));
    Ok(match missing { None => (State::Ok, here), Some(m) => (State::Partly, format!("{here}\n{} {m}", t("Bir kısmı okunamadı:", "Part of it could not be read:"))) })
}

/// Writes Laragon's php.ini values into every PHP the moved projects use.
fn take_php(app: &mut App, l: &Laragon, pick: &Pick, done: &[Outcome], log: Log) -> Option<Outcome> {
    app.refresh();
    let used: Vec<packages::Package> = app.sites.iter().filter(|s| done.iter().any(|o| o.site.as_ref() == Some(&s.name))).filter_map(|s| webconf::site_php(app, Some(s)).cloned())
        .fold(vec![], |mut v, p| { if !v.contains(&p) { v.push(p); } v });
    let values: Vec<_> = l.php.iter().flat_map(|p| &p.values).filter(|(k, _)| pick.php.contains(k)).collect();
    if used.is_empty() || values.is_empty() { return None; }
    let text = values.iter().map(|(k, v)| format!("{k} = {v}")).collect::<Vec<_>>().join(", ");
    let r = used.iter().try_for_each(|p| {
        let ini = fs::read_to_string(php::ensure_ini(&app.paths, &app.config, p)?)?;
        php::save_ini(&app.paths, p, &values.iter().fold(ini, |s, (k, v)| php::set_directive(&s, k, v)))
    });
    let names = used.iter().map(|p| format!("PHP {}", p.version())).collect::<Vec<_>>().join(", ");
    log(format!("{names}: {text}"));
    Some(match r { Ok(()) => Outcome { name: names, state: State::Ok, note: text, site: None }, Err(e) => Outcome { name: names, state: State::Failed, note: format!("{e:#}"), site: None } })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_laragons_settings() {
        let ini = "; x\n[preferences]\nDataDir=D:\\lara gon\\data\nHostnameFormat={name}.forge\n;DataDir=E:\\old\n[apache]\nDocumentRoot=\"C:/www\"\nPort=80\n[mysqld]\ndatadir= \"C:/laragon/data/mysql-8.4\"\n";
        assert_eq!(ini_get(ini, "preferences", "DataDir"), Some("D:\\lara gon\\data"));
        assert_eq!((ini_get(ini, "Apache", "documentroot"), ini_get(ini, "nginx", "Port"), ini_get(ini, "preferences", "Port")), (Some("C:/www"), None, None));
        assert_eq!(ini_get(ini, "mysqld", "datadir"), Some("C:/laragon/data/mysql-8.4"));
        assert!(same_path(Path::new("C:/laragon/data/mysql-8.4"), Path::new("c:\\Laragon\\data\\mysql-8.4\\")));
    }

    #[test]
    fn folder_names_are_turned_back_into_database_names() {
        for (f, n) in [("shop", "shop"), ("my@002dshop", "my-shop"), ("a@0020b@002ec", "a b.c"), ("eski_yedek", "eski_yedek")] { assert_eq!(folder_db(f).as_deref(), Some(n), "{f}"); }
        for f in ["mysql", "sys", "performance_schema", "#innodb_redo", "@1Siçek", "k@00", "a@00e7"] { assert_eq!(folder_db(f), None, "{f}"); }
    }

    #[test]
    fn a_copy_leaves_out_what_only_the_old_server_needs() {
        for n in ["binlog.000012", "binlog.index", "mysql-bin.000001", "#innodb_temp", "ibtmp1", "mysqld-auto.cnf", "PC.err", "PC.pid"] { assert!(left_out(n), "{n}"); }
        for n in ["ibdata1", "#innodb_redo", "ib_logfile0", "undo_001", "mysql.ibd", "mysql", "shop", "auto.cnf", "aria_log_control"] { assert!(!left_out(n), "{n}"); }
    }

    #[test]
    fn only_settings_the_data_depends_on_are_kept() {
        let ini = "[client]\npassword=x\n[mysqld]\nport=3306\ninnodb_page_size=8K # small\ninnodb-data-file-path=ibdata1:12M:autoextend\nlower_case_table_names=2 & calc\nplugin-load=x\n";
        assert_eq!(data_options(ini), ["--loose-innodb-page-size=8K", "--loose-innodb-data-file-path=ibdata1:12M:autoextend"]);
    }

    #[test]
    fn turkish_names_can_be_read() {
        assert_eq!((shown_db("@0ni@0nek"), shown_db("@0n@2n@2w@1i@4g@1o"), shown_db("@0n@3x")), ("çiçek".into(), "çğıöşü".into(), "@0n@3x".into()));
    }

    #[test]
    fn php_sizes_compare() {
        let a = |v| amount("memory_limit", v);
        assert!(a("1G") > a("512M") && a("512M") == a("524288K") && a("-1") > a("64G") && a("128M") == a("134217728"));
        assert_eq!((amount("max_execution_time", "0"), amount("max_execution_time", "120")), (u64::MAX, 120));
        assert_eq!(php_values("[PHP]\r\nmemory_limit = 1G\r\n;post_max_size = 2G\r\nupload_max_filesize = 2 GB\r\nmax_execution_time=36000\r\n"), [("memory_limit", "1G".to_string()), ("max_execution_time", "36000".to_string())]);
    }

    #[test]
    fn databases_get_free_names() {
        let have = ["shop".to_string(), "Shop_2".into(), "a_b".into()];
        for (n, want) in [("shop", "shop_3"), ("my-shop", "my-shop"), ("a b", "a_b_2"), ("-x", "x"), ("çiçek", "_i_ek")] { assert_eq!(free_db(n, &have), want); assert!(db::valid_name(want)); }
    }

    #[test]
    fn old_servers_get_an_account_they_understand() {
        assert!(account("mysql", "8.4.3", "p").contains("CREATE USER IF NOT EXISTS") && account("mysql", "5.7.33", "p").contains("CREATE USER"));
        for (k, v) in [("mysql", "5.7.5"), ("mysql", "5.6.51"), ("mariadb", "10.11.6")] { let a = account(k, v, "p"); assert!(!a.contains("CREATE USER") && a.contains("IDENTIFIED BY 'p'"), "{k} {v}"); }
    }

    #[test]
    fn copies_in_use_are_not_swept_away() {
        let paths = Paths { root: std::env::temp_dir().join(format!("sunucuk-laragon-{}", std::process::id())) };
        let work = Work::new(&paths).unwrap();
        let left = paths.tmp().join("laragon-1-1");
        fs::create_dir_all(left.join("data")).unwrap();
        fs::write(left.join("lock"), "").unwrap();
        sweep(&paths);
        assert!(work.dir.is_dir() && !left.exists());
        let dir = work.dir.clone();
        drop(work);
        assert!(!dir.exists());
        fs::remove_dir_all(&paths.root).unwrap();
    }
}
