//! Backups of projects and databases to places outside this computer, by hand or on a schedule, and back again.
//! Each project is one encrypted file with its database; what did not change is not sent again. Restoring never overwrites anything.
use crate::{app::App, cloud::{Entry, Login, Meter, Place, Store}, config::SiteConfig, db, i18n::t, import, laravel::Log, packages, paths::{Paths, write_if_changed}, seal::{self, Opened, Sealer}, win};
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{collections::{BTreeMap, BTreeSet}, fs, io::{BufRead, BufReader, BufWriter, Read, Write}, os::windows::fs::OpenOptionsExt, path::{Path, PathBuf}, sync::{Mutex, atomic::{AtomicU32, Ordering::Relaxed}}};
use zip::write::SimpleFileOptions;

const ENDING: &str = ".sncb";
const ABOUT: &str = "sunucuk.json";
const DUMP: &str = "database.sql";
const FILES: &str = "files/";
const HOUR: i64 = 3600;

// ---- Settings, secrets, memory --------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Target { pub id: String, pub name: String, pub place: Place }

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Folder of this computer in every place, so that several can share one.
    pub pc: String,
    /// Copies kept of each project and database.
    pub keep: u32,
    /// "off", "day" or "week"
    pub every: String,
    /// "13:00"
    pub at: String,
    /// 0 is Monday.
    pub weekday: u8,
    /// When the schedule was last changed; it counts from there.
    pub since: i64,
    /// Items that stay out. Everything else is backed up, new projects too.
    pub skip: BTreeSet<String>,
    /// Computer these settings belong to. Sunucuk is portable: a copy on another one must not share `pc`.
    #[serde(default = "String::new")]
    pub owner: String,
    pub targets: Vec<Target>,
}

/// Tells this Windows installation from others; nothing can be learned from it.
fn machine() -> String {
    static ID: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
        let id: Option<String> = winreg::RegKey::predef(winreg::enums::HKEY_LOCAL_MACHINE).open_subkey("SOFTWARE\\Microsoft\\Cryptography").and_then(|k| k.get_value("MachineGuid")).ok();
        digest(&format!("sunucuk {}", id.unwrap_or_else(|| std::env::var("COMPUTERNAME").unwrap_or_default())))
    });
    ID.clone()
}

/// Eight letters that stand for a text.
fn digest(s: &str) -> String { Sha256::digest(s.as_bytes()).iter().take(4).map(|b| format!("{b:02x}")).collect() }

/// Folder name for a computer. Where letters get lost, a mark keeps two computers apart.
fn pc_name(name: &str) -> String {
    let pc = crate::sites::slug(name);
    if pc.is_empty() { format!("bilgisayar-{}", digest(name)) } else if name.chars().any(|c| c.is_alphabetic() && !c.is_ascii() && !"ıİşŞğĞüÜöÖçÇ".contains(c)) { format!("{pc}-{}", digest(name)) } else { pc }
}

impl Default for Settings {
    fn default() -> Self {
        Self { pc: pc_name(&std::env::var("COMPUTERNAME").unwrap_or_default()), owner: machine(), keep: 7, every: "off".into(), at: "13:00".into(), weekday: 0, since: 0, skip: BTreeSet::new(), targets: vec![] }
    }
}

/// Not printable on purpose.
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Secrets { pub password: String, /// Earlier ones; older backups still need them.
    pub old: Vec<String>, /// New with every password; tells which one a backup was made with.
    pub turn: String, pub logins: BTreeMap<String, Login> }

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Done { print: String, key: String, size: u64, turn: String, /// Files that could not be read then.
    missing: Vec<String> }

impl Done {
    /// Whether this backup is still there, whole, and of what there is now in `dir`.
    fn holds(&self, print: &str, turn: &str, there: &[Saved], dir: Option<&Path>) -> bool {
        self.print == print && self.turn == turn && there.iter().any(|x| x.key == self.key && x.size == self.size) && !self.missing.iter().any(|f| dir.is_some_and(|d| fs::File::open(d.join(f)).is_ok()))
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Run { pub at: i64, pub seconds: i64, pub saved: u32, pub same: u32, pub bytes: u64, pub problems: Vec<String>, pub stopped: bool }

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Memory {
    /// Target, item: what was sent last.
    done: BTreeMap<String, BTreeMap<String, Done>>,
    /// Newest first.
    pub runs: Vec<Run>,
    /// Last run that reached every place, and last one that began.
    pub good: i64,
    pub tried: i64,
}

fn settings_file(p: &Paths) -> PathBuf { p.etc().join("backup.toml") }
fn secrets_file(p: &Paths) -> PathBuf { p.etc().join("backup.secret") }
fn memory_file(p: &Paths) -> PathBuf { p.data().join("backup.json") }

impl Settings {
    /// On another computer than before the backups get a folder of their own there. The old ones stay and can be restored.
    fn on(mut self, me: &str, name: &str) -> Self {
        if !self.owner.is_empty() && self.owner != me { let pc = pc_name(name); self.pc = if pc == self.pc { format!("{pc}-{me}") } else { pc }; }
        self.owner = me.into();
        self
    }
    pub fn load(p: &Paths) -> Result<Self> {
        match fs::read_to_string(settings_file(p)) {
            Ok(s) => { let s: Self = toml::from_str(&s).with_context(|| settings_file(p).display().to_string())?; ensure!(crate::cloud::valid_key(&s.pc) && !s.pc.contains('/'), "etc/backup.toml: pc"); Ok(s.on(&machine(), &std::env::var("COMPUTERNAME").unwrap_or_default())) }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e.into()),
        }
    }
    pub fn save(&self, p: &Paths) -> Result<()> { write_if_changed(&settings_file(p), &toml::to_string_pretty(self)?).map(|_| ()) }
}

impl Secrets {
    /// An error when the file is there but belongs to another Windows user or computer.
    pub fn load(p: &Paths) -> Result<Self> {
        match fs::read(secrets_file(p)) {
            Ok(b) => Ok(serde_json::from_slice(&seal::unprotect(&b).with_context(|| t("Yedek şifresi ve anahtarlar başka bir Windows kullanıcısına ait, burada açılamıyor. Yeniden girin.", "The backup password and keys belong to another Windows user and cannot be opened here. Enter them again."))?)?),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e.into()),
        }
    }
    pub fn save(&self, p: &Paths) -> Result<()> {
        let (to, tmp) = (secrets_file(p), secrets_file(p).with_extension("secret-tmp"));
        let mut f = fs::File::create(&tmp)?;
        f.write_all(&seal::protect(&serde_json::to_vec(self)?)?)?;
        f.sync_all()?;
        drop(f);
        Ok(fs::rename(tmp, to)?)
    }
}

