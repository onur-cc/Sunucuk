//! The problem report: what this computer runs, how Sunucuk is set up and the ends of the logs as one text, with everything private taken out.
//! It is only ever put together, shown and saved; nothing here sends anything. Also keeps the notes about crashes that go into it.
use crate::{app::App, backup, cloud::Place, config::Config, i18n::{is_turkish, t}, laravel, logs::{self, Level}, packages, paths::Paths, redact::{self, Keep, Known, Redactor}, services, svclog, vcrt, webconf, win};
use anyhow::{Context, Result, ensure};
use std::{collections::{BTreeMap, VecDeque}, fs, path::{Path, PathBuf}, sync::{Mutex, Once, OnceLock, atomic::{AtomicU32, Ordering::Relaxed}}};
use time::OffsetDateTime;

/// Lines from the end of each log.
const TAIL: usize = 60;
const ACTIVITY: usize = 150;
const WEEK: i64 = 7 * logs::DAY;
/// Stands around a project's name in texts made here, because a project may be called "api".
const NAME: char = '\u{1}';

#[derive(Clone, Debug, PartialEq)]
pub struct Part { pub id: String, pub title: String, pub text: String, pub on: bool }

impl Part {
    fn new(id: &str, title: &str, text: String) -> Self { Self { id: id.into(), title: title.into(), text: text.trim_end().into(), on: true } }
    pub fn lines(&self) -> usize { self.text.lines().count() }
}

/// Everything as it was found, still with its secrets. Only `parts` leads out of here.
pub struct Raw { known: Known, list: Vec<Part>, facts: Vec<String>, trouble: String }

/// What the user sees and may save.
#[derive(Clone, Debug, Default)]
pub struct Shown { pub parts: Vec<Part>, pub summary: String }

fn named(name: &str) -> String { format!("{NAME}{name}{NAME}") }
fn now() -> OffsetDateTime { OffsetDateTime::now_local().unwrap_or_else(|_| OffsetDateTime::now_utc()) }
fn stamp(d: OffsetDateTime) -> String { format!("{}-{:02}-{:02} {:02}:{:02}:{:02}", d.year(), d.month() as u8, d.day(), d.hour(), d.minute(), d.second()) }
fn yes(b: bool) -> &'static str { if b { t("açık", "on") } else { t("kapalı", "off") } }

// ---- Putting it together ------------------------------------------------------------------------

/// `own` are the lines of Sunucuk's activity, `problem` is the text of the error the user came from.
pub fn collect(app: &App, own: &[String], problem: Option<&str>) -> Raw {
    let (system, facts) = system(app);
    let mut list = vec![Part::new("system", t("Sürüm ve bilgisayar", "Version and computer"), system)];
    let trouble = problem.unwrap_or_default().trim().to_string();
    list.push(Part::new("problems", t("Sorunlar", "Problems"), problems(app, own, &trouble)));
    let notes = crashes(app);
    if !notes.is_empty() { list.push(Part::new("crash", t("Beklenmeyen hatalar", "Unexpected errors"), notes)); }
    list.push(Part::new("packages", t("Kurulu paketler", "Installed packages"), packages_text(app)));
    list.push(Part::new("services", t("Servisler", "Services"), services_text(app)));
    list.push(Part::new("ports", t("Portlar", "Ports"), ports(app)));
    list.push(Part::new("settings", t("Ayarlar", "Settings"), settings(app)));
    if !own.is_empty() { list.push(Part::new("activity", t("Sunucuk'un yaptıkları", "What Sunucuk did"), own[own.len().saturating_sub(ACTIVITY)..].join("\n"))); }
    list.extend(log_parts(app));
    list.retain(|p| !p.text.is_empty());
    Raw { known: known(app), list, facts, trouble }
}

impl Raw {
    /// The report without private things. `words` is what the user wrote about the problem.
    pub fn parts(&self, keep: Keep, words: &str) -> Shown {
        let mut r = Redactor::new(&self.known, keep);
        let mut say = |s: &str| {
            let mut out = String::new();
            for (i, p) in s.split(NAME).enumerate() { if i % 2 == 1 { out += &r.site(p); } else { out += p; } }
            r.text(&out)
        };
        let mut parts: Vec<Part> = vec![];
        let words = say(words.trim());
        if !words.is_empty() { parts.push(Part::new("words", t("Ne oldu?", "What happened?"), words)); }
        parts.extend(self.list.iter().map(|p| Part { id: p.id.clone(), title: say(&p.title), text: say(&p.text), on: p.on }));
        let mut summary: Vec<String> = self.facts.iter().map(|f| say(f)).collect();
        summary.extend(say(&self.trouble).lines().map(str::trim).find(|l| !l.is_empty()).map(|l| format!("{}: {l}", t("Hata", "Error"))));
        // Names first met in a later part also go from the earlier ones.
        for p in &mut parts { (p.title, p.text) = (r.last(&p.title), r.last(&p.text)); }
        Shown { parts, summary: r.last(&summary.join("\n")) }
    }
}

