//! Laravel support: project checks with one-click fixes, .env wiring, artisan, background workers and logs.
use crate::{app::{self, App}, db, env, i18n::t, need::{self, Need}, packages::{self, Package, version_key}, php, quickapp::stream, services::{Spec, running}, sites::Site, ssl, watch, webconf, win};
use anyhow::{Context, Result, bail};
use regex::Regex;
use std::{ffi::OsString, fs, io::{Read, Seek, SeekFrom}, os::windows::process::CommandExt, path::{Path, PathBuf}, process::Command};

pub struct Worker { pub id: &'static str, pub title: (&'static str, &'static str), pub command: &'static str }

/// Horizon and Pail are missing on purpose: both need PHP's pcntl extension, which does not exist on Windows.
pub const WORKERS: &[Worker] = &[
    // `listen` boots the app for every job, so code changes apply without a restart.
    Worker { id: "queue", title: ("Kuyruk", "Queue"), command: "queue:listen --tries=1 --timeout=0" },
    Worker { id: "schedule", title: ("Zamanlayıcı", "Scheduler"), command: "schedule:work" },
    Worker { id: "vite", title: ("Vite (canlı yenileme)", "Vite (hot reload)"), command: "npm run dev" },
    Worker { id: "reverb", title: ("Reverb (WebSocket)", "Reverb (WebSocket)"), command: "reverb:start --host=127.0.0.1" },
];

pub fn worker_id(site: &Site, worker: &str) -> String {
    format!("lara:{}:{worker}", webconf::site_id(site))
}

pub fn is_laravel(site: &Site) -> bool {
    site.dir.join("artisan").is_file()
}