impl Memory {
    /// When an item was last sent anywhere.
    pub fn last(&self, item: &str) -> Option<i64> { self.done.values().filter_map(|t| unstamp(t.get(item)?.key.rsplit('/').next()?.strip_suffix(ENDING)?)).max() }
    pub fn load(p: &Paths) -> Self { fs::read(memory_file(p)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default() }
    fn save(&self, p: &Paths) -> Result<()> { write_if_changed(&memory_file(p), &serde_json::to_string(self)?).map(|_| ()) }
}

/// From now on backups get this password. Earlier ones keep theirs, which stays on this computer.
pub fn set_password(p: &Paths, new: &str) -> Result<()> {
    if let Some(why) = seal::weak(new) { bail!("{why}"); }
    let mut s = match Secrets::load(p) {
        Ok(s) => s,
        // Another Windows user's: that one can still read it, and old backups may need what is in it.
        Err(_) => { let f = secrets_file(p); fs::read(&f)?; fs::rename(&f, f.with_extension(format!("secret-{}", stamp(db::now()))))?; Secrets::default() }
    };
    if s.password == new { return Ok(()); }
    if !s.password.is_empty() { let old = std::mem::take(&mut s.password); s.old.retain(|o| *o != old && o != new); s.old.push(old); }
    s.password = new.into();
    // Everything goes out once more, so that the new password alone opens a full set.
    s.turn = seal::token()?;
    s.save(p)
}

/// Adds a place, or changes the one with the same id, after trying it. `Ok(false)`: it may not remove old backups there.
pub fn set_target(app: &App, target: &Target, login: Option<Login>) -> Result<bool> {
    let p = &app.paths;
    if let Place::Folder { path } = &target.place {
        let real = |p: &Path| fs::canonicalize(p).unwrap_or(p.into());
        ensure!(!real(path).starts_with(real(&app.config.www(p))), "{}", t("Yedek klasörü projelerin içinde olamaz", "The backup folder cannot be inside the projects"));
        // On a drive with Sunucuk in "\\Sunucuk" the backups would land in the installation itself.
        ensure!(![path.clone(), path.join("Sunucuk")].iter().any(|x| real(x).starts_with(real(&p.root))), "{}", t("Burası Sunucuk'un kendi klasörü. Yedekler için başka bir yer seçin.", "This is Sunucuk's own folder. Choose another place for the backups."));
    }
    if let Place::Drive { account } = &target.place {
        ensure!(account.is_empty() || !Settings::load(p)?.targets.iter().any(|x| x.id != target.id && x.place == target.place), "{account}: {}", t("bu Google hesabı zaten yerler arasında", "this Google account is already one of the places"));
    }
    let known = Secrets::load(p)?.logins.remove(&target.id);
    let all = Store::open(&target.place, login.as_ref().or(known.as_ref()))?.check(&p.tmp())?;
    let mut s = Settings::load(p)?;
    match s.targets.iter_mut().find(|x| x.id == target.id) { Some(x) => *x = target.clone(), None => s.targets.push(target.clone()) }
    // Read again: the password may have been changed while the place was tried.
    if let Some(l) = login { let mut x = Secrets::load(p)?; x.logins.insert(target.id.clone(), l); x.save(p)?; }
    s.save(p)?;
    Ok(all)
}

/// Gives the permission for a Google account back; the place then no longer works. Nothing to do for the others.
pub fn sign_out(p: &Paths, target: &Target) -> Result<()> {
    if !matches!(target.place, Place::Drive { .. }) { return Ok(()); }
    Secrets::load(p)?.logins.get(&target.id).map_or(Ok(()), crate::drive::sign_out)
}

/// Forgets a place. The backups in it stay.
pub fn remove_target(p: &Paths, id: &str) -> Result<()> {
    let mut s = Settings::load(p)?;
    s.targets.retain(|t| t.id != id);
    s.save(p)?;
    if let Ok(mut x) = Secrets::load(p) && x.logins.remove(id).is_some() { x.save(p)?; }
    let mut m = Memory::load(p);
    m.done.remove(id);
    m.save(p)
}

// ---- Schedule -------------------------------------------------------------------------------

/// Latest moment up to now at which the schedule wanted a backup.
fn wanted(s: &Settings, now: time::OffsetDateTime) -> Option<time::OffsetDateTime> {
    let (h, m) = s.at.split_once(':')?;
    let at = now.replace_time(time::Time::from_hms(h.parse().ok()?, m.parse().ok()?, 0).ok()?);
    let back = match s.every.as_str() { "day" => 0, "week" => (now.weekday().number_days_from_monday() + 7 - s.weekday % 7) % 7, _ => return None };
    let at = at - time::Duration::days(back as i64);
    Some(if at > now { at - time::Duration::days(if s.every == "week" { 7 } else { 1 }) } else { at })
}

/// Next moment of the schedule.
pub fn next(s: &Settings, now: time::OffsetDateTime) -> Option<time::OffsetDateTime> { Some(wanted(s, now)? + time::Duration::days(if s.every == "week" { 7 } else { 1 })) }

/// Whether a scheduled backup should begin: also a missed one, and an hour after one that did not reach its place.
pub fn due(s: &Settings, m: &Memory, now: time::OffsetDateTime) -> bool {
    // A time from the future was written while the clock was wrong and must not hold back every backup until then.
    let past = |at: i64| if at > now.unix_timestamp() { 0 } else { at };
    !s.targets.is_empty() && wanted(s, now).is_some_and(|w| w.unix_timestamp() > past(m.good).max(past(s.since))) && now.unix_timestamp() - past(m.tried) >= HOUR
}

// ---- What there is to back up ---------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
pub struct Item { pub id: String, pub name: String, /// A project, not a database alone.
    pub site: bool, /// Server and database.
    pub db: Option<(&'static str, String)> }

/// A name in letters that every place accepts, and that can be turned back.
fn encode(n: &str) -> String {
    let all = letters(n);
    if all.len() <= LONGEST { return all; }
    // No place takes a longer name. The true one is inside the backup; the digest keeps two apart that begin alike.
    let mut s = String::new();
    for c in n.chars() { let c = letters(c.encode_utf8(&mut [0; 4])); if s.len() + c.len() > LONGEST - 10 { break; } s += &c; }
    format!("{s}~-{}", digest(n))
}
const LONGEST: usize = 200;
fn letters(n: &str) -> String { n.bytes().map(|b| if b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_' { (b as char).to_string() } else { format!("~{b:02X}") }).collect() }

fn decode(n: &str) -> Option<String> {
    if let Some((n, _)) = n.split_once("~-") { return decode(n).map(|n| n + "…"); }
    let (mut out, b, mut i) = (vec![], n.as_bytes(), 0);
    while i < b.len() { if b[i] == b'~' { out.push(u8::from_str_radix(n.get(i + 1..i + 3)?, 16).ok()?); i += 3; } else { out.push(b[i]); i += 1; } }
    String::from_utf8(out).ok()
}

/// The server a project's database is on: the running one of its family, or the one Sunucuk would start.
fn server(app: &App, pg: bool) -> Option<&'static str> {
    let kinds: Vec<&'static str> = db::SQL_KINDS.iter().copied().filter(|k| (*k == "postgresql") == pg && app.active(k).is_some()).collect();
    kinds.iter().copied().find(|k| app.pid(k).is_some()).or_else(|| kinds.iter().copied().find(|k| app.config.is_enabled(k))).or_else(|| kinds.iter().copied().find(|k| !db::data_dirs(app, k).is_empty()))
}

/// Projects with their databases, then the databases no project names. Those can only be seen on servers that run.
pub fn items(app: &App) -> Vec<Item> {
    let links = db::links(app);
    let mut v: Vec<Item> = app.sites.iter().map(|s| {
        let port = |pg| if pg { app.config.ports.postgresql } else { app.config.ports.mysql };
        let db = links.iter().find(|l| l.site == s.name && l.port == port(l.pg)).and_then(|l| Some((server(app, l.pg)?, l.db.clone())));
        Item { id: format!("project-{}", encode(&s.name)), name: s.name.clone(), site: true, db }
    }).collect();
    for k in db::SQL_KINDS.iter().filter(|k| app.pid(k).is_some()) {
        let Some(pkg) = app.active(k) else { continue };
        for d in db::list_on(app, pkg).unwrap_or_default() {
            if v.iter().any(|i| i.db.as_ref().is_some_and(|x| x.0 == *k && db::same_name(pkg, &x.1, &d))) { continue; }
            v.push(Item { id: format!("db-{k}-{}", encode(&d)), name: d.clone(), site: false, db: Some((k, d)) });
        }
    }
    v
}

struct Found { rel: String, path: PathBuf, size: u64, time: u64 }

/// Rebuilt by one command, or worthless tomorrow.
fn left_out(rel: &str, packages: bool, laravel: bool) -> bool {
    let name = rel.rsplit('/').next().unwrap_or(rel);
    let under = |d: &str| rel.strip_prefix(d).is_some_and(|r| r.starts_with('/'));
    name.eq_ignore_ascii_case("node_modules") || packages && rel.eq_ignore_ascii_case("vendor")
        || laravel && name != ".gitignore" && (under("storage/framework") && ["cache", "sessions", "views", "testing"].iter().any(|d| under(&format!("storage/framework/{d}"))) && !["storage/framework/cache/data"].contains(&rel)
            || under("storage/logs") || under("storage/debugbar") || under("bootstrap/cache") && name.ends_with(".php") || rel == "public/hot")
        || ["wp-content/cache", "wp-content/upgrade", "wp-content/upgrade-temp-backup"].contains(&rel)
}

/// Files of a project, sorted, and its empty folders.
fn walk(root: &Path, stop: &Meter) -> Result<(Vec<Found>, Vec<String>)> {
    let packages = root.join("composer.json").is_file() && root.join("composer.lock").is_file();
    let laravel = root.join("artisan").is_file();
    let (mut files, mut empty, mut todo) = (vec![], vec![], vec![String::new()]);
    while let Some(d) = todo.pop() {
        stop.go_on()?;
        let mut any = false;
        for e in fs::read_dir(root.join(&d)).with_context(|| root.join(&d).display().to_string())? {
            let e = e?;
            let Ok(name) = e.file_name().into_string() else { bail!("{}: {}", root.join(&d).display(), t("adı okunamayan bir dosya var", "holds a file whose name cannot be read")) };
            let (rel, k) = (if d.is_empty() { name } else { format!("{d}/{name}") }, e.file_type()?);
            // Links lead to other places, or back into the project.
            if k.is_symlink() || left_out(&rel, packages, laravel) { continue; }
            any = true;
            if k.is_dir() { todo.push(rel); continue; }
            // The folder itself may still tell the old size and time of a file that a program holds open, like a SQLite database.
            let m = fs::metadata(e.path()).or_else(|_| e.metadata())?;
            let time = m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_nanos() as u64);
            files.push(Found { path: e.path(), rel, size: m.len(), time });
        }
        if !any && !d.is_empty() { empty.push(d); }
    }
    files.sort_by(|a, b| a.rel.cmp(&b.rel));
    empty.sort();
    Ok((files, empty))
}

/// Lines that differ in every dump of the same data.
fn passing(l: &[u8]) -> bool { ["-- Dump completed", "-- Dumped ", "\\restrict", "\\unrestrict"].iter().any(|p| l.starts_with(p.as_bytes())) }

fn print(files: &[Found], empty: &[String], dump: Option<&Path>) -> Result<String> {
    let mut h = Sha256::new();
    for f in files { h.update(format!("{}\0{}\0{}\n", f.rel, f.size, f.time)); }
    for d in empty { h.update(format!("{d}/\n")); }
    if let Some(d) = dump {
        let (mut r, mut l) = (BufReader::with_capacity(1 << 20, fs::File::open(d)?), vec![]);
        while { l.clear(); r.read_until(b'\n', &mut l)? > 0 } { if !passing(&l) { h.update(&l); } }
    }
    Ok(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

// ---- One file -------------------------------------------------------------------------------

/// What a backup says about itself.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct About { pub version: u32, pub name: String, pub site: bool, pub framework: String, pub php: String, pub made: i64, pub files: u64, pub database: Option<Database>, pub config: Option<SiteConfig>, /// Laravel's public/storage was there.
    pub storage: bool, /// Files that could not be read.
    pub missing: Vec<String> }

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Database { pub server: String, pub version: String, pub name: String }

/// Pictures, films and archives do not get smaller.
fn packed(rel: &str) -> bool {
    let e = rel.rsplit('.').next().unwrap_or("").to_lowercase();
    ["jpg", "jpeg", "png", "gif", "webp", "avif", "mp4", "webm", "mov", "mp3", "ogg", "zip", "gz", "tgz", "7z", "rar", "xz", "bz2", "zst", "woff", "woff2", "pdf", "docx", "xlsx", "pptx", "phar"].contains(&e.as_str())
}

fn pack(to: &Path, password: &str, about: &mut About, files: &[Found], empty: &[String], dump: Option<&Path>, live: &Live) -> Result<()> {
    let opt = |size: u64, stored: bool| SimpleFileOptions::default().large_file(size > 0xf000_0000).compression_method(if stored { zip::CompressionMethod::Stored } else { zip::CompressionMethod::Deflated });
    let mut s = Sealer::new(BufWriter::with_capacity(1 << 20, fs::File::create(to)?), password)?;
    let mut z = zip::ZipWriter::new_stream(&mut s);
    let total: u64 = files.iter().map(|f| f.size).sum::<u64>() + dump.map_or(0, |d| d.metadata().map_or(0, |m| m.len()));
    live.meter.done.store(0, Relaxed);
    live.meter.total.store(total, Relaxed);
    let mut buf = vec![0u8; 256 << 10];
    let mut add = |z: &mut zip::ZipWriter<_>, name: &str, mut r: Box<dyn Read>, size: u64, stored: bool| -> Result<()> {
        z.start_file(name, opt(size, stored))?;
        loop {
            live.meter.go_on()?;
            let n = r.read(&mut buf).with_context(|| name.to_string())?;
            if n == 0 { return Ok(()); }
            z.write_all(&buf[..n])?;
            live.meter.done.fetch_add(n as u64, Relaxed);
        }
    };
    // First, so that a restore finds the database next to the project.
    if let Some(d) = dump { let f = fs::File::open(d)?; let n = f.metadata()?.len(); add(&mut z, DUMP, Box::new(f), n, false)?; }
    for d in empty { z.add_directory(format!("{FILES}{d}/"), opt(0, true))?; }
    for f in files {
        // Gone since the look around, or held by another program.
        let r = match fs::File::open(&f.path) { Ok(r) => r, Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue, Err(_) => { about.missing.push(f.rel.clone()); continue; } };
        // A log may grow while it is read.
        let n = r.metadata()?.len();
        add(&mut z, &format!("{FILES}{}", f.rel), Box::new(r.take(n)), n, packed(&f.rel))?;
        about.files += 1;
    }
    add(&mut z, ABOUT, Box::new(std::io::Cursor::new(serde_json::to_vec_pretty(about)?)), 0, false)?;
    z.finish()?;
    s.finish()?.into_inner().map_err(|e| e.into_error())?.sync_all()?;
    Ok(())
}

type Archive = zip::ZipArchive<BufReader<Opened<fs::File>>>;

fn open(file: &Path, passwords: &[&str]) -> Result<Archive> {
    let mut last = seal::WrongPassword.into();
    for p in passwords {
        match Opened::new(fs::File::open(file).with_context(|| file.display().to_string())?, p) {
            Ok(o) => return Ok(zip::ZipArchive::new(BufReader::with_capacity(256 << 10, o))?),
            Err(e) if e.is::<seal::WrongPassword>() => last = e,
            Err(e) => return Err(e),
        }
    }
    Err(last)
}

fn about(z: &mut Archive) -> Result<About> {
    let mut s = String::new();
    z.by_name(ABOUT).with_context(|| t("Bu yedekte ne olduğu yazmıyor", "This backup does not say what it holds"))?.take(1 << 20).read_to_string(&mut s)?;
    let a: About = serde_json::from_str(&s)?;
    ensure!(a.version <= 1, "{}", t("Bu yedek daha yeni bir Sunucuk ile alınmış, önce Sunucuk'u güncelleyin", "A newer Sunucuk made this backup; update Sunucuk first"));
    Ok(a)
}

/// Reads a finished backup from beginning to end; the zip checks every file inside.
fn verify(file: &Path, password: &str, stop: &Meter) -> Result<()> {
    let mut z = open(file, &[password])?;
    about(&mut z)?;
    let mut b = vec![0u8; 256 << 10];
    for i in 0..z.len() { let mut f = z.by_index(i)?; while f.read(&mut b)? > 0 { stop.go_on()?; } }
    Ok(())
}

// ---- Running --------------------------------------------------------------------------------

/// What a running backup or restore is doing.
#[derive(Default)]
pub struct Live { pub meter: Meter, pub text: Mutex<String>, pub at: AtomicU32, pub of: AtomicU32 }

impl Live { fn say(&self, s: String) { *self.text.lock().unwrap() = s; } }

/// Folder for dumps and unfinished files. Only one backup or restore runs at a time; the open lock file tells, also between `snc` and the window.
struct Work { dir: PathBuf, _lock: fs::File }

impl Work {
    fn new(p: &Paths) -> Result<Self> {
        let lock = fs::OpenOptions::new().write(true).create(true).truncate(false).share_mode(0).open(p.tmp().join("backup.lock"))
            .with_context(|| t("Şu an başka bir yedekleme ya da geri yükleme sürüyor", "Another backup or restore is running"))?;
        // What a crash left behind; it may hold a dump.
        for e in fs::read_dir(p.tmp())?.flatten() { if e.file_name().to_string_lossy().starts_with("backup-work-") { let _ = fs::remove_dir_all(e.path()); } }
        let dir = p.tmp().join(format!("backup-work-{}", std::process::id()));
        fs::create_dir_all(&dir)?;
        Ok(Self { dir, _lock: lock })
    }
}

impl Drop for Work { fn drop(&mut self) { let _ = fs::remove_dir_all(&self.dir); } }

/// Removes what a crash left behind, unless a backup is running.
pub fn sweep(p: &Paths) { let left = fs::read_dir(p.tmp()).into_iter().flatten().flatten().any(|e| e.file_name().to_string_lossy().starts_with("backup-work-")); if left { let _ = Work::new(p); } }

/// Servers that were off and only run for this.
struct Woken<'a> { app: &'a App, kinds: Vec<&'static str> }

impl Woken<'_> {
    fn wake(&mut self, kind: &'static str, log: Log) -> Result<()> {
        if self.app.pid(kind).is_some() { return Ok(()); }
        log(format!("{} {}", packages::kind(kind).map_or(kind, |k| k.title), t("yedek için başlatılıyor…", "is starting for the backup…")));
        self.app.start(kind)?;
        self.kinds.push(kind);
        Ok(())
    }
}

impl Drop for Woken<'_> {
    // The user may have started the rest meanwhile and need them now.
    fn drop(&mut self) { if self.app.pid(&self.app.config.web_server).is_none() { for k in &self.kinds { self.app.stop(k); } } }
}

fn stamp(at: i64) -> String {
    let t = time::OffsetDateTime::from_unix_timestamp(at).unwrap_or(time::OffsetDateTime::UNIX_EPOCH);
    format!("{:04}{:02}{:02}T{:02}{:02}{:02}Z", t.year(), u8::from(t.month()), t.day(), t.hour(), t.minute(), t.second())
}

fn unstamp(s: &str) -> Option<i64> {
    let s = s.strip_suffix('Z')?;
    let (d, h) = s.split_once('T').filter(|(d, h)| d.len() == 8 && h.len() == 6 && s.is_ascii())?;
    let n = |s: &str| s.parse::<u8>().ok();
    let day = time::Date::from_calendar_date(d[..4].parse().ok()?, time::Month::try_from(n(&d[4..6])?).ok()?, n(&d[6..])?).ok()?;
    Some(day.with_hms(n(&h[..2])?, n(&h[2..4])?, n(&h[4..])?).ok()?.assume_utc().unix_timestamp())
}

/// A backup in one of the places.
#[derive(Clone, Debug, PartialEq)]
pub struct Saved { pub key: String, pub pc: String, pub item: String, pub site: bool, pub name: String, pub at: i64, pub size: u64 }

fn saved(e: &Entry) -> Option<Saved> {
    // Less than an empty backup: cut off by a sync program or a full disk.
    if e.size < seal::SMALLEST { return None; }
    let [pc, item, file] = e.key.split('/').collect::<Vec<_>>()[..] else { return None };
    let (site, name) = match item.split_once('-')? { ("project", n) => (true, n), ("db", n) => (false, n.split_once('-')?.1), _ => return None };
    Some(Saved { key: e.key.clone(), pc: pc.into(), item: item.into(), site, name: decode(name)?, at: unstamp(file.strip_suffix(ENDING)?)?, size: e.size })
}

fn store(p: &Paths, id: &str) -> Result<Store> {
    let s = Settings::load(p)?;
    let t = s.targets.iter().find(|t| t.id == id).context("target")?;
    Store::open(&t.place, Secrets::load(p)?.logins.get(id))
}

/// Backups in a place, of every computer, newest first.
pub fn list(p: &Paths, target: &str) -> Result<Vec<Saved>> {
    let mut v: Vec<Saved> = store(p, target)?.list()?.iter().filter_map(saved).collect();
    v.sort_by(|a, b| b.at.cmp(&a.at).then(a.name.cmp(&b.name)));
    Ok(v)
}

struct Open<'a> { target: &'a Target, store: Store, there: Vec<Saved>, /// One after the other; two end it for this run.
    failed: u32, missed: bool }

/// Backs up everything that is not left out and that changed, or the items in `only`. What went wrong with single parts is in the result.
pub fn run(app: &App, only: Option<&[String]>, live: &Live, log: Log) -> Result<Run> {
    let p = &app.paths;
    let (s, secrets) = (Settings::load(p)?, Secrets::load(p)?);
    ensure!(!s.targets.is_empty(), "{}", t("Önce yedeklerin gideceği bir yer ekleyin", "First add a place for the backups"));
    ensure!(!secrets.password.is_empty(), "{}", t("Önce bir yedek şifresi belirleyin", "First set a backup password"));
    let work = Work::new(p)?;
    let began = db::now();
    // Says whose settings these are, for a copy on another computer.
    s.save(p)?;
    let mut m = Memory::load(p);
    m.tried = began;
    m.save(p)?;
    let mut run = Run { at: began, ..Default::default() };
    let mut unreached = false;
    let mut open: Vec<Open> = vec![];
    for t in &s.targets {
        live.say(format!("{}…", t.name));
        match Store::open(&t.place, secrets.logins.get(&t.id)).and_then(|store| {
            let all = store.list()?;
            // Half files of a run that was cut off.
            for e in all.iter().filter(|e| e.key.ends_with(".part") && e.key.split_once('/').is_some_and(|k| k.0 == s.pc)) { let _ = store.delete(&e.key); }
            Ok(Open { target: t, there: all.iter().filter_map(saved).filter(|x| x.pc == s.pc).collect(), store, failed: 0, missed: false })
        }) {
            Ok(o) => open.push(o),
            Err(e) => { log(format!("× {}: {e:#}", t.name)); run.problems.push(format!("{}: {e:#}", t.name)); unreached = true; }
        }
    }
    let r = if open.is_empty() { Ok(()) } else { all(app, only, &s, &secrets, &work, &mut open, &mut m, &mut run, live, log) };
    run.stopped = live.meter.go_on().is_err();
    if let Err(e) = r && !run.stopped { run.problems.push(format!("{e:#}")); }
    run.seconds = db::now() - began;
    if !unreached && !run.stopped && only.is_none() && !open.iter().any(|o| o.missed) { m.good = began; }
    m.runs.insert(0, run.clone());
    m.runs.truncate(30);
    m.save(p)?;
    Ok(run)
}

#[allow(clippy::too_many_arguments)]
fn all(app: &App, only: Option<&[String]>, s: &Settings, secrets: &Secrets, work: &Work, open: &mut [Open], m: &mut Memory, run: &mut Run, live: &Live, log: Log) -> Result<()> {
    let mut woken = Woken { app, kinds: vec![] };
    // Databases can only be listed on servers that run.
    let linked: Vec<&'static str> = items(app).iter().filter_map(|i| i.db.as_ref().map(|d| d.0)).collect();
    let mut dead: BTreeMap<&'static str, String> = BTreeMap::new();
    for k in [server(app, false), server(app, true)].into_iter().flatten() {
        if !linked.contains(&k) && (db::data_dirs(app, k).is_empty() || !app.config.is_enabled(k)) { continue; }
        if let Err(e) = woken.wake(k, log).and_then(|_| db::list_on(app, app.active(k).context("server")?).map(|_| ())) {
            log(format!("× {e:#}"));
            run.problems.push(format!("{}: {e:#}", packages::kind(k).map_or(k, |k| k.title)));
            dead.insert(k, format!("{e:#}"));
        }
    }
    let todo: Vec<Item> = items(app).into_iter().filter(|i| match only { Some(o) => o.contains(&i.id), None => !s.skip.contains(&i.id) }).collect();
    live.of.store(todo.len() as u32, Relaxed);
    for (n, i) in todo.iter().enumerate() {
        live.meter.go_on()?;
        live.at.store(n as u32 + 1, Relaxed);
        if open.iter().all(|o| o.failed >= 2) { break; }
        // Files without their database would push out complete backups.
        let r = match i.db.as_ref().and_then(|d| dead.get(d.0)) { Some(_) => Err(anyhow::anyhow!("{}", t("Veritabanı sunucusu açılamadığı için yedeklenmedi", "Not backed up: its database server could not be started"))), None => one(app, i, s, secrets, work, open, m, run, live, log) };
        for f in fs::read_dir(&work.dir)?.flatten() { let _ = fs::remove_file(f.path()); }
        m.save(&app.paths)?;
        if let Err(e) = r { live.meter.go_on()?; log(format!("× {}: {e:#}", i.name)); run.problems.push(format!("{}: {e:#}", i.name)); }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn one(app: &App, i: &Item, s: &Settings, secrets: &Secrets, work: &Work, open: &mut [Open], m: &mut Memory, run: &mut Run, live: &Live, log: Log) -> Result<()> {
    live.say(format!("{}: {}", i.name, t("bakılıyor…", "looking…")));
    let site = app.sites.iter().find(|x| i.site && x.name == i.name);
    let mut a = About { version: 1, name: i.name.clone(), site: i.site, made: db::now(), ..Default::default() };
    let mut dump = None;
    if let Some((kind, name)) = &i.db {
        let pkg = app.active(kind).context("server")?;
        // A project may name a database that was never made.
        if let Some(real) = db::list_on(app, pkg)?.into_iter().find(|d| db::same_name(pkg, d, name)) {
            let f = work.dir.join(DUMP);
            db::dump_to(app, pkg, &real, &f).with_context(|| format!("{} {real}", t("Veritabanı alınamadı:", "The database could not be read:")))?;
            a.database = Some(Database { server: kind.to_string(), version: pkg.version(), name: real });
            dump = Some(f);
        }
    }
    let (files, empty) = match site { Some(x) => walk(&x.dir, &live.meter)?, None => (vec![], vec![]) };
    if let Some(x) = site {
        a.framework = x.framework.into();
        a.php = crate::webconf::site_php(app, Some(x)).map(|p| p.version()).unwrap_or_default();
        a.config = app.config.sites.get(&x.name).cloned();
        a.storage = x.dir.join("artisan").is_file() && x.dir.join("public/storage").exists();
    }
    let print = print(&files, &empty, dump.as_deref())?;
    let password = secrets.password.as_str();
    let last = |o: &Open, m: &Memory| m.done.get(&o.target.id).and_then(|t| t.get(&i.id)).cloned();
    let needs = |o: &Open, m: &Memory| o.failed < 2 && !last(o, m).is_some_and(|d| d.holds(&print, &secrets.turn, &o.there, site.map(|x| x.dir.as_path())));
    if !open.iter().any(|o| needs(o, m)) { run.same += 1; return Ok(()); }

    let size: u64 = files.iter().map(|f| f.size).sum::<u64>() + dump.as_ref().map_or(0, |d| d.metadata().map_or(0, |m| m.len()));
    if let Some((free, _)) = win::disk(&work.dir) { ensure!(free > size + (500 << 20), "{} {} MB, {} {} MB", t("Diskte yer yetmiyor. Gereken:", "Not enough space. Needed:"), (size >> 20) + 500, t("boş:", "free:"), free >> 20); }
    live.say(format!("{}: {}", i.name, t("şifreleniyor…", "encrypting…")));
    let file = work.dir.join("backup.sncb");
    pack(&file, password, &mut a, &files, &empty, dump.as_deref(), live)?;
    live.say(format!("{}: {}", i.name, t("denetleniyor…", "checking…")));
    verify(&file, password, &live.meter).with_context(|| t("Alınan yedek geri okunamadı", "The finished backup could not be read back"))?;
    if !a.missing.is_empty() { run.problems.push(format!("{}: {} {}", i.name, t("okunamayan dosyalar:", "files that could not be read:"), a.missing.iter().take(5).cloned().collect::<Vec<_>>().join(", "))); }
    let bytes = file.metadata()?.len();
    let key = format!("{}/{}/{}{ENDING}", s.pc, i.id, stamp(a.made));
    let mut sent = false;
    for o in open.iter_mut() {
        if !needs(o, m) { continue; }
        live.say(format!("{} → {}", i.name, o.target.name));
        if let Err(e) = o.store.put(&key, &file, &live.meter) {
            live.meter.go_on()?;
            (o.failed, o.missed) = (o.failed + 1, true);
            log(format!("× {} → {}: {e:#}", i.name, o.target.name));
            run.problems.push(format!("{} → {}: {e:#}", i.name, o.target.name));
            continue;
        }
        o.failed = 0;
        sent = true;
        run.bytes += bytes;
        o.there.push(Saved { key: key.clone(), pc: s.pc.clone(), item: i.id.clone(), site: i.site, name: i.name.clone(), at: a.made, size: bytes });
        // The last one, if it is no longer as it was sent, takes the room of a good one.
        let bad = last(o, m).filter(|d| o.there.iter().any(|x| x.key == d.key && x.size != d.size)).map(|d| d.key);
        m.done.entry(o.target.id.clone()).or_default().insert(i.id.clone(), Done { print: print.clone(), key: key.clone(), size: bytes, turn: secrets.turn.clone(), missing: a.missing.clone() });
        // Only now, with a new one safely there.
        for old in bad.into_iter().chain(too_many(&o.there, &i.id, s.keep, a.made)).collect::<BTreeSet<_>>() {
            match o.store.delete(&old) { Ok(()) => o.there.retain(|x| x.key != old), Err(e) => { let note = format!("{}: {} {e:#}", o.target.name, t("eski yedek silinemedi:", "an old backup could not be removed:")); if !run.problems.contains(&note) { run.problems.push(note); } } }
        }
    }
    if sent { run.saved += 1; log(format!("✓ {} ({:.1} MB)", i.name, bytes as f64 / 1048576.0)); }
    Ok(())
}

/// Keys of the oldest backups of an item beyond the number to keep. Those from after `now` were made while the clock was wrong and count as the oldest,
/// or the one just made would be the first to go.
fn too_many(there: &[Saved], item: &str, keep: u32, now: i64) -> Vec<String> {
    let mut v: Vec<&Saved> = there.iter().filter(|x| x.item == item).collect();
    v.sort_by_key(|x| std::cmp::Reverse((x.at <= now, x.at)));
    v.into_iter().skip(keep.max(1) as usize).map(|x| x.key.clone()).collect()
}

// ---- Back again -----------------------------------------------------------------------------

#[derive(Clone)]
pub enum Source { Place { target: String, key: String }, File(PathBuf) }

/// Brings a project or database back under a name that is free. `password` is for backups made with one this computer does not know.
/// Returns the name it got.
pub fn restore(app: &mut App, from: &Source, name: &str, password: Option<&str>, npm: bool, live: &Live, log: Log) -> Result<String> {
    let p = app.paths.clone();
    let work = Work::new(&p)?;
    let (file, known) = fetch(&p, from, &work, live)?;
    let words: Vec<&str> = password.into_iter().chain(known.iter().map(String::as_str)).collect();
    let mut z = open(&file, &words)?;
    let a = about(&mut z)?;
    let kind = a.database.as_ref().and_then(|d| db::SQL_KINDS.iter().copied().find(|k| *k == d.server));
    let kind = match (&a.database, kind) { (None, _) => None, (Some(_), k) => Some(server(app, k == Some("postgresql")).with_context(|| format!("{} {}", t("Bu yedek için kurulması gereken:", "This backup needs:"), a.database.as_ref().map_or("", |d| &d.server)))?) };
    if let Some(k) = kind && app.pid(k).is_none() { app.start(k)?; log(app.started_line(k)); }
    if !a.site {
        let (k, d) = (kind.context("database")?, a.database.as_ref().context("database")?);
        ensure!(db::valid_name(name), "{}", t("Veritabanı adında yalnızca harf, rakam, - ve _ olabilir", "Database names may contain letters, digits, - and _ only"));
        let pkg = app.active(k).context("server")?.clone();
        ensure!(!db::list_on(app, &pkg)?.iter().any(|x| db::same_name(&pkg, x, name)), "{name}: {}", t("bu adda bir veritabanı var. Başka bir ad yazın.", "a database with this name already exists. Choose another name."));
        let sql = work.dir.join(DUMP);
        live.say(format!("{} → {name}", d.name));
        take(&mut z, DUMP, &sql, live)?;
        db::restore(app, &pkg, name, &sql, false)?;
        return Ok(name.into());
    }
    live.say(format!("{} → {name}", a.name));
    let plain = work.dir.join("import.zip");
    whole(z, &plain, live)?;
    let plan = import::from_backup(&plain, &a.name, a.database.as_ref().map(|d| d.name.as_str()))?;
    let dump = plan.dumps.iter().find(|d| d.file == DUMP).cloned();
    let _ = fs::remove_file(work.dir.join("fetched.sncb"));
    import::run(app, &plan, name, dump.as_ref(), npm && plan.npm && !plan.built, log)?;
    if let Some(c) = a.config {
        let e = app.config.sites.entry(name.into()).or_default();
        (e.root, e.ssl, e.workers) = (c.root, c.ssl, c.workers);
        app.config.save(&app.paths)?;
        app.refresh();
    }
    // A link, so it is not in the backup; pictures would be missing without it.
    if let Some(site) = app.sites.iter().find(|x| x.name == name).filter(|x| a.storage && x.dir.join("vendor/autoload.php").is_file() && !x.dir.join("public/storage").exists())
        && let Err(e) = crate::laravel::artisan(app, site, &["storage:link"]).and_then(|c| crate::quickapp::stream(c, log)) { log(format!("× {e:#}")); }
    Ok(name.into())
}

fn fetch(p: &Paths, from: &Source, work: &Work, live: &Live) -> Result<(PathBuf, Vec<String>)> {
    let known = Secrets::load(p).map(|s| std::iter::once(s.password).chain(s.old.into_iter().rev()).filter(|p| !p.is_empty()).collect()).unwrap_or_default();
    Ok((match from {
        Source::File(f) => f.clone(),
        Source::Place { target, key } => {
            live.say(t("Yedek alınıyor…", "Fetching the backup…").into());
            let to = work.dir.join("fetched.sncb");
            store(p, target)?.get(key, &to, &live.meter)?;
            to
        }
    }, known))
}

fn take(z: &mut Archive, name: &str, to: &Path, live: &Live) -> Result<()> {
    let (mut f, mut out, mut b) = (z.by_name(name)?, fs::File::create(to)?, vec![0u8; 256 << 10]);
    loop { live.meter.go_on()?; let n = f.read(&mut b)?; if n == 0 { return Ok(()); } out.write_all(&b[..n])?; }
}

/// The zip inside a backup, as an ordinary file.
fn whole(z: Archive, to: &Path, live: &Live) -> Result<()> {
    let mut r = z.into_inner();
    std::io::Seek::seek(&mut r, std::io::SeekFrom::Start(0))?;
    let (mut out, mut b) = (fs::File::create(to)?, vec![0u8; 1 << 20]);
    loop { live.meter.go_on()?; let n = r.read(&mut b)?; if n == 0 { return Ok(out.flush()?); } out.write_all(&b[..n])?; }
}

/// Turns a backup into an ordinary zip, for when nothing else is at hand.
pub fn unlock(p: &Paths, from: &Source, to: &Path, password: Option<&str>, live: &Live) -> Result<About> {
    ensure!(!to.exists(), "{}: {}", to.display(), t("zaten var", "already exists"));
    let work = Work::new(p)?;
    let (file, known) = fetch(p, from, &work, live)?;
    let words: Vec<&str> = password.into_iter().chain(known.iter().map(String::as_str)).collect();
    let mut z = open(&file, &words)?;
    let a = about(&mut z)?;
    // Half a zip would look like a whole one.
    whole(z, to, live).inspect_err(|_| { let _ = fs::remove_file(to); })?;
    Ok(a)
}

/// Name for a restored project or database: its own where that is free.
pub fn free_name(app: &App, s: &Saved) -> String {
    // Room for a number; project names have 50 letters at most.
    let base = if s.site { let n = crate::sites::slug(&s.name); n[..n.len().min(46)].trim_end_matches('-').to_string() } else { s.name.chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '_' }).take(55).collect() };
    let have: Vec<String> = if s.site { let www = app.config.www(&app.paths); fs::read_dir(www).into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().to_lowercase()).collect() }
        else { db::SQL_KINDS.iter().filter(|k| app.pid(k).is_some()).filter_map(|k| db::list_on(app, app.active(k)?).ok()).flatten().map(|d| d.to_lowercase()).collect() };
    let join = if s.site { '-' } else { '_' };
    (1..).map(|i| if i == 1 { base.clone() } else { format!("{base}{join}{i}") }).find(|n| !have.contains(&n.to_lowercase())).unwrap_or(base)
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::macros::datetime;

