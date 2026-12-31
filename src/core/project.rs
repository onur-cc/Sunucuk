//! The project file `snc.toml`: what a project needs, kept next to its code. `snc up` reads it and gets the project running.
//! It comes from other people's repositories, so every value is checked and none of them can name a program or a path outside.
use crate::{app::{App, OPTIONAL}, catalog, download::{self, Progress}, env, i18n::t, import, laravel::{self, Fix, Log, env_get}, need::{self, Need}, packages::{self, Package, version_key}, php, phpext, quickapp,
    sites::Site, updates, webconf};
use anyhow::{Context, Result, bail};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::{fs, path::{Component, Path}, sync::Arc};

pub const FILE: &str = "snc.toml";
const KEYS: [&str; 7] = ["php", "node", "https", "root", "extensions", "services", "workers"];

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Project {
    /// Series, e.g. "8.4".
    pub php: Option<String>,
    /// "24", or "*" for any.
    pub node: Option<String>,
    pub https: Option<bool>,
    /// Served folder, when it is not the one Sunucuk finds by itself.
    pub root: Option<String>,
    pub extensions: Vec<String>,
    /// "mysql 8.4" or just "redis".
    pub services: Vec<String>,
    /// Laravel helpers: queue, schedule, vite, reverb.
    pub workers: Vec<String>,
}

/// Whether a path from a project file stays inside the project.
pub fn inside(rel: &str) -> bool {
    !rel.is_empty() && !rel.contains([':', '"', '$', '%', '\r', '\n']) && Path::new(rel).components().all(|c| matches!(c, Component::Normal(_)))
}

fn service(line: &str) -> (&str, Option<&str>) {
    let (k, v) = line.trim().split_once(' ').unwrap_or((line.trim(), ""));
    (k, Some(v.trim()).filter(|v| !v.is_empty() && *v != "*"))
}

/// Also returns what was not understood, so that a typing mistake does not go unnoticed.
pub fn parse(text: &str) -> Result<(Project, Vec<String>)> {
    let table: toml::Table = toml::from_str(text.trim_start_matches('\u{feff}'))?;
    let notes = table.keys().filter(|k| !KEYS.contains(&k.as_str())).map(|k| format!("{FILE}: {} {k}", t("bilinmeyen ayar atlandı:", "unknown setting skipped:"))).collect();
    // 8.10 without quotes would be read as the number 8.1.
    for k in ["php", "node"] { if table.get(k).is_some_and(|v| v.is_float() || v.is_integer()) { bail!("{} {k} = \"{}\"", t("Sürümü tırnak içinde yazın:", "Write the version in quotes:"), table[k]); } }
    let p: Project = table.try_into()?;
    let bad = |what: &str, v: &str| anyhow::anyhow!("{what}: \"{v}\" {}", t("geçersiz", "is not valid"));
    let version = |v: &str| v == "*" || (v.len() < 20 && v.split('.').all(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())));
    if let Some(v) = &p.php && !(version(v) && need_of_series(v).is_some()) { return Err(bad("php", v)); }
    if let Some(v) = &p.node && !version(v) { return Err(bad("node", v)); }
    if let Some(v) = &p.root && !inside(v) { return Err(bad("root", v)); }
    if let Some(v) = p.extensions.iter().find(|e| e.is_empty() || e.len() > 40 || !e.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')) { return Err(bad("extensions", v)); }
    for s in &p.services {
        let (k, v) = service(s);
        if !OPTIONAL.contains(&k) || v.is_some_and(|v| !version(v)) { return Err(bad("services", s)).with_context(|| format!("{} {}", t("Olabilecekler:", "Allowed:"), OPTIONAL.join(", "))); }
    }
    if let Some(v) = p.workers.iter().find(|w| !laravel::WORKERS.iter().any(|x| x.id == *w)) { return Err(bad("workers", v)); }
    Ok((p, notes))
}

pub fn read(dir: &Path) -> Result<Option<(Project, Vec<String>)>> {
    match fs::read_to_string(dir.join(FILE)) {
        Ok(s) => parse(&s).map(Some).with_context(|| format!("{} {}", dir.join(FILE).display(), t("okunamadı", "could not be read"))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e).with_context(|| dir.join(FILE).display().to_string()),
    }
}

