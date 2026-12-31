//! Every log of the services and projects as one list: time, level, source and message. Only the ends of big files are read.
use crate::{app::App, i18n::t, laravel, packages, paths::{Paths, write_if_changed}, webconf};
use anyhow::{Context, Result, bail};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::{collections::{BTreeSet, HashMap}, ffi::OsString, fs, hash::{Hash, Hasher}, io::{Read, Seek, SeekFrom}, path::{Component, Path, PathBuf}, sync::{Arc, OnceLock}, time::SystemTime};
use time::{Date, Month, OffsetDateTime, PrimitiveDateTime, Time, UtcOffset};

/// How much of a file's end is read.
pub const TAIL: u64 = 1 << 20;
const MAX_ENTRIES: usize = 20_000;
const MAX_RAW: usize = 20_000;
/// Answers slower than this many milliseconds count as a warning.
pub const SLOW: u32 = 1000;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub enum Level { Debug, Info, Warn, Error }

impl Level {
    pub const ALL: [Level; 4] = [Level::Error, Level::Warn, Level::Info, Level::Debug];
    pub fn name(self) -> &'static str { match self { Level::Debug => "DEBUG", Level::Info => "INFO", Level::Warn => "WARN", Level::Error => "ERROR" } }

    /// The words the programs use, in any case; `None` for one that is not a level.
    fn of(word: &str) -> Option<Self> {
        Some(match word.to_ascii_lowercase().as_str() {
            "emerg" | "emergency" | "alert" | "crit" | "critical" | "error" | "fatal" | "panic" | "err" | "f" | "e" => Level::Error,
            "warn" | "warning" | "w" => Level::Warn,
            "notice" | "info" | "note" | "system" | "log" | "i" | "statement" | "detail" | "hint" | "context" | "location" => Level::Info,
            w if w.starts_with("debug") || w.starts_with("trace") || matches!(w, "d" | "d1" | "d2" | "d3" | "d4" | "d5") => Level::Debug,
            _ => return None,
        })
    }
}

/// Where an entry belongs: a service's own log, a project's log, a request, or what Sunucuk itself did.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub enum Kind { Service, Project, Request, Own }

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Http { pub method: String, pub path: String, pub status: u16, pub ms: Option<u32> }

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Entry {
    /// Milliseconds since 1970, UTC. A line without a time has that of the line before it.
    pub at: i64,
    pub timed: bool,
    pub level: Level,
    pub kind: Kind,
    /// "Nginx", "PHP", "Laravel", "HTTP"…
    pub source: String,
    /// The project or host name; the source again where there is none.
    pub origin: String,
    pub message: String,
    /// As it stands in the file, with the lines that follow it.
    pub raw: String,
    pub http: Option<Http>,
    #[serde(skip)]
    pub file: Option<Arc<Path>>,
    /// The same entry has the same number in every reading.
    #[serde(skip)]
    pub id: u64,
}

impl Entry {
    pub fn same(&self, o: &Entry) -> bool { self.at == o.at && self.source == o.source && self.message == o.message }
    pub fn has_trace(&self) -> bool { self.raw.contains("\n#0 ") }
}

// ---- Reading one line ---------------------------------------------------------------------------

struct Head { at: i64, level: Level, message: String }

macro_rules! re { ($s:expr) => {{ static R: OnceLock<Regex> = OnceLock::new(); R.get_or_init(|| Regex::new($s).unwrap()) }} }