    #[test]
    fn names_travel() {
        for n in ["blog", "Çiçek Deposu", "a.b", "MiX", "x~20"] { let e = encode(n); assert!(crate::cloud::valid_key(&e), "{e}"); assert_eq!(decode(&e).as_deref(), Some(n)); }
        let at = datetime!(2026-12-25 13:05:09 UTC).unix_timestamp();
        assert_eq!(stamp(at), "20261225T130509Z");
        assert_eq!(unstamp("20261225T130509Z"), Some(at));
        let s = |k: &str| saved(&Entry { key: k.into(), size: 300 });
        let x = s("ev/db-mysql-my-shop/20261225T130509Z.sncb").unwrap();
        assert_eq!((x.site, x.name.as_str(), x.at, x.pc.as_str()), (false, "my-shop", at, "ev"));
        assert_eq!(s("ev/project-blog/20261225T130509Z.sncb").unwrap().name, "blog");
        for bad in ["ev/project-blog/20261325T130509Z.sncb", "ev/project-blog/notlar.txt", "deneme-1.txt", "ev/project-blog/20261225T130509Z.part", "ev/x-blog/20261225T130509Z.sncb", "ev/project-blog/2026122éT1305Z.sncb"] { assert!(s(bad).is_none(), "{bad}"); }
    }

