//! One-click projects. The list is a plain TOML file users can extend.
use crate::{app::App, db, download, env, i18n::t, need::Need, packages::version_key, php, services, win};
use anyhow::{Context, Result, bail};
use serde::Deserialize;
use std::{fs, io::{BufRead, BufReader, Read}, os::windows::process::CommandExt, path::Path, process::{Command, Stdio}};

pub const DEFAULTS: &str = r#"# Quick apps. `kind`: "laravel" (package), "blank", "zip" (url), "command" (runs in the www folder) or "git" (asks for a URL).
# {name} is the project name. `database = true` creates a database with the same name first.

[[app]]
title = "Laravel"
kind = "laravel"
package = "laravel/laravel"

[[app]]
title = "Laravel + React"
kind = "laravel"
package = "laravel/react-starter-kit"

[[app]]
title = "Laravel + Vue"
kind = "laravel"
package = "laravel/vue-starter-kit"

[[app]]
title = "Laravel + Livewire"
kind = "laravel"
package = "laravel/livewire-starter-kit"

[[app]]
title = "PHP"
kind = "blank"

[[app]]
title = "WordPress"
kind = "zip"
url = "https://wordpress.org/latest.zip"
database = true

[[app]]
title = "Symfony"
kind = "command"
command = "composer create-project symfony/skeleton {name} --prefer-dist --no-interaction"

[[app]]
title = "CodeIgniter"
kind = "command"
command = "composer create-project codeigniter4/appstarter {name} --prefer-dist --no-interaction"

[[app]]
title = "CakePHP"
kind = "command"
command = "composer create-project cakephp/app {name} --prefer-dist --no-interaction"

[[app]]
title = "Drupal"
kind = "command"
command = "composer create-project drupal/recommended-project {name} --prefer-dist --no-interaction"
database = true

[[app]]
title = "Slim"
kind = "command"
command = "composer create-project slim/slim-skeleton {name} --prefer-dist --no-interaction"

[[app]]
title = "Vite"
kind = "command"
command = "npm create --yes vite@latest {name} -- --template vanilla --no-interactive"

[[app]]
title = "Next.js"
kind = "command"
command = "npx --yes create-next-app@latest {name} --yes"

[[app]]
title = "Git"
kind = "git"
"#;

#[derive(Clone, Debug, Deserialize)]
pub struct QuickApp {
    pub title: String,
    pub kind: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub command: String,
    #[serde(default)]
    pub package: String,
    #[serde(default)]
    pub database: bool,
}

/// Choices made in the "new project" form.
#[derive(Clone, Default)]
pub struct Options {
    pub git_url: String, pub use_sql: bool, pub npm: bool, pub version: Option<Version>,
    /// Also packages with known security holes.
    pub insecure: bool,
}

/// One release a template can start from.
#[derive(Clone, Debug, PartialEq)]
pub struct Version { pub id: String, pub label: String, php: Option<String>, laravel: Option<u32>, wordpress: bool }

impl Version {
    pub fn need(&self) -> Need { if self.wordpress { Need::wordpress(&self.id) } else { Need::new(self.php.as_deref(), self.laravel) } }
}

fn package(q: &QuickApp) -> Option<String> {
    if q.kind == "laravel" { return Some(q.package.clone()); }
    Some(regex::Regex::new(r"composer create-project ([\w.-]+/[\w.-]+) ").ok()?.captures(&q.command)?[1].to_string())
}

fn npm_package(q: &QuickApp) -> Option<String> {
    let c = regex::Regex::new(r"(?:npm (create)|npx) (?:--yes )?([\w-]+)@latest").ok()?.captures(&q.command)?;
    Some(if c.get(1).is_some() { format!("create-{}", &c[2]) } else { c[2].to_string() })
}

/// Packagist lists only what changed from one version to the next.
fn packagist(j: &serde_json::Value) -> Vec<serde_json::Map<String, serde_json::Value>> {
    let mut now = serde_json::Map::new();
    j["packages"].as_object().and_then(|p| p.values().next()).and_then(|v| v.as_array()).into_iter().flatten().filter_map(|v| v.as_object()).map(|v| {
        for (k, x) in v { if x == "__unset" { now.remove(k); } else { now.insert(k.clone(), x.clone()); } }
        now.clone()
    }).collect()
}

