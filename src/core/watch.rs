//! Watches one Laravel site while it runs. PHP gets a file put in front of that site's scripts (`assets/watch.php`), which listens to the
//! framework's own events and sends them to a port on this computer that only exists meanwhile. The project itself is not touched.
//!
//! Everything it needs lies in `etc/watch`: the hook, a copy of the site's php.ini with one section for its folder, and `live`, which says
//! where to send to. Windows deletes `live` together with the process that opened it, so the hook is silent as soon as Sunucuk is gone.
use crate::{app::App, i18n::t, laravel, mask, services, packages::{Package, version_key}, paths::{Paths, fwd, write_if_changed}, php, seal, sites::Site, webconf, win};
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{collections::{BTreeMap, VecDeque}, ffi::OsString, fs, io::{BufRead, BufReader, Read, Write}, net::{Shutdown, TcpListener, TcpStream}, os::windows::fs::OpenOptionsExt,
    path::{Path, PathBuf}, sync::{Arc, Mutex, MutexGuard, atomic::{AtomicBool, AtomicU64, Ordering}}, time::{Duration, Instant}};

/// Requests, commands and jobs that are kept; older ones go first.
pub const KEEP: usize = 300;
const KEEP_BYTES: usize = 24 << 20;
const LINE: u64 = 2 << 20;
/// What the hook sends of one request at most is less than this.
const ENTRY_EVENTS: usize = 2000;
const ENTRY_BYTES: usize = 6 << 20;
const CONNECTIONS: usize = 64;
/// So many equal queries in one request count as repeated.
pub const REPEATED: usize = 3;

// ---- Switching on and off -------------------------------------------------------------------------

fn dir(p: &Paths) -> PathBuf { p.etc().join("watch") }
fn live_file(p: &Paths) -> PathBuf { dir(p).join("live") }

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Live { port: u16, secret: String, dir: String, pub site: String, pub pid: u32, exe: PathBuf, started: u64, since: u64 }

/// The site being watched, by this or another Sunucuk process.
pub fn current(p: &Paths) -> Option<Live> {
    let l: Live = serde_json::from_slice(&fs::read(live_file(p)).ok()?).ok()?;
    // After a power cut the file can still be there.
    (win::process_identity(l.pid)? == (l.exe.clone(), l.started)).then_some(l)
}

fn watched(app: &App) -> Option<&Site> {
    let l = current(&app.paths)?;
    app.sites.iter().find(|s| s.name == l.site)
}

/// Folder of the php.ini a PHP pool starts with instead of its own while it serves the watched site.
pub fn pool_ini(app: &App, pkg: &Package) -> Option<PathBuf> {
    let s = watched(app)?;
    (webconf::site_php(app, Some(s))? == pkg).then(|| dir(&app.paths).join(&pkg.name))
}

/// Writes that php.ini: the present one plus a section PHP uses for scripts below the site's folder only.
pub fn write_ini(app: &App, pkg: &Package) -> Result<()> {
    let (Some(to), Some(s)) = (pool_ini(app, pkg), watched(app)) else { return Ok(()) };
    let ini = fs::read_to_string(php::ini_path(&app.paths, pkg))?;
    write_if_changed(&to.join("php.ini"), &hooked(&ini, &fwd(&s.root), &fwd(&dir(&app.paths).join("hook.php"))))?;
    Ok(())
}

fn hooked(ini: &str, root: &str, hook: &str) -> String {
    format!("{}\r\n\r\n[PATH=\"{root}\"]\r\nauto_prepend_file = \"{hook}\"\r\n", ini.trim_end())
}

/// For php.exe started in the watched project: a folder with one more ini file. Nothing for other projects or while nobody watches.
pub fn cli_env(app: &App, site: Option<&Site>) -> Option<(String, OsString)> {
    let s = site?;
    if watched(app)?.name != s.name { return None; }
    let mut v = std::env::var_os("PHP_INI_SCAN_DIR").filter(|v| !v.is_empty()).map(|mut v| { v.push(";"); v }).unwrap_or_default();
    v.push(win::ascii_path(&dir(&app.paths).join("cli")));
    Some(("PHP_INI_SCAN_DIR".into(), v))
}

/// Whether a watcher that ended without cleaning up left its hook behind.
pub fn leftover(p: &Paths) -> bool { dir(p).is_dir() && current(p).is_none() }

/// Takes away what is left of a watcher that is gone. PHP pools that run with the hook start again without it.
pub fn sweep(app: &App) -> Result<()> {
    if !leftover(&app.paths) { return Ok(()); }
    let _ = fs::remove_file(live_file(&app.paths));
    let r = restart_pools(app, false);
    remove(&app.paths);
    r
}