    #[test]
    fn the_newest_stay() {
        let at = |i: &str, n: i64| Saved { key: format!("{i}{n}"), pc: "ev".into(), item: i.into(), site: true, name: i.into(), at: n, size: 1 };
        let v = [at("a", 3), at("a", 1), at("a", 2), at("b", 0)];
        assert_eq!(too_many(&v, "a", 2, 9), ["a1"]);
        assert_eq!(too_many(&v, "a", 0, 9), ["a2", "a1"], "one always stays");
        assert!(too_many(&v, "b", 1, 9).is_empty() && too_many(&v, "a", 9, 9).is_empty());
    }

    #[test]
    fn schedules() {
        let fri = datetime!(2026-12-25 14:00 +3);
        let target = Target { id: "x".into(), name: "x".into(), place: Place::Folder { path: "D:\\x".into() } };
        let s = |every: &str, at: &str, weekday| Settings { every: every.into(), at: at.into(), weekday, targets: vec![target.clone()], ..Default::default() };
        assert_eq!(wanted(&s("day", "13:00", 0), fri), Some(datetime!(2026-12-25 13:00 +3)));
        assert_eq!(wanted(&s("day", "15:00", 0), fri), Some(datetime!(2026-12-24 15:00 +3)));
        assert_eq!(wanted(&s("week", "13:00", 4), fri), Some(datetime!(2026-12-25 13:00 +3)));
        assert_eq!(wanted(&s("week", "15:00", 4), fri), Some(datetime!(2026-12-18 15:00 +3)));
        assert_eq!(wanted(&s("week", "13:00", 0), fri), Some(datetime!(2026-12-21 13:00 +3)));
        assert_eq!(next(&s("day", "15:00", 0), fri), Some(datetime!(2026-12-25 15:00 +3)));
        for (e, a) in [("off", "13:00"), ("day", "25:00"), ("day", "x")] { assert_eq!(wanted(&s(e, a, 0), fri), None); }
        let now = fri.unix_timestamp();
        let m = |good, tried| Memory { good, tried, ..Default::default() };
        let day = s("day", "13:00", 0);
        assert!(due(&day, &m(now - 86400, now - 86400), fri), "yesterday's does not count");
        assert!(!due(&day, &m(now - 600, now - 600), fri), "done today");
        assert!(!due(&day, &m(now - 86400, now - 600), fri), "tried a moment ago");
        assert!(due(&day, &m(now - 86400, now - 2 * HOUR), fri), "tried again after an hour");
        assert!(!due(&Settings { since: now - 60, ..day.clone() }, &m(0, 0), fri), "not at once when it is switched on");
        assert!(!due(&Settings { targets: vec![], ..day }, &m(0, 0), fri));
    }