/// Exactly what a saved report holds.
pub fn compose(parts: &[Part]) -> String {
    let mut s = String::from(t("SUNUCUK SORUN RAPORU\nBu dosya kendiliğinden hiçbir yere gönderilmez. Paylaşmadan önce okuyun: parolalar, adresler ve adlar çıkarıldı, ama her özel bilgi tanınamaz.\n",
        "SUNUCUK PROBLEM REPORT\nThis file is never sent anywhere by itself. Read it before you share it: passwords, addresses and names were taken out, but not every private detail can be recognised.\n"));
    for p in parts.iter().filter(|p| p.on) { s += &format!("\n=== {} ===\n{}\n", p.title, p.text); }
    s
}

pub fn file_name() -> String { let d = now(); format!("sunucuk-{}-{}-{:02}-{:02}.txt", t("rapor", "report"), d.year(), d.month() as u8, d.day()) }

pub fn save(to: &Path, text: &str) -> Result<()> { fs::write(to, text.replace('\n', "\r\n")).with_context(|| to.display().to_string()) }

// ---- Parts --------------------------------------------------------------------------------------

fn windows() -> String {
    use winreg::{RegKey, enums::HKEY_LOCAL_MACHINE};
    let Ok(k) = RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion") else { return "Windows".into() };
    let get = |n: &str| k.get_value::<String, _>(n).unwrap_or_default();
    let (mut name, build) = (get("ProductName"), get("CurrentBuildNumber"));
    // Windows 11 still calls itself 10 there.
    if build.parse::<u32>().is_ok_and(|b| b >= 22000) { name = name.replace("Windows 10", "Windows 11"); }
    format!("{name} {} ({build}.{})", get("DisplayVersion"), k.get_value::<u32, _>("UBR").unwrap_or(0))
}

fn system(app: &App) -> (String, Vec<String>) {
    let gb = |b: u64| format!("{:.1} GB", b as f64 / 1073741824.0);
    let root = &app.paths.root;
    let text = root.to_string_lossy();
    let mut l = vec![
        format!("Sunucuk {}{}", env!("CARGO_PKG_VERSION"), if cfg!(debug_assertions) { " (debug)" } else { "" }),
        format!("{}, {}", windows(), std::env::var("PROCESSOR_ARCHITECTURE").unwrap_or_default()),
    ];
    let kinds = [app.config.web_server.as_str(), "php", "mysql", "mariadb", "postgresql"];
    let main: Vec<String> = kinds.iter().filter_map(|k| app.active(k)).map(|p| format!("{} {}", packages::kind(p.kind).map_or(p.kind, |k| k.title), p.version())).collect();
    if !main.is_empty() { l.push(main.join(", ")); }
    let facts = l.clone();
    l.push(format!("{}: {}", t("Rapor zamanı", "Time of the report"), stamp(now())));
    l.push(format!("{}: {} · Windows: {}", t("Dil", "Language"), if is_turkish() { "Türkçe" } else { "English" }, if win::system_is_turkish() { "Türkçe" } else { t("başka", "other") }));
    let m = win::Meter::default().machine();
    l.push(format!("{}: {} / {} · {} {}", t("Bellek", "Memory"), gb(m.mem_used), gb(m.mem_total), std::thread::available_parallelism().map_or(1, |n| n.get()), t("çekirdek", "cores")));
    if let Some((free, total)) = win::disk(root) { l.push(format!("{}: {} / {}", t("Diskte boş yer", "Free disk space"), gb(free), gb(total))); }
    l.push(format!("Visual C++: {}", vcrt::version().unwrap_or_else(|| t("yok", "missing").into())));
    // The path itself stays out; these are the things about it that cause trouble.
    let mut odd = vec![];
    if text.contains(' ') { odd.push(t("boşluk var", "has a space")); }
    if !text.is_ascii() { odd.push(t("Türkçe ya da başka özel harf var", "has letters outside English")); }
    if text.to_lowercase().contains("program files") { odd.push("Program Files"); }
    if text.to_lowercase().contains("onedrive") { odd.push("OneDrive"); }
    if text.starts_with("\\\\") { odd.push(t("ağ klasörü", "network folder")); }
    if text.len() > 80 { odd.push(t("çok uzun", "very long")); }
    l.push(format!("{}: {}", t("Sunucuk klasörünün yolu", "Path of Sunucuk's folder"), if odd.is_empty() { t("sıradan", "ordinary").into() } else { odd.join(", ") }));
    (l.join("\n"), facts)
}

