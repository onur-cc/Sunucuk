#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod brand;
mod ui;

use sunucuk::{app::App, hosts, paths::Paths, selfupdate, setup, shell, win};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    // Elevated helper: rewrites Sunucuk's block in the hosts file and exits.
    if let [flag, list] = &args[..] && flag == "--apply-hosts" {
        std::process::exit(hosts::apply_from_list(std::path::Path::new(list)).is_err() as i32);
    }
    match args.first().map(String::as_str) {
        // A fresh version is asked whether it runs here at all before it takes over.
        Some("--selftest") => std::process::exit(if args.get(1).is_some_and(|v| v == selfupdate::CURRENT) { 0 } else { 3 }),
        Some("--finish-update") => std::process::exit(selfupdate::program_dir().and_then(|d| selfupdate::finish(&d, args.get(1).and_then(|p| p.parse().ok()).unwrap_or(0))).is_err() as i32),
        Some("--setup" | "--uninstall") => std::process::exit(ui::setup::run(&args)),
        Some("--updated") => { let _ = ui::BIRTH.set(ui::Birth::Updated(args.get(1).cloned().unwrap_or_default())); }
        Some("--update-failed") => { let _ = ui::BIRTH.set(ui::Birth::Failed(args.get(1).cloned().unwrap_or_default())); }
        _ => {}
    }
    if let Err(e) = start(args.iter().any(|a| a == "--minimized"), args.iter().position(|a| a == "--do").and_then(|i| args.get(i + 1)).cloned()) {
        // Ending at once brings the previous version back; a message box would only delay that.
        if !matches!(ui::BIRTH.get(), Some(ui::Birth::Updated(_))) { rfd::MessageDialog::new().set_level(rfd::MessageLevel::Error).set_title("Sunucuk").set_description(format!("{e:#}")).show(); }
        std::process::exit(1);
    }
}

/// `command` comes from the Jump List: `--do site:blog`.
fn start(minimized: bool, command: Option<String>) -> anyhow::Result<()> {
    let paths = Paths::discover()?;
    sunucuk::report::watch_crashes(&paths);
    if !win::single_instance(&setup::instance_key(&paths.root)) {
        // An older version does not listen, but its window can still be raised.
        if shell::send(&paths.root, command.as_deref().unwrap_or("open")).is_err() { win::show_window_titled(ui::TITLE); }
        return Ok(());
    }
    if ui::BIRTH.get().is_none() && let Ok(d) = selfupdate::program_dir() { selfupdate::sweep(&d); }
    ui::run(App::open(paths)?, minimized, command)
}