    #[test]
    fn what_stays_out() {
        for (rel, want) in [("vendor", true), ("app/vendor", false), ("node_modules", true), ("a/node_modules", true), ("storage/framework/views/x.php", true), ("storage/framework/views/.gitignore", false), ("storage/framework/views", false),
            ("storage/framework/cache/data", false), ("storage/framework/cache/data/ab", true), ("storage/logs/laravel.log", true), ("storage/app/a.pdf", false), ("bootstrap/cache/config.php", true), (".env", false), (".git", false)] {
            assert_eq!(left_out(rel, true, true), want, "{rel}");
        }
        assert!(!left_out("vendor", false, false) && !left_out("storage/logs/a", false, false));
    }

    /// A home with the projects "bir" and "iki", a folder as place, and a password.
    struct Home { app: App, disk: PathBuf }
    impl Drop for Home { fn drop(&mut self) { let _ = fs::remove_dir_all(self.disk.parent().unwrap()); } }

    impl Home {
        fn new(name: &str) -> Self {
            let d = std::env::temp_dir().join(format!("sunucuk-run-{name}-{}", std::process::id()));
            let (home, disk) = (d.join("ev"), d.join("disk"));
            for (f, s) in [("sunucuk.toml", "language = \"tr\"\n"), ("www/bir/index.php", "<?php echo 1;"), ("www/iki/index.php", "<?php echo 2;")] { let p = home.join(f); fs::create_dir_all(p.parent().unwrap()).unwrap(); fs::write(p, s).unwrap(); }
            fs::create_dir_all(&disk).unwrap();
            let app = App::open(Paths { root: home }).unwrap();
            assert_eq!(app.sites.len(), 2);
            set_target(&app, &Target { id: "d".into(), name: "disk".into(), place: Place::Folder { path: disk.clone() } }, None).unwrap();
            set_password(&app.paths, "ilk uzun şifre 1").unwrap();
            Self { app, disk }
        }
        fn run(&self) -> Run { self.run_with(&|_| ()) }
        fn run_with(&self, log: Log) -> Run { run(&self.app, None, &Live::default(), log).unwrap() }
        fn dir(&self, project: &str) -> PathBuf { self.disk.join("Sunucuk").join(Settings::load(&self.app.paths).unwrap().pc).join(format!("project-{project}")) }
        fn files(&self, project: &str) -> Vec<PathBuf> { let mut v: Vec<PathBuf> = fs::read_dir(self.dir(project)).into_iter().flatten().flatten().map(|e| e.path()).collect(); v.sort(); v }
        /// Keys tell the second, so two runs need one between them.
        fn later(&self) { std::thread::sleep(std::time::Duration::from_millis(1100)); }
        fn write(&self, f: &str, s: &str) { fs::write(self.app.paths.www().join(f), s).unwrap(); }
    }
    fn holds(f: &Path, password: &str, name: &str) -> Option<String> { let mut z = open(f, &[password]).ok()?; let mut s = String::new(); z.by_name(&format!("{FILES}{name}")).ok()?.read_to_string(&mut s).ok()?; Some(s) }