fn remove(p: &Paths) {
    let d = dir(p);
    // The part that makes PHP look for the hook goes first; a php.exe that has just read it gets the time to load it.
    let _ = fs::remove_dir_all(d.join("cli"));
    std::thread::sleep(Duration::from_millis(400));
    let _ = fs::remove_dir_all(&d);
}

/// Running PHP pools that were started with a php.ini from the watch folder. `fallen`: also one that was killed meanwhile, as Git Bash does
/// with everything `snc watch` started when it is ended there; one that the user stopped stays off.
fn restart_pools(app: &App, fallen: bool) -> Result<()> {
    for e in fs::read_dir(dir(&app.paths)).into_iter().flatten().flatten().filter(|e| e.path().join("php.ini").is_file()) {
        let id = format!("php:{}", e.file_name().to_string_lossy());
        if app.pid(&id).is_some() || fallen && services::crashed(&app.paths, &id) { app.stop(&id); app.start(&id)?; }
    }
    Ok(())
}

/// Times this program watched before: workers started then carry the hook and find the new watcher by themselves.
static PAST: Mutex<Vec<(String, u64, u64)>> = Mutex::new(vec![]);

/// Now as Windows writes the start of a process: 100 ns since 1601.
fn clock() -> u64 { (time::OffsetDateTime::now_utc().unix_timestamp_nanos() / 100) as u64 + 116_444_736_000_000_000 }

/// Queue and scheduler processes of the watched site that were started before it was watched and cannot be heard.
pub fn deaf(app: &App) -> Vec<String> {
    let Some(s) = watched(app) else { return vec![] };
    let Some(at) = current(&app.paths).map(|l| l.since) else { return vec![] };
    let past = PAST.lock().unwrap();
    ["queue", "schedule"].iter().map(|w| laravel::worker_id(s, w)).filter(|id| app.pid(id).and_then(win::process_identity).is_some_and(|p| p.1 < at && !past.iter().any(|x| x.0 == s.name && (x.1..x.2).contains(&p.1)))).collect()
}

pub struct Watcher { pub site: String, app: App, live: Option<fs::File>, port: u16, shared: Arc<Shared> }

struct Shared { secret: String, stop: AtomicBool, data: Mutex<Data>, socks: Mutex<Vec<(u64, TcpStream)>>, wake: Box<dyn Fn() + Send + Sync> }

impl Watcher {
    /// `wake` is called after something arrived, not more often than ten times a second.
    pub fn start(app: &App, name: &str, wake: impl Fn() + Send + Sync + 'static) -> Result<Watcher> {
        let s = app.sites.iter().find(|s| s.name == name && laravel::is_laravel(s)).with_context(|| format!("{name}: {}", t("Laravel projesi değil", "not a Laravel project")))?;
        let pkg = laravel::site_php(app, s)?;
        if version_key(&pkg.name) < vec![7, 2] { bail!("{}", t("İzleyici için PHP 7.2 ya da daha yenisi gerekir.", "The watcher needs PHP 7.2 or newer.")); }
        if let Some(l) = current(&app.paths) { bail!("{}: {} (PID {})", l.site, t("zaten izleniyor", "is being watched already"), l.pid); }
        sweep(app)?;
        let listener = TcpListener::bind(("127.0.0.1", 0))?;
        let port = listener.local_addr()?.port();
        let secret = format!("{}{}{}{}", seal::token()?, seal::token()?, seal::token()?, seal::token()?);
        let d = dir(&app.paths);
        write_if_changed(&d.join("hook.php"), include_str!("../assets/watch.php"))?;
        let before = fs::read_to_string(php::ini_path(&app.paths, pkg)).ok().and_then(|i| php::directive(&i, "auto_prepend_file")).unwrap_or_default();
        write_if_changed(&d.join("cli").join("watch.ini"), &format!("auto_prepend_file = \"{}\"\r\nsunucuk.before = \"{before}\"\r\n", fwd(&d.join("hook.php"))))?;
        let pid = std::process::id();
        let (exe, started) = win::process_identity(pid).context("process")?;
        let text = serde_json::to_vec(&Live { port, secret: secret.clone(), dir: fwd(&s.dir), site: s.name.clone(), pid, exe, started, since: clock() })?;
        let shared = Arc::new(Shared { secret, stop: AtomicBool::new(false), data: Default::default(), socks: Default::default(), wake: Box::new(wake) });
        std::thread::spawn({ let sh = shared.clone(); move || accept(listener, &sh) });
        let mut w = Watcher { site: s.name.clone(), app: app.clone(), live: None, port, shared };
        let hooked = (|| {
            // DELETE access, and DELETE_ON_CLOSE: the file is gone with this process, however it ends.
            let mut f = fs::OpenOptions::new().create_new(true).write(true).access_mode(0x4000_0000 | 0x0001_0000).share_mode(7).custom_flags(0x0400_0000).open(live_file(&app.paths))?;
            f.write_all(&text)?;
            w.live = Some(f);
            let id = format!("php:{}", pkg.name);
            if app.pid(&id).is_some() { app.stop(&id); app.start(&id)?; }
            Ok(())
        })();
        if let Err(e) = hooked { let _ = w.stop(app); return Err(e); }
        Ok(w)
    }

