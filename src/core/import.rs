//! Makes a project out of a backup: a folder or an archive, with its database dump if there is one. The backup is only read.
use crate::{app::App, db, download, env, i18n::t, laravel::{self, Fix, Log, env_get, env_set}, need::Need, packages, quickapp, services, sites, webconf};
use anyhow::{Context, Result, bail};
use regex::Regex;
use serde_json::Value;
use std::{collections::BTreeSet, fs, io::{BufRead, BufReader, Read}, path::{Path, PathBuf}, process::Command};

/// Rebuilt from their lock files or useless elsewhere.
const LEFT_OUT: &[&str] = &["node_modules"];

#[derive(Clone, Debug, PartialEq)]
pub struct Dump { pub file: String, pub size: u64, pub pg: bool, outside: bool }

#[derive(Clone, Debug)]
enum Source { Folder(PathBuf), Zip(PathBuf, Vec<(String, u64)>) }

#[derive(Clone, Debug)]
pub struct Plan {
    source: Source,
    /// Path of the project inside the source, "" or ending in "/".
    root: String,
    pub name: String,
    pub framework: &'static str,
    pub version: Option<String>,
    pub need: Need,
    pub dumps: Vec<Dump>,
    pub vendor: bool,
    pub env: bool,
    /// Built front end is part of the backup.
    pub built: bool,
    pub npm: bool,
    /// Name the database had; it gets it back where that is free.
    database: Option<String>,
    /// Unpacked by us; removed with the plan.
    temp: Option<PathBuf>,
}

fn walk(dir: &Path, base: &Path, depth: usize, out: &mut Vec<(String, u64)>) {
    for e in fs::read_dir(dir).into_iter().flatten().flatten() {
        let Ok(k) = e.file_type() else { continue };
        let n = e.file_name().to_string_lossy().to_lowercase();
        if k.is_dir() { if depth > 0 && !["node_modules", "vendor", ".git"].contains(&n.as_str()) { walk(&e.path(), base, depth - 1, out); } }
        else if k.is_file() && let Ok(p) = e.path().strip_prefix(base) { out.push((p.to_string_lossy().replace('\\', "/"), e.metadata().map_or(0, |m| m.len()))); }
    }
}

impl Source {
    fn files(&self) -> Vec<(String, u64)> {
        match self { Self::Folder(d) => { let mut v = vec![]; walk(d, d, 4, &mut v); v } Self::Zip(_, v) => v.clone() }
    }
    fn has(&self, path: &str) -> bool {
        match self { Self::Folder(d) => d.join(path).exists(), Self::Zip(_, v) => { let dir = format!("{path}/"); v.iter().any(|(n, _)| n == path || n.starts_with(&dir)) } }
    }
    fn read(&self, path: &str, max: u64) -> Option<Vec<u8>> {
        let mut out = vec![];
        match self {
            Self::Folder(d) => { fs::File::open(d.join(path)).ok()?.take(max).read_to_end(&mut out).ok()?; }
            Self::Zip(z, _) => { let mut z = archive(z).ok()?; let i = index(&mut z, path)?; z.by_index(i).ok()?.take(max).read_to_end(&mut out).ok()?; }
        }
        Some(out)
    }
}

type Zip = zip::ZipArchive<BufReader<fs::File>>;
fn archive(p: &Path) -> Result<Zip> { Ok(zip::ZipArchive::new(BufReader::new(fs::File::open(p)?))?) }
fn index(z: &mut Zip, path: &str) -> Option<usize> { (0..z.len()).find(|i| z.name_for_index(*i).is_some_and(|n| n.is_ok_and(|n| n.replace('\\', "/") == path))) }

fn text(b: Option<Vec<u8>>) -> Option<String> { b.map(|b| String::from_utf8_lossy(&b).into_owned()) }

fn plain_reader(file: &str, r: impl Read + Send + 'static) -> Box<dyn BufRead + Send> {
    if file.to_lowercase().ends_with(".gz") { Box::new(BufReader::new(flate2::read::MultiGzDecoder::new(r))) } else { Box::new(BufReader::new(r)) }
}

fn is_sql(n: &str) -> bool { let n = n.to_lowercase(); n.ends_with(".sql") || n.ends_with(".sql.gz") }