fn problems(app: &App, own: &[String], trouble: &str) -> String {
    let mut l: Vec<String> = vec![];
    if !trouble.is_empty() { l.push(format!("{}:\n{trouble}", t("Ekrandaki hata", "The error on the screen"))); }
    l.extend(vcrt::problem(app));
    for (id, port, who) in app.conflicts() { l.push(format!("{} {port}: {who} ({})", t("Port dolu", "Port in use"), service(app, &id))); }
    if !app.hosts_ok() { l.push(t("hosts dosyası güncel değil", "The hosts file is not up to date").into()); }
    for id in app.known().iter().filter(|i| services::crashed(&app.paths, i)) { l.push(format!("{} {}", service(app, id), t("kendiliğinden durdu", "stopped on its own"))); }
    for (site, text, _) in laravel::Versions::default().php_problems(app) { l.push(format!("{}: {text}", named(&site))); }
    // The last errors of all logs, each once.
    let since = logs::millis(now()) - WEEK;
    let snap = logs::Reader::default().read(app, own);
    let mut seen: Vec<(String, u32, i64)> = vec![];
    for e in snap.entries.iter().rev().filter(|e| e.level == Level::Error && matches!(e.kind, logs::Kind::Service | logs::Kind::Own) && e.at >= since) {
        let text = format!("{}: {}", e.source, e.message);
        if let Some(s) = seen.iter_mut().find(|s| s.0 == text) { s.1 += 1; } else if seen.len() < 25 { seen.push((text, 1, e.at)); }
    }
    if !seen.is_empty() {
        l.push(format!("\n{}:", t("Son bir haftanın hataları", "Errors of the last week")));
        l.extend(seen.into_iter().map(|(text, n, at)| format!("{}  {text}{}", logs::time_text(at, logs::local()).split('.').next().unwrap_or(""), if n > 1 { format!("  ×{n}") } else { String::new() })));
    }
    l.join("\n").trim_start().into()
}

/// A service by its program and version, never by a name the user gave.
fn service(app: &App, id: &str) -> String {
    let mut p = id.splitn(3, ':');
    match (p.next().unwrap_or(""), p.next(), p.next()) {
        ("lara", Some(site), Some(worker)) => format!("Laravel {worker}: {}", named(app.sites.iter().find(|s| webconf::site_id(s) == site).map_or(site, |s| &s.name))),
        ("proc", ..) => "Procfile".into(),
        _ => app.spec(id).map(|s| s.title).unwrap_or_else(|_| id.into()),
    }
}

fn packages_text(app: &App) -> String {
    app.packages.iter().map(|p| {
        let mut notes = vec![];
        if app.active(p.kind) == Some(p) { notes.push(t("seçili", "selected")); }
        if p.external { notes.push(t("bağlı klasörden", "from a linked folder")); }
        format!("{:<12} {}{}", p.kind, p.name, if notes.is_empty() { String::new() } else { format!("  ({})", notes.join(", ")) })
    }).collect::<Vec<_>>().join("\n")
}

fn services_text(app: &App) -> String {
    let wanted = app.wanted();
    app.known().iter().filter_map(|id| {
        let up = app.pid(id).is_some();
        let state = if up { t("çalışıyor", "running") } else if services::crashed(&app.paths, id) { t("kendiliğinden durdu", "stopped on its own") } else if wanted.contains(id) && app.spec(id).is_ok() { t("kapalı", "stopped") } else if wanted.contains(id) { t("kurulu değil", "not installed") } else { return None };
        Some(format!("{state:<14} {}", service(app, id)))
    }).collect::<Vec<_>>().join("\n")
}

fn ports(app: &App) -> String {
    let p = &app.config.ports;
    let ours: Vec<(u32, String)> = app.known().iter().filter_map(|i| app.pid(i).map(|n| (n, service(app, i)))).collect();
    let mut list = vec![("HTTP", p.http), ("HTTPS", p.https), ("MySQL / MariaDB", p.mysql), ("PostgreSQL", p.postgresql), ("MongoDB", p.mongodb), ("Redis", p.redis), ("Memcached", p.memcached), ("SMTP", p.mail_smtp), ("Mailpit", p.mail_ui), ("Meilisearch", p.meilisearch), ("SeaweedFS", p.s3)];
    list.extend(app.packages.iter().filter(|k| k.kind == "php").map(|k| ("PHP", app.php_port(&k.name))));
    list.into_iter().map(|(name, port)| {
        let who = match win::port_owner(port) {
            None => t("boş", "free").into(),
            Some(pid) => match ours.iter().find(|o| o.0 == pid) { Some(o) => format!("Sunucuk · {}", o.1), None => win::process_name(pid) },
        };
        format!("{port:<6} {name:<16} {who}")
    }).collect::<Vec<_>>().join("\n")
}

