//! Per-version php.ini files kept in `etc/php/<package>/`, never inside the package.
use crate::{packages::{Package, version_key}, paths::{Paths, fwd, write_if_changed}, config::Config, i18n::t, win};
use anyhow::{Result, bail};
use std::{collections::BTreeMap, os::windows::process::CommandExt, path::PathBuf, process::Command};

pub const DEFAULT_EXTENSIONS: &[&str] =
    &["curl", "exif", "fileinfo", "gd", "intl", "mbstring", "mysqli", "openssl", "pdo_mysql", "pdo_pgsql", "pdo_sqlite", "sodium", "sqlite3", "zip"];
const ZEND: &[&str] = &["opcache", "xdebug"];

pub fn ini_dir(paths: &Paths, pkg: &Package) -> PathBuf {
    paths.etc().join("php").join(&pkg.name)
}
/// The same folder for a command line or PHPRC, which PHP reads in the ANSI code page. A php.ini it cannot find is skipped without a word.
pub fn ini_arg(paths: &Paths, pkg: &Package) -> PathBuf { win::ascii_path(&ini_dir(paths, pkg)) }

/// php.exe as it should be started: it builds PHP_BINARY, which projects start again, from its own path.
pub fn exe(pkg: &Package) -> PathBuf { win::ascii_path(&pkg.dir).join("php.exe") }

/// php.exe that also finds the DLLs an add-on brought along. Windows looks for those on PATH, not next to the add-on.
pub fn command(paths: &Paths, pkg: &Package) -> Command {
    let mut c = Command::new(exe(pkg));
    c.env("PATH", with_path(&[addon_dir(paths, pkg)])).creation_flags(win::NO_WINDOW);
    c
}

/// PATH with these folders first.
pub fn with_path(first: &[PathBuf]) -> std::ffi::OsString {
    let now = std::env::var_os("PATH").unwrap_or_default();
    std::env::join_paths(first.iter().map(|d| win::ascii_path(d)).chain(std::env::split_paths(&now)).filter(|d| !d.to_string_lossy().contains('"'))).unwrap_or(now)
}

pub fn ini_path(paths: &Paths, pkg: &Package) -> PathBuf {
    ini_dir(paths, pkg).join("php.ini")
}

fn key_of(line: &str) -> Option<(&str, &str)> {
    let (k, v) = line.split_once('=')?;
    Some((k.trim(), v.split(';').next().unwrap_or("").trim().trim_matches('"')))
}

/// Sets `key`, reusing its active or commented line so the file keeps its shape.
pub fn set_directive(ini: &str, key: &str, value: &str) -> String {
    let mut lines: Vec<String> = ini.lines().map(String::from).collect();
    let new = format!("{key} = {value}");
    let at = lines.iter().position(|l| key_of(l).is_some_and(|(k, _)| k == key)).or_else(|| {
        lines.iter().position(|l| l.trim().strip_prefix(';').and_then(key_of).is_some_and(|(k, _)| k == key))
    });
    match at {
        Some(i) => lines[i] = new,
        None => {
            let i = lines.iter().position(|l| l.trim() == "[PHP]").map_or(0, |i| i + 1);
            lines.insert(i, new);
        }
    }
    lines.join("\r\n") + "\r\n"
}

/// Comments `key` out, so PHP's own default counts again.
pub fn unset_directive(ini: &str, key: &str) -> String {
    ini.lines().map(|l| if key_of(l).is_some_and(|(k, _)| k == key) { format!(";{}", l.trim()) } else { l.into() }).collect::<Vec<_>>().join("\r\n") + "\r\n"
}