fn json(path: PathBuf) -> serde_json::Value {
    fs::read(path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

/// Installed version of a Composer package, from the lock file.
pub fn locked(site: &Site, package: &str) -> Option<String> { locked_in(&json(site.dir.join("composer.lock")), package) }

pub fn locked_in(j: &serde_json::Value, package: &str) -> Option<String> {
    ["packages", "packages-dev"].iter().filter_map(|k| j[k].as_array()).flatten()
        .find(|p| p["name"] == package).and_then(|p| p["version"].as_str()).map(|v| v.trim_start_matches('v').to_string())
}

/// Points APP_URL at the site's new address, but only where it held the old one. Returns whether it changed.
pub fn move_app_url(site: &Site, old: &str, new: &str) -> Result<bool> {
    let path = site.dir.join(".env");
    let Ok(text) = fs::read_to_string(&path) else { return Ok(false) };
    if !is_laravel(site) || env_get(&text, "APP_URL").is_none_or(|u| u.trim_end_matches('/') != old.trim_end_matches('/')) { return Ok(false); }
    crate::paths::write_if_changed(&path, &env_set(&text, "APP_URL", new.trim_end_matches('/')))?;
    Ok(true)
}

fn too_new(app: &App, site: &Site, laravel: &str) -> Option<(String, Option<String>)> {
    let major = *version_key(laravel).first()?;
    let (_, max) = need::laravel_range(major)?;
    let now = need::series(site_php(app, site).ok()?);
    if now <= max { return None; }
    let text = format!("{}: Laravel {major}, PHP {}.{} {} {}.{})", site.host, now[0], now[1], t("ile çalışmaz (en yeni:", "is too new (newest supported:"), max[0], max[1]);
    let composer = json(site.dir.join("composer.json"));
    Some((text, Need::new(composer["require"]["php"].as_str(), Some(major)).installed(app).map(|p| p.name.clone())))
}

/// Remembers Laravel versions, because composer.lock is large and this runs every second or two.
#[derive(Default)]
pub struct Versions(std::collections::HashMap<PathBuf, (Option<std::time::SystemTime>, Option<String>)>);

impl Versions {
    /// Laravel version of each project, by site name.
    pub fn known(&self, app: &App) -> std::collections::HashMap<String, String> {
        app.sites.iter().filter_map(|s| Some((s.name.clone(), self.0.get(&s.dir)?.1.clone()?))).collect()
    }

    pub fn php_problems(&mut self, app: &App) -> Vec<(String, String, Option<String>)> {
        app.sites.iter().filter(|s| s.enabled && is_laravel(s)).filter_map(|s| {
            let when = fs::metadata(s.dir.join("composer.lock")).and_then(|m| m.modified()).ok();
            let e = self.0.entry(s.dir.clone()).or_insert((None, None));
            if e.0 != when { *e = (when, locked(s, "laravel/framework")); }
            let (text, fix) = too_new(app, s, e.1.as_deref()?)?;
            Some((s.name.clone(), text, fix))
        }).collect()
    }
}

pub fn workers_for(site: &Site) -> Vec<&'static Worker> {
    WORKERS.iter().filter(|w| match w.id {
        "vite" => json(site.dir.join("package.json"))["scripts"]["dev"].is_string(),
        "reverb" => locked(site, "laravel/reverb").is_some(),
        _ => true,
    }).collect()
}

// ---- .env ---------------------------------------------------------------------------------

pub fn env_get(text: &str, key: &str) -> Option<String> {
    text.lines().rev().filter_map(|l| l.trim().split_once('=')).find(|(k, _)| k.trim() == key).map(|(_, v)| {
        let v = v.trim();
        match v.chars().next() {
            Some(q @ ('"' | '\'')) => v[1..].split(q).next().unwrap_or("").to_string(),
            _ => v.split(" #").next().unwrap_or("").trim().to_string(),
        }
    })
}

fn quote(v: &str) -> String {
    if v.is_empty() || v.bytes().all(|b| b.is_ascii_alphanumeric() || b"_-.:/@".contains(&b)) { v.into() }
    else if !v.contains('\'') { format!("'{v}'") }
    else { format!("\"{}\"", v.replace('\\', "\\\\").replace('"', "\\\"").replace('$', "\\$")) }
}

/// Changes keys in place: an active line first, then its commented twin, else a new line at the end.
pub fn env_set(text: &str, key: &str, value: &str) -> String {
    let nl = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let mut lines: Vec<String> = text.lines().map(String::from).collect();
    let is = |l: &str| l.split_once('=').is_some_and(|(k, _)| k.trim() == key);
    let at = lines.iter().rposition(|l| is(l)).or_else(|| lines.iter().position(|l| l.trim_start().strip_prefix('#').is_some_and(is)));
    let new = format!("{key}={}", quote(value));
    match at { Some(i) => lines[i] = new, None => lines.push(new) }
    lines.join(nl) + nl
}

/// This computer, or a Docker-style service name such as "mysql". Servers elsewhere are never touched.
/// An S3 address on this computer.
pub fn local_s3(url: &str) -> bool {
    url.split_once("://").is_some_and(|(_, r)| { let h = r.split(['/', ':']).next().unwrap_or(""); !h.is_empty() && is_local(h) })
}

pub fn is_local(host: &str) -> bool {
    let h = host.trim().to_lowercase();
    h == "null" || h == "::1" || h == "0.0.0.0" || h == "host.docker.internal" || h.starts_with("127.") || (!h.contains('.') && !h.contains(':'))
}

fn family(driver: &str) -> &str { if driver == "mariadb" { "mysql" } else { driver } }

#[derive(Clone, Debug, PartialEq)]
pub struct Change { pub key: String, pub old: String, pub new: String }

/// How to reach the server a project's DB_CONNECTION asks for, or without one the server in use.
fn sql(app: &App, conn: Option<&str>) -> Option<(&'static str, &'static str, u16)> {
    let p = match conn { Some(c) => db::for_driver(app, c)?, None => db::current(app).ok()? };
    let c = &app.config.ports;
    Some(match p.kind { "postgresql" => ("pgsql", "postgres", c.postgresql), "mariadb" => ("mariadb", "root", c.mysql), _ => ("mysql", "root", c.mysql) })
}

/// What .env should say so the project talks to Sunucuk's services. `use_sql` moves a SQLite project to the SQL server.
pub fn env_changes(app: &App, site: &Site, text: &str, use_sql: bool) -> Vec<Change> {
    let get = |k: &str| env_get(text, k);
    let c = &app.config;
    let mut want: Vec<(&str, String)> = vec![("APP_URL", site.url(c).trim_end_matches('/').to_string())];
    let local = |k: &str| is_local(&get(k).unwrap_or_default());
    let conn = get("DB_CONNECTION").unwrap_or_default();
    if let Some((driver, user, port)) = sql(app, (!use_sql).then_some(conn.as_str())) {
        if use_sql || (family(&conn) == family(driver) && get("DB_URL").is_none_or(|u| u.is_empty()) && local("DB_HOST")) {
            // Older Laravel versions have no "mariadb" driver; "mysql" works for both servers.
            if use_sql { want.push(("DB_CONNECTION", family(driver).into())); }
            want.extend([("DB_HOST", "127.0.0.1".into()), ("DB_PORT", port.to_string()), ("DB_USERNAME", user.into()), ("DB_PASSWORD", c.db_password.clone())]);
            let name = get("DB_DATABASE").filter(|d| db::valid_name(d) && (!use_sql || d != "laravel"));
            want.push(("DB_DATABASE", name.unwrap_or_else(|| webconf::site_id(site).replace('-', "_"))));
        }
    }
    if app.active("mailpit").is_some() && local("MAIL_HOST") {
        want.extend([("MAIL_MAILER", "smtp".into()), ("MAIL_HOST", "127.0.0.1".into()), ("MAIL_PORT", c.ports.mail_smtp.to_string()), ("MAIL_USERNAME", "null".into()), ("MAIL_PASSWORD", "null".into())]);
        want.push((if get("MAIL_ENCRYPTION").is_some() { "MAIL_ENCRYPTION" } else { "MAIL_SCHEME" }, "null".into()));
    }
    if app.active("redis").is_some() && local("REDIS_HOST") {
        want.extend([("REDIS_HOST", "127.0.0.1".into()), ("REDIS_PORT", c.ports.redis.to_string())]);
    }
    if app.active("meilisearch").is_some() && locked(site, "laravel/scout").is_some() {
        want.push(("MEILISEARCH_HOST", format!("http://127.0.0.1:{}", c.ports.meilisearch)));
    }
    if app.active("seaweedfs").is_some() && locked(site, "league/flysystem-aws-s3-v3").is_some() {
        let (end, empty) = (get("AWS_ENDPOINT").unwrap_or_default(), |k: &str| get(k).is_none_or(|v| v.is_empty()));
        // Keys of a real account stay as they are.
        if local_s3(&end) || (end.is_empty() && empty("AWS_ACCESS_KEY_ID")) {
            want.extend([("AWS_ACCESS_KEY_ID", app::S3_KEY.into()), ("AWS_SECRET_ACCESS_KEY", app::S3_SECRET.into()), ("AWS_ENDPOINT", format!("http://127.0.0.1:{}", c.ports.s3)), ("AWS_USE_PATH_STYLE_ENDPOINT", "true".into())]);
            if empty("AWS_DEFAULT_REGION") { want.push(("AWS_DEFAULT_REGION", "us-east-1".into())); }
            if empty("AWS_BUCKET") { want.push(("AWS_BUCKET", webconf::site_id(site).replace('_', "-"))); }
        }
    }
    let same = |old: &Option<String>, new: &str| match old { Some(o) => o == new, None => new.is_empty() || new == "null" };
    want.into_iter().filter(|(k, v)| !same(&get(k), v)).map(|(k, v)| Change { key: k.into(), old: get(k).unwrap_or_default(), new: v }).collect()
}

/// Applies the changes; the previous file is kept in Sunucuk's own backup folder, outside the project's git.
pub fn sync_env(app: &App, site: &Site, use_sql: bool) -> Result<Vec<Change>> {
    let path = site.dir.join(".env");
    let old = fs::read_to_string(&path).with_context(|| path.display().to_string())?;
    let changes = env_changes(app, site, &old, use_sql);
    if changes.is_empty() { return Ok(changes); }
    let new = changes.iter().fold(old.clone(), |t, c| env_set(&t, &c.key, &c.new));
    write_env(app, site, &old, &new)?;
    Ok(changes)
}

fn write_env(app: &App, site: &Site, old: &str, new: &str) -> Result<()> {
    let dir = app.paths.backup().join("env");
    fs::create_dir_all(&dir)?;
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_millis();
    fs::write(dir.join(format!("{}_{stamp}.env", webconf::site_id(site))), old)?;
    crate::paths::write_if_changed(&site.dir.join(".env"), new)?;
    if site.dir.join("bootstrap/cache/config.php").is_file() {
        quiet(artisan(app, site, &["config:clear"])?)?;
    }
    Ok(())
}

/// Changes one value and nothing else: comments, spacing and line endings stay. A missing key goes to the end.
pub fn env_put(text: &str, key: &str, value: &str) -> String {
    let (mut pos, mut at) = (0, None);
    for l in text.split_inclusive('\n') {
        if let Some((k, v)) = l.trim_end_matches(['\r', '\n']).split_once('=') && k.trim() == key { at = Some((pos + k.len() + 1, v)); }
        pos += l.len();
    }
    let Some((start, rest)) = at else {
        let nl = if text.contains("\r\n") { "\r\n" } else { "\n" };
        return format!("{text}{}{key}={}{nl}", if text.is_empty() || text.ends_with('\n') { "" } else { nl }, quote(value));
    };
    let old = rest.trim_start();
    let start = start + rest.len() - old.len();
    let (len, gap) = match old.chars().next() {
        Some('#') => (0, " "),
        Some(q @ ('"' | '\'')) => (old[1..].find(q).map_or(old.len(), |i| i + 2), ""),
        _ => (old.split(" #").next().unwrap_or("").trim_end().len(), ""),
    };
    format!("{}{}{gap}{}", &text[..start], quote(value), &text[start + len..])
}

/// Sets one .env value, keeping the previous file as `sync_env` does.
pub fn set_env(app: &App, site: &Site, key: &str, value: &str) -> Result<()> {
    let path = site.dir.join(".env");
    let old = fs::read_to_string(&path).with_context(|| path.display().to_string())?;
    let new = env_put(&old, key, value);
    if new == old { Ok(()) } else { write_env(app, site, &old, &new) }
}

// ---- Commands -----------------------------------------------------------------------------

pub fn site_php<'a>(app: &'a App, site: &Site) -> Result<&'a Package> {
    webconf::site_php(app, Some(site)).context(t("PHP kurulu değil", "PHP is not installed"))
}

