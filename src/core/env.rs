//! Tool PATH, terminal, command shims, user PATH and start-with-Windows.
use crate::{app::App, packages, paths::{Paths, write_if_changed}, php, places, win};
use anyhow::Result;
use std::{ffi::OsString, os::windows::process::CommandExt, path::PathBuf, process::Command};
use winreg::{RegKey, enums::*};

/// Folders of the selected versions, in PATH order.
pub fn tool_dirs(app: &App) -> Vec<PathBuf> {
    let mut v = vec![app.paths.shims()];
    for (kind, sub) in [("php", ""), ("nodejs", ""), ("bun", ""), ("deno", ""), ("symfony", ""), ("python", ""), ("python", "Scripts"), ("git", "cmd"), ("mysql", "bin"),
        ("mariadb", "bin"), ("postgresql", "bin"), ("mongodb", "bin"), ("redis", ""), ("apache", "bin"), ("nginx", ""), ("ngrok", ""), ("cloudflared", "")] {
        if let Some(p) = packages::active(&app.packages, &app.config, kind) {
            v.push(if sub.is_empty() { p.dir.clone() } else { p.dir.join(sub) });
        }
    }
    v
}

pub fn vars(app: &App) -> Vec<(String, OsString)> {
    vars_for(app, packages::active(&app.packages, &app.config, "php"))
}

/// Same, with a specific PHP first on PATH.
pub fn vars_for(app: &App, php: Option<&packages::Package>) -> Vec<(String, OsString)> {
    // The add-on folder too: Windows looks for the DLLs an add-on brought along on PATH.
    let mut dirs: Vec<PathBuf> = php.map(|p| [p.dir.clone(), php::addon_dir(&app.paths, p)]).into_iter().flatten().chain(tool_dirs(app)).collect();
    for d in &mut dirs { *d = win::ascii_path(d); }
    dirs.extend(std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()));
    let mut v = vec![("PATH".to_string(), std::env::join_paths(dirs.iter().filter(|d| !d.to_string_lossy().contains('"'))).unwrap_or_default())];
    if let Some(p) = php {
        v.push(("PHPRC".into(), php::ini_arg(&app.paths, p).into()));
    }
    v
}

pub fn on_path(exe: &str) -> bool {
    std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()).any(|d| d.join(exe).is_file())
}

/// Code editors found on this computer.
pub fn editors() -> Vec<(&'static str, PathBuf)> {
    let var = |v: &str| std::env::var_os(v).map(PathBuf::from).unwrap_or_default();
    let (local, pf) = (var("LOCALAPPDATA"), var("ProgramFiles"));
    let mut storm: Vec<PathBuf> = std::fs::read_dir(pf.join("JetBrains")).into_iter().flatten().flatten().map(|e| e.path().join("bin").join("phpstorm64.exe")).collect();
    storm.push(local.join("JetBrains").join("Toolbox").join("scripts").join("PhpStorm.cmd"));
    storm.push(local.join("Programs").join("PhpStorm").join("bin").join("phpstorm64.exe"));
    let path = |f: &str| std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()).map(|d| d.join(f)).collect::<Vec<_>>();
    [
        ("PhpStorm", storm),
        ("VS Code", [vec![local.join("Programs").join("Microsoft VS Code").join("bin").join("code.cmd"), pf.join("Microsoft VS Code").join("bin").join("code.cmd")], path("code.cmd")].concat()),
        ("Cursor", [vec![local.join("Programs").join("cursor").join("resources").join("app").join("bin").join("cursor.cmd")], path("cursor.cmd")].concat()),
    ].into_iter().filter_map(|(n, c)| c.into_iter().find(|p| p.is_file()).map(|p| (n, p))).collect()
}

pub fn open_editor(exe: &std::path::Path, dir: &std::path::Path) -> Result<()> {
    // Rust quotes arguments for .cmd files safely and refuses ones it cannot.
    Command::new(exe).arg(dir).creation_flags(win::NO_WINDOW).spawn()?;
    Ok(())
}

pub fn find_tool(app: &App, kind: &str, rel: &str) -> Option<PathBuf> {
    packages::active(&app.packages, &app.config, kind).map(|p| p.dir.join(rel)).filter(|p| p.is_file())
}

/// `cmd /C <line>` with the tool PATH.
pub fn shell(app: &App, line: &str) -> Command {
    let mut c = Command::new(comspec());
    c.raw_arg(format!("/D /S /C \"{line}\"")).envs(vars(app));
    c
}