    /// Silences the hook at once, then starts the PHP pool without it and removes the files.
    pub fn stop(mut self, app: &App) -> Result<()> {
        self.quiet();
        let r = restart_pools(app, true);
        remove(&app.paths);
        r
    }

    fn quiet(&mut self) {
        if self.live.is_some() && let Some(l) = current(&self.app.paths) { PAST.lock().unwrap().push((l.site, l.since, clock())); }
        self.live = None;
        if self.shared.stop.swap(true, Ordering::SeqCst) { return; }
        for (_, s) in self.shared.socks.lock().unwrap().drain(..) { let _ = s.shutdown(Shutdown::Both); }
        let _ = TcpStream::connect_timeout(&([127, 0, 0, 1], self.port).into(), Duration::from_millis(300));
    }

    pub fn data(&self) -> MutexGuard<'_, Data> { self.shared.data.lock().unwrap() }
    /// Rises with everything that arrives.
    pub fn rev(&self) -> u64 { self.data().rev }

}

impl Drop for Watcher {
    fn drop(&mut self) {
        // Also when a window closes without switching it off: no hook stays, whether or not the servers do.
        if self.live.is_some() { self.quiet(); let app = self.app.clone(); let _ = restart_pools(&app, true); remove(&app.paths); }
    }
}

// ---- Receiving ------------------------------------------------------------------------------------

fn accept(l: TcpListener, sh: &Arc<Shared>) {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    for c in l.incoming() {
        if sh.stop.load(Ordering::SeqCst) { return; }
        let Ok(c) = c else { std::thread::sleep(Duration::from_millis(50)); continue };
        let mut socks = sh.socks.lock().unwrap();
        // Dropped at once: the hook notices and stays silent for this request.
        if socks.len() >= CONNECTIONS { continue; }
        let Ok(copy) = c.try_clone() else { continue };
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        socks.push((id, copy));
        drop(socks);
        let sh = sh.clone();
        std::thread::spawn(move || {
            serve(c, &sh, id);
            sh.socks.lock().unwrap().retain(|s| s.0 != id);
        });
    }
}