/// PHP with the site's version and php.ini, inside the project folder.
pub fn php_command(app: &App, site: &Site) -> Result<Command> {
    let p = site_php(app, site)?;
    php::ensure_ini(&app.paths, &app.config, p)?;
    let mut c = Command::new(php::exe(p));
    c.current_dir(&site.dir).envs(env::vars_for(app, Some(p))).envs(watch::cli_env(app, Some(site)));
    Ok(c)
}

pub fn artisan(app: &App, site: &Site, args: &[&str]) -> Result<Command> {
    let mut c = php_command(app, site)?;
    c.arg("artisan").args(args);
    // `test` hands every option on to PHPUnit, which does not know these.
    if args.first() != Some(&"test") { c.args(["--no-interaction", "--no-ansi"]); }
    Ok(c)
}

pub fn composer(app: &App, site: &Site, args: &[&str]) -> Result<Command> {
    let phar = app.active("composer").context(t("Composer kurulu değil, Paketler'den kurun", "Composer is not installed, get it from Packages"))?;
    let mut c = php_command(app, site)?;
    c.arg(&phar.exe).args(args).args(["--no-interaction", "--no-ansi"]);
    Ok(c)
}

fn npm(app: &App, site: &Site, line: &str) -> Command {
    let mut c = env::shell(app, line);
    c.current_dir(&site.dir).envs(vite_env(app, site));
    c
}

fn quiet(mut c: Command) -> Result<String> {
    let o = c.stdin(std::process::Stdio::null()).creation_flags(win::NO_WINDOW).output()?;
    let text = String::from_utf8_lossy(&o.stdout).into_owned() + &String::from_utf8_lossy(&o.stderr);
    if !o.status.success() { bail!("{}", text.trim()); }
    Ok(text)
}

