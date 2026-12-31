//! Step debugging without reading a manual: installs Xdebug for the project's PHP, turns it on and tells the editor to listen.
use crate::{app::App, download::Progress, env, i18n::t, laravel::Log, packages::Package, paths::write_if_changed, php, phpext, quickapp, sites::Site, webconf, win};
use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use std::{fs, os::windows::process::CommandExt, path::PathBuf, process::Command};

pub const EXTENSION: &str = "xdebug.php-debug";

#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    pub php: String,
    pub installed: bool,
    /// Loaded and allowed to debug.
    pub on: bool,
    pub port: u16,
    /// .vscode/launch.json listens on this port.
    pub launch: bool,
    /// VS Code or Cursor, and whether it has the PHP Debug extension.
    pub code: Option<(&'static str, bool)>,
    pub storm: bool,
}

fn port(ini: &str) -> u16 { php::directive(ini, "xdebug.client_port").and_then(|p| p.trim_matches('"').parse().ok()).unwrap_or(9003) }

fn has(ini: &str) -> bool { php::enabled_extensions(ini).iter().any(|e| e == "xdebug") }

fn debugs(ini: &str) -> bool {
    has(ini) && php::directive(ini, "xdebug.mode").is_some_and(|m| m.trim_matches('"').split(',').any(|x| x.trim() == "debug")) && php::directive(ini, "xdebug.start_with_request").is_none_or(|v| !v.trim_matches('"').eq_ignore_ascii_case("no"))
}

fn launch_file(site: &Site) -> PathBuf { site.dir.join(".vscode").join("launch.json") }

/// An editor that reads .vscode: its name, its command and whether the extension is there.
fn code() -> Option<(&'static str, PathBuf, bool)> {
    let home = std::env::var_os("USERPROFILE").map(PathBuf::from).unwrap_or_default();
    env::editors().into_iter().filter_map(|(n, exe)| {
        let dir = match n { "VS Code" => ".vscode", "Cursor" => ".cursor", _ => return None };
        let there = fs::read_dir(home.join(dir).join("extensions")).into_iter().flatten().flatten().any(|e| e.file_name().to_string_lossy().to_lowercase().starts_with(&format!("{EXTENSION}-")));
        Some((n, exe, there))
    }).max_by_key(|c| c.2)
}

fn package<'a>(app: &'a App, site: &Site) -> Result<&'a Package> { webconf::site_php(app, Some(site)).context(t("PHP kurulu değil", "PHP is not installed")) }

pub fn state(app: &App, site: &Site) -> Result<State> {
    let pkg = package(app, site)?;
    let ini = fs::read_to_string(php::ini_path(&app.paths, pkg)).unwrap_or_default();
    let port = port(&ini);
    Ok(State {
        php: pkg.version(), installed: php::available_extensions(&app.paths, pkg).iter().any(|e| e == "xdebug"), on: debugs(&ini), port,
        launch: fs::read_to_string(launch_file(site)).ok().and_then(|s| plain(&s)).is_some_and(|v| listens(&v, port)),
        code: code().map(|c| (c.0, c.2)), storm: env::editors().iter().any(|e| e.0 == "PhpStorm"),
    })
}

/// Address that starts debugging for this browser: Xdebug answers with a cookie, so the pages after it are debugged too.
pub fn debug_url(site_url: &str) -> String { format!("{site_url}?XDEBUG_SESSION_START=sunucuk") }

/// Removes that cookie.
pub fn stop_url(site_url: &str) -> String { format!("{site_url}?XDEBUG_SESSION_STOP=1") }

/// php.ini with Xdebug loaded and waiting to be asked. Own settings stay unless they rule debugging out.
fn turned_on(ini: &str, value: &str) -> String {
    let mut s = php::toggle_extension(ini, "xdebug", value, true);
    let get = |s: &str, k: &str| php::directive(s, k).map(|v| v.trim_matches('"').to_string());
    match get(&s, "xdebug.mode") {
        Some(m) if m.split(',').any(|x| x.trim() == "debug") => {}
        Some(m) if !m.is_empty() && m != "off" => s = php::set_directive(&s, "xdebug.mode", &format!("{m},debug")),
        _ => s = php::set_directive(&s, "xdebug.mode", "develop,debug"),
    }
    if get(&s, "xdebug.start_with_request").is_none_or(|v| v.eq_ignore_ascii_case("no")) { s = php::set_directive(&s, "xdebug.start_with_request", "trigger"); }
    for (k, v) in [("xdebug.client_host", "127.0.0.1"), ("xdebug.client_port", "9003")] { if get(&s, k).is_none() { s = php::set_directive(&s, k, v); } }
    s
}

fn restart(app: &App, pkg: &Package) -> Result<()> {
    let id = format!("php:{}", pkg.name);
    if app.stop(&id) { app.start(&id)?; }
    Ok(())
}

pub fn set_on(app: &App, site: &Site, on: bool) -> Result<()> {
    let pkg = package(app, site)?;
    let ini = fs::read_to_string(php::ensure_ini(&app.paths, &app.config, pkg)?)?;
    let value = php::extension_value(&app.paths, pkg, "xdebug");
    php::save_ini(&app.paths, pkg, &if on { turned_on(&ini, &value) } else { php::toggle_extension(&ini, "xdebug", &value, false) })?;
    restart(app, pkg)
}