/// Nothing is ever sent back, so a page or program that finds the port learns nothing.
fn serve(c: TcpStream, sh: &Shared, conn: u64) {
    let _ = c.set_read_timeout(Some(Duration::from_secs(2)));
    let mut r = BufReader::new(c);
    let mut line = vec![];
    if r.by_ref().take(512).read_until(b'\n', &mut line).is_err() || !line.ends_with(b"\n") { return; }
    let Ok(hello) = serde_json::from_slice::<Value>(&line) else { return };
    let given = hello["secret"].as_str().unwrap_or("").as_bytes();
    let wrong = given.iter().zip(sh.secret.as_bytes()).fold(given.len() ^ sh.secret.len(), |a, (x, y)| a | usize::from(x ^ y));
    if wrong != 0 { return; }
    // Without a limit: a queue worker keeps its connection for hours.
    let _ = r.get_ref().set_read_timeout(None);
    let mut told = Instant::now() - Duration::from_secs(1);
    loop {
        line.clear();
        if r.by_ref().take(LINE).read_until(b'\n', &mut line).is_err() || !line.ends_with(b"\n") || sh.stop.load(Ordering::SeqCst) { break; }
        let Ok(v) = serde_json::from_slice::<Value>(&line) else { break };
        // Masked before it is stored, and outside the lock.
        let got = read(v);
        sh.data.lock().unwrap().take(conn, got, line.len());
        // The rest that is already here belongs to the same picture.
        if r.buffer().is_empty() || told.elapsed() > Duration::from_millis(100) { told = Instant::now(); (sh.wake)(); }
    }
    sh.data.lock().unwrap().gone(conn);
    (sh.wake)();
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind { Request, Command, Job }

#[derive(Clone, Debug, PartialEq)]
pub struct Place { pub path: String, pub line: u32 }

#[derive(Clone, Debug, PartialEq)]
pub struct Frame { pub at: Place, pub call: String }

#[derive(Clone, Debug, PartialEq)]
pub enum What {
    /// `same` tells apart queries that differ in more than their values.
    Query { sql: String, bind: Vec<String>, ms: f64, db: String, same: u64 },
    Error { class: String, text: String, trace: Vec<Frame>, because: Vec<(String, String, Option<Place>)>, logged: bool },
    Log { level: String, text: String, context: String },
    Dump { label: String, text: String },
    Mail { subject: String, from: String, to: String, cc: String, bcc: String, text: String },
    /// Put on a queue.
    Queued { name: String, queue: String, on: String },
    /// Ran at once, inside the request.
    Ran { name: String, ms: f64, ok: bool },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Event { /** Milliseconds after the start. */ pub t: f64, pub at: Option<Place>, pub what: What }

/// What is known once a request was answered.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Detail { pub route: String, pub action: String, pub kind: String, pub size: Option<u64>, pub location: String, pub headers: Vec<(String, String)>, pub input: String }

#[derive(Clone, Debug)]
pub struct Entry {
    pub id: u64,
    conn: u64,
    pub kind: Kind,
    pub method: String,
    /// Path, command line or class of the job.
    pub name: String,
    /// Host of a request; connection and queue of a job.
    pub place: String,
    /// Which attempt of a job.
    pub attempt: u64,
    /// Unix time in milliseconds.
    pub at: i64,
    pub done: bool,
    /// HTTP status, exit code, or 0/1 for a job.
    pub status: Option<i64>,
    pub ms: Option<f64>,
    /// Until the process was finished with it, after the answer.
    pub total: f64,
    pub mem: u64,
    pub detail: Arc<Detail>,
    pub events: Vec<Arc<Event>>,
    /// Queries after the limit; they are only counted.
    pub more: (u64, f64),
    /// The process went away without a last word.
    pub cut: bool,
    bytes: usize,
}

/// A query that ran several times in one entry.
#[derive(Clone, Debug, PartialEq)]
pub struct Repeat { pub sql: String, pub count: usize, pub ms: f64, /** Every time with the same values, too. */ pub equal: bool, pub at: Option<Place>, pub same: u64 }

impl Entry {
    pub fn queries(&self) -> impl Iterator<Item = (&Event, &str, f64, u64)> { self.events.iter().filter_map(|e| match &e.what { What::Query { sql, ms, same, .. } => Some((&**e, sql.as_str(), *ms, *same)), _ => None }) }
    pub fn query_count(&self) -> u64 { self.queries().count() as u64 + self.more.0 }
    pub fn query_ms(&self) -> f64 { self.queries().map(|q| q.2).sum::<f64>() + self.more.1 }
    pub fn slowest(&self) -> f64 { self.queries().map(|q| q.2).fold(0.0, f64::max) }

    /// The ones that took longest together come first.
    pub fn repeats(&self) -> Vec<Repeat> {
        let mut by: BTreeMap<u64, Vec<&Event>> = BTreeMap::new();
        for q in self.queries() { by.entry(q.3).or_default().push(q.0); }
        let values = |e: &Event| match &e.what { What::Query { bind, .. } => bind.clone(), _ => vec![] };
        let mut v: Vec<Repeat> = by.into_iter().filter(|x| x.1.len() >= REPEATED).map(|(same, l)| Repeat {
            sql: match &l[0].what { What::Query { sql, .. } => sql.clone(), _ => String::new() }, count: l.len(),
            ms: l.iter().map(|e| match e.what { What::Query { ms, .. } => ms, _ => 0.0 }).sum(), equal: l.iter().all(|e| values(e) == values(l[0])), at: l.iter().find_map(|e| e.at.clone()), same,
        }).collect();
        v.sort_by(|a, b| b.ms.total_cmp(&a.ms).then(b.count.cmp(&a.count)));
        v
    }

    pub fn failed(&self) -> bool {
        self.events.iter().any(|e| matches!(&e.what, What::Error { logged: true, .. }) || matches!(&e.what, What::Ran { ok: false, .. }))
            || match self.kind { Kind::Request => self.status.is_some_and(|s| s >= 500), _ => self.status.is_some_and(|s| s != 0) }
    }
}

#[derive(Default)]
pub struct Data {
    /// Oldest first.
    pub entries: VecDeque<Arc<Entry>>,
    pub rev: u64,
    /// Everything received so far, also what was dropped since.
    pub seen: u64,
    /// New requests are let go unrecorded.
    pub paused: bool,
    next: u64,
}

fn now() -> i64 { crate::logs::millis(time::OffsetDateTime::now_utc()) }

enum Got { Begin(Box<Entry>), Event(Event), End { status: Option<i64>, ms: Option<f64>, total: f64, mem: u64, detail: Option<Detail>, more: (u64, f64) }, Unknown }

impl Data {
    pub fn clear(&mut self) { self.entries.clear(); self.rev += 1; }

    fn open(&mut self, conn: u64) -> Option<&mut Entry> { self.entries.iter_mut().rev().find(|e| e.conn == conn && !e.done).map(Arc::make_mut) }

    fn take(&mut self, conn: u64, got: Got, size: usize) {
        self.rev += 1;
        match got {
            Got::Begin(mut e) => {
                self.gone(conn);
                self.seen += 1;
                if self.paused { return; }
                self.next += 1;
                (e.id, e.conn, e.bytes) = (self.next, conn, size);
                self.entries.push_back(Arc::new(*e));
            }
            Got::Event(x) => if let Some(e) = self.open(conn) && e.events.len() < ENTRY_EVENTS && e.bytes < ENTRY_BYTES { e.bytes += size; e.events.push(Arc::new(x)); },
            Got::End { status, ms, total, mem, detail, more } => if let Some(e) = self.open(conn) {
                (e.done, e.status, e.ms, e.total, e.mem, e.more) = (true, status, ms.or(Some(total)), total, mem, more);
                if let Some(d) = detail { e.detail = Arc::new(d); }
            },
            Got::Unknown => {}
        }
        let mut bytes: usize = self.entries.iter().map(|e| e.bytes).sum();
        while self.entries.len() > KEEP || (bytes > KEEP_BYTES && self.entries.len() > 1) { bytes -= self.entries.pop_front().map_or(0, |e| e.bytes); }
    }

    fn gone(&mut self, conn: u64) { if let Some(e) = self.open(conn) { (e.done, e.cut, e.ms) = (true, true, Some((now() - e.at).max(0) as f64)); self.rev += 1; } }
}

/// One line of the hook, with everything secret taken out.
fn read(mut v: Value) -> Got {
    let own = |v: &Value, k: &str| v[k].as_str().unwrap_or("").to_string();
    let text = |v: &Value, k: &str| mask::text(v[k].as_str().unwrap_or(""));
    let place = |v: &Value| Some(Place { path: v.get(0)?.as_str()?.to_string(), line: v.get(1)?.as_u64()? as u32 });
    let num = |v: &Value, k: &str| v[k].as_f64().unwrap_or(0.0);
    let kind = own(&v, "k");
    let begin = |kind, name: String, place: String| Got::Begin(Box::new(Entry { id: 0, conn: 0, kind, method: own(&v, "method"), name, place, attempt: v["try"].as_u64().unwrap_or(0),
        at: now() - num(&v, "t") as i64, done: false, status: None, ms: None, total: 0.0, mem: 0, detail: Default::default(), events: vec![], more: (0, 0.0), cut: false, bytes: 0 }));
    let what = match kind.as_str() {
        "request" => return begin(Kind::Request, mask::url(&own(&v, "name")), own(&v, "host")),
        "command" => return begin(Kind::Command, text(&v, "name"), String::new()),
        "job" => return begin(Kind::Job, own(&v, "name"), [own(&v, "on"), own(&v, "queue")].join(" · ")),
        "end" => {
            let detail = v["headers"].is_object().then(|| {
                mask::json(&mut v["headers"]);
                mask::json(&mut v["input"]);
                Detail { route: own(&v, "route"), action: own(&v, "action"), kind: own(&v, "type"), size: v["size"].as_u64(), location: mask::url(&own(&v, "location")),
                    headers: v["headers"].as_object().map(|m| m.iter().map(|(k, x)| (k.clone(), x.as_str().map_or_else(|| x.to_string(), String::from))).collect()).unwrap_or_default(), input: pretty(&v["input"]) }
            });
            // "ms" of the answer comes before the total, which is "t".
            return Got::End { status: v["status"].as_i64(), ms: v["ms"].as_f64(), total: num(&v, "t"), mem: v["mem"].as_u64().unwrap_or(0), detail, more: (v["more"].as_u64().unwrap_or(0), num(&v, "moreMs")) };
        }
        "query" => {
            let (sql, hide) = mask::sql(v["sql"].as_str().unwrap_or(""));
            let names = v["names"].as_array().cloned().unwrap_or_default();
            let bind = v["bind"].as_array().map(|l| l.iter().enumerate().map(|(i, x)| {
                let secret = hide.get(i).copied().unwrap_or(false) || names.get(i).and_then(Value::as_str).is_some_and(mask::key);
                match x { Value::Null => "null".into(), _ if secret => mask::HIDDEN.into(), Value::String(s) => mask::text(s), x => x.to_string() }
            }).collect()).unwrap_or_default();
            What::Query { same: same(&sql), sql, bind, ms: num(&v, "ms"), db: own(&v, "db") }
        }
        "error" => What::Error { class: own(&v, "class"), text: text(&v, "text"), logged: v["logged"] == true,
            trace: v["trace"].as_array().map(|l| l.iter().filter_map(|f| Some(Frame { at: place(f)?, call: f.get(2).and_then(Value::as_str).unwrap_or("").into() })).collect()).unwrap_or_default(),
            because: v["because"].as_array().map(|l| l.iter().map(|p| (own(p, "class"), text(p, "text"), place(&p["at"]))).collect()).unwrap_or_default() },
        "log" => { mask::json(&mut v["context"]); What::Log { level: own(&v, "level"), text: text(&v, "text"), context: pretty(&v["context"]) } }
        "dump" => What::Dump { label: own(&v, "label"), text: text(&v, "text").trim_end().into() },
        "mail" => What::Mail { subject: mask::mail(&own(&v, "subject")), from: own(&v, "from"), to: own(&v, "to"), cc: own(&v, "cc"), bcc: own(&v, "bcc"), text: mask::mail(&own(&v, "text")) },
        "queued" => What::Queued { name: own(&v, "name"), queue: own(&v, "queue"), on: own(&v, "on") },
        "ran" => What::Ran { name: own(&v, "name"), ms: num(&v, "ms"), ok: v["ok"] == true },
        _ => return Got::Unknown,
    };
    Got::Event(Event { t: num(&v, "t"), at: place(&v["at"]), what })
}

fn pretty(v: &Value) -> String {
    match v { Value::Object(m) if m.is_empty() => String::new(), Value::Array(l) if l.is_empty() => String::new(), Value::Null => String::new(), v => serde_json::to_string_pretty(v).unwrap_or_default() }
}

/// Equal for queries that differ only in values, in the length of a list of values, or in spaces.
fn same(sql: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    macro_rules! re { ($s:expr) => {{ static R: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new(); R.get_or_init(|| regex::Regex::new($s).unwrap()) }} }
    let s = re!(r"'(?:[^'\\]|\\.|'')*'|\b\d+(?:\.\d+)?\b").replace_all(sql, "?");
    let s = re!(r"\?(?:\s*,\s*\?)+").replace_all(&s, "?");
    let mut h = std::hash::DefaultHasher::new();
    for w in s.split_whitespace() { w.hash(&mut h); }
    h.finish()
}

fn own(p: &Place, root: &Path) -> bool {
    let plain = |s: &str| s.replace('\\', "/").to_lowercase();
    let (p, r) = (plain(&p.path), plain(&root.to_string_lossy()));
    p.strip_prefix(r.trim_end_matches('/')).is_some_and(|x| x.starts_with('/') && !x.contains("/vendor/") && x != "/public/index.php" && x != "/artisan")
}

/// Where something happened in the project's own code; an error in a package is traced back to the line that led there.
pub fn place<'a>(e: &'a Event, root: &Path) -> Option<&'a Place> {
    let trace: &[Frame] = match &e.what { What::Error { trace, .. } => trace, _ => &[] };
    e.at.iter().chain(trace.iter().map(|f| &f.at)).find(|p| own(p, root)).or(e.at.as_ref())
}