fn composer_version(m: &serde_json::Map<String, serde_json::Value>) -> Version {
    let req = |k: &str| m.get("require").and_then(|r| r[k].as_str()).map(String::from);
    let id = m.get("version").and_then(|v| v.as_str()).unwrap_or("").to_string();
    Version { label: id.trim_start_matches('v').into(), php: req("php"), laravel: req("laravel/framework").and_then(|c| version_key(&c).first().copied()), id, wordpress: false }
}

/// Releases of a template, newest first and one per line of development. Empty when it has no versions.
pub fn versions(q: &QuickApp) -> Result<Vec<Version>> {
    let plain = |id: String, label: String| Version { id, label, php: None, laravel: None, wordpress: false };
    let mut out = vec![];
    if q.kind == "zip" && q.url == "https://wordpress.org/latest.zip" {
        let j = download::json("https://api.wordpress.org/core/stable-check/1.0/")?;
        out = j.as_object().into_iter().flatten().map(|(v, _)| Version { wordpress: true, ..plain(v.clone(), v.clone()) }).collect();
        out.sort_by_key(|v: &Version| std::cmp::Reverse(version_key(&v.id)));
    } else if let Some(p) = package(q) {
        out = packagist(&download::json(&format!("https://repo.packagist.org/p2/{p}.json"))?).iter().map(composer_version).filter(|v| !v.id.contains('-')).collect();
        // Laravel's starter kits are not tagged any more: the installer itself takes the main branch.
        if q.kind == "laravel" && p != "laravel/laravel" {
            for v in &mut out { v.label = format!("Laravel {} · {}", v.laravel.unwrap_or(0), v.label); }
            let dev = packagist(&download::json(&format!("https://repo.packagist.org/p2/{p}~dev.json"))?);
            if let Some(mut v) = dev.iter().find(|m| m.get("default-branch").is_some_and(|b| b == true)).map(composer_version) {
                v.label = format!("Laravel {}", v.laravel.unwrap_or(0));
                out.insert(0, v);
            }
        }
    } else if let Some(p) = npm_package(q) {
        let tags = download::json(&format!("https://registry.npmjs.org/-/package/{p}/dist-tags"))?;
        let latest = tags["latest"].as_str().context("latest")?.to_string();
        let major = version_key(&latest).first().copied().unwrap_or(0);
        out.push(plain("latest".into(), latest));
        // npm takes the newest release of a major by itself.
        out.extend((1..=3).filter_map(|i| major.checked_sub(i)).filter(|m| *m > 0).map(|m| plain(m.to_string(), format!("{m}.x"))));
        return Ok(out);
    }
    let parts = if q.package == "laravel/laravel" { 1 } else { 2 };
    let mut seen = std::collections::HashSet::new();
    out.retain(|v| v.id.starts_with("dev-") || seen.insert(version_key(&v.id).into_iter().take(parts).collect::<Vec<_>>()));
    out.truncate(12);
    Ok(out)
}

#[derive(Deserialize)]
struct List { #[serde(default)] app: Vec<QuickApp> }

pub fn load(path: &Path) -> Result<Vec<QuickApp>> {
    let text = fs::read_to_string(path).unwrap_or_else(|_| DEFAULTS.into());
    Ok(toml::from_str::<List>(&text).with_context(|| path.display().to_string())?.app)
}

/// Strict on purpose: the name ends up in a command line, a hostname and a database name.
pub fn valid_name(n: &str) -> bool {
    !n.is_empty() && n.len() <= 50 && n.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && !n.starts_with('-') && !n.ends_with('-')
}

pub fn valid_git_url(u: &str) -> bool {
    (u.starts_with("https://") || u.starts_with("http://") || u.starts_with("ssh://") || u.starts_with("git@"))
        && !u.contains(char::is_whitespace) && !u.contains(['"', '\''])
}

pub fn stream(c: Command, log: &(dyn Fn(String) + Sync)) -> Result<()> { stream_with(c, log, &|_| ()) }

/// Without terminal colour codes; some tools print them even when told not to.
fn plain(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars();
    while let Some(c) = it.next() {
        if c != '\u{1b}' { out.push(c); } else if it.next() == Some('[') { it.by_ref().find(|c| ('@'..='~').contains(c)); }
    }
    out
}

/// `started` gets the process id, so a caller can end it.
pub fn stream_with(mut c: Command, log: &(dyn Fn(String) + Sync), started: &dyn Fn(u32)) -> Result<()> {
    let mut child = c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).creation_flags(win::NO_WINDOW).spawn()?;
    started(child.id());
    let pump = |r: Box<dyn Read + Send>| {
        for l in BufReader::new(r).split(b'\n').map_while(Result::ok) {
            // Progress bars redraw with \r; keep the last state only.
            let l = plain(String::from_utf8_lossy(&l).trim_end().rsplit('\r').next().unwrap_or(""));
            if !l.is_empty() { log(l); }
        }
    };
    let (o, e) = (child.stdout.take().unwrap(), child.stderr.take().unwrap());
    std::thread::scope(|s| {
        s.spawn(|| pump(Box::new(e)));
        pump(Box::new(o));
    });
    let st = child.wait()?;
    if !st.success() {
        bail!("{} ({st})", t("Komut başarısız oldu", "The command failed"));
    }
    Ok(())
}

