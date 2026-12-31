//! HTTPS downloads with checksum checks, and safe unpacking.
use crate::{catalog::{Archive, Release}, i18n::t, paths::Paths};
use anyhow::{Context, Result, bail};
use sha2::{Digest, Sha256};
use std::{fs, io::{Read, Write}, path::{Path, PathBuf}, sync::{Arc, atomic::{AtomicBool, AtomicU64, Ordering::Relaxed}}, time::Duration};

#[derive(Default)]
pub struct Progress { pub done: AtomicU64, pub total: AtomicU64, pub cancel: AtomicBool }

/// A stand-in on this computer, for tests. Release builds know only https.
pub fn is_local(url: &str) -> bool { cfg!(debug_assertions) && url.starts_with("http://127.0.0.1:") }

fn agent(url: &str) -> ureq::Agent {
    ureq::Agent::config_builder().https_only(!is_local(url)).user_agent(concat!("Sunucuk/", env!("CARGO_PKG_VERSION")))
        .timeout_connect(Some(Duration::from_secs(20))).build().new_agent()
}

/// The internet was out of reach, as opposed to an answer nobody wanted.
pub fn offline(e: &anyhow::Error) -> bool {
    e.chain().filter_map(|c| c.downcast_ref::<ureq::Error>()).any(|e| matches!(e, ureq::Error::Io(_) | ureq::Error::Timeout(_) | ureq::Error::HostNotFound | ureq::Error::ConnectionFailed))
}

/// An error as the user reads it.
pub fn say(e: &anyhow::Error) -> String {
    if !offline(e) { return format!("{e:#}"); }
    format!("{}\n\n{e:#}", t("İnternete ulaşılamadı. Bağlantınızı kontrol edip yeniden deneyin.", "The internet could not be reached. Check your connection and try again."))
}

pub fn text(url: &str) -> Result<String> {
    let mut r = agent(url).get(url).config().timeout_global(Some(Duration::from_secs(40))).build().call().with_context(|| url.to_string())?;
    Ok(r.body_mut().with_config().limit(40 << 20).lossy_utf8(true).read_to_string()?)
}

pub fn json(url: &str) -> Result<serde_json::Value> {
    Ok(serde_json::from_str(&text(url)?)?)
}

/// Size if the URL exists.
pub fn head(url: &str) -> Option<u64> {
    let r = agent(url).head(url).config().timeout_global(Some(Duration::from_secs(15))).build().call().ok()?;
    Some(r.headers().get("content-length").and_then(|v| v.to_str().ok()?.parse().ok()).unwrap_or(0))
}

pub fn file(url: &str, dest: &Path, sha256: Option<&str>, prog: &Progress) -> Result<()> {
    let r = agent(url).get(url).call().with_context(|| url.to_string())?;
    prog.done.store(0, Relaxed);
    prog.total.store(r.body().content_length().unwrap_or(0), Relaxed);
    let mut body = r.into_body().into_with_config().limit(4 << 30).reader();
    let mut out = fs::File::create(dest)?;
    let (mut hash, mut buf) = (Sha256::new(), vec![0u8; 256 * 1024]);
    loop {
        if prog.cancel.load(Relaxed) {
            bail!("{}", t("İndirme iptal edildi", "Download cancelled"));
        }
        let n = body.read(&mut buf)?;
        if n == 0 { break; }
        out.write_all(&buf[..n])?;
        hash.update(&buf[..n]);
        prog.done.fetch_add(n as u64, Relaxed);
    }
    out.flush()?;
    let total = prog.total.load(Relaxed);
    if total != 0 && total != prog.done.load(Relaxed) {
        bail!("{}", t("İndirme yarım kaldı", "The download is incomplete"));
    }
    let got: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
    if let Some(want) = sha256 && !want.eq_ignore_ascii_case(&got) {
        bail!("{}: {url}", t("SHA-256 uyuşmuyor, dosya kullanılmadı", "SHA-256 mismatch, file not used"));
    }
    Ok(())
}

/// Unpacks into `dest`. `strip` removes a leading folder; `None` removes a single common top folder.
pub fn unzip(zip: &Path, dest: &Path, strip: Option<&str>) -> Result<()> {
    let mut z = zip::ZipArchive::new(std::io::BufReader::new(fs::File::open(zip)?))?;
    let mut names = vec![];
    for i in 0..z.len() {
        let f = z.by_index(i)?;
        // `enclosed_name` rejects absolute paths and `..`.
        names.push((f.enclosed_name().with_context(|| format!("unsafe path in archive, entry {i}"))?, f.is_dir()));
    }
    let prefix: Option<PathBuf> = match strip {
        Some(s) => Some(s.into()),
        None => {
            // Loose files next to the real folder (Apache Lounge ships readmes) do not count.
            let mut tops: Vec<_> = names.iter().filter(|(n, dir)| *dir || n.components().count() > 1)
                .filter_map(|(n, _)| n.components().next()).map(|c| PathBuf::from(c.as_os_str())).collect();
            tops.sort();
            tops.dedup();
            let loose_exe = names.iter().any(|(n, dir)| !dir && n.components().count() == 1
                && n.extension().is_some_and(|e| ["exe", "dll", "php"].iter().any(|x| e.eq_ignore_ascii_case(x))));
            (tops.len() == 1 && !loose_exe).then(|| tops.remove(0))
        }
    };
    for (i, (name, is_dir)) in names.iter().enumerate() {
        let rel = match &prefix {
            Some(p) => match name.strip_prefix(p) { Ok(r) if r.as_os_str().is_empty() => continue, Ok(r) => r, Err(_) => continue },
            None => name.as_path(),
        };
        let to = dest.join(rel);
        if *is_dir {
            fs::create_dir_all(&to)?;
        } else {
            fs::create_dir_all(to.parent().context("no parent")?)?;
            std::io::copy(&mut z.by_index(i)?, &mut fs::File::create(&to)?)?;
        }
    }
    Ok(())
}