/// "999+" once queries were only counted, for some of them may be the same too.
pub fn plus(n: usize, more: u64) -> String { format!("{n}{}", if more > 0 { "+" } else { "" }) }

/// One line for the terminal about a finished entry.
pub fn line(e: &Entry, slow: f64) -> String {
    let mut s = match e.kind {
        Kind::Request => format!("{:<6} {} {}", e.method, e.status.map_or("  -".into(), |s| s.to_string()), e.name),
        Kind::Command => format!("artisan {} {}", e.status.map_or("  -".into(), |s| format!("{s:>3}")), e.name),
        Kind::Job => format!("job    {} {}", match e.status { Some(0) => " ok", Some(_) => "ERR", None => "  -" }, e.name),
    };
    s += &format!("  {:.0} ms", e.ms.unwrap_or(0.0));
    if e.cut { s += &format!("  {}", t("yarıda kesildi", "broke off")); }
    if e.query_count() > 0 { s += &format!("  {} SQL {:.1} ms", e.query_count(), e.query_ms()); }
    if e.slowest() >= slow { s += &format!("  {} {:.0} ms", t("yavaş", "slow"), e.slowest()); }
    if let Some(r) = e.repeats().first() { s += &format!("  {}× {}", plus(r.count, e.more.0), t("aynı sorgu", "same query")); }
    s
}