pub fn comspec() -> PathBuf {
    std::env::var_os("ComSpec").map_or_else(|| r"C:\Windows\System32\cmd.exe".into(), PathBuf::from)
}

pub fn open_terminal(app: &App, dir: &std::path::Path, run: &str) -> Result<()> {
    write_shims(app)?;
    let site = crate::laravel::site_at(app, dir);
    let php = crate::webconf::site_php(app, site);
    let mut c = Command::new(comspec());
    let then = if run.is_empty() { String::new() } else { format!(" & {run}") };
    c.raw_arg(format!("/K title Sunucuk{then}")).current_dir(dir).envs(vars_for(app, php)).envs(crate::watch::cli_env(app, site)).creation_flags(win::NEW_CONSOLE);
    c.spawn()?;
    Ok(())
}

/// A program as a .cmd file should name it. cmd reads such a file in the console's code page, so letters like "ğ" must not be in it.
fn in_cmd(paths: &Paths, exe: &std::path::Path) -> String {
    match exe.strip_prefix(&paths.root) {
        Ok(r) if !exe.to_string_lossy().is_ascii() => format!(r"%~dp0..\..\{}", r.display()),
        _ => exe.display().to_string(),
    }
}

/// Small .cmd files that always call the selected versions, so PATH needs one entry that never changes.
pub fn write_shims(app: &App) -> Result<()> {
    let dir = app.paths.shims();
    std::fs::create_dir_all(&dir)?;
    let act = |k| packages::active(&app.packages, &app.config, k);
    let mut want: Vec<(String, String)> = vec![];
    let snc = app.paths.root.join("snc.exe");
    // By its real path: snc takes the folder it is started from as its home, and projects are looked up there.
    let at = in_cmd(&app.paths, &snc);
    if snc.is_file() {
        want.push(("snc".into(), format!("@\"{at}\" %*\r\n")));
    }
    if snc.is_file() && act("php").is_some() {
        // Through snc, so php and composer use the version chosen for the project you are in.
        want.push(("php".into(), format!("@\"{at}\" php %*\r\n")));
        if act("composer").is_some() { want.push(("composer".into(), format!("@\"{at}\" composer %*\r\n"))); }
        if act("wpcli").is_some() { want.push(("wp".into(), format!("@\"{at}\" wp %*\r\n"))); }
    } else if let Some(p) = act("php") {
        let run = format!("@echo off\r\nset \"PHPRC={}\"\r\n\"{}\"", php::ini_arg(&app.paths, p).display(), in_cmd(&app.paths, &php::exe(p)));
        want.push(("php".into(), format!("{run} %*\r\n")));
        if let Some(c) = act("composer") {
            want.push(("composer".into(), format!("{run} \"{}\" %*\r\n", in_cmd(&app.paths, &win::ascii_path(&c.exe)))));
        }
    }
    for (kind, tools) in [
        ("nodejs", &["node.exe", "npm.cmd", "npx.cmd"][..]), ("python", &["python.exe"]), ("git", &["cmd/git.exe"]),
        ("bun", &["bun.exe"]), ("deno", &["deno.exe"]), ("symfony", &["symfony.exe"]), ("mysql", &["bin/mysql.exe", "bin/mysqldump.exe"]), ("mariadb", &["bin/mariadb.exe", "bin/mariadb-dump.exe"]),
        ("postgresql", &["bin/psql.exe", "bin/pg_dump.exe"]), ("redis", &["redis-cli.exe"]),
        ("cloudflared", &["cloudflared.exe"]), ("ngrok", &["ngrok.exe"]),
    ] {
        for t in tools {
            if let Some(exe) = act(kind).map(|p| p.dir.join(t.replace('/', "\\"))).filter(|e| e.is_file()) {
                let stem = exe.file_stem().unwrap_or_default().to_string_lossy().into_owned();
                want.push((stem, format!("@call \"{}\" %*\r\n", in_cmd(&app.paths, &win::ascii_path(&exe)))));
            }
        }
    }
    for e in std::fs::read_dir(&dir)?.flatten() {
        let n = e.file_name().to_string_lossy().into_owned();
        if let Some(stem) = n.strip_suffix(".cmd") && !want.iter().any(|w| w.0 == stem)
            && ["snc", "php", "composer", "wp", "symfony", "bun", "deno", "node", "npm", "npx", "python", "git", "mysql", "mysqldump", "mariadb", "mariadb-dump", "psql", "pg_dump", "redis-cli", "cloudflared", "ngrok"].contains(&stem) {
            let _ = std::fs::remove_file(e.path());
        }
    }
    for (n, text) in want {
        write_if_changed(&dir.join(format!("{n}.cmd")), &text)?;
    }
    Ok(())
}