fn month(name: &str) -> u8 { ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"].iter().position(|m| *m == name.to_ascii_lowercase()).map_or(0, |i| i as u8 + 1) }

fn stamp(y: &str, mo: u8, d: &str, clock: &str, zone: UtcOffset) -> Option<i64> {
    let mut p = clock.split([':', '.', ',']);
    let mut n = || p.next().and_then(|s| s.trim().parse::<u8>().ok());
    let (h, m, s) = (n()?, n()?, n()?);
    let ms = p.next().map_or(0, |f| format!("{:0<3}", f)[..3].parse().unwrap_or(0));
    let date = Date::from_calendar_date(y.parse().ok()?, Month::try_from(mo).ok()?, d.trim().parse().ok()?).ok()?;
    Some((PrimitiveDateTime::new(date, Time::from_hms_milli(h, m, s, ms).ok()?).assume_offset(zone).unix_timestamp_nanos() / 1_000_000) as i64)
}

/// "Z", "UTC", "+03", "+0300", "+03:00"; other names mean the computer's own zone.
fn zone(s: &str, local: UtcOffset) -> UtcOffset {
    let d: String = s.chars().filter(char::is_ascii_digit).collect();
    match s.trim() {
        "Z" | "UTC" | "GMT" => UtcOffset::UTC,
        s if s.starts_with(['+', '-']) && d.len() >= 2 => {
            let (h, m): (i8, i8) = (d[..2].parse().unwrap_or(0), d.get(2..4).and_then(|m| m.parse().ok()).unwrap_or(0));
            let k = if s.starts_with('-') { -1 } else { 1 };
            UtcOffset::from_hms(h * k, m * k, 0).unwrap_or(local)
        }
        _ => local,
    }
}

/// `bare` is the zone of Laravel times, which carry none.
fn head(l: &str, local: UtcOffset, bare: UtcOffset) -> Option<Head> {
    let of = |at: Option<i64>, level, message: &str| Some(Head { at: at?, level, message: message.trim().into() });
    let num = |m: &str| m.parse().unwrap_or(0);
    match l.as_bytes().first()? {
        b'[' => {
            // Laravel
            if let Some(c) = re!(r"^\[(\d{4})-(\d\d)-(\d\d)[ T](\d\d:\d\d:\d\d(?:\.\d+)?)(Z|[+-]\d\d:?\d\d)?\] [\w-]+\.([A-Za-z]+): (.*)$").captures(l) {
                let z = c.get(5).map_or(bare, |z| zone(z.as_str(), local));
                return of(stamp(&c[1], num(&c[2]), &c[3], &c[4], z), Level::of(&c[6]).unwrap_or(Level::Info), c[7].split(" {\"").next().unwrap_or(""));
            }
            // PHP
            if let Some(c) = re!(r"^\[(\d\d)-([A-Z][a-z]{2})-(\d{4}) (\d\d:\d\d:\d\d)(?: ([^\]]+))?\] ?(.*)$").captures(l) {
                let level = match c[6].strip_prefix("PHP ").and_then(|m| m.split_once(':')).map(|m| m.0) {
                    Some(k) if k.contains("rror") => Level::Error,
                    Some("Warning" | "Notice" | "Deprecated" | "User Warning" | "User Notice" | "User Deprecated" | "Startup" | "Core Warning" | "Compile Warning" | "Strict Standards") => Level::Warn,
                    _ => Level::Info,
                };
                return of(stamp(&c[3], month(&c[2]), &c[1], &c[4], zone(c.get(5).map_or("", |z| z.as_str()), local)), level, c[6].strip_prefix("PHP ").unwrap_or(&c[6]));
            }
            // Apache
            let c = re!(r"^\[[A-Z][a-z]{2} ([A-Z][a-z]{2}) +(\d+) (\d\d:\d\d:\d\d(?:\.\d+)?) (\d{4})\] \[(?:\w*:)?(\w+)\] (?:\[(?:pid|client|remote) [^\]]*\] )*(.*)$").captures(l)?;
            of(stamp(&c[4], month(&c[1]), &c[2], &c[3], local), Level::of(&c[5]).unwrap_or(Level::Info), &c[6])
        }
        b'{' => {
            // MongoDB
            let j: serde_json::Value = serde_json::from_str(l).ok()?;
            let c = re!(r"^(\d{4})-(\d\d)-(\d\d)T(\d\d:\d\d:\d\d\.\d+)(\S+)$").captures(j["t"]["$date"].as_str()?)?;
            let why = ["error", "errmsg", "reason"].iter().find_map(|k| j["attr"][k].as_str().or(j["attr"][k]["errmsg"].as_str())).map(|e| format!(": {e}")).unwrap_or_default();
            of(stamp(&c[1], num(&c[2]), &c[3], &c[4], zone(&c[5], local)), Level::of(j["s"].as_str()?)?, &format!("{}{why}", j["msg"].as_str()?))
        }
        b't' => {
            // Mailpit
            let c = re!(r#"^time="(\d{4})[/-](\d\d)[/-](\d\d)[ T](\d\d:\d\d:\d\d)([^"]*)" level=(\w+) msg="?(.*?)"?$"#).captures(l)?;
            of(stamp(&c[1], num(&c[2]), &c[3], &c[4], zone(&c[5], local)), Level::of(&c[6]).unwrap_or(Level::Info), &c[7].replace("\\\"", "\""))
        }
        b'0'..=b'9' => {
            // Nginx
            if let Some(c) = re!(r"^(\d{4})/(\d\d)/(\d\d) (\d\d:\d\d:\d\d) \[(\w+)\] (?:\d+#\d+: )?(?:\*\d+ )?(.*)$").captures(l) {
                return of(stamp(&c[1], num(&c[2]), &c[3], &c[4], local), Level::of(&c[5]).unwrap_or(Level::Info), &c[6]);
            }
            // Redis
            if let Some(c) = re!(r"^\d+:[A-Z] (\d+) ([A-Z][a-z]{2}) (\d{4}) (\d\d:\d\d:\d\d\.\d+) ([.\-*#]) (.*)$").captures(l) {
                return of(stamp(&c[3], month(&c[2]), &c[1], &c[4], local), match &c[5] { "." => Level::Debug, "#" => Level::Warn, _ => Level::Info }, &c[6]);
            }
            // MySQL, MariaDB, PostgreSQL, Meilisearch and queue workers all begin with the date and differ after it.
            let c = re!(r"^(\d{4})-(\d\d)-(\d\d)[T ] ?(\d?\d:\d\d:\d\d(?:[.,]\d+)?)(Z|[+-]\d\d:\d\d| [+-]\d\d(?::?\d\d)?| [A-Z]{2,5}\b)?\s*(.*)$").captures(l)?;
            let (mut z, mut rest) = (c.get(5).map_or("", |z| z.as_str()).trim().to_string(), c[6].to_string());
            // A word after the time is a zone only in front of PostgreSQL's process number.
            if !z.is_empty() && z.bytes().all(|b| b.is_ascii_uppercase()) && z != "Z" && !rest.starts_with('[') { rest = format!("{z} {rest}"); z.clear(); }
            let at = stamp(&c[1], num(&c[2]), &c[3], &c[4], zone(&z, local));
            if let Some(m) = re!(r"^\d+ \[(\w+)\] (?:\[MY-\d+\] )?(?:\[(\w+)\] )?(.*)$").captures(&rest) { return of(at, Level::of(&m[1]).unwrap_or(Level::Info), &m[3]); }
            if let Some(m) = re!(r"^(?:\[\d+\] )?([A-Z]+\d?):? +(.*)$").captures(&rest) && let Some(level) = Level::of(&m[1]) { return of(at, level, &m[2]); }
            of(at, if rest.trim_end().ends_with(" FAIL") { Level::Error } else { Level::Info }, &rest)
        }
        _ => None,
    }
}

/// One line of an access log: Nginx's and Apache's usual form or the ones in `webconf.rs`.
fn request(l: &str, local: UtcOffset) -> Option<(i64, Option<String>, Http)> {
    let own = re!(r#"^\S+ \[([^\]]+)\] (\S+) "((?:[^"\\]|\\.)*)" (\d{3}) \S+(?: (\d+))?$"#);
    let usual = re!(r#"^\S+ \S+ .*?\[([^\]]+)\] "((?:[^"\\]|\\.)*)" (\d{3}) \S+(?: "(?:[^"\\]|\\.)*" "(?:[^"\\]|\\.)*"(?: (\S+) ([\d.]+))?)?$"#);
    let (time, host, line, status, ms) = if let Some(c) = own.captures(l) {
        (c[1].to_string(), Some(c[2].to_string()), c[3].to_string(), c[4].parse().ok()?, c.get(5).and_then(|n| n.as_str().parse::<u64>().ok()).map(|n| (n / 1000) as u32))
    } else {
        let c = usual.captures(l)?;
        (c[1].to_string(), c.get(4).map(|h| h.as_str().to_string()), c[2].to_string(), c[3].parse().ok()?, c.get(5).and_then(|n| n.as_str().parse::<f64>().ok()).map(|s| (s * 1000.0).round() as u32))
    };
    let c = re!(r"^(\d\d)/([A-Z][a-z]{2})/(\d{4}):(\d\d:\d\d:\d\d) ?(\S*)$").captures(&time)?;
    let at = stamp(&c[3], month(&c[2]), &c[1], &c[4], zone(&c[5], local))?;
    let mut w = line.splitn(3, ' ');
    let (method, path) = (w.next().unwrap_or(""), w.next());
    let (method, path) = match path { Some(p) if method.bytes().all(|b| b.is_ascii_uppercase()) => (method.to_string(), p.to_string()), _ => (String::new(), line.clone()) };
    Some((at, host.filter(|h| !matches!(h.as_str(), "-" | "")), Http { method, path, status, ms }))
}

/// Colour codes and other control characters gone; tabs and line ends stay.
fn plain(s: &str) -> String {
    let s = if s.contains('\x1b') { re!(r"\x1b(?:\[[0-9;?]*[ -/]*[@-~]|\][^\x07]*\x07|.)").replace_all(s, "").into_owned() } else { s.to_string() };
    if s.contains(|c: char| c.is_control() && c != '\n' && c != '\t') { s.replace(|c: char| c.is_control() && c != '\n' && c != '\t', "") } else { s }
}

// ---- Reading a file -----------------------------------------------------------------------------

/// What a log file is, from its name and place.
#[derive(Clone, PartialEq, Debug)]
pub struct About { pub kind: Kind, pub source: String, pub origin: String,
    /// Every line that has no time belongs to the entry before it, as in error logs with stack traces.
    joined: bool }

/// Entries of one log text. `mtime` stands in where no line has a time; `cut` says the first line is only the rest of one.
fn parse(text: &str, about: &About, file: Option<&Arc<Path>>, base: u64, mtime: i64, cut: bool, local: UtcOffset, bare: UtcOffset) -> Vec<Arc<Entry>> {
    let mut out: Vec<Entry> = vec![];
    let (mut at, mut dated) = (base, false);
    for (i, whole) in text.split_inclusive('\n').enumerate() {
        let line = plain(whole.trim_end());
        let line = line.as_str();
        let id = { let mut h = std::hash::DefaultHasher::new(); (file, at, line).hash(&mut h); h.finish() };
        at += whole.len() as u64;
        if (cut && i == 0) || line.is_empty() && out.is_empty() { continue; }
        let mut e = Entry { at: out.last().map_or(mtime, |e| e.at), timed: true, level: Level::Info, kind: about.kind, source: about.source.clone(), origin: about.origin.clone(), message: String::new(), raw: line.into(), http: None, file: file.cloned(), id };
        if about.kind == Kind::Request {
            let Some((at, host, h)) = request(line, local) else { continue };
            e.at = at;
            if let Some(h) = host { e.origin = h; }
            e.level = if h.status >= 500 { Level::Error } else if h.status >= 400 || h.ms.is_some_and(|m| m >= SLOW) { Level::Warn } else { Level::Info };
            e.message = format!("{} {} => {}{}", h.method, h.path, h.status, h.ms.map(|m| format!(" ({m} ms)")).unwrap_or_default()).trim_start().into();
            e.http = Some(h);
        } else if let Some(h) = head(line.trim_start(), local, bare) {
            (e.at, e.level, e.message) = (h.at, h.level, h.message);
            dated = true;
        } else {
            // A trace or the further lines of a message.
            let more = about.joined || dated && (line.is_empty() || line.starts_with(['\t', '#']));
            if more && let Some(l) = out.last_mut() {
                if l.raw.len() + line.len() < MAX_RAW { l.raw.push('\n'); l.raw.push_str(line); }
                continue;
            }
            if about.joined && cut || line.trim().is_empty() { continue; }
            e.timed = false;
            e.message = line.trim().into();
            let w = e.message.trim_start_matches(['×', ' ', '[']).to_ascii_lowercase();
            if e.message.starts_with('×') || ["error", "fatal", "npm err", "exception"].iter().any(|k| w.starts_with(k)) { e.level = Level::Error; } else if w.starts_with("warn") || w.starts_with("npm warn") { e.level = Level::Warn; }
        }
        if e.message.is_empty() { e.message = "–".into(); }
        e.message = e.message.replace('\t', " ");
        if e.raw.len() > MAX_RAW { let mut n = MAX_RAW; while !e.raw.is_char_boundary(n) { n -= 1; } e.raw.truncate(n); }
        out.push(e);
    }
    for e in &mut out { e.raw.truncate(e.raw.trim_end().len()); }
    out.into_iter().map(Arc::new).collect()
}

/// Sunucuk's own lines, "10:37:20  [nginx] ✓ …", kept in memory since it was started; they carry no date.
fn parse_own(lines: &[String], now: OffsetDateTime) -> Vec<Arc<Entry>> {
    let (mut day, mut later) = (now.date(), now.time());
    let mut out: Vec<Arc<Entry>> = lines.iter().rev().filter_map(|l| {
        let (clock, text) = l.split_once("  ")?;
        let mut n = clock.split(':').filter_map(|n| n.parse::<u8>().ok());
        let tod = Time::from_hms(n.next()?, n.next()?, n.next()?).ok()?;
        if tod > later { day = day.previous_day()?; }
        later = tod;
        let text = plain(text);
        let first = text.lines().next().unwrap_or("").trim();
        let (tag, message) = first.strip_prefix('[').and_then(|r| r.split_once(']')).filter(|(k, _)| *k == "laravel" || packages::kind(k).is_some()).unwrap_or(("", first));
        let source = if tag.is_empty() { "Sunucuk".into() } else { title(tag) };
        let level = if message.trim_start().starts_with('×') { Level::Error } else { Level::Info };
        let mut h = std::hash::DefaultHasher::new();
        (day, l).hash(&mut h);
        Some(Arc::new(Entry { at: (PrimitiveDateTime::new(day, tod).assume_offset(now.offset()).unix_timestamp_nanos() / 1_000_000) as i64, timed: true, level, kind: Kind::Own, origin: source.clone(), source,
            message: message.trim().into(), raw: text.clone(), http: None, file: None, id: h.finish() }))
    }).collect();
    out.reverse();
    out
}

fn title(kind: &str) -> String { if kind == "laravel" { "Laravel".into() } else { packages::kind(kind).map_or(kind, |k| k.title).into() } }

/// `sites` are (id, name) of the projects.
fn about(stem: &str, sites: &[(String, String)]) -> About {
    let it = |kind, source: String, origin: String, joined| About { kind, source, origin, joined };
    if let Some((site, worker)) = stem.strip_prefix("lara_").and_then(|r| r.rsplit_once('_')) {
        let name = sites.iter().find(|s| s.0 == site).map_or(site, |s| &s.1);
        let w = laravel::WORKERS.iter().find(|w| w.id == worker).map_or(worker, |w| t(w.title.0, w.title.1));
        return it(Kind::Project, w.split(" (").next().unwrap_or(w).into(), name.into(), false);
    }
    if let Some(p) = stem.strip_prefix("proc_") { return it(Kind::Service, p.into(), p.into(), false); }
    if stem.ends_with("_access") { let k = title(stem.trim_end_matches("_access")); return it(Kind::Request, "HTTP".into(), k, false); }
    let k = title(stem.split('_').next().unwrap_or(stem));
    it(Kind::Service, k.clone(), k, stem.ends_with("_error") || stem.ends_with("_errors"))
}

/// Laravel writes times in the zone of `config/app.php`, which is UTC unless the project says otherwise.
fn in_utc(dir: &Path) -> bool {
    let read = |f: &str| fs::read_to_string(dir.join(f)).unwrap_or_default();
    let c = read("config/app.php");
    let c = re!(r#"(?m)^\s*['"]timezone['"]\s*=>\s*(env\(\s*['"]APP_TIMEZONE['"]\s*,\s*)?['"]([^'"]+)['"]"#).captures(&c);
    let own = if c.as_ref().is_none_or(|c| c.get(1).is_some()) { laravel::env_get(&read(".env"), "APP_TIMEZONE").filter(|z| !z.is_empty()) } else { None };
    matches!(own.as_deref().or(c.as_ref().map(|c| c.get(2).unwrap().as_str())).unwrap_or("UTC"), "UTC" | "GMT" | "Etc/UTC" | "Z")
}

// ---- All files together -------------------------------------------------------------------------

#[derive(Clone, PartialEq, Debug)]
pub struct LogFile { pub path: Arc<Path>, pub about: About, pub size: u64 }

impl LogFile {
    pub fn name(&self) -> String { let n = self.path.file_name().unwrap_or_default().to_string_lossy(); if self.about.source == "Laravel" { format!("{} · {n}", self.about.origin) } else { n.into_owned() } }
}

#[derive(Default, Clone)]
pub struct Snapshot {
    /// Goes up when something was written.
    pub rev: u64,
    /// Oldest first.
    pub entries: Arc<Vec<Arc<Entry>>>,
    pub files: Vec<LogFile>,
    pub warnings_day: usize,
    pub errors_today: usize,
    pub requests_15: usize,
}

type Known = (SystemTime, u64, Vec<Arc<Entry>>);

/// Remembers what it read, so only files that changed are read again.
#[derive(Default)]
pub struct Reader { known: HashMap<Arc<Path>, Known>, own: (usize, Option<String>), last: Snapshot }

pub fn files(app: &App) -> Vec<LogFile> {
    let ids: Vec<(String, String)> = app.sites.iter().map(|s| (webconf::site_id(s), s.name.clone())).collect();
    let is_log = |p: &Path| p.extension().is_some_and(|e| e == "log");
    let mut v: Vec<LogFile> = fs::read_dir(app.paths.logs()).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| is_log(p)).map(|p| {
        LogFile { about: about(&p.file_stem().unwrap_or_default().to_string_lossy(), &ids), size: 0, path: p.into() }
    }).collect();
    v.extend(app.sites.iter().filter(|s| laravel::is_laravel(s)).filter_map(|s| Some(LogFile { about: About { kind: Kind::Project, source: "Laravel".into(), origin: s.name.clone(), joined: true }, size: 0, path: laravel::log_file(s)?.into() })));
    for f in &mut v { f.size = fs::metadata(&f.path).map_or(0, |m| m.len()); }
    v.sort_by(|a, b| (a.about.kind as u8, &a.path).cmp(&(b.about.kind as u8, &b.path)));
    v
}

impl Reader {
    /// Forgets what it knows, so everything is read again.
    pub fn forget(&mut self) { self.known.clear(); self.own = Default::default(); self.last.rev += 1; }

    pub fn read(&mut self, app: &App, own: &[String]) -> Snapshot {
        let now = OffsetDateTime::now_local().unwrap_or_else(|_| OffsetDateTime::now_utc());
        let files = files(app);
        let mut changed = files.len() != self.last.files.len() || (own.len(), own.last()) != (self.own.0, self.own.1.as_ref());
        for f in &files {
            let Ok(m) = fs::metadata(&f.path) else { continue };
            let when = m.modified().unwrap_or(SystemTime::UNIX_EPOCH);
            if self.known.get(&f.path).is_some_and(|k| (k.0, k.1) == (when, m.len())) { continue; }
            let bare = if f.about.source == "Laravel" && app.sites.iter().find(|s| s.name == f.about.origin).is_none_or(|s| in_utc(&s.dir)) { UtcOffset::UTC } else { now.offset() };
            let mtime = when.duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64);
            let (text, from) = tail(&f.path);
            self.known.insert(f.path.clone(), (when, m.len(), parse(&text, &f.about, Some(&f.path), from, mtime, from > 0, now.offset(), bare)));
            changed = true;
        }
        let before = self.known.len();
        self.known.retain(|p, _| files.iter().any(|f| f.path == *p));
        if changed || before != self.known.len() {
            self.own = (own.len(), own.last().cloned());
            let mut all: Vec<Arc<Entry>> = files.iter().filter_map(|f| self.known.get(&f.path)).flat_map(|k| k.2.iter().cloned()).chain(parse_own(own, now)).collect();
            all.sort_by_key(|e| e.at);
            let extra = all.len().saturating_sub(MAX_ENTRIES);
            all.drain(..extra);
            self.last.entries = Arc::new(all);
            self.last.rev += 1;
        }
        let ms = millis(now);
        let midnight = midnight(now);
        let shown = |e: &&Arc<Entry>| Tab::Services.holds(e);
        let l = &mut self.last;
        l.warnings_day = l.entries.iter().filter(shown).filter(|e| e.level == Level::Warn && e.at >= ms - DAY).count();
        l.errors_today = l.entries.iter().filter(shown).filter(|e| e.level == Level::Error && e.at >= midnight).count();
        l.requests_15 = l.entries.iter().filter(|e| e.kind == Kind::Request && e.at >= ms - 15 * 60_000).count();
        l.files = files;
        l.clone()
    }
}

/// The end of a file and the place in it where that begins.
fn tail(path: &Path) -> (String, u64) {
    let mut buf = vec![];
    let mut from = 0;
    if let Ok(mut f) = fs::File::open(path) {
        from = f.metadata().map_or(0, |m| m.len()).saturating_sub(TAIL);
        let _ = f.seek(SeekFrom::Start(from));
        let _ = f.take(2 * TAIL).read_to_end(&mut buf);
    }
    (String::from_utf8_lossy(&buf).into_owned(), from)
}

pub const DAY: i64 = 86_400_000;
pub fn millis(t: OffsetDateTime) -> i64 { (t.unix_timestamp_nanos() / 1_000_000) as i64 }
fn midnight(t: OffsetDateTime) -> i64 { millis(t.replace_time(Time::MIDNIGHT)) }

/// "2026-12-24 10:37:20.211" in local time; without the fraction where the log has none.
pub fn time_text(at: i64, local: UtcOffset) -> String {
    let Ok(d) = OffsetDateTime::from_unix_timestamp_nanos(at as i128 * 1_000_000).map(|d| d.to_offset(local)) else { return String::new() };
    let ms = if d.millisecond() == 0 { String::new() } else { format!(".{:03}", d.millisecond()) };
    format!("{}-{:02}-{:02} {:02}:{:02}:{:02}{ms}", d.year(), d.month() as u8, d.day(), d.hour(), d.minute(), d.second())
}

pub fn local() -> UtcOffset { UtcOffset::current_local_offset().unwrap_or(UtcOffset::UTC) }

// ---- Choosing -----------------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq, Hash, Default, Debug)]
pub enum Tab { #[default] Services, Projects, Own, Requests }

impl Tab {
    pub fn holds(self, e: &Entry) -> bool {
        match self {
            // What Sunucuk did with a service belongs to that service too.
            Tab::Services => e.kind != Kind::Own || e.source != "Sunucuk",
            Tab::Projects => e.kind == Kind::Project,
            Tab::Own => e.kind == Kind::Own,
            Tab::Requests => e.kind == Kind::Request,
        }
    }
    /// What the first filter chooses between: projects and hosts by name, everything else by service.
    pub fn group(self, e: &Entry) -> &str { match self { Tab::Projects | Tab::Requests => &e.origin, _ => &e.source } }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Default, Debug)]
pub enum Period { Quarter, Hour, Today, #[default] Day, Week, All }

impl Period {
    pub const ALL: [Period; 6] = [Period::Quarter, Period::Hour, Period::Today, Period::Day, Period::Week, Period::All];
    fn since(self, now: OffsetDateTime) -> i64 {
        let n = millis(now);
        match self { Period::Quarter => n - 15 * 60_000, Period::Hour => n - 3_600_000, Period::Today => midnight(now), Period::Day => n - DAY, Period::Week => n - 7 * DAY, Period::All => i64::MIN }
    }
}

#[derive(Clone, PartialEq, Eq, Hash, Default, Debug)]
pub struct Filter { pub tab: Tab, pub group: Option<String>, pub file: Option<PathBuf>, pub level: Option<Level>, pub period: Period, pub query: String }

impl Filter {
    /// Matching entries, and what the first filter can choose from.
    pub fn apply(&self, all: &[Arc<Entry>], now: OffsetDateTime) -> (Vec<Arc<Entry>>, Vec<String>) {
        let (since, q) = (self.period.since(now), self.query.trim().to_lowercase());
        let mut groups = BTreeSet::new();
        let rows = all.iter().filter(|e| {
            let mine = self.tab.holds(e);
            if mine && !groups.contains(self.tab.group(e)) { groups.insert(self.tab.group(e).to_string()); }
            (match &self.file { Some(f) => e.file.as_deref() == Some(f.as_path()), None => mine && self.group.as_ref().is_none_or(|g| g == self.tab.group(e)) })
                && self.level.is_none_or(|l| l == e.level) && e.at >= since
                && (q.is_empty() || [&e.message, &e.source, &e.origin, &e.raw].iter().any(|s| s.to_lowercase().contains(&q)))
        }).cloned().collect();
        (rows, groups.into_iter().collect())
    }
}

/// Plain text of entries, for a file or the clipboard.
pub fn export(list: &[Arc<Entry>], local: UtcOffset) -> String {
    let mut s = String::new();
    for e in list {
        let from = if e.origin == e.source { e.source.clone() } else { format!("{} ({})", e.source, e.origin) };
        s += &format!("{}  {:<5}  {from}  {}\r\n", if e.timed { time_text(e.at, local) } else { "-".into() }, e.level.name(), e.message);
        for l in e.raw.lines().skip(1) { s += &format!("    {l}\r\n"); }
    }
    s
}

// ---- Stack traces -------------------------------------------------------------------------------

#[derive(Clone, PartialEq, Debug)]
pub struct Frame { pub path: String, pub line: u32 }

#[derive(Clone, PartialEq, Debug)]
pub struct Trace { pub class: Option<String>, pub text: String, pub frames: Vec<Frame> }

/// Exception, message and places in the code, as far as the entry names them.
pub fn trace(e: &Entry) -> Trace {
    let raw = &e.raw;
    let class = re!(r"\[object\] \(([\w\\]+)\(code").captures(raw).or_else(|| re!(r"Uncaught (?:exception )?'?([A-Za-z_][\w\\]*)'?: ").captures(raw)).map(|c| c[1].replace("\\\\", "\\"));
    let mut frames: Vec<Frame> = vec![];
    let mut add = |path: &str, line: &str| if let Ok(line) = line.parse() { let f = Frame { path: path.replace("\\\\", "\\"), line }; if !frames.contains(&f) { frames.push(f); } };
    let first = raw.lines().next().unwrap_or("");
    if let Some(c) = re!(r" at ((?:[A-Za-z]:|/)[^:\n]+):(\d+)\)").captures(first).or_else(|| re!(r" in ((?:[A-Za-z]:|/)[^:\n]+?)(?::| on line )(\d+)$").captures(first)) { add(&c[1], &c[2]); }
    for c in re!(r"(?m)^#\d+ (.+?)\((\d+)\):").captures_iter(raw) { add(&c[1], &c[2]); }
    let short = |c: &str| c.rsplit('\\').next().unwrap_or(c).to_string();
    let mut text = e.message.clone();
    if let Some(m) = re!(r"Uncaught (?:exception )?'?[\w\\]+'?: (.*?)(?: in (?:[A-Za-z]:|/)[^:]+:\d+)?$").captures(&e.message) { text = m[1].into(); }
    else if let Some(m) = re!(r"^(.*) in (?:[A-Za-z]:|/)[^:]+ on line \d+$").captures(&e.message) { text = m[1].into(); }
    Trace { class: class.as_deref().map(short), text, frames }
}

/// A place from a log as it is shown, and the file it may stand for. Logs can hold anything, so only paths inside one of the
/// project folders count; a project that was moved is found again by the name of its folder.
pub fn locate(path: &str, roots: &[PathBuf]) -> (String, Option<PathBuf>) {
    let p = path.replace('/', "\\");
    let safe = |r: &str| !r.is_empty() && !r.contains(':') && Path::new(r).components().all(|c| matches!(c, Component::Normal(_)));
    let low = p.to_ascii_lowercase();
    let show = |r: &str| r.replace('\\', "/");
    for root in roots {
        let r = root.to_string_lossy().replace('/', "\\").trim_end_matches('\\').to_ascii_lowercase() + "\\";
        if low.starts_with(&r) && let Some(rest) = p.get(r.len()..) && safe(rest) { return (show(rest), Some(root.join(rest))); }
    }
    for root in roots {
        let Some(name) = root.file_name() else { continue };
        let key = format!("\\{}\\", name.to_string_lossy().to_ascii_lowercase());
        if let Some(i) = low.find(&key) && let Some(rest) = p.get(i + key.len()..) && safe(rest) { return (show(rest), Some(root.join(rest))); }
    }
    (show(&p), None)
}

/// Arguments that open a file at a line in an editor from `env::editors`.
pub fn editor_args(editor: &str, file: &Path, line: u32) -> Vec<OsString> {
    if editor == "PhpStorm" { return vec!["--line".into(), line.to_string().into(), file.into()]; }
    let mut at = file.as_os_str().to_owned();
    at.push(format!(":{line}"));
    vec!["-g".into(), at]
}

// ---- Keeping and clearing -----------------------------------------------------------------------

fn pin_file(p: &Paths) -> PathBuf { p.etc().join("pinned-logs.json") }
pub fn load_pins(p: &Paths) -> Vec<Entry> { fs::read(pin_file(p)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default() }
pub fn save_pins(p: &Paths, pins: &[Entry]) -> Result<()> { write_if_changed(&pin_file(p), &serde_json::to_string_pretty(pins)?).map(|_| ()) }

/// Empties log files. Anything that is not a log of Sunucuk or of a project is refused.
pub fn clear(app: &App, list: &[PathBuf]) -> Result<()> {
    let ok = files(app);
    let mut errors = vec![];
    for p in list {
        let plain = fs::symlink_metadata(p).is_ok_and(|m| m.is_file());
        if !plain || !ok.iter().any(|f| *f.path == **p) { errors.push(format!("{}: {}", p.display(), t("bir kayıt dosyası değil", "not a log file"))); continue; }
        // Services keep the file open for appending, so it is emptied and not deleted.
        if let Err(e) = fs::OpenOptions::new().write(true).truncate(true).open(p).with_context(|| p.display().to_string()) { errors.push(format!("{e:#}")); continue; }
        if p.parent() == Some(app.paths.logs().as_path()) { let _ = fs::remove_file(p.with_extension("log.old")); }
    }
    if errors.is_empty() { Ok(()) } else { bail!("{}", errors.join("\n")) }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TR: UtcOffset = time::macros::offset!(+3);
    fn read(text: &str, kind: Kind, joined: bool) -> Vec<Arc<Entry>> {
        parse(text, &About { kind, source: "X".into(), origin: "X".into(), joined }, None, 0, 0, false, TR, UtcOffset::UTC)
    }
    /// Local time, level and message of the first entry.
    fn one(text: &str) -> (String, Level, String) { let e = &read(text, Kind::Service, true)[0]; (time_text(e.at, TR), e.level, e.message.clone()) }
    fn is(line: &str, time: &str, level: Level, message: &str) { assert_eq!(one(line), (time.into(), level, message.into()), "{line}"); }

    #[test]
    fn each_program_writes_its_own_way() {
        use Level::*;
        is(r#"2026/12/24 10:35:07 [error] 15312#15276: *5 connect() failed, client: 127.0.0.1"#, "2026-12-24 10:35:07", Error, "connect() failed, client: 127.0.0.1");
        is("2026/12/24 10:35:07 [warn] 1#2: conflicting server name", "2026-12-24 10:35:07", Warn, "conflicting server name");
        is("[Thu Dec 24 10:37:20.211302 2026] [mpm_winnt:notice] [pid 19524:tid 376] AH00455: Apache/2.4.72", "2026-12-24 10:37:20.211", Info, "AH00455: Apache/2.4.72");
        is("[Thu Dec 24 10:37:22.292483 2026] [core:error] [pid 20656:tid 1736] [client 127.0.0.1:64690] AH10244: invalid URI path (/%)", "2026-12-24 10:37:22.292", Error, "AH10244: invalid URI path (/%)");
        is("[24-Dec-2026 07:35:45 UTC] PHP Warning:  Undefined variable $a in C:\\www\\a.php on line 1", "2026-12-24 10:35:45", Warn, "Warning:  Undefined variable $a in C:\\www\\a.php on line 1");
        is("[24-Dec-2026 10:35:45 Europe/Istanbul] elle yazilan", "2026-12-24 10:35:45", Info, "elle yazilan");
        is("2026-12-24T07:34:48.022268Z 0 [Warning] [MY-010068] [Server] CA certificate ca.pem is self signed.", "2026-12-24 10:34:48.022", Warn, "CA certificate ca.pem is self signed.");
        is("2026-12-24T10:34:32.858045+03:00 0 [System] [MY-015015] [Server] MySQL Server - start.", "2026-12-24 10:34:32.858", Info, "MySQL Server - start.");
        is("2026-12-24  9:05:01 0 [ERROR] InnoDB: The log is broken", "2026-12-24 09:05:01", Error, "InnoDB: The log is broken");
        is("2026-12-24 10:37:32.524 +03 [4152] LOG:  starting PostgreSQL 19.0", "2026-12-24 10:37:32.524", Info, "starting PostgreSQL 19.0");
        is("2026-12-24 07:37:32.524 UTC [4152] FATAL:  role \"x\" does not exist", "2026-12-24 10:37:32.524", Error, "role \"x\" does not exist");
        is(r#"{"t":{"$date":"2026-12-24T10:37:34.369+03:00"},"s":"W",  "c":"CONTROL", "id":22120, "ctx":"x","msg":"Access control is off","attr":{}}"#, "2026-12-24 10:37:34.369", Warn, "Access control is off");
        is(r#"time="2026/12/24 10:37:25" level=info msg="[smtpd] starting on 127.0.0.1:11425 (no encryption)""#, "2026-12-24 10:37:25", Info, "[smtpd] starting on 127.0.0.1:11425 (no encryption)");
        is("8212:M 24 Dec 2026 10:37:25.120 * Ready to accept connections", "2026-12-24 10:37:25.120", Info, "Ready to accept connections");
        is("2026-12-24T07:37:25.120331Z  WARN actix_server: slow start", "2026-12-24 10:37:25.120", Warn, "actix_server: slow start");
        is("  2026-12-24 10:37:25 App\\Jobs\\Send ........ 12ms FAIL", "2026-12-24 10:37:25", Error, "App\\Jobs\\Send ........ 12ms FAIL");
        is("[2026-12-24 07:12:04] local.WARNING: No sender {\"a\":1}", "2026-12-24 10:12:04", Warn, "No sender");
        is("[2026-12-24T07:12:04.5+00:00] production.CRITICAL: Down", "2026-12-24 10:12:04.500", Error, "Down");
    }

    #[test]
    fn requests_of_both_servers() {
        let l = concat!(r#"127.0.0.1 - - [24/Dec/2026:10:35:45 +0300] "GET /yavas.php HTTP/1.1" 200 15 "-" "curl/8.21.0" portfolyo.localhost 1.261"#, "\n",
            r#"127.0.0.1 - - [24/Dec/2026:10:35:46 +0300] "GET /eski HTTP/1.1" 502 150 "-" "a \"b\" c""#, "\n",
            r#"127.0.0.1 [24/Dec/2026:10:37:22 +0300] portfolyo.localhost "GET /yok.css HTTP/1.1" 404 236 5369"#, "\n",
            r#"::1 [24/Dec/2026:10:37:23 +0300] a.localhost "POST /api HTTP/1.1" 200 -"#, "\n",
            r#"127.0.0.1 - - [24/Dec/2026:10:37:24 +0300] "\x16\x03\x01" 400 150 "-" "-" localhost 0.000"#, "\nnot a request\n");
        let e = read(l, Kind::Request, false);
        let h = |i: usize| { let e: &Entry = &e[i]; let h = e.http.clone().unwrap(); (e.origin.clone(), h.method, h.path, h.status, h.ms, e.level) };
        assert_eq!(e.len(), 5);
        assert_eq!(h(0), ("portfolyo.localhost".into(), "GET".into(), "/yavas.php".into(), 200, Some(1261), Level::Warn));
        assert_eq!(h(1), ("X".into(), "GET".into(), "/eski".into(), 502, None, Level::Error));
        assert_eq!(h(2), ("portfolyo.localhost".into(), "GET".into(), "/yok.css".into(), 404, Some(5), Level::Warn));
        assert_eq!(h(3), ("a.localhost".into(), "POST".into(), "/api".into(), 200, None, Level::Info));
        assert_eq!((h(4).1.as_str(), h(4).3, e[0].message.as_str()), ("", 400, "GET /yavas.php => 200 (1261 ms)"));
    }

    const LARAVEL: &str = "[2026-12-23 09:32:11] local.ERROR: SQLSTATE[23000]: Duplicate entry {\"exception\":\"[object] (Illuminate\\\\Database\\\\UniqueConstraintViolationException(code: 23000): SQLSTATE[23000]: Duplicate at C:\\\\www\\\\blog\\\\vendor\\\\x\\\\Connection.php:822)\n[stacktrace]\n#0 C:\\www\\blog\\vendor\\x\\Connection.php(822): run()\n#1 C:\\www\\blog\\app\\UserController.php(57): create()\n#2 {main}\n\"} \n[2026-12-23 09:32:12] local.INFO: next\n";

    #[test]
    fn traces_stay_with_their_entry() {
        let e = read(LARAVEL, Kind::Project, true);
        assert_eq!((e.len(), e[0].has_trace(), e[1].has_trace()), (2, true, false));
        let t = trace(&e[0]);
        assert_eq!((t.class.as_deref(), t.text.as_str()), (Some("UniqueConstraintViolationException"), "SQLSTATE[23000]: Duplicate entry"));
        assert_eq!(t.frames, [Frame { path: r"C:\www\blog\vendor\x\Connection.php".into(), line: 822 }, Frame { path: r"C:\www\blog\app\UserController.php".into(), line: 57 }]);
        let p = "[24-Dec-2026 07:35:44 UTC] PHP Fatal error:  Uncaught RuntimeException: Olmadı: x in C:\\w\\hata.php:2\nStack trace:\n#0 C:\\w\\hata.php(3): Depo->kaydet('x')\n#1 {main}\n  thrown in C:\\w\\hata.php on line 2\n";
        let t = trace(&read(p, Kind::Service, true)[0]);
        assert_eq!((t.class.as_deref(), t.text.as_str(), t.frames.iter().map(|f| f.line).collect::<Vec<_>>()), (Some("RuntimeException"), "Olmadı: x", vec![2, 3]));
        let t = trace(&read("[24-Dec-2026 07:35:45 UTC] PHP Warning:  Undefined $a in C:\\w\\a.php on line 7", Kind::Service, true)[0]);
        assert_eq!((t.text.as_str(), t.frames[0].line), ("Warning:  Undefined $a", 7));
    }

    #[test]
    fn lines_without_a_time() {
        let e = read("  VITE v7 ready\n\n\x1b[31mError: port in use\x1b[0m\n", Kind::Project, false);
        assert_eq!(e.iter().map(|e| (e.timed, e.level, e.message.as_str())).collect::<Vec<_>>(), [(false, Level::Info, "VITE v7 ready"), (false, Level::Error, "Error: port in use")]);
        // The end of a big file starts in the middle of a line and of a trace.
        let cut = parse("half a line\n#4 x.php(1): y()\n2026/12/24 10:35:07 [warn] 1#2: ok\n", &About { kind: Kind::Service, source: "X".into(), origin: "X".into(), joined: true }, None, 9, 0, true, TR, TR);
        assert_eq!((cut.len(), cut[0].message.as_str()), (1, "ok"));
        assert_eq!(read("", Kind::Service, true).len(), 0);
    }

    #[test]
    fn own_lines_get_their_day() {
        let now = time::macros::datetime!(2026-12-24 00:10:00 +3);
        let e = parse_own(&["23:59:58  [nginx] ✓ Nginx 1.31 hazır :80".into(), "00:01:00  × olmadı\nayrıntı".into()], now);
        assert_eq!((time_text(e[0].at, TR), e[0].source.as_str(), e[0].message.as_str()), ("2026-12-23 23:59:58".into(), "Nginx", "✓ Nginx 1.31 hazır :80"));
        assert_eq!((time_text(e[1].at, TR), e[1].source.as_str(), e[1].level, e[1].raw.as_str()), ("2026-12-24 00:01:00".into(), "Sunucuk", Level::Error, "× olmadı\nayrıntı"));
    }

    #[test]
    fn files_tell_what_they_are() {
        let ids = [("blog".to_string(), "Blog".to_string())];
        let a = |s: &str| { let a = about(s, &ids); (a.kind, a.source, a.origin, a.joined) };
        assert_eq!(a("nginx_access"), (Kind::Request, "HTTP".into(), "Nginx".into(), false));
        assert_eq!(a("php_errors"), (Kind::Service, "PHP".into(), "PHP".into(), true));
        assert_eq!(a("php_php-8.4.29-nts"), (Kind::Service, "PHP".into(), "PHP".into(), false));
        assert_eq!((a("lara_blog_vite").1, a("lara_blog_vite").2), ("Vite".into(), "Blog".into()));
    }

    #[test]
    fn filters_choose() {
        let now = time::macros::datetime!(2026-12-23 13:00:00 +3);
        let e = read(LARAVEL, Kind::Project, true);
        let n = |f: Filter| f.apply(&e, now).0.len();
        let all = Filter { tab: Tab::Projects, ..Default::default() };
        assert_eq!((n(all.clone()), all.apply(&e, now).1), (2, vec!["X".to_string()]));
        assert_eq!((n(Filter { period: Period::Quarter, ..all.clone() }), n(Filter { level: Some(Level::Error), ..all.clone() }), n(Filter { query: "usercontroller".into(), ..all.clone() }), n(Filter { tab: Tab::Requests, ..all.clone() })), (0, 1, 1, 0));
        let x = export(&e, TR);
        assert!(x.starts_with("2026-12-23 12:32:11  ERROR  X  SQLSTATE[23000]: Duplicate entry\r\n    [stacktrace]\r\n") && x.ends_with("12:32:12  INFO   X  next\r\n"));
    }

    #[test]
    fn only_places_inside_projects_open() {
        let roots = [PathBuf::from(r"D:\www\blog"), PathBuf::from(r"D:\www")];
        let at = |p: &str| locate(p, &roots);
        assert_eq!(at(r"d:\WWW\Blog\app\A.php"), ("app/A.php".into(), Some(r"D:\www\blog\app\A.php".into())));
        assert_eq!(at("D:/www/x/a.php"), ("x/a.php".into(), Some(r"D:\www\x/a.php".replace('/', "\\").into())));
        assert_eq!(at(r"C:\old\blog\app\A.php"), ("app/A.php".into(), Some(r"D:\www\blog\app\A.php".into())));
        for bad in [r"D:\www\blog\..\..\x.exe", r"\\host\share\x.php", r"C:\Windows\x.exe", r"D:\www\blog\a.php:stream", r"\\host\blog\..\x"] { assert_eq!(at(bad).1, None, "{bad}"); }
        assert_eq!(editor_args("VS Code", Path::new("a.php"), 7), ["-g", "a.php:7"]);
        assert_eq!(editor_args("PhpStorm", Path::new("a.php"), 7), ["--line", "7", "a.php"]);
    }

    #[test]
    fn clearing_stays_inside() {
        let root = std::env::temp_dir().join(format!("sunucuk-logs-{}", std::process::id()));
        let app = App::open(Paths { root: root.clone() }).unwrap();
        let (mine, other) = (app.paths.logs().join("nginx_error.log"), root.join("other.log"));
        for f in [&mine, &other] { fs::write(f, "2026/12/24 10:35:07 [warn] 1#2: x\n").unwrap(); }
        assert_eq!(Reader::default().read(&app, &[]).entries.len(), 1);
        assert!(clear(&app, &[other.clone()]).is_err() && clear(&app, &[mine.clone()]).is_ok());
        assert_eq!((fs::metadata(&mine).unwrap().len(), fs::metadata(&other).unwrap().len() > 0), (0, true));
        let pin = Entry { file: None, id: 0, ..(*read(LARAVEL, Kind::Project, true)[0]).clone() };
        save_pins(&app.paths, &[pin.clone()]).unwrap();
        assert_eq!(load_pins(&app.paths), [pin]);
        fs::remove_dir_all(root).unwrap();
    }
}