/// Splits what the user typed into arguments; quotes group words. There is no shell, so `&` or `|` are plain text.
pub fn split_args(line: &str) -> Vec<String> {
    let (mut out, mut cur, mut quote, mut any) = (vec![], String::new(), None, false);
    for c in line.trim().chars() {
        match quote {
            Some(q) if c == q => quote = None,
            Some(_) => cur.push(c),
            None if c == '"' || c == '\'' => { quote = Some(c); any = true; }
            None if c.is_whitespace() => if any || !cur.is_empty() { out.push(std::mem::take(&mut cur)); any = false; },
            None => cur.push(c),
        }
    }
    if any || !cur.is_empty() { out.push(cur); }
    if out.first().is_some_and(|a| a == "php") { out.remove(0); }
    if out.first().is_some_and(|a| a == "artisan") { out.remove(0); }
    out
}

/// Commands that delete data; the UI asks first.
pub fn is_destructive(args: &[String]) -> bool {
    args.first().is_some_and(|a| ["migrate:fresh", "migrate:refresh", "migrate:reset", "migrate:rollback", "db:wipe", "queue:flush", "queue:clear", "model:prune", "schema:dump"].contains(&a.as_str()))
}

// ---- Workers ------------------------------------------------------------------------------

/// laravel-vite-plugin reads these; with them the dev server runs on https under the site's own name.
fn vite_env(app: &App, site: &Site) -> Vec<(String, OsString)> {
    if !site.ssl { return vec![]; }
    match ssl::site_cert(&app.paths, &webconf::site_id(site), &site.names()) {
        Ok(c) => vec![("VITE_DEV_SERVER_CERT".into(), c.cert.into()), ("VITE_DEV_SERVER_KEY".into(), c.key.into())],
        Err(_) => vec![],
    }
}

fn find<'a>(app: &'a App, id: &str) -> Option<(&'a Site, &'static Worker)> {
    let (site, worker) = id.strip_prefix("lara:")?.split_once(':')?;
    Some((app.sites.iter().find(|s| webconf::site_id(s) == site)?, WORKERS.iter().find(|w| w.id == worker)?))
}

pub fn worker_spec(app: &App, id: &str) -> Result<Spec> {
    let (site, w) = find(app, id).with_context(|| format!("{id}: not found"))?;
    let pkg = site_php(app, site)?;
    let mut s = Spec {
        id: id.into(), title: format!("{} · {}", site.name, t(w.title.0, w.title.1)), exe: php::exe(pkg),
        args: std::iter::once("artisan").chain(w.command.split(' ')).map(Into::into).collect(),
        raw_args: None, cwd: site.dir.clone(), env: env::vars_for(app, Some(pkg)), ports: vec![], stop: vec![],
    };
    s.env.extend(watch::cli_env(app, Some(site)));
    if w.id == "vite" {
        if app.active("nodejs").is_none() && !env::on_path("node.exe") { bail!("{}", t("Node.js kurulu değil, Paketler'den kurun", "Node.js is not installed, get it from Packages")); }
        (s.exe, s.args, s.raw_args) = (env::comspec(), vec![], Some(format!("/D /S /C \"{}\"", w.command)));
        s.env.extend(vite_env(app, site));
    }
    Ok(s)
}

/// Vite removes `public/hot` only when it exits by itself. A leftover makes the site load assets from a dead server.
pub fn after_stop(app: &App, id: &str) {
    if let Some((site, w)) = find(app, id) && w.id == "vite" {
        let _ = fs::remove_file(site.dir.join("public").join("hot"));
    }
}

// ---- Project checks -----------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
pub enum Fix { Composer, CreateEnv, Key, UsePhp(String), Extension(String), SyncEnv, CreateDb(String), Migrate, StorageLink, ClearCache, NpmInstall, NpmBuild, RemoveHot }

#[derive(Clone, Debug, PartialEq)]
pub struct Check { pub ok: bool, pub text: String, pub fix: Option<Fix> }

/// Lowest PHP a Composer constraint such as "^8.2|^8.3" accepts.
pub fn php_min(constraint: &str) -> Option<Vec<u32>> {
    let re = Regex::new(r"\d+(\.\d+)*").ok()?;
    constraint.split('|').filter_map(|p| re.find(p)).map(|m| m.as_str().split('.').filter_map(|n| n.parse().ok()).collect()).min()
}

fn loaded_modules(app: &App, site: &Site) -> Vec<String> {
    let Ok(mut c) = php_command(app, site) else { return vec![] };
    c.arg("-m");
    quiet(c).unwrap_or_default().lines().map(|l| l.trim().to_lowercase()).collect()
}