/// Composer refuses releases with known security holes, which is every Laravel that no longer gets fixes.
pub fn refused() -> &'static str { t("Composer bu sürümü kurmadı: paketlerinde bilinen güvenlik açıkları var.", "Composer did not install this version: its packages have known security holes.") }

/// Runs `composer create-project` for a folder that does not exist yet. When Composer refuses, its half made folder goes, so that the name is free again.
pub(crate) fn create_project(mut c: Command, dir: &Path, insecure: bool, log: &(dyn Fn(String) + Sync)) -> Result<()> {
    use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
    if insecure { c.env("COMPOSER_NO_SECURITY_BLOCKING", "1"); }
    let hit = AtomicBool::new(false);
    let r = stream(c, &|l| { if l.contains("affected by security advisories") { hit.store(true, Relaxed); } log(l); });
    if r.is_err() && hit.load(Relaxed) {
        let _ = fs::remove_dir_all(dir);
        bail!("{}\n{}", refused(), t("Yeni bir proje için en güncel sürümü seçin. Eski sürüm şartsa yeni proje penceresinde buna izin verin; terminalde komuta --insecure ekleyin.",
            "Choose the newest version for a new project. If it has to be the old one, allow it in the new project window, or add --insecure in a terminal."));
    }
    r
}

pub fn create(app: &App, q: &QuickApp, name: &str, opt: &Options, log: &(dyn Fn(String) + Sync)) -> Result<()> {
    if !valid_name(name) {
        bail!("{}", t("Proje adında yalnızca a-z, 0-9 ve - olabilir", "Project names may contain a-z, 0-9 and - only"));
    }
    let www = app.config.www(&app.paths);
    let dir = www.join(name);
    if dir.exists() {
        bail!("{}: {}", dir.display(), t("zaten var", "already exists"));
    }
    if q.database {
        // These know MySQL best, and WordPress knows nothing else.
        let runs = |pg| db::of_family(app, pg).ok().filter(|p| services::running(&app.paths, p.kind).is_some());
        let wp = q.title == "WordPress";
        let Some(on) = runs(false).or_else(|| runs(true).filter(|_| !wp)) else {
            bail!("{}", if wp { t("WordPress için önce MySQL ya da MariaDB'yi başlatın", "Start MySQL or MariaDB first, WordPress needs one of them") } else { t("Önce veritabanı sunucusunu başlatın", "Start the database server first") });
        };
        db::create_on(app, on, name, None)?;
        log(format!("{}: {name}", t("Veritabanı oluşturuldu", "Database created")));
    }
    let git_url = opt.git_url.as_str();
    // The newest one, unless a version was chosen. Offline the tool decides by itself.
    let version = opt.version.clone().or_else(|| versions(q).ok()?.into_iter().next());
    if let Some(v) = &version { log(format!("{} {}", q.title, v.label)); }
    let mut app = app.clone();
    match q.kind.as_str() {
        "laravel" => crate::laravel::create(&mut app, &crate::laravel::NewProject { package: &q.package, name, version: version.as_ref(), use_sql: opt.use_sql, npm: opt.npm, insecure: opt.insecure }, log)?,
        "blank" => {
            fs::create_dir_all(&dir)?;
            fs::write(dir.join("index.php"), format!("<?php\n\necho '<h1>{name}</h1>';\necho '<p>PHP ' . PHP_VERSION . '</p>';\n"))?;
        }
        "zip" => {
            let tmp = app.paths.tmp().join(format!("quick-{name}.zip"));
            let url = version.as_ref().map_or(q.url.clone(), |v| format!("https://wordpress.org/wordpress-{}.zip", v.id));
            log(url.clone());
            let r = download::file(&url, &tmp, None, &Default::default()).and_then(|_| download::unzip(&tmp, &dir, None));
            let _ = fs::remove_file(&tmp);
            r?;
            if dir.join("wp-config-sample.php").is_file() { wordpress_local(&app, &dir, Some(name), None)?; }
            if let Some(v) = &version { use_php(&mut app, name, &v.need(), log)?; }
        }
        "command" => {
            let mut line = q.command.replace("{name}", name);
            let mut own = None;
            if let Some(v) = &version {
                if npm_package(q).is_some() { line = line.replacen("@latest", &format!("@{}", v.id), 1); }
                else if let Some(p) = package(q) {
                    line = line.replacen(&format!("{p} {name}"), &format!("{p} {name} {}", v.id), 1);
                    own = Some(use_php(&mut app, name, &v.need(), log)?);
                }
            }
            log(format!("> {line}"));
            // Straight to that PHP: the usual "composer" would take the default one, as there is no project yet.
            if let (Some(p), Some(c), Some(rest)) = (&own, app.active("composer"), line.strip_prefix("composer ")) { line = format!("\"{}\" \"{}\" {rest}", php::exe(p).display(), win::ascii_path(&c.exe).display()); }
            let mut c = env::shell(&app, &line);
            if let Some(p) = &own { php::ensure_ini(&app.paths, &app.config, p)?; c.envs(env::vars_for(&app, Some(p))); }
            c.current_dir(&www);
            create_project(c, &dir, opt.insecure, log)?;
        }
        "git" => {
            if !valid_git_url(git_url) { bail!("{}", t("Geçerli bir Git adresi girin", "Enter a valid Git URL")); }
            let git = env::find_tool(&app, "git", "cmd/git.exe").unwrap_or_else(|| "git.exe".into());
            let mut c = Command::new(git);
            c.args(["clone", "--progress", "--", git_url, name]).current_dir(&www).env("GIT_TERMINAL_PROMPT", "0");
            stream(c, log)?;
        }
        k => bail!("unknown kind: {k}"),
    }
    Ok(())
}