/// Whether PHP understands `v` for this directive. Sizes are "512M", "2G", plain bytes or -1; times are seconds.
pub fn valid_value(key: &str, v: &str) -> bool {
    let number = |s: &str| !s.is_empty() && s.len() < 15 && s.bytes().all(|b| b.is_ascii_digit());
    match key {
        "memory_limit" | "upload_max_filesize" | "post_max_size" => (key == "memory_limit" && v == "-1") || number(v.strip_suffix(['K', 'M', 'G', 'k', 'm', 'g']).unwrap_or(v)),
        "max_execution_time" => number(v),
        "date.timezone" => v.split('/').all(|p| p.starts_with(|c: char| c.is_ascii_alphabetic()) && p.bytes().all(|b| b.is_ascii_alphanumeric() || b"_-+".contains(&b))),
        _ => !v.contains(['\r', '\n', ';', '"']),
    }
}

/// php.net's last day of security fixes for each series. Newer series than the table are supported.
pub fn support_ended(version: &str, today: (i32, u8, u8)) -> bool {
    let k = version_key(version);
    match (k.first().copied().unwrap_or(0), k.get(1).copied().unwrap_or(0)) {
        (0, _) => false,
        (1..=6, _) | (7, 0..=3) => true,
        (7, _) => today > (2022, 11, 28),
        (8, 0) => today > (2023, 11, 26),
        (8, n @ 1..=6) => today > (2024 + n as i32, 12, 31),
        _ => false,
    }
}

/// Messages PHP prints while it starts, one per line.
fn startup_problems(out: &str) -> Vec<String> {
    out.lines().filter_map(|l| l.trim().strip_prefix("Warning: ").or_else(|| l.trim().strip_prefix("Fatal error: ")))
        .map(|l| l.trim_start_matches("PHP Startup: ").trim_end_matches(" in Unknown on line 0").to_string()).collect()
}