pub fn check(app: &App, site: &Site) -> Vec<Check> {
    let dir = &site.dir;
    let mut v = vec![];
    let mut add = |ok: bool, good: String, bad: String, fix: Option<Fix>| v.push(Check { ok, text: if ok { good } else { bad }, fix: fix.filter(|_| !ok) });
    let own = |s: &str| s.to_string();

    let composer = json(dir.join("composer.json"));
    let Ok(pkg) = site_php(app, site) else { return vec![Check { ok: false, text: t("PHP kurulu değil", "PHP is not installed").into(), fix: None }] };
    if let Some(min) = composer["require"]["php"].as_str().and_then(php_min) {
        let fits = |p: &Package| version_key(&p.version()) >= min;
        let need = min.iter().map(|n| n.to_string()).collect::<Vec<_>>().join(".");
        let major = locked(site, "laravel/framework").and_then(|v| version_key(&v).first().copied());
        let other = Need::new(composer["require"]["php"].as_str(), major).installed(app).filter(|p| fits(p)).map(|p| Fix::UsePhp(p.name.clone()));
        add(fits(pkg), format!("PHP {}", pkg.version()), format!("PHP {} {} {need}+", pkg.version(), t("yetersiz, gereken:", "is too old, needs")), other);
    }
    if let Some((text, better)) = locked(site, "laravel/framework").and_then(|v| too_new(app, site, &v)) { add(false, String::new(), text, better.map(Fix::UsePhp)); }
    let have = loaded_modules(app, site);
    let mut exts: Vec<String> = ["curl", "fileinfo", "mbstring", "openssl", "pdo"].map(own).into();
    exts.extend(composer["require"].as_object().into_iter().flatten().filter_map(|(k, _)| k.strip_prefix("ext-")).map(|e| e.to_lowercase()));
    let text = fs::read_to_string(dir.join(".env")).ok();
    let get = |k: &str| text.as_deref().and_then(|t| env_get(t, k)).unwrap_or_default();
    let conn = get("DB_CONNECTION");
    match conn.as_str() { "mysql" | "mariadb" => exts.push("pdo_mysql".into()), "pgsql" => exts.push("pdo_pgsql".into()), "sqlite" => exts.push("pdo_sqlite".into()), _ => {} }
    let redis_used = ["CACHE_STORE", "CACHE_DRIVER", "SESSION_DRIVER", "QUEUE_CONNECTION"].iter().any(|k| get(k) == "redis");
    if redis_used && get("REDIS_CLIENT") != "predis" && locked(site, "predis/predis").is_none() { exts.push("redis".into()); }
    let mut missing: Vec<_> = exts.into_iter().filter(|e| !have.contains(e)).collect();
    missing.dedup();
    if missing.is_empty() { add(true, t("PHP eklentileri tamam", "PHP extensions are complete").into(), String::new(), None); }
    let dlls = php::available_extensions(&app.paths, pkg);
    for e in missing {
        let hint = if dlls.contains(&e) { "" } else { t(" (PHP sayfasından kurun)", " (install it from the PHP page)") };
        add(false, String::new(), format!("{} {e}{hint}", t("Eksik PHP eklentisi:", "Missing PHP extension:")), dlls.contains(&e).then(|| Fix::Extension(e.clone())));
    }

    let vendor = dir.join("vendor/autoload.php").is_file();
    add(vendor, t("Composer paketleri kurulu", "Composer packages installed").into(), t("Composer paketleri kurulu değil", "Composer packages are not installed").into(), Some(Fix::Composer));
    add(text.is_some(), t(".env var", ".env exists").into(), t(".env dosyası yok", "There is no .env file").into(), Some(Fix::CreateEnv));
    if let Some(txt) = &text {
        add(!get("APP_KEY").is_empty(), "APP_KEY".into(), t("APP_KEY boş", "APP_KEY is empty").into(), vendor.then_some(Fix::Key));
        let ch = env_changes(app, site, txt, false);
        add(ch.is_empty(), t(".env Sunucuk servisleriyle uyumlu", ".env matches Sunucuk's services").into(),
            format!("{} {}", t(".env farklı ayarlar içeriyor:", ".env has different settings:"), ch.iter().map(|c| c.key.as_str()).collect::<Vec<_>>().join(", ")), Some(Fix::SyncEnv));
        let mut db_ready = conn == "sqlite";
        if conn == "sqlite" {
            let file = Some(get("DB_DATABASE")).filter(|d| Path::new(d).is_absolute()).map_or_else(|| dir.join("database/database.sqlite"), PathBuf::from);
            db_ready = file.is_file();
            add(db_ready, t("SQLite veritabanı var", "SQLite database exists").into(), t("SQLite dosyası yok", "The SQLite file is missing").into(), vendor.then_some(Fix::Migrate));
        } else if ["mysql", "mariadb", "pgsql"].contains(&conn.as_str()) {
            let name = get("DB_DATABASE");
            let ours = sql(app, Some(&conn)).or_else(|| sql(app, None)).map(|s| s.0);
            if !is_local(&get("DB_HOST")) || !get("DB_URL").is_empty() {
                add(true, format!("{} {}", t("Uzak veritabanı, dokunulmaz:", "Remote database, left alone:"), get("DB_HOST")), String::new(), None);
            } else if ours.is_none_or(|d| family(d) != family(&conn)) {
                add(false, String::new(), format!("{} {conn}, {} {}", t("Proje şunu istiyor:", "The project wants"), t("seçili sunucu:", "selected server:"), ours.unwrap_or("-")), None);
            } else { match db::for_driver(app, &conn).context("server").and_then(|p| db::list_on(app, p)) {
                Ok(l) => { db_ready = l.contains(&name); add(db_ready, format!("{} {name}", t("Veritabanı:", "Database:")), format!("{} {name}", t("Veritabanı yok:", "Missing database:")), db::valid_name(&name).then(|| Fix::CreateDb(name.clone()))); }
                Err(_) => add(false, String::new(), t("Veritabanı sunucusu kapalı", "The database server is not running").into(), None),
            } }
        }
        if vendor && db_ready && !get("APP_KEY").is_empty() {
            let pending = artisan(app, site, &["migrate:status"]).and_then(quiet).map_or_else(|e| e.to_string().to_lowercase().contains("migration table not found"), |o| o.contains("Pending") || o.to_lowercase().contains("not found"));
            add(!pending, t("Migration'lar güncel", "Migrations are up to date").into(), t("Bekleyen migration var", "There are pending migrations").into(), Some(Fix::Migrate));
        }
    }
    if vendor { add(dir.join("public/storage").exists(), t("storage bağlantısı var", "Storage link exists").into(), t("public/storage bağlantısı yok", "public/storage is not linked").into(), Some(Fix::StorageLink)); }
    let cached = ["config.php", "routes-v7.php"].iter().any(|f| dir.join("bootstrap/cache").join(f).is_file());
    if cached { add(false, String::new(), t("Ayar/rota önbelleği açık, değişiklikler görünmez", "Config or routes are cached, so changes will not show").into(), Some(Fix::ClearCache)); }
    if json(dir.join("package.json"))["scripts"]["build"].is_string() {
        let modules = node_ready(dir);
        add(modules, t("npm paketleri kurulu", "npm packages installed").into(), t("npm paketleri kurulu değil", "npm packages are not installed").into(), Some(Fix::NpmInstall));
        let hot = fs::read_to_string(dir.join("public/hot")).ok();
        if let Some(h) = &hot {
            let port = h.trim().trim_end_matches('/').rsplit(':').next().and_then(|p| p.parse().ok()).unwrap_or(5173);
            if win::port_owner(port).is_none() { add(false, String::new(), t("Vite kapalı ama public/hot kalmış, tasarım yüklenmez", "Vite is off but public/hot was left behind, so assets will not load").into(), Some(Fix::RemoveHot)); }
        } else if modules {
            let built = dir.join("public/build/manifest.json").is_file();
            add(built, t("Ön yüz derlenmiş", "Front end is built").into(), t("Ön yüz derlenmemiş (Vite'ı açın ya da derleyin)", "Front end is not built (start Vite or build it)").into(), Some(Fix::NpmBuild));
        }
    }
    v
}

