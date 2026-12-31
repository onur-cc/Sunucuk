//! Installs Xdebug, phpredis and other PECL builds that match a PHP exactly: version, thread safety and compiler.
use crate::{config::Config, download::{self, Progress, text}, i18n::t, packages::{Package, version_key}, paths::Paths, php, win};
use anyhow::{Context, Result, bail};
use regex::Regex;
use std::{fs, os::windows::process::CommandExt, process::Command};

pub const ADDONS: &[(&str, &str)] = &[("xdebug", "Xdebug"), ("redis", "phpredis"), ("imagick", "Imagick"), ("mongodb", "MongoDB"), ("apcu", "APCu"),
    ("memcached", "Memcached"), ("pcov", "PCOV"), ("pdo_sqlsrv", "PDO SQL Server"), ("sqlsrv", "SQL Server")];

#[derive(Debug, PartialEq)]
pub struct Build { pub minor: String, pub ts: &'static str }

/// Asks PHP itself; folder names do not say whether a build is thread safe.
pub fn build_of(pkg: &Package) -> Result<Build> {
    let o = Command::new(php::exe(pkg)).args(["-n", "-r", "echo PHP_MAJOR_VERSION,'.',PHP_MINOR_VERSION,'|',PHP_ZTS;"]).creation_flags(win::NO_WINDOW).output()?;
    let s = String::from_utf8_lossy(&o.stdout).into_owned();
    let (minor, zts) = s.trim().split_once('|').context("php.exe did not answer")?;
    Ok(Build { minor: minor.into(), ts: if zts == "1" { "ts" } else { "nts" } })
}

pub struct Source { pub version: String, pub url: String, pub sha256: Option<String> }

pub fn find_xdebug(page: &str, b: &Build) -> Option<Source> {
    let re = Regex::new(&format!(r#"SHA256:(?:&nbsp;|\s)*([0-9a-f]{{64}})"\s+href='(/files/php_xdebug-([\d.]+)-{}-{}-v[sc]\d+-x86_64\.dll)'"#, regex::escape(&b.minor), b.ts)).ok()?;
    re.captures_iter(page).map(|c| Source { version: c[3].into(), url: format!("https://xdebug.org{}", &c[2]), sha256: Some(c[1].into()) }).max_by_key(|s| version_key(&s.version))
}

pub fn locate(name: &str, b: &Build) -> Result<Source> {
    let none = || format!("PHP {} {}: {}", b.minor, b.ts, t("bu sürüm için hazır derleme yok", "no ready-made build for this version"));
    if name == "xdebug" {
        return find_xdebug(&text("https://xdebug.org/download")?, b).with_context(none);
    }
    let base = format!("https://downloads.php.net/~windows/pecl/releases/{name}/");
    let mut versions: Vec<String> = Regex::new(r#"href="([\d.]+)/""#)?.captures_iter(&text(&base)?).map(|c| c[1].to_string()).collect();
    versions.sort_by_key(|v| std::cmp::Reverse(version_key(v)));
    for v in versions.into_iter().take(6) {
        let re = Regex::new(&format!(r"php_{name}-{}-{}-{}-v[sc]\d+-x64\.zip", regex::escape(&v), regex::escape(&b.minor), b.ts))?;
        if let Some(m) = re.find(&text(&format!("{base}{v}/"))?) {
            return Ok(Source { url: format!("{base}{v}/{}", m.as_str()), version: v, sha256: None });
        }
    }
    bail!(none())
}

pub fn install(paths: &Paths, cfg: &Config, pkg: &Package, name: &str, prog: &Progress) -> Result<String> {
    let src = locate(name, &build_of(pkg)?)?;
    let dir = php::addon_dir(paths, pkg);
    fs::create_dir_all(&dir)?;
    let tmp = paths.tmp().join(format!("ext-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&tmp)?;
    let dll = format!("php_{name}.dll");
    let done = (|| {
        let got = tmp.join("file");
        download::file(&src.url, &got, src.sha256.as_deref(), prog)?;
        if src.url.ends_with(".zip") { download::unzip(&got, &tmp.join("z"), Some(""))?; } else { fs::create_dir_all(tmp.join("z"))?; fs::rename(&got, tmp.join("z").join(&dll))?; }
        let new = tmp.join("z").join(&dll);
        // Try it before it goes into php.ini: a build that does not load would print warnings on every request.
        let key = if name == "xdebug" { "zend_extension" } else { "extension" };
        let o = Command::new(php::exe(pkg)).env("PATH", php::with_path(&[tmp.join("z")])).args(["-n", "-d", &format!("{key}={}", win::ascii_path(&new).display()), "-r", &format!("echo extension_loaded('{name}') ? 'loaded' : 'no';")])
            .creation_flags(win::NO_WINDOW).output()?;
        let out = String::from_utf8_lossy(&o.stdout).into_owned();
        if !out.ends_with("loaded") { bail!("{dll}: {}\n{}", t("bu PHP ile yüklenemedi", "does not load with this PHP"), out.trim()); }
        // Some bring DLLs of their own, Imagick more than three hundred. They go next to the add-on; one in use that is already there stays.
        for e in fs::read_dir(tmp.join("z"))?.flatten().filter(|e| e.path().extension().is_some_and(|x| x.eq_ignore_ascii_case("dll"))) {
            let to = dir.join(e.file_name());
            if let Err(why) = fs::copy(e.path(), &to) && fs::read(&to).ok() != fs::read(e.path()).ok() { return Err(why).with_context(|| to.display().to_string()); }
        }
        Ok(())
    })();
    let _ = fs::remove_dir_all(&tmp);
    done?;
    let ini = php::ensure_ini(paths, cfg, pkg)?;
    let mut s = php::toggle_extension(&fs::read_to_string(&ini)?, name, &php::extension_value(paths, pkg, name), true);
    if name == "xdebug" {
        // Debugging starts only when the browser or IDE asks for it, so ordinary requests stay quick.
        for (k, v) in [("xdebug.mode", "develop,debug"), ("xdebug.start_with_request", "trigger"), ("xdebug.client_host", "127.0.0.1"), ("xdebug.client_port", "9003")] {
            if php::directive(&s, k).is_none() { s = php::set_directive(&s, k, v); }
        }
    }
    fs::write(&ini, s)?;
    Ok(src.version)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Reads the publishers' listings, downloads nothing. Run with --include-ignored.
    #[test]
    #[ignore]
    fn live_listings_have_builds_for_current_php() {
        for (minor, ts) in [("8.3", "ts"), ("8.4", "nts"), ("8.5", "ts")] {
            for (id, _) in ADDONS {
                let s = locate(id, &Build { minor: minor.into(), ts }).unwrap_or_else(|e| panic!("{id} {minor} {ts}: {e:#}"));
                println!("{id} {minor} {ts}: {} sha256:{}", s.url, s.sha256.is_some());
            }
        }
    }

    #[test]
    fn picks_the_newest_stable_matching_xdebug() {
        let l = |v: &str, ts: &str, h: char| format!("<a title=\"SHA256:&nbsp;{}\" href='/files/php_xdebug-{v}-8.5-{ts}-vs17-x86_64.dll'>", h.to_string().repeat(64));
        let page = [l("3.6.0alpha1", "ts", 'a'), l("3.5.1", "ts", 'b'), l("3.5.3", "ts", 'c'), l("3.5.4", "nts", 'd')].join("\n");
        let s = find_xdebug(&page, &Build { minor: "8.5".into(), ts: "ts" }).unwrap();
        assert_eq!((s.version.as_str(), s.sha256.unwrap()), ("3.5.3", "c".repeat(64)));
        assert!(find_xdebug(&page, &Build { minor: "8.4".into(), ts: "ts" }).is_none());
    }
}