/// One line for the terminal about something inside a request.
pub fn event_line(e: &Event, root: &Path, slow: f64) -> String {
    let one = |s: &str, max: usize| { let s = s.split_whitespace().collect::<Vec<_>>().join(" "); if s.chars().count() > max { s.chars().take(max).collect::<String>() + "…" } else { s } };
    let mut s = String::from("    ") + &match &e.what {
        What::Query { sql, bind, ms, .. } => format!("sql    {ms:>7.2} ms{} {}{}", if *ms >= slow { " !" } else { "  " }, one(sql, 300), if bind.is_empty() { String::new() } else { format!("  [{}]", one(&bind.join(", "), 200)) }),
        What::Error { class, text, .. } => format!("error  {class}: {}", one(text, 400)),
        What::Log { level, text, .. } => format!("log    {level}: {}", one(text, 400)),
        What::Dump { text, .. } => format!("dump   {}", one(text, 400)),
        What::Mail { subject, to, .. } => format!("mail   {to}: {}", one(subject, 200)),
        What::Queued { name, queue, on } => format!("queued {name}  {on} {queue}"),
        What::Ran { name, ms, ok } => format!("job    {name}  {ms:.1} ms{}", if *ok { "" } else { "  ERR" }),
    };
    if let Some(p) = place(e, root) { s += &format!("  {}:{}", crate::logs::locate(&p.path, &[root.to_path_buf()]).0, p.line); }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn send(d: &mut Data, conn: u64, v: Value) { let n = v.to_string().len(); d.take(conn, read(v), n); }
    fn query(sql: &str, bind: Value) -> Value { json!({ "k": "query", "sql": sql, "bind": bind, "names": [], "ms": 2.5, "db": "sqlite", "at": ["C:\\p\\app\\A.php", 12], "t": 3 }) }

    #[test]
    fn a_request_from_begin_to_end() {
        let mut d = Data::default();
        send(&mut d, 1, json!({ "k": "request", "method": "POST", "name": "/login?token=abc", "host": "a.test", "t": 1 }));
        send(&mut d, 2, json!({ "k": "command", "name": "user:add --password=x", "t": 1 }));
        for i in 0..4 { send(&mut d, 1, query("select * from users where id = ?", json!([i]))); }
        send(&mut d, 1, query("select * from users where id in (?, ?)", json!([1, 2])));
        send(&mut d, 1, query("select * from users where id in (?, ?, ?)", json!([1, 2, 3])));
        send(&mut d, 1, query("update users set password = ? where id = ?", json!(["$2y$x", 3])));
        send(&mut d, 1, json!({ "k": "end", "status": 302, "ms": 20.5, "t": 24.0, "mem": 1, "more": 3, "moreMs": 1.5, "headers": { "cookie": "a=b", "accept": "*/*" }, "input": { "email": "a@b.c", "password": "x" } }));
        let e = &d.entries[0];
        assert_eq!((e.name.as_str(), e.status, e.ms, e.total, e.done, e.query_count()), ("/login?token=•••", Some(302), Some(20.5), 24.0, true, 10));
        assert!(!d.entries[1].done && d.entries[1].name == "user:add --password=•••");
        let r = e.repeats();
        assert_eq!((r.len(), r[0].count, r[0].ms, r[0].equal, r[0].at.as_ref().unwrap().line), (1, 4, 10.0, false, 12));
        assert!(matches!(&e.events[6].what, What::Query { bind, .. } if bind[..] == [mask::HIDDEN.to_string(), "3".into()]));
        assert!(e.detail.headers.contains(&("cookie".into(), mask::HIDDEN.into())) && !e.detail.input.contains("\"x\"") && e.detail.input.contains("a@b.c"));
        assert!(!format!("{:?}", d.entries).contains("$2y$x"));
        // The other connection ends without a word.
        d.gone(2);
        assert!(d.entries[1].done && d.entries[1].cut);
    }

    #[test]
    fn memory_is_limited() {
        let mut d = Data::default();
        for i in 0..KEEP as u64 + 20 { send(&mut d, i, json!({ "k": "request", "name": "/", "t": 0 })); send(&mut d, i, json!({ "k": "end", "t": 1 })); }
        assert_eq!((d.entries.len(), d.seen, d.entries[0].id), (KEEP, KEEP as u64 + 20, 21));
        for _ in 0..ENTRY_EVENTS + 5 { send(&mut d, 9999, query("select 1", json!([]))); }
        send(&mut d, 9999, json!({ "k": "request", "name": "/", "t": 0 }));
        for _ in 0..ENTRY_EVENTS + 5 { send(&mut d, 9999, query("select 1", json!([]))); }
        assert_eq!(d.entries.back().unwrap().events.len(), ENTRY_EVENTS);
        for c in 0..80 { send(&mut d, 20_000 + c, json!({ "k": "request", "name": "/", "t": 0 })); for _ in 0..8 { d.take(20_000 + c, read(json!({ "k": "dump", "text": "x", "t": 0 })), 1 << 20); } }
        assert!(d.entries.iter().map(|e| e.bytes).sum::<usize>() <= KEEP_BYTES + LINE as usize);
        d.paused = true;
        let n = d.entries.len();
        send(&mut d, 7, json!({ "k": "request", "name": "/", "t": 0 }));
        send(&mut d, 7, query("select 1", json!([])));
        assert_eq!(d.entries.len(), n);
    }

    #[test]
    fn only_who_knows_the_secret_is_heard() {
        let l = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = l.local_addr().unwrap().port();
        let sh = Arc::new(Shared { secret: "abc".into(), stop: AtomicBool::new(false), data: Default::default(), socks: Default::default(), wake: Box::new(|| ()) });
        std::thread::spawn({ let sh = sh.clone(); move || accept(l, &sh) });
        let talk = |first: &str| {
            let mut c = TcpStream::connect(("127.0.0.1", port)).unwrap();
            let _ = c.write_all(format!("{first}\n{{\"k\":\"request\",\"name\":\"/x\",\"t\":0}}\n").as_bytes());
            let _ = c.shutdown(Shutdown::Write);
            let mut back = vec![];
            let _ = c.read_to_end(&mut back);
            back.len()
        };
        for bad in ["GET / HTTP/1.1", "{\"secret\":\"abd\"}", "{\"secret\":\"ab\"}", "{\"secret\":\"abcd\"}", "{\"secret\":\"\"}", "{}", "", &"x".repeat(5000)] { assert_eq!(talk(bad), 0, "{bad}"); }
        assert_eq!(sh.data.lock().unwrap().seen, 0);
        assert_eq!(talk("{\"secret\":\"abc\"}"), 0);
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(sh.data.lock().unwrap().seen, 1);
        sh.stop.store(true, Ordering::SeqCst);
        let _ = TcpStream::connect(("127.0.0.1", port));
    }

    #[test]
    fn errors_lead_to_the_projects_own_line() {
        let at = |p: &str| Place { path: p.into(), line: 1 };
        let frame = |p: &str| Frame { at: at(p), call: String::new() };
        let e = |trace| Event { t: 0.0, at: Some(at("C:\\www\\a\\vendor\\x\\Y.php")), what: What::Error { class: String::new(), text: String::new(), trace, because: vec![], logged: true } };
        let root = Path::new("c:/www/a");
        assert_eq!(place(&e(vec![frame("C:/www/a/vendor/z.php"), frame("C:\\www\\a\\app\\B.php"), frame("C:/www/a/public/index.php")]), root).unwrap().path, "C:\\www\\a\\app\\B.php");
        assert_eq!(place(&e(vec![frame("C:/www/ab/app/B.php"), frame("C:/www/a/public/index.php")]), root).unwrap().path, "C:\\www\\a\\vendor\\x\\Y.php");
    }

    #[test]
    fn the_hook_has_its_own_section() {
        let s = hooked("[PHP]\r\nauto_prepend_file = \"own.php\"\r\n", "C:/a b/public", "C:/e/hook.php");
        assert!(s.ends_with("[PATH=\"C:/a b/public\"]\r\nauto_prepend_file = \"C:/e/hook.php\"\r\n"));
        assert_eq!(php::directive(&s, "auto_prepend_file").as_deref(), Some("own.php"));
    }
}