/// Named one by one, so that a setting added later cannot slip in unseen.
fn settings(app: &App) -> String {
    let c: &Config = &app.config;
    let mut l = vec![
        format!("web_server = {} · enabled = {}", c.web_server, c.enabled.join(", ")),
        format!("hostname = {}", c.hostname),
        format!("document_root = {}", if c.document_root.is_some() { t("başka klasör", "another folder") } else { t("varsayılan", "default") }),
        format!("auto_vhosts = {} · manage_hosts = {} · ssl = {} · lan_access = {}", yes(c.auto_vhosts), yes(c.manage_hosts), yes(c.ssl), yes(c.lan_access)),
        format!("start_services_on_launch = {} · start_minimized = {} · stop_on_exit = {} · minimize_to_tray = {}", yes(c.start_services_on_launch), yes(c.start_minimized), yes(c.stop_on_exit), yes(c.minimize_to_tray)),
        format!("language = {} · theme = {} · zoom = {} · hotkey = {} · check_updates = {}", c.language, c.theme, c.zoom, c.hotkey, yes(c.check_updates)),
        format!("db_password = {}", if c.db_password.is_empty() { t("boş", "empty") } else { t("var", "set") }),
        format!("php_workers = {} · php_extensions = {}", c.php_workers, c.php_extensions.join(", ")),
        format!("external_bins = {}", c.external_bins.len()),
    ];
    if !c.versions.is_empty() { l.push(format!("versions = {}", c.versions.values().cloned().collect::<Vec<_>>().join(", "))); }
    if let Ok(b) = backup::Settings::load(&app.paths) && (!b.targets.is_empty() || b.every != "off") {
        let (folders, s3) = b.targets.iter().fold((0, 0), |n, x| if matches!(x.place, Place::Folder { .. }) { (n.0 + 1, n.1) } else { (n.0, n.1 + 1) });
        l.push(format!("backup = {} · keep {} · folder ×{folders} · cloud ×{s3}", b.every, b.keep));
    }
    if !app.sites.is_empty() { l.push(format!("\n{} ({}):", t("Projeler", "Projects"), app.sites.len())); }
    for s in &app.sites {
        let mut x = vec![s.framework.to_string()];
        if let Some(p) = webconf::site_php(app, Some(s)) { x.push(format!("PHP {}", p.version())); }
        if s.ssl { x.push("HTTPS".into()); }
        if !s.enabled { x.push(t("kapalı", "off").into()); }
        if s.proxy.is_some() { x.push("proxy".into()); }
        if !s.aliases.is_empty() { x.push(format!("{} {}", s.aliases.len(), t("ek adres", "extra addresses"))); }
        if let Some(w) = c.sites.get(&s.name).filter(|w| !w.workers.is_empty()) { x.push(w.workers.join(", ")); }
        l.push(format!("  {}: {}", named(&s.name), x.join(" · ")));
    }
    l.join("\n")
}

/// The same line over and over, apart from its time, is told once.
fn squeeze(text: &str) -> Vec<String> {
    let time = regex::Regex::new(r"^\W?\d{2,4}[-/]\w{2,3}[-/]\d{2,4}[T ]\d\d:\d\d:\d\d\S*(?: [\w/+-]+\])?").expect("fixed pattern");
    let mut out: Vec<(&str, u32)> = vec![];
    for l in text.lines() {
        match out.last_mut() { Some(x) if time.replace(x.0, "") == time.replace(l, "") && !l.trim().is_empty() => *x = (l, x.1 + 1), _ => out.push((l, 1)) }
    }
    out.into_iter().map(|(l, n)| if n > 1 { format!("{l}  ×{n}") } else { l.into() }).collect()
}

fn log_parts(app: &App) -> Vec<Part> {
    let mut out = vec![];
    for f in logs::files(app).into_iter().filter(|f| f.size > 0 && f.path.starts_with(app.paths.logs()) && f.about.kind != logs::Kind::Request) {
        let stem = f.path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        let php = stem == "php_errors";
        let Ok(Some(((_, when), text))) = svclog::tail(&f.path, if php { 400 } else { TAIL * 2 }, 256 << 10, None) else { continue };
        let text = if php { redact::php_engine_only(&text) } else { text };
        let mut lines = squeeze(&text);
        lines.drain(..lines.len().saturating_sub(TAIL));
        // The rest of an entry whose beginning is missing could be anything.
        if let Some(i) = lines.iter().position(|l| redact::is_head(l)) { lines.drain(..i); }
        let project = f.about.kind == logs::Kind::Project;
        // What programs of the user and their projects print is theirs, not Sunucuk's.
        let own = !project && !stem.starts_with("proc_");
        let title = if project { format!("{} · {}", named(&f.about.origin), f.about.source) } else if own { format!("{}.log", stem) } else { "Procfile".into() };
        let at = when.map(|w| stamp(OffsetDateTime::from(w).to_offset(logs::local()))).unwrap_or_default();
        let mut p = Part::new(&format!("log:{stem}"), &format!("{} {title}", t("Kayıt:", "Log:")), lines.join("\n"));
        if p.text.is_empty() { continue; }
        p.text = format!("{} {at} · {}\n{}", t("Son yazılma:", "Last written:"), if is_turkish() { format!("son {} satır", lines.len()) } else { format!("last {} lines", lines.len()) }, p.text);
        p.on = own;
        out.push(p);
    }
    out
}