/// The project's own package manager, judged by its lock file.
fn node_install(dir: &Path) -> &'static str {
    let has = |f: &str| dir.join(f).is_file();
    if has("pnpm-lock.yaml") { "pnpm install" } else if has("yarn.lock") { "yarn install" } else if has("bun.lock") || has("bun.lockb") { "bun install" }
    else { "npm install --no-fund --no-audit" }
}

/// Package managers leave a marker when they finish; a bare folder can be an install that broke off.
fn node_ready(dir: &Path) -> bool {
    let m = dir.join("node_modules");
    [".package-lock.json", ".modules.yaml", ".yarn-integrity", ".yarn-state.yml"].iter().any(|f| m.join(f).is_file()) || (m.is_dir() && node_install(dir).starts_with("bun"))
}

pub type Log<'a> = &'a (dyn Fn(String) + Sync);

/// Applies one fix. `UsePhp` only changes the settings, which the caller must save.
pub fn fix(app: &mut App, site: &Site, f: &Fix, log: Log) -> Result<()> {
    match f {
        Fix::Composer => stream(composer(app, site, &["install"])?, log),
        Fix::CreateEnv => {
            let ex = site.dir.join(".env.example");
            if !ex.is_file() { bail!("{}", t(".env.example da yok; .env dosyasını elle oluşturun", "There is no .env.example either; create .env by hand")); }
            if !site.dir.join(".env").exists() { fs::copy(ex, site.dir.join(".env"))?; }
            sync_env(app, site, false)?;
            if site.dir.join("vendor/autoload.php").is_file() { stream(artisan(app, site, &["key:generate"])?, log)?; }
            Ok(())
        }
        Fix::Key => stream(artisan(app, site, &["key:generate"])?, log),
        Fix::UsePhp(name) => {
            app.config.sites.entry(site.name.clone()).or_default().php = Some(name.clone());
            app.config.save(&app.paths)?;
            app.refresh();
            Ok(())
        }
        Fix::Extension(e) => {
            let pkg = site_php(app, site)?;
            let ini = php::ensure_ini(&app.paths, &app.config, pkg)?;
            let text = php::toggle_extension(&fs::read_to_string(&ini)?, e, &php::extension_value(&app.paths, pkg, e), true);
            fs::write(&ini, text)?;
            let id = format!("php:{}", pkg.name);
            if running(&app.paths, &id).is_some() { app.stop(&id); app.start(&id)?; }
            Ok(())
        }
        Fix::SyncEnv => { for c in sync_env(app, site, false)? { log(format!("{}: {} → {}", c.key, hide(&c.key, &c.old), hide(&c.key, &c.new))); } Ok(()) }
        Fix::CreateDb(n) => {
            let conn = env_get(&fs::read_to_string(site.dir.join(".env"))?, "DB_CONNECTION").unwrap_or_default();
            db::create_on(app, match db::for_driver(app, &conn) { Some(p) => p, None => db::current(app)? }, n, None)
        }
        Fix::Migrate => {
            let text = fs::read_to_string(site.dir.join(".env"))?;
            let file = site.dir.join("database/database.sqlite");
            if env_get(&text, "DB_CONNECTION").as_deref() == Some("sqlite") && !file.exists() && !env_get(&text, "DB_DATABASE").is_some_and(|d| Path::new(&d).is_absolute()) { fs::File::create(file)?; }
            stream(artisan(app, site, &["migrate"])?, log)
        }
        Fix::StorageLink => stream(artisan(app, site, &["storage:link"])?, log),
        Fix::ClearCache => stream(artisan(app, site, &["optimize:clear"])?, log),
        Fix::NpmInstall => stream(npm(app, site, node_install(&site.dir)), log),
        Fix::NpmBuild => stream(npm(app, site, "npm run build"), log),
        Fix::RemoveHot => Ok(fs::remove_file(site.dir.join("public/hot"))?),
    }
}

