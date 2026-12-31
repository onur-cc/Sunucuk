//! Which PHP a project can run on, and getting one.
use crate::{app::App, catalog, download, i18n::t, packages::{Package, version_key}, php};
use anyhow::{Context, Result};
use regex::Regex;

pub type Series = [u32; 2];

const KNOWN: [Series; 15] = [[7, 0], [7, 1], [7, 2], [7, 3], [7, 4], [8, 0], [8, 1], [8, 2], [8, 3], [8, 4], [8, 5], [8, 6], [8, 7], [8, 8], [8, 9]];

/// PHP series each Laravel major supports, from laravel.com/docs/<major>.x/releases. Composer does not know the upper end:
/// Laravel 12 allows "^8.2" and still breaks on 8.6. Newer majors are not limited here.
const LARAVEL: &[(u32, Series, Series)] = &[(5, [7, 1], [7, 4]), (6, [7, 2], [8, 0]), (7, [7, 2], [8, 0]), (8, [7, 3], [8, 1]), (9, [8, 0], [8, 2]), (10, [8, 1], [8, 3]), (11, [8, 2], [8, 4]), (12, [8, 2], [8, 5]), (13, [8, 3], [8, 6])];

/// Newest PHP each WordPress release was made for, from make.wordpress.org's compatibility table.
const WORDPRESS: &[(Series, Series)] = &[([5, 2], [7, 3]), ([5, 5], [7, 4]), ([5, 8], [8, 0]), ([6, 0], [8, 1]), ([6, 3], [8, 2]), ([6, 6], [8, 3]), ([6, 8], [8, 4])];

pub fn laravel_range(major: u32) -> Option<(Series, Series)> { LARAVEL.iter().find(|r| r.0 == major).map(|r| (r.1, r.2)) }

pub fn series(p: &Package) -> Series { let k = version_key(&p.version()); [k.first().copied().unwrap_or(0), k.get(1).copied().unwrap_or(0)] }

/// Whether some release of the series satisfies a Composer constraint such as "^7.4|^8.0" or ">=8.1 <8.4".
pub fn allows(constraint: &str, s: Series) -> bool {
    let part = Regex::new(r"(\^|~|>=|<=|>|<|=|!=)?\s*v?(\d+)(?:\.(\d+|\*|x))?(?:\.(\d+|\*|x))?").expect("fixed pattern");
    let c = Regex::new(r"\s+-\s+").expect("fixed pattern").replace_all(constraint, " <=").into_owned();
    let (first, last) = ([s[0], s[1], 0], [s[0], s[1], u32::MAX]);
    c.split('|').filter(|o| !o.trim().is_empty()).any(|or| {
        let hyphen = constraint.contains(" - ");
        let (mut lo, mut hi) = ([0, 0, 0], [u32::MAX; 3]);
        for (i, m) in part.captures_iter(or).enumerate() {
            let num = |i: usize| m.get(i).and_then(|x| x.as_str().parse::<u32>().ok());
            let (a, b, p) = (num(2).unwrap_or(0), num(3), num(4));
            let v = [a, b.unwrap_or(0), p.unwrap_or(0)];
            let after = match (b, p) { (None, _) => [a + 1, 0, 0], (Some(b), None) => [a, b + 1, 0], (Some(b), Some(p)) => [a, b, p + 1] };
            let (l, h) = match m.get(1).map(|o| o.as_str()) {
                Some("^") => (v, [a + 1, 0, 0]),
                Some("~") => (v, if p.is_some() { [a, v[1] + 1, 0] } else { [a + 1, 0, 0] }),
                Some(">=") | Some(">") => (v, [u32::MAX; 3]),
                Some("<") => ([0, 0, 0], v),
                Some("<=") => ([0, 0, 0], after),
                Some("!=") => continue,
                _ if hyphen && i == 0 => (v, [u32::MAX; 3]),
                _ => (v, after),
            };
            (lo, hi) = (lo.max(l), hi.min(h));
        }
        lo <= last && first < hi
    })
}

#[derive(Clone, Debug, PartialEq)]
pub struct Need(Vec<Series>);

impl Need {
    /// From composer.json's "php" and the Laravel major, whichever is known.
    pub fn new(constraint: Option<&str>, laravel: Option<u32>) -> Self {
        let by_composer: Vec<Series> = KNOWN.into_iter().filter(|s| constraint.is_none_or(|c| allows(c, *s))).collect();
        let both: Vec<Series> = by_composer.iter().copied().filter(|s| laravel.and_then(laravel_range).is_none_or(|(min, max)| (min..=max).contains(s))).collect();
        Self(if !both.is_empty() { both } else if !by_composer.is_empty() { by_composer } else { KNOWN.into() })
    }

    pub fn wordpress(version: &str) -> Self {
        let k = version_key(version);
        let v = [k.first().copied().unwrap_or(9), k.get(1).copied().unwrap_or(0)];
        let max = WORDPRESS.iter().find(|w| v <= w.0).map_or([8, 9], |w| w.1);
        Self(KNOWN.into_iter().filter(|s| *s >= [7, 0] && *s <= max).collect())
    }

    fn open(&self) -> bool { self.0.last() == KNOWN.last() }

    pub fn fits(&self, s: Series) -> bool { self.0.contains(&s) || (self.open() && s > KNOWN[KNOWN.len() - 1]) }