// ---- What to look for ---------------------------------------------------------------------------

/// Active lines of a `.env`: name and value.
fn env_values(text: &str) -> Vec<(String, String)> {
    text.lines().filter_map(|l| {
        // Old values are often kept as comments.
        let (k, v) = l.trim().trim_start_matches(['#', ' ']).trim_start_matches("export ").split_once('=')?;
        let v = v.trim();
        let v = match v.chars().next() { Some(q @ ('"' | '\'')) => v[1..].split(q).next().unwrap_or(""), _ => v.split(" #").next().unwrap_or("").trim() };
        (!k.trim().contains(' ') && !v.is_empty()).then(|| (k.trim().to_string(), v.to_string()))
    }).collect()
}

fn small_file(p: &Path) -> Option<String> { fs::metadata(p).ok().filter(|m| m.is_file() && m.len() < 256 << 10).and_then(|_| win::read_text(p)) }

fn known(app: &App) -> Known {
    let (c, p) = (&app.config, &app.paths);
    let mut k = Known { host_end: c.hostname.split_once("{name}").map_or(String::new(), |x| x.1.to_string()), ..Default::default() };
    k.secrets.push(c.db_password.clone());
    if let Ok(s) = backup::Secrets::load(p) {
        k.secrets.extend([s.password.clone()].into_iter().chain(s.old.clone()).chain(s.logins.values().flat_map(|l| [l.key.clone(), l.secret.clone()])));
    }
    k.roots.push((p.root.display().to_string(), "[Sunucuk]".into()));
    k.roots.push((c.www(p).display().to_string(), redact::WWW.into()));
    for (i, b) in c.external_bins.iter().enumerate() { k.roots.push((b.display().to_string(), format!("[bin {}]", i + 1))); }
    if let Ok(b) = backup::Settings::load(p) {
        for x in b.targets {
            match x.place {
                Place::Folder { path } => k.roots.push((path.display().to_string(), t("[yedek yeri]", "[backup place]").into())),
                Place::S3 { endpoint, bucket, prefix, .. } => k.secrets.extend([bucket, prefix, endpoint.split("://").last().unwrap_or_default().to_string()]),
                Place::Drive { account } => k.secrets.push(account),
            }
            k.secrets.push(x.name);
        }
        k.computers.push(b.pc);
    }
    // Servers get the short form of a folder with Turkish letters.
    let short: Vec<(String, String)> = k.roots.iter().filter(|r| !r.0.is_ascii()).flat_map(|r| win::known_ascii_paths(Path::new(&r.0)).into_iter().map(|p| (p.display().to_string(), r.1.clone()))).collect();
    k.roots.extend(short);

    for s in &app.sites { k.sites.push((s.name.clone(), s.names())); }
    let ours = |v: &str| app.sites.iter().any(|s| s.name.eq_ignore_ascii_case(v) || s.names().iter().any(|h| v.contains(h.as_str())));
    for s in &app.sites {
        for f in fs::read_dir(&s.dir).into_iter().flatten().flatten().filter(|f| { let n = f.file_name().to_string_lossy().into_owned(); n.starts_with(".env") && !n.ends_with(".example") }) {
            for (key, v) in env_values(&small_file(&f.path()).unwrap_or_default()) {
                if key.ends_with("DB_DATABASE") { k.databases.push(v); continue; }
                let hot = ["PASS", "KEY", "SECRET", "TOKEN"].iter().any(|w| key.to_uppercase().contains(w));
                let dull = v.len() < 4 || v.contains("${") || v.bytes().all(|b| b.is_ascii_digit() || b == b'.') || ours(&v) || v.contains("://localhost") || v.contains("://127.0.0.1");
                if redact::is_plain(&v) || !hot && dull { continue; }
                k.secrets.push(v);
            }
        }
        if let Some(wp) = small_file(&s.dir.join("wp-config.php")) {
            for l in wp.lines().filter(|l| l.trim_start().starts_with("define")) {
                let mut q = l.split(['\'', '"']).skip(1).step_by(2);
                let (Some(key), Some(v)) = (q.next(), q.next()) else { continue };
                if key == "DB_NAME" { k.databases.push(v.into()); } else if ["DB_USER", "DB_PASSWORD"].contains(&key) || key.ends_with("_KEY") || key.ends_with("_SALT") { k.secrets.push(v.into()); }
            }
        }
    }
    // A database is a folder in the data of MySQL and MariaDB.
    for d in fs::read_dir(p.data()).into_iter().flatten().flatten().filter(|d| { let n = d.file_name().to_string_lossy().into_owned(); n.starts_with("mysql-") || n.starts_with("mariadb-") }) {
        k.databases.extend(fs::read_dir(d.path()).into_iter().flatten().flatten().filter(|x| x.path().is_dir()).map(|x| x.file_name().to_string_lossy().into_owned())
            .filter(|n| !n.starts_with('#') && !["mysql", "sys", "performance_schema"].contains(&n.as_str())));
    }
    k.databases.retain(|d| !ours(d));
    k.databases.sort();
    k.databases.dedup();
    k.secrets.retain(|s| !s.is_empty() && !redact::is_plain(s));

    let env = |n: &str| std::env::var(n).ok().filter(|v| !v.is_empty());
    k.users.extend(env("USERNAME"));
    k.users.extend(env("USERPROFILE").and_then(|p| Some(Path::new(&p).file_name()?.to_string_lossy().into_owned())));
    k.computers.extend(["COMPUTERNAME", "USERDOMAIN", "USERDNSDOMAIN"].iter().filter_map(|n| env(n)));
    let machine = |key: &str, name: &str| winreg::RegKey::predef(winreg::enums::HKEY_LOCAL_MACHINE).open_subkey(key).and_then(|k| k.get_value::<String, _>(name)).ok().filter(|v| v.trim().len() > 2);
    // Often the full name or e-mail address of the person.
    k.users.extend(machine(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion", "RegisteredOwner"));
    k.computers.extend(machine(r"SYSTEM\CurrentControlSet\Services\Tcpip\Parameters", "Hostname"));
    k
}

// ---- Crashes ------------------------------------------------------------------------------------

static RECENT: Mutex<VecDeque<String>> = Mutex::new(VecDeque::new());

/// Keeps the last lines of the activity for a crash note.
pub fn remember(line: &str) {
    let mut l = RECENT.lock().unwrap_or_else(|e| e.into_inner());
    if l.len() >= 30 { l.pop_front(); }
    l.push_back(line.chars().take(2000).collect());
}

/// Writes a short note to `logs` whenever something panics, then goes on as before: whoever catches it still does.
pub fn watch_crashes(paths: &Paths) {
    static ONCE: Once = Once::new();
    static DIR: OnceLock<PathBuf> = OnceLock::new();
    static COUNT: AtomicU32 = AtomicU32::new(0);
    let _ = DIR.set(paths.logs());
    ONCE.call_once(|| {
        let before = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            // Something that fails again and again must not fill the disk.
            let n = COUNT.fetch_add(1, Relaxed);
            if n < 5 && let Some(dir) = DIR.get() {
                let what = info.payload().downcast_ref::<&str>().map(|s| s.to_string()).or_else(|| info.payload().downcast_ref::<String>().cloned()).unwrap_or_default();
                let place = info.location().map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column())).unwrap_or_default();
                write_note(dir, n, &what, &place);
            }
            before(info);
        }));
    });
}