/// All of it: Xdebug itself (downloaded when missing), php.ini and the editor's launch.json.
pub fn setup(app: &App, site: &Site, prog: &Progress, log: Log) -> Result<()> {
    let pkg = package(app, site)?;
    if !php::available_extensions(&app.paths, pkg).iter().any(|e| e == "xdebug") {
        log(format!("↓ Xdebug · PHP {}", pkg.version()));
        log(format!("✓ Xdebug {}", phpext::install(&app.paths, &app.config, pkg, "xdebug", prog)?));
    }
    set_on(app, site, true)?;
    log(format!("✓ php.ini · PHP {}", pkg.version()));
    let port = port(&fs::read_to_string(php::ini_path(&app.paths, pkg))?);
    if code().is_some() || site.dir.join(".vscode").is_dir() {
        if write_launch(site, port)? { log("✓ .vscode/launch.json".into()); }
    }
    Ok(())
}

/// Adds the PHP Debug extension to VS Code or Cursor through the editor's own command.
pub fn install_extension(log: Log) -> Result<()> {
    let (_, exe, _) = code().context("VS Code")?;
    let mut c = Command::new(exe);
    c.args(["--install-extension", EXTENSION]).creation_flags(win::NO_WINDOW);
    quickapp::stream(c, log)
}

fn write_launch(site: &Site, port: u16) -> Result<bool> {
    let f = launch_file(site);
    let old = match fs::read_to_string(&f) { Ok(s) => Some(s), Err(e) if e.kind() == std::io::ErrorKind::NotFound => None, Err(e) => return Err(e).with_context(|| f.display().to_string()) };
    match with_listener(old.as_deref(), port).with_context(|| f.display().to_string())? { Some(new) => write_if_changed(&f, &new), None => Ok(false) }
}

// ---- launch.json: JSON with comments ------------------------------------------------------

fn listens(v: &Value, port: u16) -> bool {
    v["configurations"].as_array().into_iter().flatten().any(|c| c["type"] == "php" && c["request"] == "launch" && c["port"].as_u64().unwrap_or(9003) == port as u64)
}

/// Comments and commas before a closing bracket blanked out, everything else at the same byte.
fn blank(text: &str) -> String {
    let mut b = text.as_bytes().to_vec();
    let (mut i, mut comma) = (0, None);
    while i < b.len() {
        match b[i] {
            b'"' => { i += 1; while i < b.len() && b[i] != b'"' { i += if b[i] == b'\\' { 2 } else { 1 }; } comma = None; }
            b'/' if b.get(i + 1) == Some(&b'/') => { while i < b.len() && b[i] != b'\n' { b[i] = b' '; i += 1; } continue; }
            b'/' if b.get(i + 1) == Some(&b'*') => {
                let end = text[i + 2..].find("*/").map_or(b.len(), |e| i + 4 + e);
                for x in &mut b[i..end] { if *x != b'\n' { *x = b' '; } }
                i = end;
                continue;
            }
            b',' => comma = Some(i),
            b']' | b'}' => if let Some(c) = comma.take() { b[c] = b' '; },
            c if c.is_ascii_whitespace() => {}
            _ => comma = None,
        }
        i += 1;
    }
    String::from_utf8(b).unwrap_or_default()
}

fn plain(text: &str) -> Option<Value> { serde_json::from_str(blank(text.trim_start_matches('\u{feff}')).trim()).ok() }

/// Byte after the "[" of the outer "configurations".
fn list_start(blanked: &str) -> Option<usize> {
    let b = blanked.as_bytes();
    let (mut i, mut depth) = (0, 0);
    while i < b.len() {
        match b[i] {
            b'"' => {
                let from = i + 1;
                i += 1;
                while i < b.len() && b[i] != b'"' { i += if b[i] == b'\\' { 2 } else { 1 }; }
                if depth == 1 && blanked.get(from..i) == Some("configurations") {
                    let rest = blanked[i + 1..].trim_start().strip_prefix(':')?.trim_start();
                    return rest.starts_with('[').then(|| blanked.len() - rest.len() + 1);
                }
            }
            b'{' | b'[' => depth += 1,
            b'}' | b']' => depth -= 1,
            _ => {}
        }
        i += 1;
    }
    None
}