    #[test]
    fn a_backup_that_was_cut_short_is_made_again() {
        let h = Home::new("cut");
        assert_eq!((h.run().saved, h.run().same), (2, 2));
        let old = h.files("bir").remove(0);
        // As a sync program leaves it that was stopped halfway.
        let all = fs::read(&old).unwrap();
        fs::write(&old, &all[..all.len() - 40]).unwrap();
        h.later();
        let r = h.run();
        assert_eq!((r.saved, r.same), (1, 1), "half a file is no backup");
        let now = h.files("bir");
        assert!(now.len() == 1 && now[0] != old && holds(&now[0], "ilk uzun şifre 1", "index.php").is_some(), "the half one is gone");
        fs::write(&now[0], "").unwrap();
        assert!(list(&h.app.paths, "d").unwrap().iter().all(|x| x.name != "bir"), "an empty file is not shown as a backup");
        h.later();
        assert_eq!(h.run().saved, 1);
    }

    #[test]
    fn one_failed_upload_does_not_count_as_done() {
        let h = Home::new("missed");
        fs::create_dir_all(h.dir("bir").parent().unwrap()).unwrap();
        fs::write(h.dir("bir"), "in the way").unwrap();
        let r = h.run();
        assert_eq!((r.saved, r.problems.len()), (1, 1));
        let (now, s) = (time::OffsetDateTime::now_utc() + time::Duration::hours(2), Settings { every: "week".into(), at: "00:00".into(), weekday: time::OffsetDateTime::now_utc().weekday().number_days_from_monday(), ..Settings::load(&h.app.paths).unwrap() });
        let due = |m: &Memory| due(&s, &Memory { tried: m.tried - 30 * 86400, good: if m.good == 0 { 0 } else { now.unix_timestamp() }, ..m.clone() }, now);
        assert!(due(&Memory::load(&h.app.paths)), "tried again within the hour, not next week");
        fs::remove_file(h.dir("bir")).unwrap();
        assert_eq!(h.run().saved, 1);
        assert!(!due(&Memory::load(&h.app.paths)));
    }