/// Values that must not end up in the activity log.
pub fn hide(key: &str, value: &str) -> String {
    if !value.is_empty() && value != "null" && ["PASSWORD", "KEY", "SECRET", "TOKEN"].iter().any(|s| key.contains(s)) { "••••".into() } else { value.into() }
}

/// Fixes everything that has a fix, looking again after each step because one fix can reveal the next.
pub fn fix_all(app: &mut App, name: &str, log: Log) -> Result<()> { fix_some(app, name, log, &|_| true) }

pub fn fix_some(app: &mut App, name: &str, log: Log, wanted: &dyn Fn(&Fix) -> bool) -> Result<()> {
    let mut done: Vec<Fix> = vec![];
    let mut errors = vec![];
    for _ in 0..16 {
        app.refresh();
        let site = app.sites.iter().find(|s| s.name == name).cloned().context("site not found")?;
        let Some(f) = check(app, &site).into_iter().filter_map(|c| c.fix).find(|f| !done.contains(f) && wanted(f)) else { break };
        // One failure (no network, say) must not keep the rest from being fixed.
        if let Err(e) = fix(app, &site, &f, log) { errors.push(format!("{f:?}: {e:#}")); }
        done.push(f);
    }
    if errors.is_empty() { Ok(()) } else { bail!("{}", errors.join("\n")) }
}

// ---- New project --------------------------------------------------------------------------

pub struct NewProject<'a> { pub package: &'a str, pub name: &'a str, pub version: Option<&'a crate::quickapp::Version>, pub use_sql: bool, pub npm: bool, pub insecure: bool }

pub fn create(app: &mut App, n: &NewProject, log: Log) -> Result<()> {
    let www = app.config.www(&app.paths);
    let phar = app.active("composer").context(t("Composer kurulu değil, Paketler'den kurun", "Composer is not installed, get it from Packages"))?.exe.clone();
    if n.use_sql && !db::SQL_KINDS.iter().any(|k| running(&app.paths, k).is_some()) {
        bail!("{}", t("Önce veritabanı sunucusunu başlatın ya da SQLite seçin", "Start the database server first, or choose SQLite"));
    }
    // Without a known version: what every Laravel still offered runs on.
    let need = n.version.map_or_else(|| Need::new(Some("8.3 - 8.5"), None), |v| v.need());
    let pkg = &need.provide(app, &|l| log(l))?;
    log(format!("PHP {}", pkg.version()));
    let own_php = app.active("php").is_none_or(|a| a.name != pkg.name).then(|| pkg.name.clone());
    php::ensure_ini(&app.paths, &app.config, pkg)?;
    let mut c = Command::new(php::exe(pkg));
    c.arg(phar).args(["create-project", n.package, n.name]).args(n.version.map(|v| v.id.as_str())).args(n.version.filter(|v| v.id.starts_with("dev-")).map(|_| "--stability=dev"))
        .args(["--prefer-dist", "--no-interaction", "--no-ansi"]).current_dir(&www).envs(env::vars_for(app, Some(pkg)));
    let made = crate::quickapp::create_project(c, &www.join(n.name), n.insecure, log);
    // Also after a broken download, so that carrying on uses the right PHP.
    if let Some(p) = own_php && www.join(n.name).is_dir() {
        app.config.sites.entry(n.name.into()).or_default().php = Some(p);
        app.config.save(&app.paths)?;
    }
    made.with_context(|| if www.join(n.name).join("artisan").is_file() {
        t("Proje klasörü oluştu ama paketler kurulamadı. Sorunu giderince Laravel sayfasındaki \"Hepsini düzelt\" kaldığı yerden devam eder.",
          "The project folder was created but its packages were not installed. Once the cause is gone, \"Fix all\" on the Laravel page carries on from here.")
    } else { t("Proje oluşturulamadı", "The project could not be created") })?;
    app.refresh();
    let site = app.sites.iter().find(|s| s.name == n.name).cloned().context("site not found")?;
    if n.use_sql {
        sync_env(app, &site, true)?;
        let text = fs::read_to_string(site.dir.join(".env"))?;
        db::create(app, &env_get(&text, "DB_DATABASE").unwrap_or_default())?;
    }
    if !n.npm || (app.active("nodejs").is_none() && !env::on_path("node.exe")) {
        for f in [Fix::SyncEnv, Fix::Migrate, Fix::StorageLink] { fix(app, &site, &f, log)?; }
        return Ok(());
    }
    fix_all(app, n.name, log)
}

// ---- Logs ---------------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
pub struct Entry { pub time: String, pub level: String, pub message: String, pub detail: String }

pub fn parse_log(text: &str) -> Vec<Entry> {
    let re = Regex::new(r"^\[(\d{4}-\d\d-\d\d[ T]\d\d:\d\d:\d\d)[^\]]*\] [\w-]+\.([A-Z]+): (.*)$").unwrap();
    let mut out: Vec<Entry> = vec![];
    for l in text.lines() {
        if let Some(c) = re.captures(l) {
            let msg = c[3].split(" {\"").next().unwrap_or("").to_string();
            out.push(Entry { time: c[1].into(), level: c[2].into(), message: msg, detail: l.into() });
        } else if let Some(e) = out.last_mut() && e.detail.len() < 20_000 {
            e.detail.push('\n');
            e.detail.push_str(l);
        }
    }
    out
}

/// Newest log file ("single" and "daily" channels alike).
pub fn log_file(site: &Site) -> Option<PathBuf> {
    fs::read_dir(site.dir.join("storage/logs")).ok()?.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "log"))
        .max_by_key(|p| fs::metadata(p).and_then(|m| m.modified()).ok())
}