/// launch.json that also listens for Xdebug; None when it does already. Other entries and comments stay as they are.
fn with_listener(old: Option<&str>, port: u16) -> Result<Option<String>> {
    let entry = json!({ "name": "Xdebug (Sunucuk)", "type": "php", "request": "launch", "port": port });
    let lines = format!("{{\n            \"name\": \"Xdebug (Sunucuk)\",\n            \"type\": \"php\",\n            \"request\": \"launch\",\n            \"port\": {port}\n        }}");
    let Some(old) = old.filter(|s| !s.trim().is_empty()) else {
        return Ok(Some(format!("{{\n    \"version\": \"0.2.0\",\n    \"configurations\": [\n        {lines}\n    ]\n}}\n")));
    };
    let help = || format!("{}\n\n{lines}", t("Bu dosyayı bozmadan değiştiremedim. Şu parçayı \"configurations\" içine siz ekleyin:", "This file could not be changed safely. Add this to \"configurations\" yourself:"));
    let Some(mut before) = plain(old) else { bail!("{}", help()) };
    if listens(&before, port) { return Ok(None); }
    let blanked = blank(old);
    let new = match list_start(&blanked) {
        Some(at) => {
            let comma = if blanked[at..].trim_start().starts_with(']') { "" } else { "," };
            format!("{}\n        {lines}{comma}{}", &old[..at], &old[at..])
        }
        None if before.as_object().is_some_and(|o| !o.contains_key("configurations")) => {
            let at = blanked.find('{').context("{")? + 1;
            format!("{}\n    \"configurations\": [\n        {lines}\n    ]{}{}", &old[..at], if before.as_object().is_some_and(|o| o.is_empty()) { "\n" } else { "," }, &old[at..])
        }
        None => bail!("{}", help()),
    };
    // Read back: exactly one entry more, nothing else different.
    let after = plain(&new);
    if before.get("configurations").is_none() { before["configurations"] = json!([]); }
    if let Some(l) = before["configurations"].as_array_mut() { l.insert(0, entry); }
    if after.as_ref() != Some(&before) { bail!("{}", help()); }
    Ok(Some(new))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adds_a_listener_and_keeps_the_rest_of_launch_json() {
        let new = with_listener(None, 9003).unwrap().unwrap();
        assert!(listens(&plain(&new).unwrap(), 9003));
        assert_eq!(with_listener(Some(&new), 9003).unwrap(), None);
        assert!(with_listener(Some(&new), 9010).unwrap().unwrap().contains("9010"));

        let old = "{\r\n  // \"configurations\": [ ünlü not\r\n  \"version\": \"0.2.0\", /* a ] */\r\n  \"compounds\": [{\"configurations\": [\"x\"]}],\r\n  \"configurations\": [\r\n    { \"name\": \"Jest // [\", \"type\": \"node\", \"request\": \"launch\", }, // son\r\n  ],\r\n}\r\n";
        let new = with_listener(Some(old), 9003).unwrap().unwrap();
        assert!(new.contains("ünlü not") && new.contains("// son") && new.contains("Jest // ["));
        let v = plain(&new).unwrap();
        assert_eq!((v["configurations"].as_array().unwrap().len(), v["compounds"][0]["configurations"][0].as_str()), (2, Some("x")));
        assert_eq!(new.len() - old.len(), new.replace("\r\n", "\n").len() - old.replace("\r\n", "\n").len());

        for (old, n) in [("{}", 1), ("{ \"version\": \"0.2.0\" }", 1), ("{\"configurations\":[]}", 1), ("\u{feff}{\"configurations\":[/* boş */]}", 1), ("  ", 1)] {
            assert_eq!(plain(&with_listener(Some(old), 9003).unwrap().unwrap()).unwrap()["configurations"].as_array().unwrap().len(), n, "{old}");
        }
        for bad in ["{ \"configurations\": 5 }", "{ broken", "[]"] { assert!(with_listener(Some(bad), 9003).is_err(), "{bad}"); }
    }

    #[test]
    fn php_ini_is_only_changed_where_it_stops_debugging() {
        let on = |s: &str| turned_on(s, "\"C:/x/php_xdebug.dll\"");
        let s = on("[PHP]\r\n;zend_extension=xdebug\r\n");
        assert!(debugs(&s) && port(&s) == 9003);
        let s = on("zend_extension=xdebug\r\nxdebug.mode = coverage\r\nxdebug.start_with_request = yes\r\nxdebug.client_port = 9010\r\n");
        assert_eq!((php::directive(&s, "xdebug.mode").as_deref(), php::directive(&s, "xdebug.start_with_request").as_deref(), port(&s)), (Some("coverage,debug"), Some("yes"), 9010));
        assert!(!debugs("zend_extension=xdebug\r\nxdebug.mode=off\r\n") && debugs(&on("zend_extension=xdebug\r\nxdebug.mode=off\r\n")));
        assert!(!debugs(";zend_extension=xdebug\r\nxdebug.mode=debug\r\n"));
    }

    #[test]
    fn addresses_start_and_stop_a_session() {
        assert_eq!(debug_url("https://a.test/"), "https://a.test/?XDEBUG_SESSION_START=sunucuk");
        assert_eq!(stop_url("https://a.test/"), "https://a.test/?XDEBUG_SESSION_STOP=1");
    }

    #[test]
    fn a_broken_comment_does_not_panic() {
        for s in ["{ /* ş", "{ \"a", "{ \"a\\", "//ş", "/*/", "/"] { assert_eq!(plain(s), None); assert!(with_listener(Some(s), 1).is_err()); }
        assert!(launch_file(&Site { name: "a".into(), dir: "C:/a".into(), root: Default::default(), host: String::new(), aliases: vec![], framework: "PHP", php: None, proxy: None, enabled: true, ssl: false }).ends_with(".vscode/launch.json"));
    }
}