fn problems_with(paths: &Paths, pkg: &Package, ini: &str) -> Result<Vec<String>> {
    static TURN: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let file = paths.tmp().join(format!("ini-{}-{}.ini", std::process::id(), TURN.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
    std::fs::create_dir_all(paths.tmp())?;
    std::fs::write(&file, ini)?;
    let o = command(paths, pkg).arg("-c").arg(win::ascii_path(&file))
        .args(["-d", "display_startup_errors=1", "-d", "display_errors=1", "-d", "log_errors=0", "-d", "html_errors=0", "-r", ""]).output();
    let _ = std::fs::remove_file(&file);
    Ok(startup_problems(&String::from_utf8_lossy(&o?.stdout)))
}

/// Writes php.ini after this PHP has started with it once. A line it cannot use would print a warning on every request.
/// Problems the present file has too do not count.
pub fn save_ini(paths: &Paths, pkg: &Package, ini: &str) -> Result<()> {
    let path = ini_path(paths, pkg);
    let mut bad = problems_with(paths, pkg, ini)?;
    if !bad.is_empty() {
        let old = problems_with(paths, pkg, &std::fs::read_to_string(&path).unwrap_or_default())?;
        bad.retain(|b| !old.contains(b));
    }
    if !bad.is_empty() { bail!("{}\n\n{}", t("PHP bu değişikliği kabul etmedi, php.ini olduğu gibi kaldı.", "PHP did not accept this change, php.ini was left as it was."), bad.join("\n")); }
    write_if_changed(&path, ini)?;
    Ok(())
}

/// What `php -i` says about the build: names as PHP prints them.
pub fn build_facts(paths: &Paths, pkg: &Package) -> Result<Vec<(String, String)>> {
    let o = command(paths, pkg).arg("-c").arg(ini_arg(paths, pkg)).arg("-i").output()?;
    let out = String::from_utf8_lossy(&o.stdout).into_owned();
    Ok(["PHP Version", "Build Date", "Compiler", "Architecture", "Thread Safety", "Loaded Configuration File"].iter()
        .filter_map(|k| out.lines().find_map(|l| l.split_once(" => ").filter(|x| x.0 == *k)).map(|x| (k.to_string(), x.1.trim().to_string()))).collect())
}

/// The full phpinfo() page of this PHP with its php.ini, as a file.
pub fn info_page(paths: &Paths, pkg: &Package) -> Result<PathBuf> {
    let o = Command::new(win::ascii_path(&pkg.exe)).env("PATH", with_path(&[addon_dir(paths, pkg)])).arg("-c").arg(ini_arg(paths, pkg)).arg("-i").creation_flags(win::NO_WINDOW).output()?;
    let out = String::from_utf8_lossy(&o.stdout).into_owned();
    let Some(at) = out.find("<!DOCTYPE") else { bail!("phpinfo: {}", out.lines().next().unwrap_or("-")) };
    let file = paths.tmp().join(format!("phpinfo-{}.html", pkg.version()));
    std::fs::write(&file, &out[at..])?;
    Ok(file)
}

/// Value of an active directive.
pub fn directive(ini: &str, key: &str) -> Option<String> {
    ini.lines().filter(|l| !l.trim_start().starts_with(';')).filter_map(key_of).find(|(k, _)| *k == key).map(|(_, v)| v.to_string())
}

fn ext_name(v: &str) -> String {
    let f = v.rsplit(['/', '\\']).next().unwrap_or(v);
    f.trim_start_matches("php_").trim_end_matches(".dll").to_string()
}

pub fn enabled_extensions(ini: &str) -> Vec<String> {
    ini.lines().filter_map(key_of).filter(|(k, _)| *k == "extension" || *k == "zend_extension")
        .map(|(_, v)| ext_name(v)).collect()
}

/// `value` is what a new line gets: the bare name, or a full path for add-ons kept outside the package.
pub fn toggle_extension(ini: &str, name: &str, value: &str, on: bool) -> String {
    let key = if ZEND.contains(&name) { "zend_extension" } else { "extension" };
    let is_it = |l: &str| key_of(l).is_some_and(|(k, v)| k == key && ext_name(v) == name);
    let mut lines: Vec<String> = ini.lines().map(String::from).collect();
    if on {
        if !lines.iter().any(|l| is_it(l)) {
            let line = format!("{key}={value}");
            match lines.iter().position(|l| l.trim().strip_prefix(';').is_some_and(is_it)) {
                Some(i) => lines[i] = line,
                None => lines.push(line),
            }
        }
    } else {
        for l in lines.iter_mut().filter(|l| is_it(l)) {
            *l = format!(";{}", l.trim());
        }
    }
    lines.join("\r\n") + "\r\n"
}

/// Add-ons Sunucuk installed for this PHP. The package folder itself may be linked and read-only.
pub fn addon_dir(paths: &Paths, pkg: &Package) -> PathBuf {
    paths.etc().join("php").join("ext").join(&pkg.name)
}

pub fn extension_value(paths: &Paths, pkg: &Package, name: &str) -> String {
    let own = addon_dir(paths, pkg).join(format!("php_{name}.dll"));
    if own.is_file() { format!("\"{}\"", fwd(&win::ascii_path(&own))) } else { name.into() }
}

/// Extensions available as DLLs: shipped with this PHP or installed as add-ons.
pub fn available_extensions(paths: &Paths, pkg: &Package) -> Vec<String> {
    let mut v: Vec<String> = [pkg.dir.join("ext"), addon_dir(paths, pkg)].iter().flat_map(std::fs::read_dir).flatten().flatten()
        .map(|e| e.file_name().to_string_lossy().to_lowercase())
        .filter(|n| n.starts_with("php_") && n.ends_with(".dll")).map(|n| ext_name(&n)).collect();
    v.sort();
    v.dedup();
    v
}

/// Creates php.ini on first use; afterwards only refreshes the paths and ports Sunucuk owns.
pub fn ensure_ini(paths: &Paths, cfg: &Config, pkg: &Package) -> Result<PathBuf> {
    let path = ini_path(paths, pkg);
    let mut ini = match std::fs::read_to_string(&path) {
        Ok(s) => s,
        Err(_) => {
            let base = std::fs::read(pkg.dir.join("php.ini-development")).unwrap_or_else(|_| b"[PHP]\r\n".to_vec());
            let mut s = String::from_utf8_lossy(&base).into_owned();
            for (k, v) in [
                ("memory_limit", "512M"), ("upload_max_filesize", "512M"), ("post_max_size", "512M"),
                ("max_execution_time", "300"), ("max_input_vars", "5000"), ("cgi.force_redirect", "0"),
                ("cgi.fix_pathinfo", "1"), ("SMTP", "127.0.0.1"),
            ] {
                s = set_directive(&s, k, v);
            }
            let have = available_extensions(paths, pkg);
            for e in cfg.php_extensions.iter().filter(|e| have.contains(e)) {
                s = toggle_extension(&s, e, e, true);
            }
            s
        }
    };
    // PHP loads its DLLs with names in the ANSI code page.
    let quoted = |p: PathBuf| format!("\"{}\"", fwd(&win::ascii_path(&p)));
    ini = set_directive(&ini, "extension_dir", &quoted(pkg.dir.join("ext")));
    ini = set_directive(&ini, "error_log", &quoted(paths.logs().join("php_errors.log")));
    ini = set_directive(&ini, "smtp_port", &cfg.ports.mail_smtp.to_string());
    ini = set_directive(&ini, "sys_temp_dir", &quoted(paths.tmp()));
    ini = set_directive(&ini, "session.save_path", &quoted(paths.tmp()));
    // Keep add-on paths right when the whole folder was moved.
    for e in std::fs::read_dir(addon_dir(paths, pkg)).into_iter().flatten().flatten() {
        let name = ext_name(&e.file_name().to_string_lossy().to_lowercase());
        if enabled_extensions(&ini).contains(&name) {
            ini = toggle_extension(&ini, &name, &name, false);
            ini = ini.lines().filter(|l| !l.trim().strip_prefix(';').and_then(key_of).is_some_and(|(k, v)| k.ends_with("extension") && ext_name(v) == name && v.contains('/'))).collect::<Vec<_>>().join("\r\n") + "\r\n";
            let key = if ZEND.contains(&name.as_str()) { "zend_extension" } else { "extension" };
            ini += &format!("{key}={}\r\n", extension_value(paths, pkg, &name));
        }
    }
    let ca = paths.ssl().join("cacert.pem");
    if ca.is_file() {
        ini = set_directive(&ini, "curl.cainfo", &quoted(ca.clone()));
        ini = set_directive(&ini, "openssl.cafile", &quoted(ca));
    }
    write_if_changed(&path, &ini)?;
    Ok(path)
}

/// Every PHP has its own FastCGI port, so sites can use different versions side by side. The place a version gets is
/// kept for good: were it counted anew, adding 8.4 would move a running 8.5 and its sites would reach the wrong PHP.
pub fn assign_ports(paths: &Paths, pkgs: &[Package]) -> BTreeMap<String, u16> {
    let file = paths.etc().join("php-ports.json");
    let mut m: BTreeMap<String, u16> = std::fs::read(&file).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    let mut all: Vec<&str> = pkgs.iter().filter(|p| p.kind == "php").map(|p| p.name.as_str()).collect();
    all.sort_by_key(|n| (version_key(n), *n));
    for n in all {
        if !m.contains_key(n) {
            let free = (0..).find(|i| !m.values().any(|v| v == i)).unwrap_or(0);
            m.insert(n.into(), free);
        }
    }
    if let Ok(s) = serde_json::to_string_pretty(&m) { let _ = crate::paths::write_if_changed(&file, &s); }
    m
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_version_never_moves_the_port_of_another() {
        let paths = Paths { root: std::env::temp_dir().join(format!("sunucuk-ports-{}", std::process::id())) };
        let pkg = |n: &str| Package { kind: "php", name: n.into(), dir: Default::default(), exe: Default::default(), external: false };
        let before = assign_ports(&paths, &[pkg("php-8.3.1"), pkg("php-8.5.1")]);
        let after = assign_ports(&paths, &[pkg("php-8.3.1"), pkg("php-8.4.1"), pkg("php-8.5.1")]);
        assert!(before.iter().all(|(k, v)| after[k] == *v));
        assert_eq!(after.values().collect::<std::collections::BTreeSet<_>>().len(), 3);
        // Removed and installed again: same place.
        assert_eq!(assign_ports(&paths, &[pkg("php-8.4.1")])["php-8.4.1"], after["php-8.4.1"]);
        std::fs::remove_dir_all(&paths.root).unwrap();
    }

    #[test]
    fn values_are_checked_before_php_sees_them() {
        for (k, v) in [("memory_limit", "512M"), ("memory_limit", "-1"), ("post_max_size", "2g"), ("upload_max_filesize", "1048576"), ("max_execution_time", "0"), ("date.timezone", "Europe/Istanbul"), ("date.timezone", "America/Argentina/Buenos_Aires"), ("date.timezone", "UTC"), ("date.timezone", "Etc/GMT+3")] {
            assert!(valid_value(k, v), "{k} {v}");
        }
        for (k, v) in [("memory_limit", "512 MB"), ("memory_limit", "M"), ("post_max_size", "-1"), ("max_execution_time", "30s"), ("date.timezone", "Europe/"), ("date.timezone", "a;b"), ("display_errors", "On\nx=1")] {
            assert!(!valid_value(k, v), "{k} {v}");
        }
    }

    #[test]
    fn series_age_out_on_the_day_php_net_gives() {
        assert!(support_ended("7.4.33", (2026, 1, 1)) && support_ended("5.6.40", (2020, 1, 1)));
        assert!(!support_ended("8.1.30", (2025, 12, 31)) && support_ended("8.1.30", (2026, 1, 1)));
        assert!(!support_ended("8.2.30", (2026, 12, 24)) && !support_ended("8.6.1", (2030, 1, 1)) && !support_ended("php", (2030, 1, 1)));
    }

    #[test]
    fn startup_warnings_are_picked_out() {
        let out = "MIB search path: c:/usr\r\n\r\nWarning: PHP Startup: Unable to load dynamic library 'oci8' (tried: x) in Unknown on line 0\r\nWarning: Invalid \"memory_limit\" setting. in Unknown on line 0\r\n";
        assert_eq!(startup_problems(out), ["Unable to load dynamic library 'oci8' (tried: x)", "Invalid \"memory_limit\" setting."]);
        assert!(startup_problems("").is_empty());
    }

    #[test]
    fn directives_and_extensions_edit_in_place() {
        let ini = "[PHP]\r\n;memory_limit = 1\r\nmemory_limit = 128M\r\n;extension=curl\r\n;extension=pdo_mysql\r\nextension=gd ; image\r\n";
        let s = set_directive(ini, "memory_limit", "512M");
        assert!(s.contains("memory_limit = 512M") && s.contains(";memory_limit = 1") && !s.contains("128M"));
        let s = toggle_extension(&s, "curl", "curl", true);
        assert_eq!(enabled_extensions(&s), ["curl", "gd"]);
        let s = toggle_extension(&toggle_extension(&s, "gd", "gd", false), "xdebug", "\"C:/x y/php_xdebug.dll\"", true);
        assert_eq!(enabled_extensions(&s), ["curl", "xdebug"]);
        assert!(s.contains("zend_extension=\"C:/x y/php_xdebug.dll\""));
        assert_eq!(toggle_extension(&s, "curl", "curl", true), s);
        let s = unset_directive(&s, "memory_limit");
        assert_eq!(directive(&s, "memory_limit"), None);
        assert_eq!(directive(&set_directive(&s, "memory_limit", "1G"), "memory_limit").as_deref(), Some("1G"));
    }
}