/// Latest entries, newest first.
pub fn recent_log(site: &Site, max: usize) -> Vec<Entry> {
    let mut buf = vec![];
    if let Some(mut f) = log_file(site).and_then(|p| fs::File::open(p).ok()) {
        let len = f.metadata().map_or(0, |m| m.len());
        let _ = f.seek(SeekFrom::Start(len.saturating_sub(512 * 1024)));
        let _ = f.read_to_end(&mut buf);
    }
    let mut v = parse_log(&String::from_utf8_lossy(&buf));
    v.reverse();
    v.truncate(max);
    v
}

/// Site whose folder contains `dir`.
pub fn site_at<'a>(app: &'a App, dir: &Path) -> Option<&'a Site> {
    let low = |p: &Path| PathBuf::from(p.to_string_lossy().to_lowercase());
    let d = low(dir);
    app.sites.iter().find(|s| d.starts_with(low(&s.dir)))
}

pub fn active_php_name(app: &App) -> Option<String> {
    packages::active(&app.packages, &app.config, "php").map(|p| p.name.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn env_edits_keep_the_rest_of_the_file() {
        let s = "APP_NAME=\"My App\"\nAPP_URL=http://localhost\n\n# DB_HOST=127.0.0.1\nDB_PASSWORD='a b' \nX=1 # note\n";
        assert_eq!(env_get(s, "APP_NAME").as_deref(), Some("My App"));
        assert_eq!(env_get(s, "DB_PASSWORD").as_deref(), Some("a b"));
        assert_eq!(env_get(s, "X").as_deref(), Some("1"));
        assert_eq!(env_get(s, "DB_HOST"), None);
        let n = env_set(&env_set(&env_set(s, "APP_URL", "https://a.test"), "DB_HOST", "::1"), "NEW", "p#w d");
        assert!(n.contains("\nAPP_URL=https://a.test\n") && n.contains("\nDB_HOST=::1\n") && !n.contains("# DB_HOST") && n.ends_with("NEW='p#w d'\n"));
        assert!(n.starts_with("APP_NAME=\"My App\"\n") && n.contains("X=1 # note"));
        assert_eq!(env_get(&n, "NEW").as_deref(), Some("p#w d"));
        assert!(env_set("A=1\r\nB=2\r\n", "A", "3").starts_with("A=3\r\nB=2\r\n"));
    }

    #[test]
    fn one_env_value_changes_alone() {
        let s = "# QUEUE_CONNECTION=redis\r\nA=1\nQUEUE_CONNECTION = sync # jobs\r\n\r\nCACHE_STORE=\"file\"  # x\nEMPTY=\nNOTE= # later\nDB_CONNECTION=mysql";
        assert_eq!(env_put(s, "QUEUE_CONNECTION", "database"), s.replace("= sync", "= database"));
        assert_eq!(env_put(s, "CACHE_STORE", "redis"), s.replace("\"file\"", "redis"));
        assert_eq!(env_put(s, "DB_CONNECTION", "pgsql"), s.replace("mysql", "pgsql"));
        assert_eq!(env_put(s, "EMPTY", "a b"), s.replace("EMPTY=", "EMPTY='a b'"));
        assert_eq!(env_put(s, "NOTE", "v"), s.replace("NOTE= #", "NOTE= v #"));
        assert_eq!(env_put(s, "NEW", "v"), format!("{s}\r\nNEW=v\r\n"));
        assert_eq!(env_put("A=1\nA=2\n", "A", "3"), "A=1\nA=3\n");
        assert_eq!(env_put("", "A", "3"), "A=3\n");
    }

    #[test]
    fn only_an_s3_store_on_this_computer_is_ours() {
        for (url, ours) in [("http://127.0.0.1:8333", true), ("http://localhost:9000/x", true), ("http://minio:9000", true), ("https://s3.eu-central-1.amazonaws.com", false), ("https://abc.r2.cloudflarestorage.com", false), ("", false), ("https://", false)] {
            assert_eq!(local_s3(url), ours, "{url}");
        }
    }

    #[test]
    fn php_constraints_and_arguments() {
        assert_eq!(php_min("^8.2|^8.3"), Some(vec![8, 2]));
        assert_eq!(php_min(">=8.1.0 <8.6"), Some(vec![8, 1, 0]));
        assert_eq!(php_min("*"), None);
        assert_eq!(split_args("php artisan make:model \"Blog Post\" -mfc"), ["make:model", "Blog Post", "-mfc"]);
        assert_eq!(split_args("tinker --execute='1 + 1'"), ["tinker", "--execute=1 + 1"]);
        assert!(is_destructive(&split_args("artisan migrate:fresh --seed")) && !is_destructive(&split_args("migrate")));
    }

    #[test]
    fn log_entries_keep_their_stack_trace() {
        let l = "[2026-12-23 10:00:00] local.INFO: hi\n[2026-12-23 10:00:01] local.ERROR: Boom {\"exception\":\"[object]\n[stacktrace]\n#0 a.php(1)\n\"}\n";
        let e = parse_log(l);
        assert_eq!((e.len(), e[1].level.as_str(), e[1].message.as_str()), (2, "ERROR", "Boom"));
        assert!(e[1].detail.contains("#0 a.php(1)"));
        assert_eq!(hide("DB_PASSWORD", "x"), "••••");
        assert!(["", "127.0.0.1", "localhost", "mysql", "::1"].iter().all(|h| is_local(h)) && !is_local("db.example.com") && !is_local("10.0.0.5"));
    }
}
