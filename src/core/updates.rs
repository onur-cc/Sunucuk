//! Compares installed packages with what their projects publish. A fix within a series ("8.3.33 → 8.3.38") is an update;
//! a new series ("PHP 8.7") is only announced, because it goes next to the old one and nothing switches to it by itself.
use crate::{catalog, packages::{self, Package, version_key}, paths::{Paths, fwd, write_if_changed}, php};
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::{collections::{BTreeMap, BTreeSet}, fs, time::{SystemTime, UNIX_EPOCH}};

/// What the last check found, kept between runs so starting Sunucuk again does not ask everyone again.
#[derive(Clone, Default, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Store {
    /// Unix time of the last check that reached at least one source.
    pub checked: u64,
    pub latest: BTreeMap<String, Vec<String>>,
    /// New series the user does not want to hear about.
    pub hidden: BTreeSet<String>,
    /// Already announced with a Windows notification.
    pub told: BTreeSet<String>,
    /// Installed versions ("mysql 8.4.13") the user wants to stay on; nothing newer is announced for them.
    pub pinned: BTreeSet<String>,
}

pub fn now() -> u64 { SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs()) }

impl Store {
    pub fn load(paths: &Paths) -> Self { fs::read(paths.etc().join("updates.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default() }
    pub fn save(&self, paths: &Paths) {
        if let Ok(s) = serde_json::to_string_pretty(self) { let _ = write_if_changed(&paths.etc().join("updates.json"), &s); }
    }
    pub fn is_pinned(&self, kind: &str, version: &str) -> bool { self.pinned.contains(&format!("{kind} {version}")) }
    /// Pins a version, or lets it go again.
    pub fn toggle_pin(&mut self, kind: &str, version: &str) {
        let id = format!("{kind} {version}");
        if !self.pinned.remove(&id) { self.pinned.insert(id); }
    }
    /// Updates worth telling: not hidden, and not for a pinned version.
    pub fn news(&self, pkgs: &[Package]) -> Vec<Update> {
        let mut l = find(pkgs, &self.latest);
        l.retain(|u| !self.hidden.contains(&u.id()) && !self.is_pinned(u.kind, &u.from));
        l
    }
    /// A clock that was set back must not switch the check off.
    pub fn older_than(&self, secs: u64) -> bool { now().abs_diff(self.checked) > secs }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Update {
    pub kind: &'static str,
    /// Newest installed version, of the same series for a plain update.
    pub from: String,
    pub to: String,
    pub new_series: bool,
}

impl Update {
    pub fn id(&self) -> String { format!("{} {}", self.kind, self.to) }
    pub fn title(&self) -> &'static str { packages::kind(self.kind).map_or(self.kind, |k| k.title) }
}

/// How many leading numbers make a series that lives on next to newer ones; 0 when a project has just one line.
fn series_len(kind: &str) -> usize {
    match kind { "php" | "mysql" | "mariadb" | "mongodb" | "python" | "nginx" => 2, "nodejs" | "postgresql" => 1, _ => 0 }
}

pub fn series(kind: &str, version: &str) -> Vec<u32> { version_key(version).into_iter().take(series_len(kind)).collect() }

/// Kinds that are installed and have a source to ask. ngrok publishes no version number.
pub fn kinds(pkgs: &[Package]) -> Vec<&'static str> {
    let mut v: Vec<&'static str> = pkgs.iter().map(|p| p.kind).filter(|k| catalog::DOWNLOADABLE.contains(k) && *k != "ngrok").collect();
    v.dedup();
    v
}

/// nginx numbers its development line with an odd second part.
fn stable(kind: &str, version: &str) -> bool { kind != "nginx" || version_key(version).get(1).is_none_or(|n| n % 2 == 0) }

/// The newest version to show next to an installed one: its own update if there is one, otherwise the newest stable release.
pub fn newest<'a>(kind: &str, have: &str, offered: &'a [String]) -> Option<&'a str> {
    let same = |v: &&String| series(kind, v) == series(kind, have);
    let top = |f: &dyn Fn(&&String) -> bool| offered.iter().filter(f).max_by_key(|v| version_key(v)).map(String::as_str);
    top(&same).filter(|v| version_key(v) > version_key(have)).or_else(|| top(&|v| same(v) || stable(kind, v)))
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Standing {
    /// Nothing newer in its series.
    Current,
    /// Its project no longer offers this series.
    Old,
    /// There is no list, or the folder name does not tell the version.
    Unknown,
}

/// How an installed version without an update stands against the offered ones.
pub fn standing(kind: &str, have: &str, offered: &[String]) -> Standing {
    let mine = version_key(have);
    let Some(top) = offered.iter().map(|v| version_key(v)).max().filter(|_| !mine.is_empty()) else { return Standing::Unknown };
    if mine >= top { return Standing::Current; }
    match offered.iter().filter(|v| series(kind, v) == series(kind, have)).map(|v| version_key(v)).max() {
        Some(v) if mine >= v => Standing::Current,
        // "node-v22" may be any 22.x.
        Some(_) => Standing::Unknown,
        None if mine.len() < series_len(kind) => Standing::Unknown,
        None => Standing::Old,
    }
}

pub fn find(pkgs: &[Package], latest: &BTreeMap<String, Vec<String>>) -> Vec<Update> {
    let mut out = vec![];
    for kind in kinds(pkgs) {
        let Some(offered) = latest.get(kind) else { continue };
        // Newest installed version of each series; folders without a version number cannot be compared.
        let mut have: BTreeMap<Vec<u32>, String> = BTreeMap::new();
        for v in pkgs.iter().filter(|p| p.kind == kind).filter_map(|p| packages::version_in(&p.name)) {
            let best = have.entry(series(kind, &v)).or_insert_with(|| v.clone());
            if version_key(&v) > version_key(best) { *best = v; }
        }
        for (s, from) in &have {
            let newest = offered.iter().filter(|v| series(kind, v) == *s).max_by_key(|v| version_key(v));
            // A folder called "node-v22" may hold any 22.x, so there is nothing to compare.
            if let Some(to) = newest.filter(|v| version_key(v) > version_key(from) && !version_key(v).starts_with(&version_key(from))) { out.push(Update { kind, from: from.clone(), to: to.clone(), new_series: false }); }
        }
        if let (Some((top, from)), Some(to)) = (have.last_key_value(), offered.iter().filter(|v| stable(kind, v)).max_by_key(|v| version_key(v)))
            && series(kind, to) > *top { out.push(Update { kind, from: from.clone(), to: to.clone(), new_series: true }); }
    }
    out
}

/// Asks every source at the same time. Sources that do not answer are left out.
pub fn fetch(kinds: Vec<&'static str>) -> BTreeMap<String, Vec<String>> {
    let jobs: Vec<_> = kinds.into_iter().map(|k| std::thread::spawn(move || catalog::fetch(k).ok().map(|l| (k.to_string(), l.into_iter().map(|r| r.version).collect())))).collect();
    jobs.into_iter().filter_map(|j| j.join().ok().flatten()).collect()
}

/// Takes php.ini and the add-ons along to a newer PHP of the same series, whose extensions are compatible.
pub fn carry_php(paths: &Paths, old: &Package, new: &Package) -> Result<()> {
    let (from, to) = (php::ini_path(paths, old), php::ini_path(paths, new));
    if from.is_file() && !to.exists() {
        let text = fs::read_to_string(&from)?.replace(&fwd(&old.dir), &fwd(&new.dir)).replace(&old.dir.to_string_lossy().into_owned(), &new.dir.to_string_lossy()).replace(&old.name, &new.name);
        fs::create_dir_all(to.parent().context("no folder")?)?;
        fs::write(&to, text)?;
    }
    let (from, to) = (php::addon_dir(paths, old), php::addon_dir(paths, new));
    for e in fs::read_dir(from).into_iter().flatten().flatten() {
        fs::create_dir_all(&to)?;
        let dest = to.join(e.file_name());
        if !dest.exists() { fs::copy(e.path(), dest)?; }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pkg(kind: &'static str, name: &str) -> Package { Package { kind, name: name.into(), dir: format!("C:/x/{name}").into(), exe: Default::default(), external: false } }
    fn offer(k: &str, v: &[&str]) -> (String, Vec<String>) { (k.into(), v.iter().map(|s| s.to_string()).collect()) }

    #[test]
    fn updates_stay_in_their_series_and_new_series_are_announced() {
        let have = [pkg("php", "php-8.5.11-Win32-vs17-x64"), pkg("php", "php-8.3.33-Win32-vs16-x64"), pkg("php", "php-8.3.16-Win32-vs16-x64"),
            pkg("nginx", "nginx-1.30.4"), pkg("redis", "redis-x64-5.0.14.1"), pkg("mailpit", "mailpit"), pkg("nodejs", "node-v22")];
        let latest = [offer("php", &["8.7.0", "8.6.1", "8.5.14", "8.4.29", "8.3.38"]), offer("nginx", &["1.31.2", "1.30.4"]), offer("redis", &["8.2.1"]), offer("mailpit", &["1.30"]), offer("nodejs", &["22.24.0"])].into();
        let got: Vec<_> = find(&have, &latest).into_iter().map(|u| (u.kind, u.from, u.to, u.new_series)).collect();
        let want = |k, a: &str, b: &str, n| (k, a.to_string(), b.to_string(), n);
        assert_eq!(got, [want("php", "8.3.33", "8.3.38", false), want("php", "8.5.11", "8.5.14", false), want("php", "8.5.11", "8.7.0", true), want("redis", "5.0.14.1", "8.2.1", false)]);
    }

    #[test]
    fn a_pin_silences_only_its_version() {
        let have = [pkg("php", "php-8.5.11-Win32-vs17-x64"), pkg("php", "php-8.3.33-Win32-vs16-x64"), pkg("mailpit", "mailpit-1.30.0")];
        let mut s = Store { latest: [offer("php", &["8.6.1", "8.5.14", "8.3.38"]), offer("mailpit", &["1.31.0"])].into(), ..Default::default() };
        let ids = |s: &Store| s.news(&have).iter().map(Update::id).collect::<Vec<_>>();
        assert_eq!(ids(&s), ["php 8.3.38", "php 8.5.14", "php 8.6.1", "mailpit 1.31.0"]);
        s.toggle_pin("php", "8.5.11");
        assert_eq!(ids(&s), ["php 8.3.38", "mailpit 1.31.0"]);
        s.hidden.insert("mailpit 1.31.0".into());
        s.toggle_pin("php", "8.5.11");
        assert_eq!(ids(&s), ["php 8.3.38", "php 8.5.14", "php 8.6.1"]);
        // Files written before pins existed still load.
        assert!(serde_json::from_str::<Store>(r#"{"checked":5}"#).unwrap().pinned.is_empty());
    }

    #[test]
    fn newest_and_standing_know_series() {
        let v = |l: &[&str]| l.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let nginx = v(&["1.33.2", "1.32.1", "1.31.11", "1.30.9"]);
        assert_eq!([newest("nginx", "1.30.4", &nginx), newest("nginx", "1.31.11", &nginx), newest("nginx", "1.33.2", &nginx)], [Some("1.30.9"), Some("1.32.1"), Some("1.33.2")]);
        assert_eq!(newest("redis", "5.0", &[]), None);
        let php = v(&["8.6.1", "8.5.14"]);
        let s = |kind, have| standing(kind, have, &php);
        assert_eq!([s("php", "8.5.14"), s("php", "8.7.0"), s("php", "8.1.30"), s("php", ""), s("php", "8")], [Standing::Current, Standing::Current, Standing::Old, Standing::Unknown, Standing::Unknown]);
        assert_eq!(standing("nodejs", "22", &v(&["24.1.0", "22.24.0"])), Standing::Unknown);
        assert_eq!(standing("mailpit", "1.2.0", &[]), Standing::Unknown);
    }

    #[test]
    fn php_settings_and_addons_move_along() {
        let paths = Paths { root: std::env::temp_dir().join(format!("sunucuk-carry-{}", std::process::id())) };
        let (old, new) = (pkg("php", "php-8.3.1"), pkg("php", "php-8.3.9"));
        fs::create_dir_all(php::ini_dir(&paths, &old)).unwrap();
        fs::create_dir_all(php::addon_dir(&paths, &old)).unwrap();
        fs::write(php::ini_path(&paths, &old), "memory_limit = 777M\nextension_dir = \"C:/x/php-8.3.1/ext\"\n").unwrap();
        fs::write(php::addon_dir(&paths, &old).join("php_xdebug.dll"), "x").unwrap();
        carry_php(&paths, &old, &new).unwrap();
        let ini = fs::read_to_string(php::ini_path(&paths, &new)).unwrap();
        assert!(ini.contains("777M") && ini.contains("C:/x/php-8.3.9/ext") && !ini.contains("8.3.1/"));
        assert!(php::addon_dir(&paths, &new).join("php_xdebug.dll").is_file());
        fs::remove_dir_all(&paths.root).unwrap();
    }
}