fn dump(file: String, size: u64, head: &[u8], outside: bool) -> Dump {
    let mut s = vec![];
    let _ = plain_reader(&file, std::io::Cursor::new(head.to_vec())).take(4000).read_to_end(&mut s);
    let s = String::from_utf8_lossy(&s);
    Dump { pg: s.contains("PostgreSQL database") || s.contains("pg_catalog"), file, size, outside }
}

/// A dump the user picked next to the backup.
pub fn dump_file(p: &Path) -> Result<Dump> {
    let mut head = vec![];
    fs::File::open(p)?.take(65536).read_to_end(&mut head)?;
    if head.starts_with(b"PGDMP") { bail!("{}", t("Bu, pg_dump'ın özel biçimi. Düz .sql olarak yeniden alın.", "This is pg_dump's custom format. Dump it again as plain .sql.")); }
    Ok(dump(p.display().to_string(), p.metadata()?.len(), &head, true))
}

fn slug(p: &Path) -> String {
    let n = p.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
    let n = [".tar.gz", ".tgz", ".tar", ".zip", ".7z", ".rar"].iter().find_map(|e| n.strip_suffix(e)).unwrap_or(&n).to_string();
    sites::slug(&n).chars().take(50).collect::<String>().trim_matches('-').into()
}

pub fn inspect(app: &App, path: &Path) -> Result<Plan> {
    let mut temp = None;
    let lower = path.to_string_lossy().to_lowercase();
    let source = if path.is_dir() { Source::Folder(path.into()) } else if lower.ends_with(".zip") {
        let mut z = archive(path).with_context(|| t("Zip okunamadı", "The zip could not be read"))?;
        let mut v = Vec::with_capacity(z.len());
        for i in 0..z.len() {
            let f = z.by_index_raw(i)?;
            if f.encrypted() { bail!("{}", t("Zip parolalı. Önce kendiniz açıp klasörünü seçin.", "The zip has a password. Unpack it yourself and choose the folder.")); }
            if !f.is_dir() { v.push((f.name()?.replace('\\', "/"), f.size())); }
        }
        Source::Zip(path.into(), v)
    } else if [".tar", ".tar.gz", ".tgz", ".7z", ".rar"].iter().any(|e| lower.ends_with(e)) {
        // Windows' own tar refuses absolute paths and "..".
        let dir = app.paths.tmp().join(format!("import-{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_millis()));
        fs::create_dir_all(&dir)?;
        temp = Some(dir.clone());
        let mut c = Command::new(PathBuf::from(std::env::var_os("SystemRoot").unwrap_or("C:\\Windows".into())).join("System32").join("tar.exe"));
        c.arg("-xf").arg(path).arg("-C").arg(&dir);
        if let Err(e) = quickapp::stream(c, &|_| ()) { let _ = fs::remove_dir_all(&dir); return Err(e).with_context(|| t("Arşiv açılamadı", "The archive could not be unpacked")); }
        Source::Folder(dir)
    } else { bail!("{}", t("Proje klasörü ya da .zip, .tar.gz, .7z, .rar dosyası seçin", "Choose a project folder or a .zip, .tar.gz, .7z or .rar file")) };
    let r = plan(source, slug(path), temp.clone());
    if r.is_err() && let Some(d) = temp { let _ = fs::remove_dir_all(d); }
    r
}

/// A folder in which no project was recognised, taken as it is; None when it holds no files.
pub fn plain(path: &Path) -> Option<Plan> {
    let source = Source::Folder(path.into());
    if source.files().is_empty() { return None; }
    Some(Plan { source, root: String::new(), name: slug(path), framework: "HTML", version: None, need: Need::new(None, None), dumps: vec![], vendor: false, env: false, built: false, npm: false, database: None, temp: None })
}

fn plan(source: Source, name: String, temp: Option<PathBuf>) -> Result<Plan> {
    let files = source.files();
    // The shallowest folder that looks like a project; the order settles ties.
    let marks = ["artisan", "wp-includes/version.php", "composer.json", "index.php", "package.json", "public/index.php", "index.html"];
    let root = files.iter().filter_map(|(f, _)| {
        let (i, m) = marks.iter().enumerate().find(|(_, m)| f == *m || f.ends_with(&format!("/{m}")))?;
        let root = &f[..f.len() - m.len()];
        (!root.split('/').any(|d| ["vendor", "node_modules", "__MACOSX"].contains(&d))).then(|| (root.matches('/').count(), i, root.to_string()))
    }).min().map(|m| m.2).with_context(|| t("Burada bir proje bulunamadı", "No project was found here"))?;
    plan_at(source, files, root, name, temp)
}

/// A project from one of our own backups, whatever it is; its files are in "files/".
pub fn from_backup(zip: &Path, name: &str, database: Option<&str>) -> Result<Plan> {
    let mut z = archive(zip)?;
    let mut v = Vec::with_capacity(z.len());
    for i in 0..z.len() { let f = z.by_index_raw(i)?; if !f.is_dir() { v.push((f.name()?.replace('\\', "/"), f.size())); } }
    let p = plan_at(Source::Zip(zip.into(), v.clone()), v, "files/".into(), name.into(), None)?;
    Ok(Plan { name: name.into(), database: database.map(String::from), ..p })
}

fn plan_at(source: Source, files: Vec<(String, u64)>, root: String, name: String, temp: Option<PathBuf>) -> Result<Plan> {
    let at = |f: &str| format!("{root}{f}");
    let framework = sites::framework(|f| source.has(&at(f)));
    let json = |f: &str| source.read(&at(f), 64 << 20).and_then(|b| serde_json::from_slice::<Value>(&b).ok()).unwrap_or_default();
    let composer = json("composer.json");
    let php = composer["require"]["php"].as_str();
    let (version, need) = match framework {
        "Laravel" => {
            let v = laravel::locked_in(&json("composer.lock"), "laravel/framework").or_else(|| {
                let c = composer["require"]["laravel/framework"].as_str()?;
                Regex::new(r"\d+").ok()?.captures_iter(&c.split('|').map(|p| p.split('.').next().unwrap_or("")).collect::<Vec<_>>().join(" ")).filter_map(|m| m[0].parse::<u32>().ok()).max().map(|m| m.to_string())
            });
            let major = v.as_deref().and_then(|v| packages::version_key(v).first().copied());
            (v, Need::new(php, major))
        }
        "WordPress" => {
            let v = text(source.read(&at("wp-includes/version.php"), 1 << 16)).and_then(|s| Some(Regex::new(r"\$wp_version\s*=\s*'([\d.]+)").ok()?.captures(&s)?[1].to_string()));
            let need = v.as_deref().map_or_else(|| Need::new(None, None), Need::wordpress);
            (v, need)
        }
        _ => (None, Need::new(php, None)),
    };
    let mut dumps: Vec<Dump> = files.iter().filter(|(f, _)| is_sql(f) && !["vendor/", "node_modules/", "database/schema/", "__MACOSX/"].iter().any(|d| f.contains(d)))
        .take(30).filter_map(|(f, n)| Some(dump(f.clone(), *n, &source.read(f, 65536)?, false))).collect();
    dumps.sort_by_key(|d| std::cmp::Reverse(d.size));
    Ok(Plan {
        framework, version, need, dumps, name: if root.is_empty() { name } else { name_of(&root).unwrap_or(name) },
        vendor: source.has(&at("vendor/autoload.php")), env: source.has(&at(".env")),
        built: source.has(&at("public/build/manifest.json")) || source.has(&at("public/mix-manifest.json")),
        npm: source.has(&at("package.json")), source, root, database: None, temp,
    })
}

/// Removes unpacked archives a crash left behind; they may hold passwords. Fresh ones may still be in use by `snc`.
pub fn sweep(paths: &crate::paths::Paths) {
    for e in fs::read_dir(paths.tmp()).into_iter().flatten().flatten() {
        let old = e.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|a| a.as_secs() > 6 * 3600);
        if !old || !e.file_name().to_string_lossy().starts_with("import-") { continue; }
        let _ = if e.path().is_dir() { fs::remove_dir_all(e.path()) } else { fs::remove_file(e.path()) };
    }
}

/// Folder name inside the archive, unless it is a server's usual one.
fn name_of(root: &str) -> Option<String> {
    let n = slug(Path::new(root.trim_end_matches('/').rsplit('/').next()?));
    (!n.is_empty() && !["public-html", "htdocs", "www", "html", "httpdocs", "files", "site", "app", "src"].contains(&n.as_str())).then_some(n)
}

impl Plan {
    /// Folder of the project inside the source; empty when it is the source itself.
    pub fn part(&self) -> &str { self.root.trim_end_matches('/') }

    /// Also takes what lies next to the project in the source.
    pub fn whole(self) -> Self { Self { root: String::new(), ..self } }

    /// Forgets the unpacked copy, if there was one.
    pub fn discard(&self) { if let Some(t) = &self.temp { let _ = fs::remove_dir_all(t); } }

    fn copy(&self, to: &Path, log: Log) -> Result<()> {
        let skip = |rel: &str| rel.split('/').any(|d| LEFT_OUT.contains(&d));
        let mut n = 0usize;
        let mut tick = |log: Log| { n += 1; if n % 2000 == 0 { log(format!("{n} {}", t("dosya kopyalandı…", "files copied…"))); } };
        match &self.source {
            Source::Folder(d) => {
                let from = d.join(&self.root);
                let mut todo = vec![PathBuf::new()];
                while let Some(rel) = todo.pop() {
                    fs::create_dir_all(to.join(&rel))?;
                    for e in fs::read_dir(from.join(&rel)).with_context(|| from.join(&rel).display().to_string())? {
                        let e = e?;
                        let (k, rel) = (e.file_type()?, rel.join(e.file_name()));
                        // Links would lead back into the backup or out of it.
                        if k.is_symlink() || skip(&rel.to_string_lossy().replace('\\', "/")) { continue; }
                        if k.is_dir() { todo.push(rel); } else { fs::copy(e.path(), to.join(&rel)).with_context(|| e.path().display().to_string())?; tick(log); }
                    }
                }
            }
            Source::Zip(p, _) => {
                let mut z = archive(p)?;
                for i in 0..z.len() {
                    let mut f = z.by_index(i)?;
                    let name = f.name()?.replace('\\', "/");
                    let Some(rel) = name.strip_prefix(&self.root).filter(|r| !r.is_empty() && !skip(r)) else { continue };
                    if f.is_symlink() { continue; }
                    let rel = PathBuf::from(rel);
                    if rel.components().any(|c| !matches!(c, std::path::Component::Normal(_))) || name.contains(':') { bail!("{}: {name}", t("Arşivde güvensiz yol", "Unsafe path in the archive")); }
                    let dest = to.join(rel);
                    if f.is_dir() { fs::create_dir_all(dest)?; continue; }
                    fs::create_dir_all(dest.parent().context("no parent")?)?;
                    std::io::copy(&mut f, &mut fs::File::create(&dest).with_context(|| name.clone())?)?;
                    tick(log);
                }
            }
        }
        Ok(())
    }

    fn open_dump(&self, d: &Dump, app: &App) -> Result<(Box<dyn BufRead + Send>, Option<PathBuf>)> {
        if d.outside { return Ok((plain_reader(&d.file, fs::File::open(&d.file)?), None)); }
        match &self.source {
            Source::Folder(dir) => Ok((plain_reader(&d.file, fs::File::open(dir.join(&d.file))?), None)),
            Source::Zip(p, _) => {
                let tmp = app.paths.tmp().join(format!("import-{}.sql", std::process::id()));
                let mut z = archive(p)?;
                let i = index(&mut z, &d.file).context("dump")?;
                std::io::copy(&mut z.by_index(i)?, &mut fs::File::create(&tmp)?)?;
                Ok((plain_reader(&d.file, fs::File::open(&tmp)?), Some(tmp)))
            }
        }
    }
}

/// Why a dump cannot go in right now; None when it can.
pub fn dump_problem(app: &App, d: &Dump) -> Option<String> {
    let want = if d.pg { "PostgreSQL" } else { "MySQL / MariaDB" };
    let up = db::of_family(app, d.pg).ok().filter(|p| services::running(&app.paths, p.kind).is_some());
    up.is_none().then(|| format!("{want} {}", t("kapalı. Başlatırsanız veritabanı da aktarılır.", "is off. Start it to import the database too.")))
}

pub(crate) fn free_db(app: &App, on: &packages::Package, name: &str) -> Result<String> {
    let have = db::list_on(app, on)?;
    let base: String = name.replace('-', "_").chars().take(55).collect();
    Ok((1..).map(|i| if i == 1 { base.clone() } else { format!("{base}_{i}") }).find(|n| !have.iter().any(|h| h.eq_ignore_ascii_case(n))).unwrap_or(base))
}

pub fn run(app: &mut App, plan: &Plan, name: &str, dump: Option<&Dump>, npm: bool, log: Log) -> Result<()> {
    if !quickapp::valid_name(name) { bail!("{}", t("Proje adında yalnızca a-z, 0-9 ve - olabilir", "Project names may contain a-z, 0-9 and - only")); }
    let www = app.config.www(&app.paths);
    let dir = www.join(name);
    if dir.exists() { bail!("{}: {}", dir.display(), t("zaten var", "already exists")); }
    if let Some(d) = dump && let Some(why) = dump_problem(app, d) { bail!("{why}"); }
    let pkg = plan.need.provide(app, &|l| log(l))?;
    log(format!("PHP {}", pkg.version()));

    // Folders that start with a dot are no sites, so nothing serves a half-copied project.
    let stage = www.join(format!(".sunucuk-{name}"));
    if stage.exists() { fs::remove_dir_all(&stage)?; }
    log(t("Dosyalar kopyalanıyor…", "Copying files…").into());
    if let Err(e) = plan.copy(&stage, log).and_then(|_| download::rename_patiently(&stage, &dir)) { let _ = fs::remove_dir_all(&stage); return Err(e); }
    if app.active("php").is_none_or(|a| a.name != pkg.name) {
        app.config.sites.entry(name.into()).or_default().php = Some(pkg.name.clone());
        app.config.save(&app.paths)?;
    }
    app.refresh();
    finish(app, plan, name, dump, npm, log).with_context(|| t("Dosyalar alındı ama proje tam hazır değil", "The files were imported, but the project is not fully ready"))
}

fn finish(app: &mut App, plan: &Plan, name: &str, dump: Option<&Dump>, npm: bool, log: Log) -> Result<()> {
    let site = app.sites.iter().find(|s| s.name == name).cloned().context("site not found")?;
    let mut database = None;
    if let Some(d) = dump {
        let on = db::of_family(app, d.pg)?;
        let n = match &plan.database { Some(o) if db::valid_name(o) && !db::list_on(app, on)?.iter().any(|h| h.eq_ignore_ascii_case(o)) => o.clone(), _ => free_db(app, on, name)? };
        log(format!("{} {} → {n}", t("Veritabanı aktarılıyor:", "Importing the database:"), d.file));
        db::create_on(app, on, &n, None)?;
        let (r, tmp) = plan.open_dump(d, app)?;
        let res = db::import_from(app, on, &n, r);
        if let Some(t) = tmp { let _ = fs::remove_file(t); }
        // Half a database would only look like the real one.
        if res.is_err() { let _ = db::drop_on(app, on, &n); }
        res.with_context(|| t("Veritabanı dökümü aktarılamadı", "The database dump could not be imported"))?;
        database = Some(n);
    }
    match plan.framework {
        "Laravel" => {
            for d in ["storage/framework/cache/data", "storage/framework/sessions", "storage/framework/views", "storage/logs", "bootstrap/cache"] { fs::create_dir_all(site.dir.join(d))?; }
            // Hold paths of the old computer.
            for e in fs::read_dir(site.dir.join("bootstrap/cache"))?.flatten() { if e.path().extension().is_some_and(|x| x == "php") { fs::remove_file(e.path())?; } }
            let _ = fs::remove_file(site.dir.join("public/hot"));
            // An empty file is what a project leaves whose tables were never made.
            let had_sqlite = site.dir.join("database/database.sqlite").metadata().is_ok_and(|m| m.len() > 0);
            if !site.dir.join(".env").is_file() && site.dir.join(".env.example").is_file() { fs::copy(site.dir.join(".env.example"), site.dir.join(".env"))?; }
            if let Ok(old) = fs::read_to_string(site.dir.join(".env")) {
                let (new, make) = local_env(app, &site, &old, database.as_deref().zip(dump.map(|d| d.pg)), log)?;
                fs::write(site.dir.join(".env"), new)?;
                if let Some((n, pg)) = make { db::create_on(app, db::of_family(app, pg)?, &n, None)?; }
            }
            let node = npm && has_node(app);
            if plan.npm && !plan.built && !node { log(no_front_end().into()); }
            laravel::fix_some(app, name, log, &|f| match f {
                // The data is already there; changing its tables is the user's call.
                Fix::Migrate => database.is_none() && !had_sqlite,
                Fix::NpmInstall | Fix::NpmBuild => node,
                _ => true,
            })
        }
        "WordPress" => {
            let prefix = match (&database, dump) { (Some(_), Some(d)) => plan.open_dump(d, app).ok().and_then(|(r, tmp)| { let p = table_prefix(r); if let Some(t) = tmp { let _ = fs::remove_file(t); } p }), _ => None };
            quickapp::wordpress_local(app, &site.dir, database.as_deref(), prefix.as_deref())?;
            if database.is_none() { log(t("Döküm seçilmedi: wp-config.php içindeki veritabanını siz ayarlayın.", "No dump was chosen: set the database in wp-config.php yourself.").into()); }
            Ok(())
        }
        _ => {
            if let Some(n) = &database { log(format!("{} {n} (127.0.0.1, {})", t("Veritabanı hazır, projenin ayarına şunu yazın:", "The database is ready. Put this into the project's settings:"), if dump.is_some_and(|d| d.pg) { "postgres" } else { "root" })); }
            if site.dir.join("composer.json").is_file() && !site.dir.join("vendor/autoload.php").is_file() && app.active("composer").is_some() { quickapp::stream(laravel::composer(app, &site, &["install"])?, log)?; }
            Ok(())
        }
    }
}

/// Whether npm can run here.
pub fn has_node(app: &App) -> bool { app.active("nodejs").is_some() || env::on_path("node.exe") }

pub fn no_front_end() -> &'static str { t("Yedekte derlenmiş ön yüz yok. Node.js ile derlenene kadar sayfalar hata verebilir.", "The backup has no built front end. Pages may fail until it is built with Node.js.") }

fn table_prefix(r: impl BufRead) -> Option<String> {
    let re = Regex::new(r"(?i)CREATE TABLE (?:IF NOT EXISTS )?`?([A-Za-z0-9_]*)options`?\s").ok()?;
    r.split(b'\n').map_while(Result::ok).filter(|l| l.len() < 500).find_map(|l| re.captures(&String::from_utf8_lossy(&l)).map(|c| c[1].to_string()))
}

/// Turns a server's .env into one for this computer. Live databases and mail servers are cut off on purpose:
/// a test here must not change real data or write to real customers. Also returns a database that has to be created.
fn local_env(app: &App, site: &sites::Site, old: &str, dumped: Option<(&str, bool)>, log: Log) -> Result<(String, Option<(String, bool)>)> {
    let get = |k: &str| env_get(old, k).unwrap_or_default();
    let mut set: Vec<(&str, String)> = vec![("APP_ENV", "local".into()), ("APP_DEBUG", "true".into()), ("APP_URL", site.url(&app.config).trim_end_matches('/').into())];
    let conn = Some(get("DB_CONNECTION")).filter(|c| !c.is_empty()).unwrap_or(if get("DB_DATABASE").is_empty() { "sqlite" } else { "mysql" }.into());
    let mut make = None;
    if dumped.is_some() || ["mysql", "mariadb", "pgsql"].contains(&conn.as_str()) {
        let remote = [get("DB_HOST"), get("DB_URL"), get("DATABASE_URL")].into_iter().find(|h| !h.is_empty() && !laravel::is_local(h));
        // The project's own kind of server; the other one where only that runs.
        let own = conn == "pgsql";
        let server = [own, !own].into_iter().filter_map(|pg| db::of_family(app, pg).ok()).find(|p| services::running(&app.paths, p.kind).is_some());
        let pg = dumped.map_or(server.map_or(own, |p| p.kind == "postgresql"), |d| d.1);
        let name = match (dumped, server) { (Some(d), _) => d.0.to_string(), (None, Some(s)) => { let n = free_db(app, s, &site.name)?; make = Some((n.clone(), pg)); n } (None, None) => webconf::site_id(site).replace('-', "_") };
        let port = if pg { app.config.ports.postgresql } else { app.config.ports.mysql };
        set.extend([("DB_CONNECTION", if pg { "pgsql" } else { "mysql" }.into()), ("DB_HOST", "127.0.0.1".into()), ("DB_PORT", port.to_string()), ("DB_DATABASE", name),
            ("DB_USERNAME", if pg { "postgres" } else { "root" }.into()), ("DB_PASSWORD", app.config.db_password.clone())]);
        for k in ["DB_URL", "DATABASE_URL", "DB_SOCKET"] { if !get(k).is_empty() { set.push((k, String::new())); } }
        if remote.is_some() { log(t("Uzak veritabanı bağlantısı yerel veritabanıyla değiştirildi.", "The remote database connection was replaced with a local one.").into()); }
    } else if conn == "sqlite" && Path::new(&get("DB_DATABASE")).has_root() {
        set.push(("DB_DATABASE", crate::paths::fwd(&site.dir.join("database").join("database.sqlite"))));
    }
    if app.active("mailpit").is_some() {
        set.extend([(if get("MAIL_DRIVER").is_empty() { "MAIL_MAILER" } else { "MAIL_DRIVER" }, "smtp".into()), ("MAIL_HOST", "127.0.0.1".into()), ("MAIL_PORT", app.config.ports.mail_smtp.to_string()), ("MAIL_USERNAME", "null".into()), ("MAIL_PASSWORD", "null".into())]);
        for k in ["MAIL_ENCRYPTION", "MAIL_SCHEME"] { if !get(k).is_empty() { set.push((k, "null".into())); } }
    } else { set.push((if get("MAIL_DRIVER").is_empty() { "MAIL_MAILER" } else { "MAIL_DRIVER" }, "log".into())); }
    if !["", "null"].contains(&get("SESSION_DOMAIN").as_str()) { set.push(("SESSION_DOMAIN", "null".into())); }
    if get("SESSION_SECURE_COOKIE") == "true" && !site.ssl { set.push(("SESSION_SECURE_COOKIE", "false".into())); }
    let changed: BTreeSet<&str> = set.iter().filter(|(k, v)| get(k) != *v).map(|(k, _)| *k).collect();
    if !changed.is_empty() { log(format!("{} {}", t(".env bu bilgisayara uyarlandı:", ".env adapted to this computer:"), changed.into_iter().collect::<Vec<_>>().join(", "))); }
    Ok((set.iter().fold(old.to_string(), |s, (k, v)| env_set(&s, k, v)), make))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_project_inside_a_backup() {
        let z = |names: &[&str]| plan(Source::Zip("x.zip".into(), names.iter().map(|n| (n.to_string(), 1)).collect()), "yedek".into(), None);
        let p = z(&["home/site/shop/artisan", "home/site/shop/composer.json", "home/site/shop/vendor/a/artisan", "home/site/shop/package.json"]).unwrap();
        assert_eq!((p.root.as_str(), p.name.as_str(), p.framework, p.npm, p.vendor), ("home/site/shop/", "shop", "Laravel", true, false));
        let p = z(&["public_html/wp-includes/version.php", "public_html/wp-login.php", "public_html/index.php"]).unwrap();
        assert_eq!((p.root.as_str(), p.name.as_str(), p.framework), ("public_html/", "yedek", "WordPress"));
        assert!(z(&["a.txt", "vendor/x/composer.json"]).is_err());
    }

    #[test]
    fn reads_the_prefix_of_wordpress_tables() {
        assert_eq!(table_prefix(&b"x\nCREATE TABLE `wpx7_options` (\n"[..]).as_deref(), Some("wpx7_"));
        assert_eq!(table_prefix(&b"nothing"[..]), None);
    }
}