pub(crate) fn random_token(len: usize) -> Result<String> {
    // RandomState is seeded by the OS; hashing a counter with fresh seeds is enough for local dev salts.
    use std::hash::{BuildHasher, Hasher};
    let mut s = String::new();
    while s.len() < len {
        let mut h = std::collections::hash_map::RandomState::new().build_hasher();
        h.write_usize(s.len());
        s += &format!("{:016x}", h.finish());
    }
    s.truncate(len);
    Ok(s)
}

/// Picks a PHP for a new project and remembers it where it is not the default one.
fn use_php(app: &mut App, name: &str, need: &Need, log: &(dyn Fn(String) + Sync)) -> Result<crate::packages::Package> {
    let p = need.provide(app, &|l| log(l))?;
    if app.active("php").is_none_or(|a| a.name != p.name) {
        app.config.sites.entry(name.into()).or_default().php = Some(p.name.clone());
        app.config.save(&app.paths)?;
    }
    Ok(p)
}

/// Sets `define('NAME', value)` in a wp-config.php, adding it before WordPress is loaded where it is missing.
fn wp_define(text: &str, name: &str, value: &str) -> String {
    let re = regex::Regex::new(&format!(r#"(?m)^[ \t]*define\(\s*['"]{name}['"]\s*,.*\);"#)).expect("fixed pattern");
    let line = format!("define( '{name}', {value} );");
    if re.is_match(text) { return re.replace(text, regex::NoExpand(&line)).into_owned(); }
    let at = ["/* That's all", "/** Absolute path", "require_once"].iter().find_map(|m| text.find(m)).unwrap_or(text.len());
    format!("{}{line}\n{}", &text[..at], &text[at..])
}

/// wp-config.php for this computer: our database server, and the address the browser asked for instead of the one stored in the data.
pub fn wordpress_local(app: &App, dir: &Path, database: Option<&str>, prefix: Option<&str>) -> Result<()> {
    let path = dir.join("wp-config.php");
    let fresh = !path.is_file();
    let mut s = String::from_utf8_lossy(&fs::read(if fresh { dir.join("wp-config-sample.php") } else { path.clone() })?).into_owned();
    if let Some(d) = database {
        let quote = |v: &str| format!("'{}'", v.replace('\\', "\\\\").replace('\'', "\\'"));
        for (k, v) in [("DB_NAME", quote(d)), ("DB_USER", quote("root")), ("DB_PASSWORD", quote(&app.config.db_password)), ("DB_HOST", quote(&format!("127.0.0.1:{}", app.config.ports.mysql)))] { s = wp_define(&s, k, &v); }
    }
    if let Some(p) = prefix.filter(|_| fresh) { s = s.replace("$table_prefix = 'wp_';", &format!("$table_prefix = '{p}';")); }
    let here = "( empty( $_SERVER['HTTPS'] ) || $_SERVER['HTTPS'] === 'off' ? 'http://' : 'https://' ) . ( $_SERVER['HTTP_HOST'] ?? 'localhost' )";
    for k in ["WP_HOME", "WP_SITEURL"] { s = wp_define(&s, k, here); }
    while s.contains("put your unique phrase here") {
        s = s.replacen("put your unique phrase here", &random_token(64)?, 1);
    }
    fs::write(path, s)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_come_from_the_command() {
        let l: List = toml::from_str(DEFAULTS).unwrap();
        let by = |t: &str| l.app.iter().find(|a| a.title == t).unwrap();
        assert_eq!(package(by("Symfony")).as_deref(), Some("symfony/skeleton"));
        assert_eq!((npm_package(by("Vite")).as_deref(), npm_package(by("Next.js")).as_deref(), npm_package(by("Slim"))), (Some("create-vite"), Some("create-next-app"), None));
        let j = serde_json::json!({ "packages": { "a/b": [{ "version": "v2.0.0", "require": { "php": "^8.3", "laravel/framework": "^13.1" } }, { "version": "v1.0.0" }, { "version": "v0.9.0", "require": "__unset" }] } });
        let v: Vec<_> = packagist(&j).iter().map(composer_version).collect();
        assert_eq!(v.iter().map(|v| (v.label.as_str(), v.laravel, v.php.is_some())).collect::<Vec<_>>(), [("2.0.0", Some(13), true), ("1.0.0", Some(13), true), ("0.9.0", None, false)]);
    }

    #[test]
    fn what_composer_refuses_leaves_the_name_free() {
        let dir = std::env::temp_dir().join(format!("snc-refused-{}", std::process::id()));
        let run = |text: &str| { fs::create_dir_all(&dir).unwrap(); let mut c = Command::new("cmd"); c.args(["/c", &format!("echo {text}& exit 2")]); create_project(c, &dir, false, &|_| ()).unwrap_err().to_string() };
        assert!(!run("no network").contains(refused()) && dir.is_dir());
        assert!(run("found x but these were not loaded, because they are affected by security advisories").starts_with(refused()) && !dir.exists());
    }

    #[test]
    fn wordpress_settings_are_replaced_or_added() {
        let s = "<?php\ndefine('DB_NAME', 'old$1');\n  define( \"WP_DEBUG\", false );\n/* That's all, stop editing! */\nrequire_once 'x';\n";
        let n = wp_define(&wp_define(s, "DB_NAME", "'new$1'"), "WP_HOME", "'h'");
        assert!(n.contains("define( 'DB_NAME', 'new$1' );") && !n.contains("old") && n.contains("define( 'WP_HOME', 'h' );\n/* That's all") && n.contains("WP_DEBUG"));
    }

    #[test]
    fn defaults_parse_and_names_are_strict() {
        let l: List = toml::from_str(DEFAULTS).unwrap();
        assert!(l.app.iter().all(|a| ["laravel", "blank", "zip", "command", "git"].contains(&a.kind.as_str())));
        assert!(valid_name("my-shop2"));
        for bad in ["", "My", "a b", "a&calc", "../x", "-a", "a|b", "a%PATH%"] { assert!(!valid_name(bad), "{bad}"); }
        assert_eq!(plain("a\u{1b}[90m.\u{1b}[39mb"), "a.b");
        assert!(!valid_git_url("--upload-pack=calc") && !valid_git_url("ext::sh -c x"));
    }
}