/// Moves a finished folder into place; antivirus scanners often hold fresh files for a moment.
pub fn rename_patiently(from: &Path, to: &Path) -> Result<()> {
    for _ in 0..20 {
        if fs::rename(from, to).is_ok() { return Ok(()); }
        std::thread::sleep(Duration::from_millis(250));
    }
    fs::rename(from, to).with_context(|| format!("cannot move into {}", to.display()))
}

fn place(paths: &Paths, kind: &str, name: &str, fill: impl FnOnce(&Path) -> Result<()>) -> Result<PathBuf> {
    let dest = paths.bin().join(kind).join(name);
    if dest.exists() {
        bail!("{name}: {}", t("zaten kurulu", "already installed"));
    }
    let staging = paths.tmp().join(format!("install-{kind}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&staging);
    fs::create_dir_all(&staging)?;
    let done = fill(&staging).and_then(|_| {
        let k = crate::packages::kind(kind).context("unknown package kind")?;
        if !k.exe.iter().any(|e| staging.join(e).is_file()) {
            bail!("{name}: {} ({})", t("beklenen dosya pakette yok", "expected file is not in the package"), k.exe[0]);
        }
        fs::create_dir_all(dest.parent().context("no parent")?)?;
        rename_patiently(&staging, &dest)?;
        let _ = crate::setup::note_package(paths, kind, name, &dest);
        Ok(())
    });
    if done.is_err() {
        let _ = fs::remove_dir_all(&staging);
    }
    done.map(|_| dest)
}

pub fn install(paths: &Paths, r: &Release, prog: &Arc<Progress>) -> Result<PathBuf> {
    let tmp = paths.tmp().join(format!("download-{}-{}.part", r.kind, std::process::id()));
    let res = file(&r.url, &tmp, r.sha256.as_deref(), prog).and_then(|_| place(paths, r.kind, &r.name, |dir| match &r.archive {
        Archive::Zip => unzip(&tmp, dir, None),
        Archive::ZipSub(s) => unzip(&tmp, dir, Some(s)),
        Archive::File(name) => { fs::copy(&tmp, dir.join(name))?; Ok(()) }
    }));
    let _ = fs::remove_file(&tmp);
    let dest = res?;
    if r.kind == "php" {
        // PHP for Windows has no CA bundle of its own; without one https:// calls from PHP fail.
        let _ = ca_bundle(paths);
    }
    Ok(dest)
}

pub fn ca_bundle(paths: &Paths) -> Result<()> {
    let sum = text("https://curl.se/ca/cacert.pem.sha256")?;
    let sum = sum.split_whitespace().next().context("empty checksum")?;
    let tmp = paths.tmp().join("cacert.part");
    file("https://curl.se/ca/cacert.pem", &tmp, Some(sum), &Progress::default())?;
    fs::rename(tmp, paths.ssl().join("cacert.pem"))?;
    Ok(())
}

/// Installs a package the user already has as a .zip.
pub fn import_zip(paths: &Paths, kind: &str, zip: &Path) -> Result<PathBuf> {
    let name = zip.file_stem().context("no file name")?.to_string_lossy().into_owned();
    place(paths, kind, &name, |dir| unzip(zip, dir, None))
}

#[cfg(test)]
mod tests {
    use super::*;
    use zip::write::SimpleFileOptions;

    fn make(path: &Path, files: &[&str]) {
        let mut z = zip::ZipWriter::new(fs::File::create(path).unwrap());
        for f in files {
            z.start_file(*f, SimpleFileOptions::default()).unwrap();
            z.write_all(b"x").unwrap();
        }
        z.finish().unwrap();
    }

    #[test]
    fn unzip_strips_the_top_folder_and_refuses_escapes() {
        let d = std::env::temp_dir().join(format!("sunucuk-zip-{}", std::process::id()));
        fs::create_dir_all(&d).unwrap();
        make(&d.join("a.zip"), &["Apache24/bin/httpd.exe", "ReadMe.txt"]);
        unzip(&d.join("a.zip"), &d.join("a"), None).unwrap();
        assert!(d.join("a/bin/httpd.exe").is_file());
        make(&d.join("b.zip"), &["php.exe", "ext/php_curl.dll"]);
        unzip(&d.join("b.zip"), &d.join("b"), None).unwrap();
        assert!(d.join("b/php.exe").is_file() && d.join("b/ext/php_curl.dll").is_file());
        make(&d.join("c.zip"), &["../evil.txt"]);
        assert!(unzip(&d.join("c.zip"), &d.join("c"), None).is_err());
        assert!(!d.join("evil.txt").exists());
        fs::remove_dir_all(&d).unwrap();
    }
}

#[cfg(test)]
mod live {
    use super::*;

    /// Needs the internet: `cargo test -- --ignored`
    #[test]
    #[ignore]
    fn a_wrong_checksum_is_refused() {
        let to = std::env::temp_dir().join(format!("sunucuk-live-{}", std::process::id()));
        let url = "https://getcomposer.org/versions";
        file(url, &to, None, &Progress::default()).unwrap();
        assert!(fs::metadata(&to).unwrap().len() > 100);
        assert!(file(url, &to, Some(&"0".repeat(64)), &Progress::default()).is_err());
        assert!(file("http://getcomposer.org/versions", &to, None, &Progress::default()).is_err(), "plain http must be refused");
        fs::remove_file(&to).unwrap();
    }
}