impl Project {
    pub fn text(&self) -> String {
        let list = |v: &[String]| format!("[{}]", v.iter().map(|s| format!("\"{s}\"")).collect::<Vec<_>>().join(", "));
        let mut s = format!("# {}\n# {}\n\n", t("Bu projenin çalışması için gerekenler. Kodla birlikte paylaşın.", "What this project needs to run. Share it together with the code."),
            t("Sunucuk'u olan biri bu klasörde \"snc up\" yazınca eksikler kurulur ve proje açılır.", "With Sunucuk, \"snc up\" in this folder installs what is missing and starts the project."));
        for (k, v) in [("php", &self.php), ("node", &self.node), ("root", &self.root)] { if let Some(v) = v { s += &format!("{k} = \"{v}\"\n"); } }
        if let Some(h) = self.https { s += &format!("https = {h}\n"); }
        for (k, v) in [("extensions", &self.extensions), ("services", &self.services), ("workers", &self.workers)] { if !v.is_empty() { s += &format!("{k} = {}\n", list(v)); } }
        s
    }
}

fn need_of_series(v: &str) -> Option<Need> {
    if v == "*" { return Some(Need::new(None, None)); }
    let k = version_key(v);
    let s = [*k.first()?, *k.get(1)?];
    Some(Need::new(Some(&format!("{}.{}.*", s[0], s[1])), None)).filter(|n| n.fits(s) && n.label() == format!("PHP {}.{}", s[0], s[1]))
}

/// PHP the code itself asks for.
pub fn need_of_code(site: &Site) -> Need {
    if site.framework == "WordPress" {
        let v = fs::read_to_string(site.root.join("wp-includes/version.php")).ok().and_then(|s| Some(Regex::new(r"\$wp_version\s*=\s*'([\d.]+)").ok()?.captures(&s)?[1].to_string()));
        return v.map_or_else(|| Need::new(None, None), |v| Need::wordpress(&v));
    }
    let major = laravel::locked(site, "laravel/framework").and_then(|v| version_key(&v).first().copied());
    Need::new(composer(site)["require"]["php"].as_str(), major)
}