    #[test]
    fn a_locked_file_is_fetched_later() {
        let h = Home::new("locked");
        h.write("bir/kasa.db", "önemli");
        let lock = fs::OpenOptions::new().read(true).share_mode(0).open(h.app.paths.www().join("bir/kasa.db")).unwrap();
        let r = h.run();
        assert!(r.saved == 2 && r.problems.len() == 1 && r.problems[0].contains("kasa.db"), "{:?}", r.problems);
        assert_eq!(h.run().same, 2, "as long as it is locked there is nothing new");
        drop(lock);
        h.later();
        let r = h.run();
        assert_eq!((r.saved, r.problems.len()), (1, 0));
        assert_eq!(holds(h.files("bir").last().unwrap(), "ilk uzun şifre 1", "kasa.db").as_deref(), Some("önemli"));
    }

    #[test]
    fn a_new_password_counts_also_in_the_middle_of_a_run() {
        let h = Home::new("password");
        h.run_with(&|l| if l.contains("bir") { set_password(&h.app.paths, "ikinci uzun şifre").unwrap(); });
        h.later();
        assert_eq!(h.run().saved, 2, "everything goes out with the new one");
        for p in ["bir", "iki"] { assert!(holds(h.files(p).last().unwrap(), "ikinci uzun şifre", "index.php").is_some()); }
        assert_eq!(Secrets::load(&h.app.paths).unwrap().old, ["ilk uzun şifre 1"]);
        assert_eq!(h.run().same, 2);
    }

    #[test]
    fn a_wrong_clock_does_not_push_out_the_new_backup() {
        let h = Home::new("clock");
        h.run();
        // Seven from a time when the clock was years ahead.
        let one = fs::read(&h.files("bir")[0]).unwrap();
        for i in 1..=7 { fs::write(h.dir("bir").join(format!("2039010{i}T100000Z.sncb")), &one).unwrap(); }
        h.write("bir/index.php", "<?php echo 'yeni';");
        h.later();
        assert_eq!(h.run().saved, 1);
        let mine: Vec<PathBuf> = h.files("bir").into_iter().filter(|f| !f.file_name().unwrap().to_string_lossy().starts_with("2039")).collect();
        assert!(mine.last().is_some_and(|f| holds(f, "ilk uzun şifre 1", "index.php").is_some_and(|s| s.contains("yeni"))), "{:?}", h.files("bir"));
        assert_eq!((h.files("bir").len(), h.run().same), (7, 2));
        // The schedule goes on, too.
        let now = datetime!(2026-12-25 14:00 +3);
        let ahead = Memory { good: now.unix_timestamp() + 9_000_000, tried: now.unix_timestamp() + 9_000_000, ..Default::default() };
        let s = Settings { every: "day".into(), since: now.unix_timestamp() + 9_000_000, ..Settings::load(&h.app.paths).unwrap() };
        assert!(due(&s, &ahead, now));
    }

    #[test]
    fn half_files_of_a_crash_are_cleared_away() {
        let h = Home::new("part");
        h.run();
        for d in [h.dir("bir"), h.disk.join("Sunucuk/baska-pc/project-bir")] { fs::create_dir_all(&d).unwrap(); fs::write(d.join("20261225T100000Z.part"), "yarım").unwrap(); }
        h.run();
        assert_eq!(h.files("bir").len(), 1);
        assert!(h.disk.join("Sunucuk/baska-pc/project-bir/20261225T100000Z.part").is_file(), "another computer may be writing it");
    }

    #[test]
    fn a_file_held_open_goes_in_whole() {
        let h = Home::new("open");
        let f = h.app.paths.www().join("bir/database.sqlite");
        fs::write(&f, "ilk ").unwrap();
        h.run();
        // As SQLite does it: the file stays open and grows.
        let mut w = fs::OpenOptions::new().append(true).open(&f).unwrap();
        w.write_all(&[b'x'; 200_000]).unwrap();
        h.later();
        assert_eq!(h.run().saved, 1, "the change is seen");
        assert_eq!(holds(h.files("bir").last().unwrap(), "ilk uzun şifre 1", "database.sqlite").map(|s| s.len()), Some(200_004));
        drop(w);
    }

    #[test]
    fn a_copy_on_another_computer_keeps_to_itself() {
        let h = Home::new("copy");
        h.run();
        let toml = fs::read_to_string(settings_file(&h.app.paths)).unwrap();
        assert!(toml.contains(&format!("owner = \"{}\"", machine())), "written down by the first run");
        let was = Settings::load(&h.app.paths).unwrap();
        for (name, want) in [("LAPTOP", "laptop".to_string()), (was.pc.as_str(), format!("{}-0a0b0c0d", was.pc))] { assert_eq!(was.clone().on("0a0b0c0d", name).pc, want); }
        // As if this were the copy: the first computer's seven backups stay however often this one runs.
        fs::write(settings_file(&h.app.paths), toml.replace(&machine(), "0a0b0c0d")).unwrap();
        let old = h.disk.join("Sunucuk").join(&was.pc);
        assert_ne!(Settings::load(&h.app.paths).unwrap().pc, was.pc);
        h.later();
        assert_eq!(h.run().saved, 2);
        assert_eq!((fs::read_dir(old.join("project-bir")).unwrap().count(), h.files("bir").len()), (1, 1));
        // Settings from before stay as they are.
        fs::write(settings_file(&h.app.paths), toml.replace(&format!("owner = \"{}\"", machine()), "").replace(&was.pc, "eski-ad")).unwrap();
        assert_eq!(Settings::load(&h.app.paths).unwrap().pc, "eski-ad");
        assert_ne!(pc_name("ИВАН-ПК"), pc_name("ОЛЬГА-ПК"));
        assert_eq!((pc_name("MÜDÜR_PC"), pc_name("DESKTOP-1A")), ("mudur-pc".into(), "desktop-1a".into()));
    }

    #[test]
    fn long_names_fit() {
        let h = Home::new("long");
        let (a, b) = ("Müşteri İşleri ".repeat(9) + "A", "Müşteri İşleri ".repeat(9) + "B");
        for n in [&a, &b] { let e = encode(n); assert!(e.len() <= LONGEST && crate::cloud::valid_key(&e)); assert!(decode(&e).is_some_and(|d| d.starts_with("Müşteri İşleri ") && d.ends_with('…'))); }
        assert_ne!(encode(&a), encode(&b));
        fs::rename(h.app.paths.www().join("bir"), h.app.paths.www().join(&a)).unwrap();
        let mut app = h.app.clone();
        app.refresh();
        let r = run(&app, None, &Live::default(), &|_| ()).unwrap();
        assert_eq!((r.saved, r.problems.clone()), (2, vec![]));
        assert_eq!(run(&app, None, &Live::default(), &|_| ()).unwrap().same, 2);
        let x = list(&app.paths, "d").unwrap().into_iter().find(|x| x.name.ends_with('…')).unwrap();
        assert!(crate::quickapp::valid_name(&free_name(&app, &x)));
    }

