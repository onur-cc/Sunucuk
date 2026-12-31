//! Starts, tracks and stops background programs. State is on disk, so GUI and CLI see the same services.
use crate::{i18n::t, paths::Paths, vcrt, win};
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::{ffi::OsString, fs, os::windows::process::CommandExt, path::PathBuf, process::{Command, Stdio}, time::{Duration, Instant}};

#[derive(Clone, Debug)]
pub enum Stop {
    /// Named events the program may wait on (they differ between versions); `{pid}` is filled in.
    Event(&'static [&'static str]),
    Run(PathBuf, Vec<OsString>, Vec<(String, OsString)>),
}

#[derive(Clone, Debug)]
pub struct Spec {
    pub id: String,
    pub title: String,
    pub exe: PathBuf,
    pub args: Vec<OsString>,
    /// Appended without quoting, for `cmd /C`.
    pub raw_args: Option<String>,
    pub cwd: PathBuf,
    pub env: Vec<(String, OsString)>,
    pub ports: Vec<u16>,
    /// Empty: end the process directly.
    pub stop: Vec<Stop>,
}

#[derive(Serialize, Deserialize)]
struct Record { pid: u32, exe: PathBuf, started: u64 }

fn record_path(paths: &Paths, id: &str) -> PathBuf {
    paths.run().join(format!("{}.json", id.replace(|c: char| !c.is_ascii_alphanumeric() && c != '-' && c != '.', "_")))
}

pub fn log_path(paths: &Paths, id: &str) -> PathBuf {
    paths.logs().join(format!("{}.log", id.replace(|c: char| !c.is_ascii_alphanumeric() && c != '-' && c != '.', "_")))
}

/// Starts a new file once the log is over 5 MB and keeps one old one.
pub fn rotate(log: &std::path::Path) {
    if fs::metadata(log).is_ok_and(|m| m.len() > 5 << 20) { let _ = fs::rename(log, log.with_extension("log.old")); }
}

/// The pid only if it is still the very process we started.
pub fn running(paths: &Paths, id: &str) -> Option<u32> {
    let r: Record = serde_json::from_slice(&fs::read(record_path(paths, id)).ok()?).ok()?;
    (win::process_identity(r.pid)? == (r.exe, r.started)).then_some(r.pid)
}

/// Ended without being stopped: a proper stop removes the record.
pub fn crashed(paths: &Paths, id: &str) -> bool { record_path(paths, id).exists() && running(paths, id).is_none() }

pub fn tail(path: &std::path::Path, lines: usize) -> String { tail_from(path, 0, lines) }

/// The last lines of what was written after the first `start` bytes.
fn tail_from(path: &std::path::Path, start: u64, lines: usize) -> String {
    use std::io::{Read, Seek, SeekFrom};
    let mut buf = vec![];
    if let Ok(mut f) = fs::File::open(path) {
        let len = f.metadata().map_or(0, |m| m.len());
        let _ = f.seek(SeekFrom::Start(len.saturating_sub(64 * 1024).max(start)));
        let _ = f.read_to_end(&mut buf);
    }
    let s = String::from_utf8_lossy(&buf);
    let all: Vec<&str> = s.lines().collect();
    all[all.len().saturating_sub(lines)..].join("\n")
}

pub fn port_conflict(port: u16) -> Option<String> {
    win::port_owner(port).map(win::process_name)
}

pub fn start(paths: &Paths, spec: &Spec) -> Result<u32> {
    if let Some(pid) = running(paths, &spec.id) {
        return Ok(pid);
    }
    for &p in &spec.ports {
        if let Some(owner) = port_conflict(p) {
            bail!("{}: {} {p} {} {owner}. {}", spec.title, t("port", "port"), t("dolu, kullanan:", "is in use by"),
                t("Ayarlar'dan başka port seçin.", "Pick another port in Settings."));
        }
    }
    fs::create_dir_all(paths.run())?;
    let log = log_path(paths, &spec.id);
    rotate(&log);
    let out = fs::OpenOptions::new().create(true).append(true).open(&log)?;
    // An error of an earlier start in the same file is not the reason for this one.
    let before = out.metadata().map_or(0, |m| m.len());
    let mut cmd = Command::new(&spec.exe);
    cmd.args(&spec.args).current_dir(&spec.cwd).envs(spec.env.iter().cloned()).stdin(Stdio::null())
        .stdout(out.try_clone()?).stderr(out).creation_flags(win::NO_WINDOW);
    if let Some(raw) = &spec.raw_args {
        cmd.raw_arg(raw);
    }
    // Windows would show a box of its own for a missing DLL and wait for an answer to it.
    if let Some(vcrt::Lack::Missing(_)) = vcrt::lack(spec) && let Some(why) = vcrt::advice(spec) { bail!("{why}"); }
    let mut child = cmd.spawn().with_context(|| format!("{}: {}", spec.title, spec.exe.display()))?;
    let pid = child.id();
    if let Some((exe, started)) = win::process_identity(pid) {
        fs::write(record_path(paths, &spec.id), serde_json::to_vec(&Record { pid, exe, started })?)?;
    }
    let deadline = Instant::now() + Duration::from_secs(if spec.ports.is_empty() { 1 } else { 45 });
    loop {
        if let Some(code) = child.try_wait()? {
            let _ = fs::remove_file(record_path(paths, &spec.id));
            if let Some(why) = vcrt::advice(spec) { bail!("{why}"); }
            if vcrt::dll_missing(code.code()) { bail!("{} {} ({code})\n{}\n{}", spec.title, t("başlatılamadı", "failed to start"), t("Gereken bir DLL dosyası yok ya da eski. Çoğu zaman Microsoft Visual C++ çalışma zamanı (x64) eksiktir:", "A DLL it needs is missing or too old. Most often this is Microsoft's Visual C++ runtime (x64):"), vcrt::PAGE); }
            bail!("{} {} ({code})\n{}", spec.title, t("başlatılamadı", "failed to start"), tail_from(&log, before, 12));
        }
        if !spec.ports.is_empty() && spec.ports.iter().all(|&p| win::port_owner(p).is_some()) {
            return Ok(pid);
        }
        if Instant::now() > deadline {
            if spec.ports.is_empty() {
                return Ok(pid);
            }
            stop(paths, spec);
            bail!("{}: {}\n{}", spec.title, t("45 saniyede hazır olmadı", "was not ready within 45 seconds"), tail_from(&log, before, 12));
        }
        std::thread::sleep(Duration::from_millis(80));
    }
}

pub fn stop(paths: &Paths, spec: &Spec) -> bool {
    let Some(pid) = running(paths, &spec.id) else { return false };
    // Polite ways first, in order; killing is the last resort because databases would need crash recovery.
    let gone = spec.stop.iter().any(|way| {
        let asked = match way {
            Stop::Event(names) => names.iter().any(|n| win::signal_event(&n.replace("{pid}", &pid.to_string()))),
            Stop::Run(exe, args, env) => Command::new(exe).args(args).envs(env.iter().cloned()).current_dir(&spec.cwd).stdin(Stdio::null())
                .stdout(Stdio::null()).stderr(Stdio::null()).creation_flags(win::NO_WINDOW).status().is_ok_and(|s| s.success()),
        };
        asked && win::wait_exit(pid, 30_000)
    });
    if !gone {
        win::kill_tree(pid);
    }
    let _ = fs::remove_file(record_path(paths, &spec.id));
    true
}