fn composer(site: &Site) -> serde_json::Value { fs::read(site.dir.join("composer.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default() }

pub fn runs_php(site: &Site) -> bool { site.proxy.is_none() && !["HTML", "React", "Vite", "Next.js", "Node.js", "Django"].contains(&site.framework) }

fn is_mysql(k: &str) -> bool { ["mysql", "mariadb"].contains(&k) }

/// What the project uses today, for a first project file. Holds no passwords or names.
pub fn describe(app: &App, site: &Site) -> Project {
    let c = app.config.sites.get(&site.name).cloned().unwrap_or_default();
    let env = [".env", ".env.example"].iter().find_map(|f| fs::read_to_string(site.dir.join(f)).ok()).unwrap_or_default();
    let get = |k: &str| env_get(&env, k).unwrap_or_default();
    let with_version = |k: &str| app.active(k).map(|p| updates::series(k, &p.version()).iter().map(u32::to_string).collect::<Vec<_>>().join(".")).filter(|v| !v.is_empty()).map_or(k.to_string(), |v| format!("{k} {v}"));
    let mut services: Vec<String> = vec![];
    match get("DB_CONNECTION").as_str() {
        "pgsql" => services.push(with_version("postgresql")),
        c if is_mysql(c) || (c != "sqlite" && !get("DB_DATABASE").is_empty()) || site.framework == "WordPress" => {
            let ours = app.config.enabled.iter().map(String::as_str).find(|k| is_mysql(k)).unwrap_or(if app.active("mysql").is_none() && app.active("mariadb").is_some() { "mariadb" } else { "mysql" });
            services.push(with_version(ours));
        }
        _ => {}
    }
    let redis = ["CACHE_STORE", "CACHE_DRIVER", "SESSION_DRIVER", "QUEUE_CONNECTION"].iter().any(|k| get(k) == "redis");
    if redis { services.push("redis".into()); }
    if get("MAIL_MAILER") == "smtp" && laravel::is_local(&get("MAIL_HOST")) { services.push("mailpit".into()); }
    if get("SCOUT_DRIVER") == "meilisearch" { services.push("meilisearch".into()); }
    if get("FILESYSTEM_DISK") == "s3" && laravel::local_s3(&get("AWS_ENDPOINT")) { services.push("seaweedfs".into()); }
    let pkg = webconf::site_php(app, Some(site)).filter(|_| runs_php(site));
    let mut extensions = vec![];
    if let Some(p) = pkg {
        let dlls = php::available_extensions(&app.paths, p);
        extensions.extend(composer(site)["require"].as_object().into_iter().flatten().filter_map(|(k, _)| k.strip_prefix("ext-")).map(str::to_lowercase).filter(|e| dlls.contains(e) || phpext::ADDONS.iter().any(|a| a.0 == e)));
        if redis && get("REDIS_CLIENT") != "predis" && laravel::locked(site, "predis/predis").is_none() && !extensions.iter().any(|e| e == "redis") { extensions.push("redis".into()); }
    }
    Project {
        php: pkg.map(|p| { let s = need::series(p); format!("{}.{}", s[0], s[1]) }),
        node: site.dir.join("package.json").is_file().then(|| app.active("nodejs").and_then(|p| version_key(&p.version()).first().map(u32::to_string)).unwrap_or("*".into())),
        https: Some(site.ssl),
        root: c.root.map(|r| r.replace('\\', "/")).filter(|r| inside(r)), extensions, services, workers: c.workers,
    }
}

/// The project file, or for a project without one what its code shows.
pub fn wanted(app: &App, site: &Site) -> Result<(Project, Vec<String>)> {
    Ok(match read(&site.dir)? { Some(p) => p, None => (Project { php: None, https: None, ..describe(app, site) }, vec![]) })
}

/// Writes the project file. One that is there already is only replaced when asked to.
pub fn write(app: &App, site: &Site, replace: bool) -> Result<std::path::PathBuf> {
    let f = site.dir.join(FILE);
    if f.exists() && !replace { bail!("{} {}", f.display(), t("zaten var", "already exists")); }
    crate::paths::write_if_changed(&f, &describe(app, site).text())?;
    Ok(f)
}

#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    /// A program, with the version that is wanted.
    Package(&'static str, Option<String>),
    Php(Need),
    UsePhp(String),
    Addon(String),
    Extension(String),
    Root(Option<String>),
    Https(bool),
    Workers(Vec<String>),
    Start(&'static str),
    Composer,
    /// What `laravel::check` would repair.
    Laravel(Vec<String>),
    /// Web server and PHP.
    Web,
}

impl Step {
    pub fn downloads(&self) -> bool { matches!(self, Self::Package(..) | Self::Php(_) | Self::Addon(_)) }

    pub fn text(&self) -> String {
        let title = |k: &str| packages::kind(k).map_or(k.to_string(), |x| x.title.to_string());
        match self {
            Self::Package(k, v) => format!("{} {}{}", t("İndir ve kur:", "Download and install:"), title(k), v.as_deref().map(|v| format!(" {v}")).unwrap_or_default()),
            Self::Php(n) => format!("{} {}", t("İndir ve kur:", "Download and install:"), n.label()),
            Self::UsePhp(n) => format!("{} {}", t("Projenin PHP sürümü:", "PHP version of the project:"), packages::version_in(n).unwrap_or(n.clone())),
            Self::Addon(e) => format!("{} {e}", t("PHP eklentisini indir ve kur:", "Download and install the PHP extension:")),
            Self::Extension(e) => format!("{} {e}", t("PHP eklentisini aç:", "Turn on the PHP extension:")),
            Self::Root(r) => format!("{} {}", t("Yayın klasörü:", "Document root:"), r.as_deref().unwrap_or("/")),
            Self::Https(on) => if *on { t("HTTPS'i aç", "Turn on HTTPS") } else { t("HTTPS'i kapat", "Turn off HTTPS") }.into(),
            Self::Workers(w) => format!("{} {}", t("Yardımcılar:", "Workers:"), w.join(", ")),
            Self::Start(k) => format!("{} {}", t("Başlat:", "Start:"), title(k)),
            Self::Composer => t("Composer paketlerini kur", "Install the Composer packages").into(),
            Self::Laravel(v) => format!("{} {}", t("Laravel'i hazırla:", "Prepare Laravel:"), v.join(" · ")),
            Self::Web => t("Web sunucusunu ve PHP'yi başlat", "Start the web server and PHP").into(),
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Plan { pub steps: Vec<Step>, pub notes: Vec<String> }

/// Modules this PHP loads with its php.ini.
fn modules(app: &App, pkg: &Package) -> Vec<String> {
    if php::ensure_ini(&app.paths, &app.config, pkg).is_err() { return vec![]; }
    let o = php::command(&app.paths, pkg).arg("-c").arg(php::ini_arg(&app.paths, pkg)).arg("-m").output();
    o.map(|o| String::from_utf8_lossy(&o.stdout).lines().map(|l| l.trim().to_lowercase()).collect()).unwrap_or_default()
}

/// The server that does the job of `k`: MySQL and MariaDB share a port and stand in for each other.
fn stand_in(app: &App, k: &'static str) -> &'static str {
    if !is_mysql(k) { return k; }
    let other = if k == "mysql" { "mariadb" } else { "mysql" };
    if app.pid(other).is_some() || (app.active(k).is_none() && app.active(other).is_some()) { other } else { k }
}

/// What is missing on this computer, in the order it has to happen. Takes a moment: asks PHP and artisan.
pub fn plan(app: &App, site: &Site, p: &Project) -> Plan {
    let mut out = Plan::default();
    let steps = &mut out.steps;
    let c = app.config.sites.get(&site.name).cloned().unwrap_or_default();
    let version = |k: &str, have: &Package, want: &str| updates::series(k, &have.version()).iter().zip(version_key(want)).all(|(a, b)| *a == b);
    if !app.packages.iter().any(|k| k.kind == app.config.web_server) { steps.push(Step::Package(if app.config.web_server == "apache" { "apache" } else { "nginx" }, None)); }
    let mut php = None;
    if runs_php(site) {
        let now = webconf::site_php(app, Some(site));
        let need = p.php.as_deref().and_then(need_of_series).unwrap_or_else(|| need_of_code(site));
        php = now.filter(|k| need.fits(need::series(k))).or_else(|| need.installed(app));
        match php {
            None => steps.push(Step::Php(need)),
            Some(k) if now != Some(k) => steps.push(Step::UsePhp(k.name.clone())),
            _ => {}
        }
        let has_composer = site.dir.join("composer.json").is_file() && !site.dir.join("vendor/autoload.php").is_file();
        if has_composer && app.active("composer").is_none() { steps.push(Step::Package("composer", None)); }
    }
    for s in &p.services {
        let (k, v) = service(s);
        let Some(k) = OPTIONAL.iter().find(|o| **o == k).copied() else { continue };
        let use_ = stand_in(app, k);
        let title = |k: &'static str| packages::kind(k).map_or(k, |x| x.title);
        match app.active(use_) {
            None => steps.push(Step::Package(k, v.map(String::from))),
            Some(have) if use_ != k => out.notes.push(format!("{} {} {}", title(k), t("yerine sizdeki kullanılacak:", "is replaced by the one you have:"), app.active(use_).map_or(title(use_).into(), |_| format!("{} {}", title(use_), have.version())))),
            // Another version of a database server would mean other data for every project, so that stays the user's decision.
            Some(have) => if let Some(v) = v.filter(|v| !version(k, have, v)) { out.notes.push(format!("{} {v} {} {}", title(k), t("isteniyor, sizde seçili olan:", "is required, but you have selected"), have.version())); }
        }
    }
    if let Some(n) = &p.node {
        match app.active("nodejs") {
            None if !import::has_node(app) => steps.push(Step::Package("nodejs", Some(n.clone()).filter(|n| n != "*"))),
            Some(have) if n != "*" && !version("nodejs", have, n) => out.notes.push(format!("Node.js {n} {} {}", t("isteniyor, sizde seçili olan:", "is required, but you have selected"), have.version())),
            _ => {}
        }
    }
    if let Some(pkg) = php && !p.extensions.is_empty() {
        let (on, dlls) = (modules(app, pkg), php::available_extensions(&app.paths, pkg));
        for e in p.extensions.iter().filter(|e| !on.contains(e) && !(e.as_str() == "opcache" && on.iter().any(|m| m == "zend opcache"))) {
            if dlls.contains(e) { steps.push(Step::Extension(e.clone())); }
            else if phpext::ADDONS.iter().any(|a| a.0 == e) { steps.push(Step::Addon(e.clone())); }
            else { out.notes.push(format!("{} {e} (PHP {})", t("Windows'ta kurulamayan PHP eklentisi:", "PHP extension that cannot be installed on Windows:"), pkg.version())); }
        }
    } else if runs_php(site) && php.is_none() { steps.extend(p.extensions.iter().filter(|e| phpext::ADDONS.iter().any(|a| a.0 == *e)).map(|e| Step::Addon(e.clone()))); }
    if let Some(r) = &p.root && c.root.as_deref().is_none_or(|have| have.replace('\\', "/") != *r) && site.root != site.dir.join(r) {
        if site.dir.join(r).is_dir() { steps.push(Step::Root(Some(r.clone()))); } else { out.notes.push(format!("{} {r}", t("Yayın klasörü projede yok:", "The project has no such document root:"))); }
    }
    if let Some(on) = p.https && on != site.ssl { steps.push(Step::Https(on)); }
    let lara = laravel::is_laravel(site);
    let new: Vec<String> = p.workers.iter().filter(|w| lara && !c.workers.contains(w)).cloned().collect();
    if !new.is_empty() { steps.push(Step::Workers(new)); }
    for s in &p.services {
        if let Some(k) = OPTIONAL.iter().find(|o| **o == service(s).0) { let k = stand_in(app, k); if app.pid(k).is_none() && !steps.contains(&Step::Start(k)) { steps.push(Step::Start(k)); } }
    }
    if lara {
        let v: Vec<String> = if php.is_some() { laravel::check(app, site).into_iter().filter(|c| c.fix.as_ref().is_some_and(repairs)).map(|c| c.text).collect() } else { vec![] };
        if !v.is_empty() { steps.push(Step::Laravel(v)); }
    } else if runs_php(site) && site.dir.join("composer.json").is_file() && !site.dir.join("vendor/autoload.php").is_file() { steps.push(Step::Composer); }
    let pool = php.map(|k| format!("php:{}", k.name));
    if app.pid(&app.config.web_server).is_none() || pool.is_some_and(|id| app.pid(&id).is_none()) { steps.push(Step::Web); }
    out
}

/// The PHP version and extensions are the project file's business.
fn repairs(f: &Fix) -> bool { !matches!(f, Fix::UsePhp(_)) }

fn install(app: &mut App, kind: &'static str, want: Option<&str>, prog: &Arc<Progress>, log: Log) -> Result<()> {
    let list = catalog::fetch(kind)?;
    let r = match want {
        Some(v) => list.iter().find(|r| r.version == v || r.version.starts_with(&format!("{v}."))).with_context(|| format!("{kind} {v}: {}", t("indirilebilecek sürümler arasında yok", "is not among the versions that can be downloaded")))?,
        None => catalog::starter(kind, &list),
    };
    log(format!("↓ {}", r.url));
    app.pin(kind);
    app.config.save(&app.paths)?;
    download::install(&app.paths, r, prog)?;
    app.refresh();
    log(format!("✓ {}", r.name));
    Ok(())
}

fn site_of(app: &App, name: &str) -> Result<Site> { app.sites.iter().find(|s| s.name == name).cloned().with_context(|| format!("{name}: {}", t("böyle bir proje yok", "no such project"))) }

fn do_step(app: &mut App, name: &str, step: &Step, prog: &Arc<Progress>, log: Log) -> Result<()> {
    let site = site_of(app, name)?;
    match step {
        Step::Package(k, v) => install(app, k, v.as_deref(), prog, log)?,
        Step::Php(n) => { n.provide(app, &|l| log(l))?; }
        Step::UsePhp(n) => {
            let own = app.active("php").is_none_or(|a| a.name != *n).then(|| n.clone());
            app.config.sites.entry(name.into()).or_default().php = own;
            app.config.save(&app.paths)?;
        }
        Step::Addon(e) => {
            let pkg = webconf::site_php(app, Some(&site)).context("PHP")?.clone();
            log(format!("✓ {e} {}", phpext::install(&app.paths, &app.config, &pkg, e, prog)?));
            let id = format!("php:{}", pkg.name);
            if app.stop(&id) { app.start(&id)?; }
        }
        Step::Extension(e) => laravel::fix(app, &site, &Fix::Extension(e.clone()), log)?,
        Step::Root(r) => { app.config.sites.entry(name.into()).or_default().root = r.clone(); app.config.save(&app.paths)?; }
        Step::Https(on) => { app.set_ssl(name, *on)?; }
        Step::Workers(w) => { app.config.sites.entry(name.into()).or_default().workers.extend(w.iter().cloned()); app.config.save(&app.paths)?; }
        Step::Start(k) => {
            app.start(k)?;
            log(app.started_line(k));
            if !app.config.is_enabled(k) { app.config.set_enabled(k, true); app.config.save(&app.paths)?; }
        }
        Step::Composer => quickapp::stream(laravel::composer(app, &site, &["install"])?, log)?,
        Step::Laravel(_) => { let node = import::has_node(app); laravel::fix_some(app, name, log, &|f| repairs(f) && (node || !matches!(f, Fix::NpmInstall | Fix::NpmBuild)))?; }
        Step::Web => {}
    }
    app.refresh();
    Ok(())
}

/// Does everything `plan` lists. What fails is told at the end and does not keep the rest from happening.
pub fn up(app: &mut App, name: &str, p: &Project, prog: &Arc<Progress>, log: Log) -> Result<()> {
    let mut errors = vec![];
    let mut settings = false;
    // Installing a program can show new needs, such as the extensions of a PHP that was not there before.
    let mut done: Vec<Step> = vec![];
    for round in 0..4 {
        let site = site_of(app, name)?;
        let plan = plan(app, &site, p);
        if round == 0 { plan.notes.iter().for_each(|n| log(format!("! {n}"))); }
        let todo: Vec<Step> = plan.steps.into_iter().filter(|s| !done.contains(s)).collect();
        let first = todo.iter().any(|s| matches!(s, Step::Package(..) | Step::Php(_)));
        if todo.is_empty() { break; }
        for s in todo.into_iter().filter(|s| !first || matches!(s, Step::Package(..) | Step::Php(_))) {
            if prog.cancel.load(std::sync::atomic::Ordering::Relaxed) { bail!("{}", t("İptal edildi", "Cancelled")); }
            if s != Step::Web { log(format!("» {}", s.text())); }
            settings |= matches!(s, Step::UsePhp(_) | Step::Root(_) | Step::Https(_));
            if let Err(e) = do_step(app, name, &s, prog, log) { errors.push(format!("{}\n{e:#}", s.text())); }
            done.push(s);
        }
    }
    if let Err(e) = open_site(app, name, settings, log) { errors.push(format!("{e:#}")); }
    if !app.hosts_ok() { log(t("! Adres için hosts dosyası güncellenmeli: snc hosts", "! The address needs an entry in the hosts file: snc hosts").into()); }
    if errors.is_empty() { Ok(()) } else { bail!("{}", errors.join("\n\n")) }
}

/// Web server, PHP and the project's own workers, but not what other projects start.
fn open_site(app: &mut App, name: &str, changed: bool, log: Log) -> Result<()> {
    env::write_shims(app)?;
    let web = app.config.web_server.clone();
    if changed && app.pid(&web).is_some() { app.reload(&|l| log(l))?; }
    let site = site_of(app, name)?;
    let mine = format!("lara:{}:", webconf::site_id(&site));
    let mut errors = vec![];
    for id in app.wanted().into_iter().filter(|i| i.starts_with("php:") || *i == web || i.starts_with(&mine)) {
        if app.pid(&id).is_some() { continue; }
        match app.start(&id) { Ok(()) => log(app.started_line(&id)), Err(e) => errors.push(format!("{e:#}")) }
    }
    if errors.is_empty() { Ok(()) } else { bail!("{}", errors.join("\n")) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_it_writes() {
        let p = Project { php: Some("8.4".into()), node: Some("*".into()), https: Some(true), root: Some("web/app".into()), extensions: vec!["intl".into(), "redis".into()],
            services: vec!["mysql 8.4".into(), "mailpit".into()], workers: vec!["queue".into()] };
        assert_eq!(parse(&p.text()).unwrap(), (p, vec![]));
        assert_eq!(parse(&Project::default().text()).unwrap().0, Project::default());
    }

    #[test]
    fn refuses_values_that_could_do_harm() {
        for bad in ["root = \"../other\"", "root = \"C:/Windows\"", "root = \"/x\"", "root = \"a/../../b\"", "root = \"x\\\"; include y\"", "extensions = [\"x\\r\\nauto_prepend_file=y\"]", "extensions = [\"../evil\"]",
            "services = [\"calc.exe\"]", "services = [\"mysql 8;x\"]", "workers = [\"rm\"]", "php = \"8\"", "php = \"9.7\"", "php = \"x\"", "node = \"24 || x\"", "php = 8.4", "x ="] {
            assert!(parse(bad).is_err(), "{bad}");
        }
        let (p, notes) = parse("php = \"8.3\"\nservces = [\"redis\"]\n").unwrap();
        assert_eq!((p.php.as_deref(), notes.len()), (Some("8.3"), 1));
        assert!(notes[0].contains("servces"));
    }

    #[test]
    fn php_is_a_series_and_services_can_have_a_version() {
        assert_eq!(need_of_series("8.4").unwrap().label(), "PHP 8.4");
        assert_eq!(need_of_series("8.4.12").unwrap().label(), "PHP 8.4");
        assert!(need_of_series("6.1").is_none() && need_of_series("8").is_none());
        assert_eq!((service("mysql 8.4"), service("redis"), service("redis *")), (("mysql", Some("8.4")), ("redis", None), ("redis", None)));
    }
}