    pub fn label(&self) -> String {
        let n = |s: Option<&Series>| s.map(|s| format!("{}.{}", s[0], s[1])).unwrap_or_default();
        if self.0.len() == KNOWN.len() { "PHP".into() } else if self.open() { format!("PHP {}+", n(self.0.first())) }
        else if self.0.len() == 1 { format!("PHP {}", n(self.0.first())) } else { format!("PHP {} – {}", n(self.0.first()), n(self.0.last())) }
    }

    /// The last series often still prints deprecations, so one below it is better where there is a choice.
    fn best<T>(&self, all: impl Iterator<Item = T>, key: impl Fn(&T) -> (Series, Vec<u32>)) -> Option<T> {
        let top = *self.0.last()?;
        all.filter(|x| self.fits(key(x).0)).max_by_key(|x| { let (s, v) = key(x); (self.open() || s < top, v) })
    }

    /// An installed PHP that suits: the default one if it does.
    pub fn installed<'a>(&self, app: &'a App) -> Option<&'a Package> {
        let top = self.0.last().copied().unwrap_or_default();
        if let Some(p) = app.active("php").filter(|p| self.fits(series(p)) && (self.open() || series(p) < top)) { return Some(p); }
        self.pick(&app.packages)
    }

    pub fn pick<'a>(&self, pkgs: &'a [Package]) -> Option<&'a Package> {
        self.best(pkgs.iter().filter(|p| p.kind == "php"), |p| (series(p), version_key(&p.version())))
    }

    /// Like `installed`, but downloads a suitable PHP when there is none. The default PHP stays what it was.
    pub fn provide(&self, app: &mut App, log: &dyn Fn(String)) -> Result<Package> {
        if let Some(p) = self.installed(app).cloned() { return Ok(p); }
        log(format!("{} {}", self.label(), t("kurulu değil, indiriliyor…", "is not installed, downloading…")));
        let key = |r: &catalog::Release| { let k = version_key(&r.version); ([k[0], k.get(1).copied().unwrap_or(0)], k) };
        let r = self.best(catalog::fetch("php")?.into_iter(), key).with_context(|| format!("{}: {}", self.label(), t("Windows için sunulmuyor", "is not offered for Windows")))?;
        app.pin("php");
        app.config.save(&app.paths)?;
        download::install(&app.paths, &r, &Default::default())?;
        app.refresh();
        let p = app.packages.iter().find(|p| p.kind == "php" && p.name == r.name).cloned().context("PHP")?;
        php::ensure_ini(&app.paths, &app.config, &p)?;
        log(format!("✓ PHP {}", p.version()));
        Ok(p)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_composer_constraints() {
        let ok = |c: &str| KNOWN.into_iter().filter(|s| *s >= [7, 2] && *s <= [8, 4] && allows(c, *s)).map(|s| format!("{}.{}", s[0], s[1])).collect::<Vec<_>>().join(" ");
        assert_eq!(ok("^7.4|^8.0"), "7.4 8.0 8.1 8.2 8.3 8.4");
        assert_eq!(ok("^7.3 || ~8.1.0"), "7.3 7.4 8.1");
        assert_eq!(ok(">=7.4 <8.2"), "7.4 8.0 8.1");
        assert_eq!(ok(">=7.3,<=8.0"), "7.3 7.4 8.0");
        assert_eq!(ok("7.4.*"), "7.4");
        assert_eq!(ok("~8.1"), "8.1 8.2 8.3 8.4");
        assert_eq!(ok("7.3 - 8.1"), "7.3 7.4 8.0 8.1");
        assert_eq!(ok("^8.1.2"), "8.1 8.2 8.3 8.4");
        assert_eq!(ok("*"), "7.2 7.3 7.4 8.0 8.1 8.2 8.3 8.4");
        assert_eq!(Need::new(Some("*"), None).label(), "PHP");
    }

    #[test]
    fn knows_what_old_projects_need() {
        assert_eq!(Need::new(Some("^8.1"), Some(10)).label(), "PHP 8.1 – 8.3");
        assert_eq!(Need::new(Some("^7.3|^8.0"), Some(8)).label(), "PHP 7.3 – 8.1");
        assert_eq!(Need::new(Some("^8.4"), None).label(), "PHP 8.4+");
        assert_eq!(Need::wordpress("5.4.2").label(), "PHP 7.0 – 7.4");
        assert_eq!(Need::wordpress("7.2").label(), "PHP");
        let p = |v: &str| Package { kind: "php", name: format!("php-{v}-nts-Win32-vs17-x64"), dir: Default::default(), exe: Default::default(), external: false };
        let all = [p("7.4.33"), p("8.1.34"), p("8.2.37"), p("8.4.29"), p("8.6.1")];
        let pick = |l, c| Need::new(c, l).pick(&all).map(|p| p.version());
        assert_eq!(pick(Some(10), Some("^8.1")).as_deref(), Some("8.2.37"));
        assert_eq!(pick(Some(8), Some("^7.3|^8.0")).as_deref(), Some("7.4.33"));
        assert_eq!(pick(Some(13), Some("^8.3")).as_deref(), Some("8.4.29"));
        assert_eq!(pick(None, Some("^8.7")), None);
    }
}
