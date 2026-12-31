//! The log files of one service: which there are, their last lines, and emptying them.
use crate::{app::App, i18n::t, services};
use anyhow::{Result, ensure};
use std::{fs, io::{Read, Seek, SeekFrom}, path::{Path, PathBuf}, time::SystemTime};

#[derive(Clone, Debug, PartialEq)]
pub struct Source {
    pub name: &'static str,
    pub path: PathBuf,
    pub len: u64,
    /// Written by this service alone, not shared with others.
    pub own: bool,
}

/// Size and time of a file, to tell whether it changed.
pub type Stamp = (u64, Option<SystemTime>);

/// The files Sunucuk set up for a service (its own output, or a path in a configuration Sunucuk writes), the most telling first.
pub fn sources(app: &App, id: &str) -> Vec<Source> {
    let dir = app.paths.logs();
    let (errors, requests) = (t("Hatalar", "Errors"), t("İstekler", "Requests"));
    let named: Vec<(&'static str, String, bool)> = match id {
        "nginx" | "apache" => vec![(errors, format!("{id}_error.log"), true), (requests, format!("{id}_access.log"), true)],
        "mysql" | "mariadb" => vec![(errors, format!("{id}_error.log"), true)],
        _ if id.starts_with("php:") => vec![(t("PHP hataları (tüm sürümler)", "PHP errors (all versions)"), "php_errors.log".into(), false)],
        _ => vec![],
    };
    named.into_iter().map(|(n, f, own)| (n, dir.join(f), own)).chain([(t("Program çıktısı", "Program output"), services::log_path(&app.paths, id), true)])
        .filter_map(|(name, path, own)| { let m = fs::symlink_metadata(&path).ok().filter(|m| m.is_file())?; Some(Source { name, path, len: m.len(), own }) }).collect()
}

/// Last `lines` lines, reading no more than `max` bytes from the end. `None` when the file is still as `known`.
pub fn tail(path: &Path, lines: usize, max: u64, known: Option<Stamp>) -> Result<Option<(Stamp, String)>> {
    let mut f = fs::File::open(path)?;
    let m = f.metadata()?;
    let stamp = (m.len(), m.modified().ok());
    if known == Some(stamp) { return Ok(None); }
    let from = m.len().saturating_sub(max);
    f.seek(SeekFrom::Start(from))?;
    let mut buf = vec![];
    f.take(max).read_to_end(&mut buf)?;
    // The first line is most likely cut in half.
    if from > 0 && let Some(i) = buf.iter().position(|b| *b == b'\n') { buf.drain(..=i); }
    let text = plain(&String::from_utf8_lossy(&buf));
    let all: Vec<&str> = text.lines().map(str::trim_end).filter(|l| !l.is_empty()).collect();
    Ok(Some((stamp, all[all.len().saturating_sub(lines)..].join("\n"))))
}

/// Without the colour codes some programs write even into files.
pub fn plain(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        if c != '\u{1b}' { out.push(c); continue; }
        if it.next_if_eq(&'[').is_some() { while let Some(c) = it.next() { if ('@'..='~').contains(&c) { break; } } }
    }
    out
}

/// Empties a file of `sources`; any other path is refused. The program can keep writing to it.
pub fn clear(app: &App, id: &str, path: &Path) -> Result<()> {
    ensure!(sources(app, id).iter().any(|s| s.path == path), "{}: {}", path.display(), t("bu kaydı Sunucuk yazmadı", "Sunucuk did not write this log"));
    fs::OpenOptions::new().write(true).open(path)?.set_len(0)?;
    Ok(())
}

/// Whether a line of Sunucuk's activity ("HH:MM:SS  [php] ✓ PHP 8.4.2 hazır") is about this service.
pub fn about(line: &str, id: &str, title: &str) -> bool {
    let body = line.split_once("  ").map_or(line, |x| x.1);
    // "PHP 8.4.2" must not find "PHP 8.4.29".
    let has = |what: &str| !what.is_empty() && body.match_indices(what).any(|(i, w)| !body[i + w.len()..].starts_with(|c: char| c.is_ascii_digit()));
    has(title) || match id.split_once(':') { Some((_, name)) => has(name), None => body.starts_with(&format!("[{id}]")) || body == format!("↻ {id}") }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tail_reads_only_whole_lines_from_the_end() {
        let p = std::env::temp_dir().join(format!("sunucuk-tail-{}.log", std::process::id()));
        fs::write(&p, "first line\nsecond\n\n\u{1b}[32mthird\u{1b}[0m\r\nfourth\n").unwrap();
        let (stamp, all) = tail(&p, 100, 1 << 20, None).unwrap().unwrap();
        assert_eq!(all, "first line\nsecond\nthird\nfourth");
        assert_eq!(tail(&p, 2, 1 << 20, None).unwrap().unwrap().1, "third\nfourth");
        assert_eq!(tail(&p, 100, 12, None).unwrap().unwrap().1, "fourth");
        assert_eq!(tail(&p, 100, 1 << 20, Some(stamp)).unwrap(), None);
        fs::remove_file(&p).unwrap();
        assert!(tail(&p, 1, 1, None).is_err());
    }

    #[test]
    fn activity_lines_find_their_service() {
        let id = "php:php-8.4.2-nts";
        assert!(about("10:24:19  [php] ✓ PHP 8.4.2 hazır :9100", id, "PHP 8.4.2"));
        assert!(about("10:24:19  [php] php-8.4.2-nts durduruldu", id, "PHP 8.4.2"));
        assert!(about("10:24:19  × PHP 8.4.2: port 9100 dolu", id, "PHP 8.4.2"));
        assert!(!about("10:24:19  [php] ✓ PHP 8.4.29 hazır :9100", id, "PHP 8.4.2"));
        assert!(about("10:24:19  [nginx] durduruldu", "nginx", "Nginx 1.31.11") && about("10:24:19  ↻ nginx", "nginx", "Nginx 1.31.11"));
        assert!(!about("10:24:19  [mysql] durduruldu", "nginx", "Nginx 1.31.11"));
    }

    #[test]
    fn only_a_services_own_files_can_be_cleared() {
        let root = std::env::temp_dir().join(format!("sunucuk-clear-{}", std::process::id()));
        let app = App::open(crate::paths::Paths { root: root.clone() }).unwrap();
        let (own, other) = (app.paths.logs().join("nginx_error.log"), app.paths.logs().join("notes.log"));
        for f in [&own, &other] { fs::write(f, "x\n").unwrap(); }
        assert_eq!(sources(&app, "nginx").iter().map(|s| (s.path.clone(), s.len)).collect::<Vec<_>>(), [(own.clone(), 2)]);
        clear(&app, "nginx", &own).unwrap();
        assert!(clear(&app, "nginx", &other).is_err() && clear(&app, "mysql", &own).is_err());
        assert_eq!((fs::read(&own).unwrap().len(), fs::read(&other).unwrap().len()), (0, 2));
        fs::remove_dir_all(root).unwrap();
    }
}