    #[test]
    fn secrets_of_another_user_are_kept() {
        let h = Home::new("other");
        fs::write(secrets_file(&h.app.paths), "of somebody else").unwrap();
        assert!(Secrets::load(&h.app.paths).is_err());
        set_password(&h.app.paths, "yepyeni bir şifre").unwrap();
        assert_eq!(Secrets::load(&h.app.paths).unwrap().password, "yepyeni bir şifre");
        assert!(fs::read_dir(h.app.paths.etc()).unwrap().flatten().any(|e| fs::read(e.path()).is_ok_and(|b| b == b"of somebody else")));
        // In use for a moment is not unreadable.
        let lock = fs::OpenOptions::new().read(true).share_mode(0).open(secrets_file(&h.app.paths)).unwrap();
        assert!(set_password(&h.app.paths, "bir başka şifre daha").is_err());
        drop(lock);
        assert_eq!(Secrets::load(&h.app.paths).unwrap().password, "yepyeni bir şifre");
    }

    #[test]
    fn sunucuks_own_folder_is_no_place() {
        let h = Home::new("own");
        let root = h.app.paths.root.with_file_name("sunucuk");
        fs::rename(&h.app.paths.root, &root).unwrap();
        let app = App::open(Paths { root: root.clone() }).unwrap();
        let add = |p: &Path| set_target(&app, &Target { id: "x".into(), name: "x".into(), place: Place::Folder { path: p.into() } }, None);
        assert!(add(root.parent().unwrap()).is_err() && add(&root).is_err());
        assert!(!root.join("deneme").exists() && add(&h.disk).is_ok());
    }

    #[test]
    fn google_drive_from_end_to_end() {
        use crate::drive::tests::{LOCAL, Stand};
        let Some(g) = Stand::new("run") else { return };
        LOCAL.set(Some(g.app()));
        let h = Home::new("drive");
        let (login, account) = g.sign_in().unwrap();
        let target = Target { id: "g".into(), name: "Google Drive".into(), place: Place::Drive { account } };
        // The password changes while the place is being tried; the list there is slow.
        g.set(serde_json::json!({ "lag": 2 }));
        let other = std::thread::spawn({ let p = h.app.paths.clone(); move || { std::thread::sleep(std::time::Duration::from_millis(800)); set_password(&p, "ikinci uzun şifre").unwrap(); } });
        let began = std::time::Instant::now();
        assert!(set_target(&h.app, &target, Some(login.clone())).unwrap());
        assert!(began.elapsed().as_millis() > 1000);
        other.join().unwrap();
        g.set(serde_json::json!({ "lag": 0 }));
        let x = Secrets::load(&h.app.paths).unwrap();
        assert!(x.password == "ikinci uzun şifre" && x.logins["g"].secret == login.secret);
        assert!(set_target(&h.app, &Target { id: "g2".into(), ..target.clone() }, Some(login.clone())).is_err(), "one account, one place");
        for f in fs::read_dir(h.app.paths.etc()).unwrap().flatten() { assert!(!fs::read(f.path()).unwrap_or_default().windows(login.secret.len()).any(|w| w == login.secret.as_bytes()), "{:?}", f.path()); }

        remove_target(&h.app.paths, "d").unwrap();
        assert_eq!((h.run().saved, h.run().same), (2, 2));
        let all = list(&h.app.paths, "g").unwrap();
        assert_eq!(all.len(), 2);
        // Cut short there: made again, and the bad one goes.
        g.post("_do", serde_json::json!({ "cut": all.iter().find(|x| x.name == "bir").unwrap().key }));
        h.later();
        assert_eq!((h.run().saved, list(&h.app.paths, "g").unwrap().len()), (1, 2));
        // Only the newest are kept.
        let mut s = Settings::load(&h.app.paths).unwrap();
        s.keep = 1;
        s.save(&h.app.paths).unwrap();
        h.write("bir/index.php", "<?php echo 'yeni';");
        h.later();
        assert_eq!((h.run().saved, list(&h.app.paths, "g").unwrap().len()), (1, 2));
        // Back again as a zip.
        let key = list(&h.app.paths, "g").unwrap().into_iter().find(|x| x.name == "bir").unwrap().key;
        let zip = h.disk.join("geri.zip");
        unlock(&h.app.paths, &Source::Place { target: "g".into(), key }, &zip, None, &Live::default()).unwrap();
        let mut z = zip::ZipArchive::new(fs::File::open(&zip).unwrap()).unwrap();
        let mut t = String::new();
        z.by_name("files/index.php").unwrap().read_to_string(&mut t).unwrap();
        assert!(t.contains("yeni"));
        // The permission is gone: said so, and nothing here is lost.
        g.post("_do", serde_json::json!({ "revokeAll": true }));
        h.write("bir/index.php", "<?php echo 'daha yeni';");
        let r = h.run();
        assert!(r.saved == 0 && r.problems.len() == 1 && r.problems[0].contains("yeniden bağlanın"), "{:?}", r.problems);
        assert!(due(&Settings { every: "day".into(), at: "00:00".into(), ..Settings::load(&h.app.paths).unwrap() }, &Memory { tried: 0, good: 0, ..Memory::load(&h.app.paths) }, time::OffsetDateTime::now_utc()));
        // Signing in again goes on where it was.
        let (login, account) = g.sign_in().unwrap();
        set_target(&h.app, &Target { place: Place::Drive { account }, ..target.clone() }, Some(login)).unwrap();
        let r = h.run();
        assert_eq!((r.saved, r.same), (1, 1));
        sign_out(&h.app.paths, &target).unwrap();
        assert_eq!(g.state()["grants"], 0);
        remove_target(&h.app.paths, "g").unwrap();
        assert!(Secrets::load(&h.app.paths).unwrap().logins.is_empty());
        assert_eq!(g.state()["files"].as_array().unwrap().len(), 3, "the backups stay there");
        g.calm();
        LOCAL.set(None);
    }

    #[test]
    fn a_file_is_packed_and_read_back() {
        let d = std::env::temp_dir().join(format!("sunucuk-backup-{}", std::process::id()));
        let site = d.join("site");
        for (f, s) in [("index.php", "<?php echo 1;"), ("alt/ç ü.txt", "Türkçe"), ("node_modules/x.js", "x"), ("a.png", "png")] { let p = site.join(f); fs::create_dir_all(p.parent().unwrap()).unwrap(); fs::write(p, s).unwrap(); }
        fs::create_dir_all(site.join("boş")).unwrap();
        fs::write(d.join("x.sql"), "CREATE TABLE a (b int);\n-- Dump completed on 2026-12-25\n").unwrap();
        let (files, empty) = walk(&site, &Meter::default()).unwrap();
        assert_eq!((files.iter().map(|f| f.rel.as_str()).collect::<Vec<_>>(), empty.clone()), (vec!["a.png", "alt/ç ü.txt", "index.php"], vec!["boş".to_string()]));
        let one = print(&files, &empty, Some(&d.join("x.sql"))).unwrap();
        fs::write(d.join("y.sql"), "CREATE TABLE a (b int);\n-- Dump completed on 2027-01-01\n").unwrap();
        assert_eq!(one, print(&files, &empty, Some(&d.join("y.sql"))).unwrap(), "the date of the dump is no change");
        fs::write(d.join("y.sql"), "CREATE TABLE a (c int);\n").unwrap();
        assert_ne!(one, print(&files, &empty, Some(&d.join("y.sql"))).unwrap());

        let mut a = About { version: 1, name: "site".into(), site: true, ..Default::default() };
        let live = Live::default();
        pack(&d.join("b.sncb"), "doğru şifre 123", &mut a, &files, &empty, Some(&d.join("x.sql")), &live).unwrap();
        verify(&d.join("b.sncb"), "doğru şifre 123", &live.meter).unwrap();
        assert!(!fs::read(d.join("b.sncb")).unwrap().windows(9).any(|w| w == b"index.php"));
        assert!(open(&d.join("b.sncb"), &["başka bir şifre"]).err().unwrap().is::<seal::WrongPassword>());
        let mut z = open(&d.join("b.sncb"), &["eski şifre 1234", "doğru şifre 123"]).unwrap();
        assert_eq!(about(&mut z).unwrap().files, 3);
        whole(z, &d.join("b.zip"), &live).unwrap();
        crate::download::unzip(&d.join("b.zip"), &d.join("out"), Some("yok")).unwrap();
        let p = import::from_backup(&d.join("b.zip"), "site", Some("eski_db")).unwrap();
        assert_eq!((p.name.as_str(), p.dumps.iter().filter(|x| x.file == DUMP).count()), ("site", 1));
        // A backup with one damaged byte is noticed.
        let mut c = fs::read(d.join("b.sncb")).unwrap();
        let n = c.len() / 2;
        c[n] ^= 1;
        fs::write(d.join("c.sncb"), c).unwrap();
        assert!(verify(&d.join("c.sncb"), "doğru şifre 123", &live.meter).is_err());
        fs::remove_dir_all(&d).unwrap();
    }
}