/// Never panics itself and waits for nothing.
fn write_note(dir: &Path, n: u32, what: &str, place: &str) {
    let d = now();
    let exe = std::env::current_exe().ok().and_then(|e| Some(e.file_stem()?.to_string_lossy().into_owned())).unwrap_or_default();
    let mut s = format!("{}\nSunucuk {} · {exe}\nthread: {}\nat: {place}\n{what}\n", stamp(d), env!("CARGO_PKG_VERSION"), std::thread::current().name().unwrap_or("-"));
    if let Ok(l) = RECENT.try_lock() && !l.is_empty() { s += "\nbefore:\n"; for x in l.iter() { s += x; s.push('\n'); } }
    let _ = fs::create_dir_all(dir);
    let _ = fs::write(dir.join(format!("crash-{}{:02}{:02}-{:02}{:02}{:02}-{}-{n}.txt", d.year(), d.month() as u8, d.day(), d.hour(), d.minute(), d.second(), std::process::id())), s);
}

/// Crash notes, newest first.
fn notes(p: &Paths) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = fs::read_dir(p.logs()).into_iter().flatten().flatten().map(|e| e.path()).filter(|f| { let n = f.file_name().unwrap_or_default().to_string_lossy().into_owned(); n.starts_with("crash-") && n.ends_with(".txt") }).collect();
    v.sort_by(|a, b| b.cmp(a));
    v
}

fn is_new(f: &Path) -> bool { !f.to_string_lossy().ends_with(".seen.txt") }

