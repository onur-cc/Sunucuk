//! What the Laravel page remembers (runs, favourite commands) and the facts it shows about a project.
use crate::{app::App, i18n::{is_turkish, t}, laravel::{self, Entry, Worker, env_get}, packages::version_key, paths::{Paths, write_if_changed}, sites::Site};
use serde::{Deserialize, Serialize};
use std::{fs, path::PathBuf, time::SystemTime};
use time::OffsetDateTime;

/// Favourites until the user changes them.
pub const FAVOURITES: [&str; 10] = ["migrate", "db:seed", "optimize", "route:list", "queue:work", "queue:restart", "schedule:run", "tinker", "cache:clear", "config:clear"];
const KEEP_RUNS: usize = 60;
const KEEP_OUTPUT: usize = 8 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum End { Done, Failed, Stopped }

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Run {
    pub site: String,
    pub label: String,
    /// Arguments after `artisan`; empty for work that is no single command, such as "Fix all".
    pub args: Vec<String>,
    /// Unix time of its start.
    pub at: u64,
    pub ms: u64,
    pub end: End,
    /// The last part of what it printed.
    pub output: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Store {
    pub favourites: Vec<String>,
    /// Show favourites only.
    pub only: bool,
    /// Oldest first.
    pub runs: Vec<Run>,
}

impl Default for Store {
    fn default() -> Self { Self { favourites: FAVOURITES.map(String::from).into(), only: true, runs: vec![] } }
}

impl Store {
    pub fn load(paths: &Paths) -> Self { fs::read(paths.etc().join("artisan.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default() }

    pub fn save(&self, paths: &Paths) -> anyhow::Result<()> {
        write_if_changed(&paths.etc().join("artisan.json"), &serde_json::to_string_pretty(self)?)?;
        Ok(())
    }

    pub fn is_favourite(&self, line: &str) -> bool { self.favourites.iter().any(|f| f == line) }

    pub fn toggle(&mut self, line: &str) {
        if self.is_favourite(line) { self.favourites.retain(|f| f != line); } else { self.favourites.push(line.into()); }
    }

    /// Adds a run and forgets the project's oldest ones.
    pub fn add(&mut self, mut run: Run) {
        if run.output.len() > KEEP_OUTPUT {
            let from = (run.output.len() - KEEP_OUTPUT..).find(|i| run.output.is_char_boundary(*i)).unwrap_or(0);
            run.output = format!("…{}", &run.output[from..]);
        }
        let mut extra = (self.runs.iter().filter(|r| r.site == run.site).count() + 1).saturating_sub(KEEP_RUNS);
        self.runs.retain(|r| { let drop = extra > 0 && r.site == run.site; if drop { extra -= 1; } !drop });
        self.runs.push(run);
    }

    /// Different commands run in a project, the latest first.
    pub fn history(&self, site: &str, max: usize) -> Vec<String> {
        let mut out: Vec<String> = vec![];
        for r in self.runs.iter().rev().filter(|r| r.site == site && !r.args.is_empty()) {
            let line = join_args(&r.args);
            if !out.contains(&line) { out.push(line); }
            if out.len() == max { break; }
        }
        out
    }
}

/// The reverse of `laravel::split_args`.
pub fn join_args(args: &[String]) -> String {
    args.iter().map(|a| match a {
        a if !a.is_empty() && !a.contains([' ', '\t', '"', '\'']) => a.clone(),
        a if a.contains('"') => format!("'{a}'"),
        a => format!("\"{a}\""),
    }).collect::<Vec<_>>().join(" ")
}

/// "Today, 14:26", "Yesterday, 14:26" or the date.
pub fn when_text(at: u64, now: OffsetDateTime) -> String {
    let d = OffsetDateTime::from_unix_timestamp(at as i64).unwrap_or(now).to_offset(now.offset());
    let day = match (now.date() - d.date()).whole_days() {
        0 => t("Bugün", "Today").to_string(),
        1 => t("Dün", "Yesterday").to_string(),
        _ => format!("{:02}.{:02}.{}", d.day(), u8::from(d.month()), d.year()),
    };
    format!("{day}, {:02}:{:02}", d.hour(), d.minute())
}

pub fn duration_text(ms: u64) -> String {
    if ms >= 60_000 { return format!("{} {} {} {}", ms / 60_000, t("dk", "min"), ms / 1000 % 60, t("sn", "s")); }
    let s = format!("{:.1}", ms as f64 / 1000.0);
    format!("{} {}", if is_turkish() { s.replace('.', ",") } else { s }, t("sn", "s"))
}

/// Whether artisan can run in a project at all.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ready { Yes, NoPhp, NoVendor, NoEnv, NoKey }

pub fn ready(app: &App, site: &Site) -> Ready {
    if laravel::site_php(app, site).is_err() { return Ready::NoPhp; }
    if !site.dir.join("vendor/autoload.php").is_file() { return Ready::NoVendor; }
    match fs::read_to_string(site.dir.join(".env")) {
        Err(_) => Ready::NoEnv,
        Ok(t) if env_get(&t, "APP_KEY").unwrap_or_default().is_empty() => Ready::NoKey,
        Ok(_) => Ready::Yes,
    }
}

type Stamp = Option<(PathBuf, SystemTime, u64)>;

fn stamp(p: PathBuf) -> Stamp { let m = fs::metadata(&p).ok()?; Some((p, m.modified().ok()?, m.len())) }

/// What the page shows about the selected project, read off the UI thread.
#[derive(Clone, Default)]
pub struct Facts {
    pub site: String,
    /// Every Laravel project by name.
    pub ready: Vec<(String, Ready)>,
    pub laravel: Option<String>,
    pub horizon: Option<String>,
    reverb: Option<String>,
    pub php: Option<String>,
    pub env: Option<String>,
    /// `CACHE_STORE`, or `CACHE_DRIVER` in projects before Laravel 11.
    pub cache_key: &'static str,
    pub workers: Vec<&'static Worker>,
    pub pint: bool,
    pub log_file: Option<PathBuf>,
    pub log: Vec<Entry>,
    /// Files that are only read again once they change.
    lock_stamp: Stamp,
    log_stamp: Stamp,
}

impl Facts {
    /// Nothing known yet about `site`.
    pub fn blank(site: &str, ready: Vec<(String, Ready)>) -> Facts { Facts { site: site.into(), ready, ..Default::default() } }

    pub fn get(&self, key: &str) -> Option<String> { self.env.as_deref().and_then(|t| env_get(t, key)) }

    pub fn read(app: &App, site: &Site, old: Facts) -> Facts {
        let dir = &site.dir;
        let mut f = Facts { site: site.name.clone(), ready: app.sites.iter().filter(|s| laravel::is_laravel(s)).map(|s| (s.name.clone(), ready(app, s))).collect(), ..Default::default() };
        let json = |file: &str| fs::read(dir.join(file)).ok().and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok()).unwrap_or_default();
        f.lock_stamp = stamp(dir.join("composer.lock"));
        if f.lock_stamp.is_some() && f.lock_stamp == old.lock_stamp { (f.laravel, f.horizon, f.reverb) = (old.laravel, old.horizon, old.reverb); }
        else {
            let j = json("composer.lock");
            let v = |p| laravel::locked_in(&j, p);
            (f.laravel, f.horizon, f.reverb) = (v("laravel/framework"), v("laravel/horizon"), v("laravel/reverb"));
        }
        f.php = laravel::site_php(app, site).ok().map(|p| p.version());
        f.env = fs::read_to_string(dir.join(".env")).ok();
        let config = fs::read_to_string(dir.join("config/cache.php")).unwrap_or_default();
        f.cache_key = cache_key(f.env.as_deref().unwrap_or(""), &config, f.laravel.as_deref());
        f.workers = laravel::WORKERS.iter().filter(|w| match w.id { "vite" => json("package.json")["scripts"]["dev"].is_string(), "reverb" => f.reverb.is_some(), _ => true }).collect();
        f.pint = dir.join("vendor/bin/pint").is_file();
        f.log_file = laravel::log_file(site);
        f.log_stamp = f.log_file.clone().and_then(stamp);
        f.log = if f.log_stamp.is_some() && f.log_stamp == old.log_stamp { old.log } else { laravel::recent_log(site, 30) };
        f
    }
}

/// The name of the cache setting: what .env uses, else what the project's config reads, else by version.
fn cache_key(env: &str, config: &str, version: Option<&str>) -> &'static str {
    let (new, old) = ("CACHE_STORE", "CACHE_DRIVER");
    if env_get(env, new).is_some() { return new; }
    if env_get(env, old).is_some() { return old; }
    if config.contains(new) { return new; }
    if config.contains(old) { return old; }
    if version.and_then(|v| version_key(v).first().copied()).is_some_and(|m| m < 11) { old } else { new }
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::macros::datetime;

    fn run(site: &str, cmd: &str) -> Run { Run { site: site.into(), label: cmd.into(), args: laravel::split_args(cmd), at: 0, ms: 0, end: End::Done, output: String::new() } }

    #[test]
    fn runs_are_kept_per_project() {
        let mut s = Store::default();
        s.add(run("b", "about"));
        for i in 0..KEEP_RUNS + 5 { s.add(run("a", &format!("make:model M{i}"))); }
        assert_eq!((s.runs.iter().filter(|r| r.site == "a").count(), s.runs.iter().filter(|r| r.site == "b").count()), (KEEP_RUNS, 1));
        s.add(run("a", "migrate"));
        s.add(run("a", "make:model M64"));
        assert_eq!(s.history("a", 3), ["make:model M64", "migrate", "make:model M63"]);
        s.add(Run { output: "ş".repeat(KEEP_OUTPUT), ..run("b", "test") });
        assert!(s.runs.last().unwrap().output.len() <= KEEP_OUTPUT + 4);
        let back: Store = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(back, s);
    }

    #[test]
    fn favourites_toggle_and_survive_old_files() {
        let mut s: Store = serde_json::from_str("{}").unwrap();
        assert!(s.only && s.is_favourite("tinker"));
        s.toggle("tinker");
        s.toggle("about");
        assert!(!s.is_favourite("tinker") && s.favourites.last().unwrap() == "about");
    }

    #[test]
    fn arguments_go_there_and_back() {
        for l in ["make:model \"Blog Post\" -mfc", "tinker '--execute=echo \"a\";'", "x \"\""] { assert_eq!(join_args(&laravel::split_args(l)), l); }
    }

    #[test]
    fn times_and_durations() {
        let now = datetime!(2026-12-24 00:30 +3);
        let at = |d: OffsetDateTime| when_text(d.unix_timestamp() as u64, now);
        assert!(at(datetime!(2026-12-24 00:05 +3)).ends_with(", 00:05") && !at(datetime!(2026-12-24 00:05 +3)).contains("2026"));
        assert_ne!(at(datetime!(2026-12-23 23:59 +3)).split(',').next(), at(now).split(',').next());
        assert_eq!(at(datetime!(2026-12-01 09:07 +3)), "01.12.2026, 09:07");
        assert!(duration_text(2840).starts_with("2,8 ") || duration_text(2840).starts_with("2.8 "));
        assert!(duration_text(72_000).starts_with("1 ") && duration_text(72_000).contains(" 12 "));
    }

    #[test]
    fn cache_setting_name() {
        assert_eq!(cache_key("CACHE_DRIVER=file\n", "env('CACHE_STORE')", Some("12.0.0")), "CACHE_DRIVER");
        assert_eq!(cache_key("", "env('CACHE_DRIVER', 'file')", None), "CACHE_DRIVER");
        assert_eq!((cache_key("", "", Some("10.4.1")), cache_key("", "", Some("12.1.0")), cache_key("", "", None)), ("CACHE_DRIVER", "CACHE_STORE", "CACHE_STORE"));
    }
}