fn same(a: &str, b: &str) -> bool {
    a.trim_end_matches('\\').eq_ignore_ascii_case(b.trim_end_matches('\\'))
}

pub fn edit_path(current: &str, dir: &str, on: bool) -> String {
    let mut v: Vec<&str> = current.split(';').filter(|p| !p.is_empty() && !same(p, dir)).collect();
    if on { v.push(dir); }
    v.join(";")
}

fn env_key(write: bool) -> std::io::Result<RegKey> {
    places::registry()?.open_subkey_with_flags("Environment", if write { KEY_READ | KEY_WRITE } else { KEY_READ })
}

pub fn in_user_path(paths: &Paths) -> bool {
    let dir = paths.shims().to_string_lossy().into_owned();
    env_key(false).and_then(|k| k.get_value::<String, _>("Path")).is_ok_and(|p| p.split(';').any(|e| same(e, &dir)))
}

pub fn set_user_path(app: &App, on: bool) -> Result<()> {
    if on { write_shims(app)?; }
    edit_user_path(&app.paths, on)
}

pub fn edit_user_path(paths: &Paths, on: bool) -> Result<()> {
    let key = env_key(true)?;
    // Read raw to keep %VARIABLES% and the REG_EXPAND_SZ type exactly as they are.
    let old = match key.get_raw_value("Path") {
        Ok(v) => {
            let u: Vec<u16> = v.bytes.chunks_exact(2).map(|b| u16::from_le_bytes([b[0], b[1]])).collect();
            String::from_utf16(&u)?.trim_end_matches('\0').to_string()
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e.into()),
    };
    let new = edit_path(&old, &paths.shims().to_string_lossy(), on);
    if new != old {
        let bytes: Vec<u8> = win::wide(&new).iter().flat_map(|u| u.to_le_bytes()).collect();
        key.set_raw_value("Path", &winreg::RegValue { bytes: bytes.into(), vtype: REG_EXPAND_SZ })?;
        if places::test().is_none() { win::broadcast_environment(); }
    }
    Ok(())
}

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

pub fn autostart_enabled() -> bool {
    places::registry().and_then(|r| r.open_subkey(RUN)).and_then(|k| k.get_value::<String, _>("Sunucuk")).is_ok()
}

pub fn set_autostart(on: bool) -> Result<()> {
    let (key, _) = places::registry()?.create_subkey(RUN)?;
    if on {
        key.set_value("Sunucuk", &format!("\"{}\" --minimized", std::env::current_exe()?.display()))?;
    } else if autostart_enabled() {
        key.delete_value("Sunucuk")?;
    }
    Ok(())
}

/// Takes back "start with Windows", but only when it starts the copy in this folder. Returns whether it did.
pub fn forget_autostart(root: &std::path::Path) -> Result<bool> {
    let Ok(key) = places::registry()?.open_subkey_with_flags(RUN, KEY_READ | KEY_WRITE) else { return Ok(false) };
    let Ok(line) = key.get_value::<String, _>("Sunucuk") else { return Ok(false) };
    let exe = line.trim_start().trim_start_matches('"').split('"').next().unwrap_or_default();
    if !std::path::Path::new(exe).parent().is_some_and(|d| same(&d.to_string_lossy(), &root.to_string_lossy())) { return Ok(false); }
    key.delete_value("Sunucuk")?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::edit_path;

    #[test]
    fn path_edits_leave_other_entries_alone() {
        let p = r"%USERPROFILE%\bin;C:\Tools\";
        let on = edit_path(p, r"D:\Sunucuk\usr\bin", true);
        assert_eq!(on, r"%USERPROFILE%\bin;C:\Tools\;D:\Sunucuk\usr\bin");
        assert_eq!(edit_path(&on, r"D:\Sunucuk\usr\bin", true), on);
        assert_eq!(edit_path(&on, r"d:\sunucuk\usr\bin\", false), p);
    }
}