/// Whether there is a note the user has not been told about.
pub fn has_news(p: &Paths) -> bool { notes(p).iter().any(|f| is_new(f)) }

/// The user knows now. Only the last ten notes are kept.
pub fn seen(p: &Paths) {
    for (i, f) in notes(p).iter().enumerate() { let _ = if i >= 10 { fs::remove_file(f) } else if is_new(f) { fs::rename(f, f.with_extension("seen.txt")) } else { Ok(()) }; }
}

fn crashes(app: &App) -> String { notes(&app.paths).iter().take(3).filter_map(|f| fs::read_to_string(f).ok()).map(|s| s.trim().to_string()).collect::<Vec<_>>().join("\n\n") }

/// For `snc report`: parts that are left out or added by their id.
pub fn choose(parts: &mut [Part], with: &[&str], without: &[&str]) -> Result<()> {
    let ids: BTreeMap<String, ()> = parts.iter().map(|p| (p.id.clone(), ())).collect();
    for w in with.iter().chain(without) { ensure!(ids.contains_key(*w), "{w}: {} {}", t("böyle bir bölüm yok. Bölümler:", "no such part. Parts:"), ids.keys().cloned().collect::<Vec<_>>().join(", ")); }
    for p in parts { if with.contains(&p.id.as_str()) { p.on = true; } if without.contains(&p.id.as_str()) { p.on = false; } }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::SiteConfig;

    fn home(name: &str) -> PathBuf { let r = std::env::temp_dir().join(format!("sunucuk-report-{name}-{}", std::process::id())); let _ = fs::remove_dir_all(&r); r }

    /// A home as people have it, with a secret in every corner. The report must not hold one of them.
    #[test]
    fn nothing_private_gets_into_the_file() {
        let root = home("private");
        let paths = Paths { root: root.clone() };
        let c = Config {
            db_password: "KokuluPeynir!7".into(), hostname: "{name}.test".into(), external_bins: vec![r"D:\Kaynak Holding\bin".into()],
            sites: [("butik-ayakkabi".to_string(), SiteConfig { proxy: Some("http://yonetici:Pabuc99@10.8.0.4:3000".into()), aliases: vec!["butikayakkabi.com.tr".into()], ..Default::default() })].into(), ..Default::default()
        };
        paths.ensure().unwrap();
        c.save(&paths).unwrap();
        let put = |f: &str, s: &str| { let f = root.join(f); fs::create_dir_all(f.parent().unwrap()).unwrap(); fs::write(f, s).unwrap(); };
        put("www/butik-ayakkabi/.env", "APP_NAME=\"Butik Ayakkabı\"\nAPP_KEY=base64:c2FodGVzYWh0ZXNhaHRlc2FodGU=\nDB_DATABASE=ayakkabi_canli\nDB_USERNAME=ayakkabici\nDB_PASSWORD='Topuklu Terlik'\n#MAIL_PASSWORD=EskiTerlik5\nMAIL_FROM_NAME=\"Hatice Demir\"\nIYZICO=sandbox-Zeytinyagi\nCACHE_STORE=file\n");
        put("www/Müşteri Paneli/wp-config.php", "<?php\ndefine('DB_NAME', 'panel_vt');\ndefine( \"DB_PASSWORD\", \"Karabiber+3\" );\ndefine('AUTH_KEY', 'uzun tuz degeri');\n");
        put("data/mysql-8.4/hukuk_burosu/x.ibd", "");
        put("data/mysql-8.4/mysql/x.ibd", "");
        put("logs/mysql_error.log", "2026-12-30T08:30:09.123456Z 9 [Warning] [MY-010055] [Server] Access denied for user 'ayakkabici'@'localhost' (using password: YES)\n2026-12-30T08:30:09.123456Z 9 [ERROR] [MY-012592] [InnoDB] Operating system error number 2 in ./hukuk_burosu/muvekkil.ibd\n");
        put("logs/php_errors.log", &format!("[30-Dec-2026 10:00:00 UTC] PHP Fatal error:  Uncaught PDOException: SQLSTATE[HY000] [1045] Access denied in {0}\\www\\butik-ayakkabi\\db.php:4\nStack trace:\n#0 {0}\\www\\butik-ayakkabi\\db.php(4): PDO->__construct('mysql:host=127....', 'ayakkabici', 'Topuklu Terlik')\n#1 {{main}}\n  thrown in {0}\\www\\butik-ayakkabi\\db.php on line 4\n[30-Dec-2026 10:00:01 UTC] Kargo: Hatice Demir, 0532 111 22 33\n", root.display()));
        put("logs/nginx_error.log", "2026/12/30 10:00:00 [error] 1#2: *1 FastCGI sent in stderr: \"PHP message: sepet Hatice\" while reading response header from upstream, client: 192.168.1.20, server: butik-ayakkabi.test, request: \"GET /siparis/hatice?token=Lahmacun1 HTTP/1.1\", host: \"butikayakkabi.com.tr\", referrer: \"http://butik-ayakkabi.test/uye/hatice\"\n");
        put("logs/nginx_access.log", "127.0.0.1 [30/Dec/2026:10:00:00 +0300] butik-ayakkabi.test \"GET /gizli-sayfa HTTP/1.1\" 200 1 1\n");
        put("logs/crash-20261230-100000-1-0.txt", "2026-12-30 10:00:00\nSunucuk 0.1.0 · sunucuk\nthread: main\nat: C:\\Users\\hderm\\.cargo\\registry\\x\\lib.rs:1:2\nboom KokuluPeynir!7\n");
        let app = App::open(paths.clone()).unwrap();
        let user = std::env::var("USERNAME").unwrap_or_default();
        let own = vec!["10:00:00  × butik-ayakkabi: mysql://ayakkabici:Topuklu%20Terlik@127.0.0.1/ayakkabi_canli".to_string(), "10:00:01  cron> mysqldump -uroot -pKarabiber+3 panel_vt".into(), format!("10:00:02  C:\\Users\\{user}\\Desktop\\Hatice.txt")];
        let raw = collect(&app, &own, Some("panel_vt: Karabiber+3 kabul edilmedi, hatice@butikayakkabi.com.tr"));
        let mut shown = raw.parts(Keep::default(), "Müşteri Paneli açılmıyor, şifre: KokuluPeynir!7");
        choose(&mut shown.parts, &["log:php_errors"], &[]).unwrap();
        for p in &mut shown.parts { p.on = true; }
        let text = compose(&shown.parts) + &shown.summary;
        for s in ["peynir", "pabuc", "yonetici", "10.8.0", "kaynak holding", "butik", "ayakkab", "terlik", "hatice", "demir", "zeytin", "c2fodg", "müşteri paneli", "musteri", "panel_vt", "karabiber", "tuz degeri", "hukuk", "0532", "111 22", "192.168", "lahmacun", "siparis", "uye/", "gizli-sayfa", "hderm", "sandbox", &root.display().to_string(), &format!("\\{user}")] {
            let low = text.to_lowercase();
            if let Some(i) = low.find(&s.to_lowercase()) { let l = low[..i].matches('\n').count(); panic!("{s:?} is in the report: {}", text.lines().nth(l).unwrap_or("")); }
        }
        for s in ["site-1", "site-2", "db.php:4", "PDO->__construct(…)", "(using password: YES)", "SQLSTATE[HY000] [1045]", "[MY-012592]", "while reading response header", "=== "] { assert!(text.contains(s), "{s:?} is missing in\n{text}"); }
        assert!(choose(&mut shown.parts, &["nothing"], &[]).is_err());
        assert!(!compose(&[Part { on: false, ..Part::new("x", "X", "off".into()) }]).contains("off"));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn repeated_lines_are_told_once() {
        let l = squeeze("[23-Dec-2026 14:40:45 UTC] PHP a\n[23-Dec-2026 14:40:46 Europe/Istanbul] PHP a\n2026-12-30T06:30:01.1Z 0 b\n2026-12-30T06:30:02.1Z 0 b\n2026-12-30T06:30:02.1Z 0 c\n\n\n");
        assert_eq!(l, ["[23-Dec-2026 14:40:46 Europe/Istanbul] PHP a  ×2", "2026-12-30T06:30:02.1Z 0 b  ×2", "2026-12-30T06:30:02.1Z 0 c", "", ""]);
    }

    #[test]
    fn values_of_an_env_file() {
        let v = env_values("A=1\n # OLD_KEY=abc # note\nB=\"x # y\"\nexport C='z'\nEMPTY=\nnot a line\n# a sentence = b\n");
        assert_eq!(v, [("A", "1"), ("OLD_KEY", "abc"), ("B", "x # y"), ("C", "z")].map(|x| (x.0.to_string(), x.1.to_string())));
    }

    #[test]
    fn a_crash_is_told_once() {
        let root = home("crash");
        let p = Paths { root: root.clone() };
        remember("10:00:00  before it");
        for i in 0..12 { write_note(&p.logs(), i, "boom", "x.rs:1:1"); }
        let first = fs::read_to_string(&notes(&p)[0]).unwrap();
        assert!(first.contains("boom") && first.contains("x.rs:1:1") && first.contains("before it"), "{first}");
        assert!(has_news(&p));
        seen(&p);
        assert!(!has_news(&p));
        assert_eq!(notes(&p).len(), 10);
        write_note(&p.logs(), 99, "again", "");
        assert!(has_news(&p));
        fs::remove_dir_all(root).unwrap();
    }
}
