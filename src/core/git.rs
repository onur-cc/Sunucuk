//! Git for one project: what changed, what must not leave this computer, commit, and sending it to GitHub or another server.
//! A project may come from a stranger's backup, so its own Git settings are looked at before anything in them could run.
use crate::{app::App, env, i18n::t, quickapp, sites, webconf, win};
use anyhow::{Context, Result, bail, ensure};
use regex::{Regex, bytes};
use std::{collections::BTreeSet, ffi::OsString, fmt, fs, io::{Read, Write}, os::windows::process::CommandExt, path::{Path, PathBuf},
    process::{Command, Stdio}, sync::{Arc, LazyLock, Mutex, atomic::{AtomicBool, AtomicU32, Ordering::Relaxed}}, time::{Duration, Instant}};

const QUICK: Duration = Duration::from_secs(60);
/// Hooks of the project may run its tests.
const COMMIT: Duration = Duration::from_secs(15 * 60);
const TRANSFER: Duration = Duration::from_secs(60 * 60);
/// Time to sign in, in the window that opens.
const SIGN_IN: Duration = Duration::from_secs(10 * 60);
/// GitHub warns from here and refuses files from `TOO_BIG`.
const BIG: u64 = 50 << 20;
const TOO_BIG: u64 = 100 << 20;
const API: &str = "https://api.github.com";
/// Every commit that is not just put aside.
const EVERYTHING: &[&str] = &["--exclude=refs/stash", "--all"];
/// Larger files are not searched for keys.
const TEXT: u64 = 1 << 20;

// ---- What must not be sent ------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    Env, Login, Key, Dump, Packages, Archive, Big(u64),
    /// Kind of key found in the text; the line is 0 when only the history has it.
    Inside(&'static str, u32),
    /// A folder with a repository of its own.
    Repo,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Risk { pub path: String, pub why: Why, /** Files it stands for. */ pub files: usize }

impl Why {
    /// Reading it would harm somebody, not just make the repository large.
    pub fn secret(self) -> bool { matches!(self, Why::Env | Why::Login | Why::Key | Why::Dump | Why::Inside(..)) }
    /// Can not be added at all.
    pub fn never(self) -> bool { matches!(self, Why::Repo) || matches!(self, Why::Big(n) if n >= TOO_BIG) }
    pub fn text(self) -> String {
        match self {
            Why::Env => t("Parolaların ve anahtarların durduğu ayar dosyası", "Settings file with passwords and keys").into(),
            Why::Login => t("İçinde parola veya anahtar olan dosya", "File that holds passwords or keys").into(),
            Why::Key => t("Özel anahtar ya da sertifika dosyası", "Private key or certificate file").into(),
            Why::Dump => t("Veritabanı dökümü, içinde kişisel veri olabilir", "Database dump, may hold personal data").into(),
            Why::Packages => t("Tek komutla yeniden kurulan paketler", "Packages that a single command reinstalls").into(),
            Why::Archive => t("Arşiv dosyası, çoğu zaman bir yedek", "Archive, often a backup").into(),
            Why::Big(n) if n >= TOO_BIG => format!("{} MB. {}", n >> 20, t("GitHub 100 MB ve üstünü kabul etmez", "GitHub refuses files of 100 MB or more")),
            Why::Big(n) => format!("{} MB. {}", n >> 20, t("Büyük dosyalar depoyu kalıcı olarak şişirir", "Large files bloat the repository for good")),
            Why::Inside(what, 0) => format!("{what} {}", t("anahtarı içeriyor", "key in its text")),
            Why::Inside(what, line) => format!("{} {line}: {what} {}", t("Satır", "Line"), t("anahtarı", "key")),
            Why::Repo => t("Kendi Git deposu olan klasör, içindekiler gönderilmez", "Folder with a repository of its own; its files are not sent").into(),
        }
    }
}

/// Told by the name alone. `packages` says that the project has a composer.json, so `vendor` can be installed again.
fn name_risk(path: &str, packages: bool) -> Option<Why> {
    let p = path.to_lowercase();
    if packages && p.starts_with("vendor/") || p.split('/').rev().skip(1).any(|d| d == "node_modules") { return Some(Why::Packages); }
    let n = p.rsplit('/').next().unwrap_or(&p);
    let ends = |l: &[&str]| l.iter().any(|e| n.ends_with(e));
    if n == ".env" || n.starts_with(".env.") && !ends(&[".example", ".dist", ".sample", ".template"]) { return Some(Why::Env); }
    if n == "auth.json" || n == "wp-config.php" { return Some(Why::Login); }
    if ends(&[".pem", ".key", ".p12", ".pfx"]) || ["id_rsa", "id_dsa", "id_ecdsa", "id_ed25519"].iter().any(|k| n.starts_with(k)) && !n.ends_with(".pub") { return Some(Why::Key); }
    // Laravel keeps the plain structure of the database there and expects it to be committed.
    if ends(&[".sql", ".sql.gz", ".sql.zip", ".sqlite", ".sqlite3"]) && !p.starts_with("database/schema/") { return Some(Why::Dump); }
    ends(&[".zip", ".rar", ".7z", ".tar", ".gz", ".tgz", ".bz2", ".xz"]).then_some(Why::Archive)
}

/// Well known key formats, in the pattern language that Git and Rust share.
const KEYS: &[(&str, &str)] = &[
    ("AWS", "(^|[^A-Za-z0-9])(AKIA|ASIA)[0-9A-Z]{16}([^A-Za-z0-9]|$)"),
    ("GitHub", "(^|[^A-Za-z0-9])gh[pousr]_[A-Za-z0-9]{36}"),
    ("GitHub", "github_pat_[A-Za-z0-9_]{50}"),
    ("Stripe", "(^|[^A-Za-z0-9])[rs]k_(live|test)_[A-Za-z0-9]{16}"),
    ("Stripe", "(^|[^A-Za-z0-9])whsec_[A-Za-z0-9+/]{24}"),
    ("Slack", "(^|[^A-Za-z0-9])xox[abeoprs]-[A-Za-z0-9-]{10}"),
    ("Slack", "hooks[.]slack[.]com/services/T[A-Za-z0-9]+/B[A-Za-z0-9]+/"),
    ("Google", "(^|[^A-Za-z0-9])AIza[0-9A-Za-z_-]{35}"),
    ("Google", "GOCSPX-[A-Za-z0-9_-]{20}"),
    // Followed by the key itself, so that code which only names the marker passes.
    ("PRIVATE KEY", "-----BEGIN ([A-Z0-9]+ )*PRIVATE KEY( BLOCK)?-----([[:space:]]*$|(\\\\r)?\\\\n[A-Za-z0-9+/]{8}|[ ]*[A-Za-z0-9+/]{16})"),
];

fn all_keys() -> String { KEYS.iter().map(|k| format!("({})", k.1)).collect::<Vec<_>>().join("|") }

/// First line of a text that holds a key. The key itself is never handed on.
fn key_inside(text: &[u8]) -> Option<(&'static str, u32)> {
    static ANY: LazyLock<bytes::Regex> = LazyLock::new(|| bytes::Regex::new(&format!("(?m){}", all_keys())).expect("fixed pattern"));
    static EACH: LazyLock<Vec<bytes::Regex>> = LazyLock::new(|| KEYS.iter().map(|k| bytes::Regex::new(&format!("(?m){}", k.1)).expect("fixed pattern")).collect());
    if text.iter().take(8000).any(|b| *b == 0) { return None; }
    let m = ANY.find(text)?;
    let kind = KEYS.iter().zip(EACH.iter()).find(|(_, r)| r.is_match(m.as_bytes())).map_or("API", |k| k.0.0);
    // The match may begin with the line break before the key.
    let at = m.start() + m.as_bytes().iter().take_while(|b| b.is_ascii_whitespace()).count();
    Some((kind, text[..at].iter().filter(|b| **b == b'\n').count() as u32 + 1))
}

/// Puts packages together to one line per folder.
fn group(out: &mut Vec<Risk>, path: &str, why: Why) {
    let mut name = path.to_string();
    if why == Why::Packages {
        let low = path.to_lowercase();
        let end = if low.starts_with("vendor/") { 7 } else { low.find("node_modules/").map_or(path.len(), |i| i + 13) };
        name.truncate(end);
        if let Some(r) = out.iter_mut().rev().find(|r| r.path == name) { r.files += 1; return; }
    }
    out.push(Risk { path: name, why, files: 1 });
}

/// Whether a file is what the risk with this name stands for.
pub fn covers(risk: &str, file: &str) -> bool { risk == file || risk.ends_with('/') && file.starts_with(risk) }

// ---- State of a project ---------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind { New, Changed, Deleted, Renamed, Conflict }

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change { pub path: String, pub from: Option<String>, pub kind: Kind, staged: u8, work: u8 }

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Status { pub commits: bool, pub branch: Option<String>, pub upstream: Option<String>, pub ahead: u32, pub behind: u32, pub changes: Vec<Change> }

/// `git status --porcelain=v2 --branch -z`.
fn parse_status(out: &str) -> Status {
    let mut s = Status { commits: true, ..Default::default() };
    let mut it = out.split('\0');
    while let Some(l) = it.next() {
        if let Some(h) = l.strip_prefix("# branch.") {
            match h.split_once(' ').unwrap_or((h, "")) {
                ("oid", v) => s.commits = v != "(initial)",
                ("head", v) => s.branch = (v != "(detached)").then(|| v.into()),
                ("upstream", v) => s.upstream = Some(v.into()),
                ("ab", v) => { let mut n = v.split(' ').map(|n| n.trim_start_matches(['+', '-']).parse().unwrap_or(0)); (s.ahead, s.behind) = (n.next().unwrap_or(0), n.next().unwrap_or(0)); }
                _ => {}
            }
            continue;
        }
        let (fields, c) = match l.as_bytes().first() { Some(b'1') => (9, Kind::Changed), Some(b'2') => (10, Kind::Renamed), Some(b'u') => (11, Kind::Conflict), Some(b'?') => (2, Kind::New), _ => continue };
        let Some(path) = l.splitn(fields, ' ').nth(fields - 1).map(String::from) else { continue };
        let from = if c == Kind::Renamed { it.next().map(String::from) } else { None };
        let (staged, work) = if c == Kind::New { (b'.', b'?') } else { (l.as_bytes().get(2).copied().unwrap_or(b'.'), l.as_bytes().get(3).copied().unwrap_or(b'.')) };
        let kind = match (c, staged, work) { (Kind::Changed, _, b'D') | (Kind::Changed, b'D', _) => Kind::Deleted, (Kind::Changed, b'A', _) => Kind::New, (k, ..) => k };
        s.changes.push(Change { path, from, kind, staged, work });
    }
    s
}

#[derive(Clone, Debug, Default)]
pub struct Repo {
    pub status: Status,
    pub risks: Vec<Risk>,
    /// Address of `origin` as written in the settings, without a password in it.
    pub remote: Option<String>,
    pub name: Option<String>,
    pub mail: Option<String>,
    pub branches: Vec<String>,
    /// Branches only the remote has.
    pub away: Vec<String>,
    /// Scripts of the project that a commit or push runs.
    pub hooks: Vec<String>,
    /// A merge or rebase that was begun and not finished.
    pub halfway: Option<&'static str>,
}

/// What a first commit would hold. Looked up without writing into the project.
#[derive(Clone, Debug, Default)]
pub struct Plan {
    pub files: Vec<String>,
    pub risks: Vec<Risk>,
    /// Lines that .gitignore will get.
    pub ignore: Vec<String>,
    /// A folder above that is a repository.
    pub outer: Option<PathBuf>,
    pub name: Option<String>,
    pub mail: Option<String>,
    pub hooks: Vec<String>,
    /// `origin` of a repository that has no commit yet.
    pub remote: Option<String>,
}

#[derive(Clone, Debug)]
pub enum Look {
    New(Plan),
    /// Its settings name programs or other addresses; nothing was run.
    Ask(Vec<String>),
    Repo(Repo),
}

/// Refusals a window can do something about.
#[derive(Clone, Debug)]
pub enum Refused {
    Taken(String), NoRights, Offline, SignIn,
    /// Files that were not there, or not risky, when the user looked.
    Risky(Vec<Risk>),
    /// Secrets in the commits that would be sent. `whole`: the search could finish.
    History { list: Vec<Risk>, whole: bool, public: bool },
}

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let names = |l: &[Risk]| l.iter().take(12).map(|r| format!("\n  {}  ({})", r.path, r.why.text())).collect::<String>() + if l.len() > 12 { "\n  …" } else { "" };
        match self {
            Refused::Taken(n) => write!(f, "{}: {n}. {}", t("GitHub hesabınızda bu adda bir depo zaten var", "Your GitHub account already has a repository with this name"), t("Başka bir ad yazın. O depo bu proje içinse adresini yapıştırın.", "Choose another name. If that repository is meant for this project, paste its address.")),
            Refused::NoRights => f.write_str(t("GitHub bu oturumun depo açmasına izin vermedi. Boş bir depoyu github.com/new sayfasında kendiniz açıp adresini yapıştırabilirsiniz.", "GitHub did not let this sign-in create a repository. You can create an empty one at github.com/new and paste its address.")),
            Refused::Offline => f.write_str(t("GitHub'a ulaşılamadı. İnternet bağlantınızı denetleyip yeniden deneyin. Projeniz bilgisayarınızda olduğu gibi duruyor.", "GitHub could not be reached. Check your connection and try again. Your project is unchanged on this computer.")),
            Refused::SignIn => f.write_str(t("GitHub oturumu geçerli değil ya da süresi dolmuş. Yeniden deneyin, oturum açma penceresi tekrar açılır.", "The GitHub sign-in is not valid or has expired. Try again; the sign-in window will open once more.")),
            Refused::Risky(l) => write!(f, "{}{}", t("Bu dosyalar gizli bilgi içerebilir ya da çok büyük, hiçbir şey kaydedilmedi:", "These files may hold secrets or are very large; nothing was committed:"), names(l)),
            Refused::History { list, whole, public } => {
                f.write_str(if list.is_empty() { t("Eski kayıtların tamamı süresinde taranamadı.", "The whole history could not be searched in time.") } else { t("Gönderilecek kayıtlarda gizli bilgi var:", "The commits to be sent hold secrets:") })?;
                f.write_str(&names(list))?;
                if !whole && !list.is_empty() { write!(f, "\n{}", t("Tarama süresinde bitmedi, başkaları da olabilir.", "The search did not finish in time, so there may be more."))?; }
                if list.is_empty() { return Ok(()); }
                write!(f, "\n{}", t("Dosyayı şimdi hariç tutmak onu eski kayıtlardan çıkarmaz. Bu parola ve anahtarları yenileriyle değiştirin.", "Excluding a file now does not take it out of older commits. Replace these passwords and keys with new ones."))?;
                if *public { write!(f, "\n{}", t("Herkese açık bir depoya gönderilmez.", "They are not sent to a public repository."))?; }
                Ok(())
            }
        }
    }
}
impl std::error::Error for Refused {}

// ---- Running Git ----------------------------------------------------------------------------

/// The selected Git package, else the one on PATH.
pub fn find(app: &App) -> Option<PathBuf> {
    env::find_tool(app, "git", "cmd/git.exe").or_else(|| std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()).filter(|d| d.is_absolute()).map(|d| d.join("git.exe")).find(|p| p.is_file()))
}

#[derive(Clone)]
pub struct Git {
    exe: PathBuf,
    dir: PathBuf,
    tmp: PathBuf,
    vars: Vec<(String, OsString)>,
    api: String,
    /// Set it to end what is running.
    pub stop: Arc<AtomicBool>,
}

struct Out { ok: bool, out: Vec<u8>, err: String }

impl Out {
    fn text(&self) -> String { String::from_utf8_lossy(&self.out).into_owned() }
    /// What Git said, for people.
    fn said(&self) -> String {
        let all = format!("{}\n{}", String::from_utf8_lossy(&self.out), self.err);
        let l: Vec<&str> = all.lines().map(|l| l.rsplit('\r').next().unwrap_or(l).trim_end()).filter(|l| !l.is_empty() && !l.starts_with("warning: in the working copy of") && !["objects: ", "deltas: ", "remote: Total "].iter().any(|p| l.contains(p))).collect();
        clean(&l[l.len().saturating_sub(40)..].join("\n"))
    }
    fn fail<T>(&self) -> Result<T> { let s = self.said(); bail!("{}", explain(&s).map_or(s.clone(), |e| format!("{e}\n\n{s}"))) }
}

/// Without passwords inside addresses.
fn clean(s: &str) -> String {
    static LOGIN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"://[^/@\s]+@").expect("fixed pattern"));
    LOGIN.replace_all(s, "://").into_owned()
}

/// Plain words for the usual refusals.
fn explain(s: &str) -> Option<&'static str> {
    let has = |l: &[&str]| l.iter().any(|x| s.contains(x));
    Some(if has(&["GH013", "PUSH PROTECTION", "push protection"]) { t("GitHub gönderilen kayıtlarda bir anahtar buldu ve gönderimi durdurdu. Anahtarı yenileyin, sonra kayıttan çıkarın.", "GitHub found a key in the commits and stopped the push. Replace the key, then take it out of the commit.") }
        else if has(&["GH001", "file size limit"]) { t("Kayıtlardan birinde GitHub'ın kabul etmediği kadar büyük bir dosya var.", "One of the commits holds a file that is too large for GitHub.") }
        else if has(&["GH007"]) { t("GitHub, gizli tuttuğunuz e-posta adresi kayıtlarda göründüğü için gönderimi durdurdu. \"E-postamı gizle\" ile adresi değiştirip yeniden kaydedin.", "GitHub stopped the push because the commits show your private e-mail address. Use \"Hide my e-mail\" and commit again.") }
        else if has(&["workflow` scope", "workflow scope"]) { t("Oturumunuzun .github/workflows dosyalarını değiştirme izni yok.", "Your sign-in is not allowed to change files in .github/workflows.") }
        else if has(&["protected branch"]) { t("Bu dal korumalı, doğrudan gönderilemez. Yeni bir dal açıp onu gönderin.", "This branch is protected. Create a new branch and push that.") }
        else if has(&["(fetch first)", "(non-fast-forward)"]) { t("Uzak depoda sizde olmayan kayıtlar var, bu yüzden gönderilmedi. Önce \"Al\" ile onları alın. Depoyu yeni açtıysanız README eklemeden, boş açın.", "The remote has commits you do not have, so nothing was sent. Pull them first. If you have just created the repository, create it empty, without a README.") }
        else if has(&["Not possible to fast-forward", "Diverging branches", "unrelated histories"]) { t("Hem sizde hem uzak depoda yeni kayıtlar var, iki taraf ayrılmış. Dosyalarınıza dokunulmadı. Birleştirmek için projeyi editörünüzde ya da terminalde açıp \"git pull --no-rebase\" çalıştırın.", "Both you and the remote have new commits, so the two have diverged. Your files were not touched. To merge them, open the project in your editor or a terminal and run \"git pull --no-rebase\".") }
        else if has(&["would be overwritten by"]) { t("Kaydedilmemiş değişiklikleriniz bu işlemle ezilecekti, o yüzden yapılmadı. Önce değişikliklerinizi kaydedin.", "This would have overwritten changes you have not committed, so nothing was done. Commit your changes first.") }
        else if has(&["Host key verification failed"]) { t("Bu sunucuya SSH ile ilk kez bağlanılıyor. Terminalde bir kez \"git fetch\" çalıştırıp sunucuyu onaylayın.", "This is the first SSH connection to this server. Run \"git fetch\" once in a terminal and confirm the server.") }
        else if has(&["Permission denied (publickey"]) { t("Sunucu SSH anahtarınızı kabul etmedi.", "The server did not accept your SSH key.") }
        else if has(&["credential-manager' is not a git command"]) { t("Git'in oturum açma yardımcısı bu kurulumda yok. Paketler sayfasından Git'i kurun.", "This Git has no sign-in helper. Install Git from the Packages page.") }
        else if has(&["Authentication failed", "could not read Username", "could not read Password", "terminal prompts disabled", "error: 403", "error: 401"]) { t("Oturum açılamadı ya da bu hesabın depoya izni yok.", "Signing in failed, or this account has no access to the repository.") }
        else if has(&["Repository not found", "does not appear to be a git repository", "not found"]) && has(&["repository", "Repository"]) { t("Bu adreste depo bulunamadı ya da hesabınızın onu görme izni yok.", "There is no repository at this address, or your account is not allowed to see it.") }
        else if has(&["Could not resolve host", "Failed to connect", "Couldn't connect", "Connection timed out", "Could not resolve hostname", "Connection was reset"]) { t("Sunucuya ulaşılamadı. İnternet bağlantınızı ve adresi denetleyin.", "The server could not be reached. Check your connection and the address.") }
        else if has(&["index.lock"]) { t("Bu depoda başka bir Git işlemi sürüyor. Bitince yeniden deneyin. Açık bir Git programı yoksa .git klasöründeki index.lock dosyası yarım kalmış bir işlemden kalmıştır, silebilirsiniz.", "Another Git program is working in this repository. Try again when it is done. If none is open, .git/index.lock is left over from an interrupted one and can be deleted.") }
        else if has(&["dubious ownership"]) { t("Bu klasörün sahibi başka bir Windows kullanıcısı, Git o yüzden açmıyor. Klasör sizinse aşağıdaki komutu terminalde bir kez çalıştırın.", "This folder belongs to another Windows user, so Git does not open it. If it is yours, run the command below once in a terminal.") }
        else if has(&["Please tell me who you are", "empty ident name", "no email was given"]) { t("Kayıtlar için adınızı ve e-postanızı yazın.", "Enter your name and e-mail for the commits.") }
        else if has(&["shallow update not allowed"]) { t("Bu depo yalnızca son kayıtlarla indirilmiş. Terminalde \"git fetch --unshallow\" çalıştırın.", "Only the latest commits of this repository were downloaded. Run \"git fetch --unshallow\" in a terminal.") }
        else if has(&["already exists"]) && has(&["branch named"]) { t("Bu adda bir dal zaten var.", "A branch with this name already exists.") }
        else { return None })
}

impl Git {
    pub fn new(app: &App, dir: &Path) -> Option<Self> {
        let site = app.sites.iter().find(|s| s.dir == dir);
        Some(Self { exe: find(app)?, dir: dir.into(), tmp: app.paths.tmp(), vars: env::vars_for(app, webconf::site_php(app, site)), api: api_address(), stop: Default::default() })
    }

    fn command(&self) -> Command {
        let mut c = Command::new(&self.exe);
        c.current_dir(&self.dir).creation_flags(win::NO_WINDOW).envs(self.vars.iter().map(|v| (&v.0, &v.1)));
        // A terminal or hook that started us must not point Git elsewhere, and traces could write down a token.
        for (k, _) in std::env::vars_os() {
            let k = k.to_string_lossy().into_owned();
            if ["GIT_TRACE", "GCM_TRACE"].iter().any(|p| k.starts_with(p)) || ["GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE", "GIT_COMMON_DIR", "GIT_OBJECT_DIRECTORY", "GIT_NAMESPACE", "GIT_PREFIX", "GIT_CURL_VERBOSE", "GIT_CONFIG_PARAMETERS"].contains(&k.as_str()) { c.env_remove(k); }
        }
        c.envs([("GIT_TERMINAL_PROMPT", "0"), ("GIT_ASKPASS", ""), ("GIT_EDITOR", "true"), ("GIT_PAGER", "cat"), ("LC_ALL", "C.UTF-8")]);
        // Never a repository from a folder above, nor one that hides in the project folder itself.
        if let Some(up) = self.dir.parent() { c.env("GIT_CEILING_DIRECTORIES", up); }
        c.args(["-c", "core.fsmonitor=false", "-c", "safe.bareRepository=explicit", "-c", "core.quotePath=false", "-c", "log.showSignature=false", "--no-pager"]);
        c
    }

    fn run(&self, args: &[&str], input: &[u8], limit: Duration) -> Result<Out> { let mut c = self.command(); c.args(args); self.wait(c, input, limit, &|_| ()) }

    /// Only looks: without the locks and the hooks that even reading can set off.
    fn read(&self, args: &[&str]) -> Result<Out> { self.read_for(args, QUICK) }

    fn read_for(&self, args: &[&str], limit: Duration) -> Result<Out> {
        let mut c = self.command();
        c.envs([("GIT_OPTIONAL_LOCKS", "0"), ("GIT_NO_LAZY_FETCH", "1")]).args(["-c", "core.hooksPath=/dev/null"]).args(args);
        self.wait(c, &[], limit, &|_| ())
    }

    fn ask(&self, args: &[&str]) -> Result<String> { let o = self.read(args)?; if o.ok { Ok(o.text()) } else { o.fail() } }

    /// Runs it to the end, to the time limit or until `stop`. `log` gets the lines of its progress.
    fn wait(&self, mut c: Command, input: &[u8], limit: Duration, log: &dyn Fn(String)) -> Result<Out> {
        ensure!(!self.stop.load(Relaxed), "{}", t("İşlem durduruldu", "Stopped"));
        let mut child = c.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().with_context(|| self.exe.display().to_string())?;
        let mut stdin = child.stdin.take().context("stdin")?;
        let input = input.to_vec();
        std::thread::spawn(move || { let _ = stdin.write_all(&input); });
        // Kept outside the threads: something a hook left running can hold the pipes open after Git has ended.
        let (out, err) = (Arc::new(Mutex::new(vec![])), Arc::new(Mutex::new(vec![])));
        let pump = |mut r: Box<dyn Read + Send>, to: &Arc<Mutex<Vec<u8>>>| { let to = to.clone(); std::thread::spawn(move || { let mut b = [0; 16384]; while let Ok(n) = r.read(&mut b) && n > 0 { to.lock().unwrap().extend_from_slice(&b[..n]); } }) };
        let threads = [pump(Box::new(child.stdout.take().context("stdout")?), &out), pump(Box::new(child.stderr.take().context("stderr")?), &err)];
        let (from, mut said) = (Instant::now(), 0);
        let ended = loop {
            if let Some(s) = child.try_wait()? { break Ok(s.success()); }
            if self.stop.load(Relaxed) { break Err(t("İşlem durduruldu", "Stopped")); }
            if from.elapsed() > limit { break Err(t("Git zamanında yanıt vermedi, işlem durduruldu", "Git did not answer in time and was stopped")); }
            let new = { let e = err.lock().unwrap(); let end = e.iter().rposition(|b| *b == b'\r' || *b == b'\n').unwrap_or(0); (end > said).then(|| { let l = String::from_utf8_lossy(&e[said..end]).into_owned(); said = end; l }) };
            if let Some(l) = new.as_deref().and_then(|l| l.rsplit(['\r', '\n']).map(str::trim).find(|l| !l.is_empty())) { log(clean(l)); }
            std::thread::sleep(Duration::from_millis(if from.elapsed().as_millis() < 300 { 4 } else { 40 }));
        };
        let ok = match ended { Ok(ok) => ok, Err(why) => { win::kill_tree(child.id()); let _ = child.wait(); bail!("{why}"); } };
        let patience = Instant::now();
        while threads.iter().any(|t| !t.is_finished()) && patience.elapsed() < Duration::from_secs(2) { std::thread::sleep(Duration::from_millis(2)); }
        let err = String::from_utf8_lossy(&err.lock().unwrap()).into_owned();
        Ok(Out { ok, out: std::mem::take(&mut *out.lock().unwrap()), err })
    }

    // ---- Looking ------------------------------------------------------------------------

    /// Every setting in force but the ones we pass along ourselves: where it comes from, name in small letters, value.
    fn settings(&self) -> Result<Vec<(String, String, String)>> {
        let s = self.ask(&["config", "--list", "--includes", "--show-scope", "-z"])?;
        let mut it = s.split('\0');
        let mut v = vec![];
        while let (Some(scope), Some(kv)) = (it.next(), it.next()) { let (k, x) = kv.split_once('\n').unwrap_or((kv, "")); if scope != "command" { v.push((scope.into(), k.to_lowercase(), x.into())); } }
        Ok(v)
    }

    /// Has a repository of its own, whatever its state.
    pub fn is_repo(&self) -> bool { self.dir.join(".git").exists() }

    fn hooks(&self, set: &[(String, String, String)]) -> Vec<String> {
        let own = set.iter().rev().find(|s| s.1 == "core.hookspath").map(|s| self.dir.join(&s.2));
        let dir = own.unwrap_or_else(|| self.dir.join(".git").join("hooks"));
        ["pre-commit", "prepare-commit-msg", "commit-msg", "post-commit", "pre-push"].iter().filter(|h| dir.join(h).is_file()).map(|h| h.to_string()).collect()
    }

    /// `trusted` holds the settings the user has already agreed to run.
    pub fn look(&self, framework: &str, trusted: &[String]) -> Result<Look> {
        if !self.is_repo() { return self.plan(framework, &[]).map(Look::New); }
        let set = self.settings()?;
        let odd: Vec<String> = set.iter().filter(|s| runs_things(&s.0, &s.1, &s.2)).map(|s| clean(&format!("{} = {}", s.1, s.2.chars().take(160).collect::<String>()))).collect();
        if odd.iter().any(|o| !trusted.contains(o)) { return Ok(Look::Ask(odd)); }
        let top = self.ask(&["rev-parse", "--show-toplevel"])?;
        ensure!(fs::canonicalize(top.trim_end_matches(['\r', '\n'])).ok() == fs::canonicalize(&self.dir).ok(), "{} {}", t("Bu klasörün deposu başka bir klasöre bağlı:", "The repository of this folder belongs to another folder:"), top.trim());
        let status = self.status()?;
        if !status.commits { return self.plan(framework, &set).map(Look::New); }
        let (mut branches, mut away) = (vec![], vec![]);
        for l in self.ask(&["for-each-ref", "--format=%(refname)", "refs/heads", "refs/remotes/origin"])?.lines() {
            if let Some(b) = l.strip_prefix("refs/heads/") { branches.push(b.to_string()); }
            else if let Some(b) = l.strip_prefix("refs/remotes/origin/") && b != "HEAD" { away.push(b.to_string()); }
        }
        away.retain(|b| !branches.contains(b));
        let git = self.dir.join(".git");
        let halfway = [("MERGE_HEAD", t("birleştirme (merge)", "merge")), ("rebase-merge", "rebase"), ("rebase-apply", "rebase"), ("CHERRY_PICK_HEAD", "cherry-pick"), ("REVERT_HEAD", "revert")].iter().find(|h| git.join(h.0).exists()).map(|h| h.1);
        Ok(Look::Repo(Repo { risks: self.risks(&status.changes), remote: setting(&set, "remote.origin.url").map(|u| clean(&u)), name: setting(&set, "user.name"), mail: setting(&set, "user.email"), hooks: self.hooks(&set), branches, away, halfway, status }))
    }

    fn status(&self) -> Result<Status> { Ok(parse_status(&self.ask(&["status", "--porcelain=v2", "--branch", "-z", "--untracked-files=all", "--ignore-submodules=dirty"])?)) }

    /// What a first commit would take, found with a repository in our own temporary folder.
    fn plan(&self, framework: &str, set: &[(String, String, String)]) -> Result<Plan> {
        static TURN: AtomicU32 = AtomicU32::new(0);
        let tmp = self.tmp.join(format!("git-{}-{}", std::process::id(), TURN.fetch_add(1, Relaxed)));
        fs::create_dir_all(&tmp)?;
        let r = (|| {
            let ignore = missing_lines(&self.ignore_file()?, &ignore_lines(framework, |f| self.dir.join(f).exists()));
            let at = tmp.join("r");
            let own = Self { dir: tmp.clone(), ..self.clone() };
            let o = own.run(&["init", "-q", "--template=", "--", "r"], &[], QUICK)?;
            if !o.ok { return o.fail(); }
            fs::create_dir_all(at.join(".git").join("info"))?;
            fs::write(at.join(".git").join("info").join("exclude"), ignore.join("\n") + "\n")?;
            let (g, w) = (format!("--git-dir={}", at.join(".git").display()), format!("--work-tree={}", self.dir.display()));
            let s = parse_status(&self.ask(&[&g, &w, "status", "--porcelain=v2", "--branch", "-z", "--untracked-files=all"])?);
            let own = if set.is_empty() { own.settings()? } else { set.to_vec() };
            let outer = self.dir.ancestors().skip(1).find(|d| d.join(".git").exists()).map(Path::to_path_buf).filter(|_| set.is_empty());
            Ok(Plan { risks: self.risks(&s.changes), files: s.changes.into_iter().map(|c| c.path).collect(), ignore, outer, name: setting(&own, "user.name"), mail: setting(&own, "user.email"), hooks: self.hooks(&own), remote: setting(set, "remote.origin.url").map(|u| clean(&u)) })
        })();
        let _ = fs::remove_dir_all(&tmp);
        r
    }

    /// Files among these that should not be committed without a second thought.
    fn risks(&self, files: &[Change]) -> Vec<Risk> {
        let (mut out, packages) = (vec![], self.dir.join("composer.json").is_file());
        for c in files.iter().filter(|c| c.kind != Kind::Deleted) {
            if c.path.ends_with('/') { group(&mut out, &c.path, Why::Repo); continue; }
            if let Some(w) = name_risk(&c.path, packages) { group(&mut out, &c.path, w); continue; }
            let p = self.dir.join(&c.path);
            let Ok(m) = fs::symlink_metadata(&p) else { continue };
            if !m.is_file() { continue; }
            if m.len() > BIG { group(&mut out, &c.path, Why::Big(m.len())); }
            else if m.len() <= TEXT && let Some((what, line)) = fs::read(&p).ok().and_then(|b| key_inside(&b)) { group(&mut out, &c.path, Why::Inside(what, line)); }
        }
        out
    }

    /// Secrets in commits that `range` would send, and whether the search could finish.
    fn sent(&self, range: &[&str]) -> Result<(Vec<Risk>, bool)> {
        let log = |extra: &[&str], limit| -> Result<Option<Vec<String>>> {
            let o = self.read_for(&[&["-c", "log.showRoot=true", "log", "--format=", "--name-only", "-z", "--no-renames", "--no-ext-diff", "--no-textconv", "--diff-filter=d"], extra, range, &["--"]].concat(), limit);
            match o { Ok(o) if o.ok => Ok(Some(o.text().split('\0').map(|n| n.trim_start_matches('\n').to_string()).filter(|n| !n.is_empty()).collect::<BTreeSet<_>>().into_iter().collect())), Ok(o) => o.fail(), Err(_) if !self.stop.load(Relaxed) => Ok(None), Err(e) => Err(e) }
        };
        let (names, pattern) = (log(&[], Duration::from_secs(120))?, format!("-G{}", all_keys()));
        let inside = log(&[&pattern], Duration::from_secs(180))?;
        let whole = names.is_some() && inside.is_some();
        let packages = self.dir.join("composer.json").is_file();
        let mut out: Vec<Risk> = names.unwrap_or_default().into_iter().filter_map(|n| name_risk(&n, packages).filter(|w| w.secret()).map(|why| Risk { path: n, why, files: 1 })).collect();
        for path in inside.unwrap_or_default() {
            if out.iter().any(|r| r.path == path) { continue; }
            // The line is told from the newest commit, if it still has it.
            let now = self.read(&["show", "--no-textconv", &format!("HEAD:{path}")]).ok().filter(|o| o.ok).and_then(|o| key_inside(&o.out));
            let (what, line) = now.unwrap_or((t("Bilinen türde bir", "Known kind of"), 0));
            out.push(Risk { path, why: Why::Inside(what, line), files: 1 });
        }
        Ok((out, whole))
    }

    // ---- .gitignore and commits ---------------------------------------------------------

    fn ignore_file(&self) -> Result<Vec<u8>> {
        let f = self.dir.join(".gitignore");
        match fs::symlink_metadata(&f) {
            Err(_) => Ok(vec![]),
            Ok(m) => {
                let b = if m.is_file() { fs::read(&f)? } else { bail!("{}: {}", f.display(), t("dosya değil", "not a file")) };
                ensure!(!b.starts_with(&[0xff, 0xfe]) && !b.starts_with(&[0xfe, 0xff]), "{}", t(".gitignore UTF-16 olarak kaydedilmiş, Git onu okuyamaz. Dosyayı UTF-8 olarak kaydedin.", ".gitignore is saved as UTF-16, which Git cannot read. Save it as UTF-8."));
                Ok(b)
            }
        }
    }

    fn add_ignore(&self, lines: &[String]) -> Result<()> {
        let old = self.ignore_file()?;
        if lines.is_empty() { return Ok(()); }
        let nl = if old.windows(2).any(|w| w == b"\r\n") { "\r\n" } else { "\n" };
        let mut new = old;
        if !new.is_empty() && !new.ends_with(b"\n") { new.extend(nl.as_bytes()); }
        for l in lines { new.extend(l.as_bytes()); new.extend(nl.as_bytes()); }
        Ok(fs::write(self.dir.join(".gitignore"), new)?)
    }

    /// Keeps files out of the repository from now on. They stay on the disk.
    pub fn exclude(&self, paths: &[String]) -> Result<()> {
        let old = self.ignore_file()?;
        let old = String::from_utf8_lossy(&old);
        self.add_ignore(&paths.iter().map(|p| ignore_line(p)).filter(|l| !old.lines().any(|o| o.trim_end() == l)).collect::<Vec<_>>())?;
        let known = self.ask(&["ls-files", "-z"])?;
        let list: Vec<&str> = known.split('\0').filter(|f| !f.is_empty() && paths.iter().any(|p| covers(p, f))).collect();
        if list.is_empty() { return Ok(()); }
        let o = self.run(&["update-index", "--force-remove", "-z", "--stdin"], list.join("\0").as_bytes(), QUICK)?;
        if o.ok { Ok(()) } else { o.fail() }
    }

    /// Commits these changes and nothing else. Risky ones have to be in `accepted`.
    pub fn commit(&self, paths: &BTreeSet<String>, message: &str, accepted: &BTreeSet<String>) -> Result<()> {
        ensure!(!message.trim().is_empty(), "{}", t("Kayıt için kısa bir açıklama yazın.", "Write a short message for the commit."));
        let s = self.status()?;
        ensure!(!s.changes.iter().any(|c| c.kind == Kind::Conflict), "{}", t("Çakışan dosyalar var. Önce onları editörünüzde düzeltin.", "Some files are in conflict. Resolve them in your editor first."));
        let (mut chosen, rest): (Vec<Change>, Vec<Change>) = s.changes.into_iter().partition(|c| paths.contains(&c.path));
        ensure!(!chosen.is_empty(), "{}", t("Kaydedilecek dosya seçilmedi.", "No file was chosen."));
        let bad: Vec<Risk> = self.risks(&chosen).into_iter().filter(|r| r.why.never() || !accepted.contains(&r.path)).collect();
        if !bad.is_empty() { return Err(Refused::Risky(bad).into()); }
        // Files staged elsewhere but not chosen here go back to "changed"; the files themselves stay as they are.
        let back: Vec<&str> = rest.iter().filter(|c| c.staged != b'.').flat_map(|c| [Some(c.path.as_str()), c.from.as_deref()]).flatten().collect();
        let step = |args: &[&str], list: &[&str]| -> Result<()> { if list.is_empty() { return Ok(()); } let o = self.run(args, list.join("\0").as_bytes(), COMMIT)?; if o.ok { Ok(()) } else { o.fail() } };
        step(&["--literal-pathspecs", "reset", "-q", "--pathspec-from-file=-", "--pathspec-file-nul"], &back)?;
        // A file taken out of the repository is still on the disk and must not come back.
        chosen.retain(|c| c.work != b'.');
        let add: Vec<&str> = chosen.iter().flat_map(|c| [Some(c.path.as_str()), c.from.as_deref().filter(|_| c.work == b'R')]).flatten().collect();
        step(&["update-index", "--add", "--remove", "--replace", "-z", "--stdin"], &add)?;
        let o = self.run(&["commit", "-q", "-F", "-"], message.trim().as_bytes(), COMMIT)?;
        if o.ok { return Ok(()); }
        let said = o.said();
        let hooks = self.hooks(&self.settings()?);
        if explain(&said).is_none() && !said.contains("fatal:") && hooks.iter().any(|h| h != "pre-push" && h != "post-commit") { bail!("{}\n\n{said}", t("Projenin kendi denetimi (Git hook) kaydı durdurdu. Dosyalarınız olduğu gibi duruyor. Çıktısı:", "The project's own check (a Git hook) stopped the commit. Your files are unchanged. It said:")); }
        o.fail()
    }

    /// Name and e-mail of commits, for this repository only.
    pub fn set_author(&self, name: &str, mail: &str) -> Result<()> {
        ensure!(valid_name(name) && valid_mail(mail), "{}", t("Geçerli bir ad ve e-posta yazın.", "Enter a valid name and e-mail address."));
        for (k, v) in [("user.name", name.trim()), ("user.email", mail.trim())] { let o = self.run(&["config", "--local", "--replace-all", "--", k, v], &[], QUICK)?; if !o.ok { return o.fail(); } }
        Ok(())
    }

    // ---- Branches, pull and push --------------------------------------------------------

    pub fn new_branch(&self, name: &str) -> Result<()> {
        ensure!(valid_branch(name) && self.read(&["check-ref-format", "--branch", name])?.ok, "{}", t("Dal adı uygun değil. Harf, rakam, - ve / kullanın.", "This is not a valid branch name. Use letters, digits, - and /."));
        let o = self.run(&["switch", "-q", "--no-track", "-c", name], &[], COMMIT)?;
        if o.ok { Ok(()) } else { o.fail() }
    }

    /// `away`: the branch is only on the remote so far.
    pub fn switch(&self, name: &str, away: bool) -> Result<()> {
        ensure!(valid_branch(name), "{name}");
        let from = format!("origin/{name}");
        let o = if away { self.run(&["switch", "-q", "-c", name, "--track", &from], &[], COMMIT)? } else { self.run(&["switch", "-q", "--no-guess", name], &[], COMMIT)? };
        if o.ok { Ok(()) } else { o.fail() }
    }

    /// Git Credential Manager, for a Git that is set up without a helper. Never the real one while testing against another server.
    fn manager(&self) -> &str { if cfg!(test) || self.api != API { "sunucuk-test-has-none" } else { "manager" } }

    /// For commands that talk to a server.
    fn online(&self, set: &[(String, String, String)]) -> Command {
        let mut c = self.command();
        let helper = set.iter().rfind(|s| s.1 == "credential.helper").is_some_and(|s| !s.2.is_empty()) || set.iter().any(|s| s.1.starts_with("credential.") && s.1.ends_with(".helper") && s.1 != "credential.helper" && !s.2.is_empty());
        if !helper { c.args(["-c", &format!("credential.helper={}", self.manager())]); }
        // ssh would wait for an answer in a window nobody sees.
        if !set.iter().any(|s| s.1 == "core.sshcommand") && ["GIT_SSH", "GIT_SSH_COMMAND"].iter().all(|v| std::env::var_os(v).is_none()) { c.env("GIT_SSH_COMMAND", "ssh -o BatchMode=yes"); }
        c
    }

    fn talk(&self, args: &[&str], log: &dyn Fn(String)) -> Result<()> {
        let mut c = self.online(&self.settings()?);
        c.args(args);
        let o = self.wait(c, &[], TRANSFER, log)?;
        if o.ok { Ok(()) } else { o.fail() }
    }

    /// Learns what is new on the remote; the files stay as they are.
    pub fn fetch(&self, log: &dyn Fn(String)) -> Result<()> { self.talk(&["fetch", "--progress", "--no-recurse-submodules", "origin"], log) }

    pub fn pull(&self, log: &dyn Fn(String)) -> Result<()> { self.talk(&["pull", "--progress", "--ff-only", "--no-rebase", "--no-autostash", "--no-recurse-submodules"], log) }

    /// Sends the current branch. `known`: the user has seen the secrets in the commits and sends them to a private place.
    pub fn push(&self, known: bool, log: &dyn Fn(String)) -> Result<()> { self.send(Some(known), log) }

    /// `known` None: the commits have just been searched.
    fn send(&self, known: Option<bool>, log: &dyn Fn(String)) -> Result<()> {
        let s = self.status()?;
        let branch = s.branch.context(t("Şu an bir dalda değilsiniz. Önce bir dal oluşturun.", "You are not on a branch. Create one first."))?;
        ensure!(valid_branch(&branch), "{branch}");
        let url = setting(&self.settings()?, "remote.origin.url").context(t("Bu deponun gönderileceği bir adres yok.", "This repository has no address to push to."))?;
        let track = self.ask(&["for-each-ref", "--format=%(upstream)%00%(upstream:remotename)%00%(upstream:remoteref)", &format!("refs/heads/{branch}")])?;
        let v: Vec<&str> = track.trim_end().split('\0').collect();
        let (up, remote, to) = match v[..] { [up, r, to] if !up.is_empty() && !r.is_empty() && r != "." && to.starts_with("refs/heads/") => (Some(up), r, to.to_string()), _ => (None, "origin", format!("refs/heads/{branch}")) };
        let there = up.filter(|u| self.read(&["rev-parse", "-q", "--verify", u]).is_ok_and(|o| o.ok));
        let range = there.map(|u| format!("{u}..HEAD"));
        if let Some(known) = known {
            let (list, whole) = self.sent(&match &range { Some(r) => vec![r.as_str()], None => EVERYTHING.to_vec() })?;
            let public = !list.is_empty() && self.is_public(&url);
            if public || !known && !(list.is_empty() && whole) { return Err(Refused::History { list, whole, public }.into()); }
        }
        let spec = format!("refs/heads/{branch}:{to}");
        let mut args = vec!["push", "--progress", "--no-follow-tags"];
        if up.is_none() { args.push("-u"); }
        args.extend(["--", remote, &spec]);
        self.talk(&args, log)
    }

    /// Whether anybody can read a GitHub repository. Asked without a sign-in.
    fn is_public(&self, url: &str) -> bool {
        let Some(p) = web_url(url).and_then(|u| u.strip_prefix("https://github.com/").map(String::from)) else { return false };
        agent().get(format!("{}/repos/{p}", self.api)).call().is_ok_and(|r| r.status() == 200)
    }

    // ---- First publication --------------------------------------------------------------

    /// Makes the first commit where there is none, creates the repository and sends it. Gives the address of its page.
    pub fn publish(&self, framework: &str, s: &Order, log: &dyn Fn(String)) -> Result<String> {
        match &s.to {
            Target::GitHub { name, .. } => ensure!(valid_repo(name), "{}", t("Depo adında yalnızca harf, rakam, nokta, - ve _ olabilir.", "A repository name may contain letters, digits, dots, - and _ only.")),
            Target::Url(u) => check_url(u)?,
        }
        let public = matches!(s.to, Target::GitHub { public: true, .. });
        let fresh = !self.is_repo();
        let set = if fresh { vec![] } else { self.settings()? };
        let old = setting(&set, "remote.origin.url");
        ensure!(old.is_none() || s.replace, "{}: {}", t("Bu deponun zaten bir adresi var", "This repository already has an address"), clean(old.as_deref().unwrap_or_default()));
        if fresh || !self.status()?.commits { self.first_commit(framework, s, public, fresh, log)?; }
        // Before anything exists on the other side.
        let (mut list, whole) = self.sent(EVERYTHING)?;
        let public = public || matches!(&s.to, Target::Url(u) if !list.is_empty() && self.is_public(u));
        if !public { list.retain(|r| !s.accepted.contains(&r.path)); }
        if (public || !s.known) && !(list.is_empty() && whole) { return Err(Refused::History { list, whole, public }.into()); }
        let url = match &s.to { Target::GitHub { name, public } => { log(t("GitHub oturumu bekleniyor…", "Waiting for the GitHub sign-in…").into()); self.create(name, *public)? } Target::Url(u) => u.trim().to_string() };
        let step = |args: &[&str]| -> Result<()> { let o = self.run(args, &[], QUICK)?; if o.ok { Ok(()) } else { o.fail() } };
        if old.is_some() {
            // The usual name for where a project was copied from; its branches must not follow it any more.
            step(if set.iter().any(|s| s.1.starts_with("remote.upstream.")) { &["remote", "remove", "origin"] } else { &["remote", "rename", "origin", "upstream"] })?;
            if let Some(b) = self.status()?.branch { let _ = self.run(&["branch", "--unset-upstream", "--", &b], &[], QUICK)?; }
        }
        step(&["remote", "add", "--", "origin", &url])?;
        log(t("Gönderiliyor…", "Sending…").into());
        self.send(None, log)?;
        Ok(web_url(&url).unwrap_or(clean(&url)))
    }

    fn first_commit(&self, framework: &str, s: &Order, public: bool, fresh: bool, log: &dyn Fn(String)) -> Result<()> {
        let plan = self.plan(framework, &if fresh { vec![] } else { self.settings()? })?;
        // Checked before the first file is written.
        let open: Vec<Risk> = plan.risks.iter().filter(|r| s.accepted.contains(&r.path) && (r.why.never() || public && r.why.secret())).cloned().collect();
        if !open.is_empty() { return Err(if public { Refused::History { list: open, whole: true, public } } else { Refused::Risky(open) }.into()); }
        let new: Vec<Risk> = plan.risks.iter().filter(|r| !s.accepted.contains(&r.path) && !s.seen.contains(&r.path)).cloned().collect();
        if !new.is_empty() { return Err(Refused::Risky(new).into()); }
        ensure!(!s.message.trim().is_empty(), "{}", t("Kayıt için kısa bir açıklama yazın.", "Write a short message for the commit."));
        if s.author.is_none() { ensure!(plan.name.is_some() && plan.mail.is_some(), "{}", t("Kayıtlar için adınızı ve e-postanızı yazın.", "Enter your name and e-mail for the commits.")); }
        if let Some((n, m)) = &s.author { ensure!(valid_name(n) && valid_mail(m), "{}", t("Geçerli bir ad ve e-posta yazın.", "Enter a valid name and e-mail address.")); }
        log(t("Depo hazırlanıyor…", "Preparing the repository…").into());
        if fresh {
            let branch = self.read(&["config", "init.defaultBranch"])?.text().trim().to_string();
            let o = self.run(&["init", "-q", "-b", if valid_branch(&branch) { &branch } else { "main" }], &[], QUICK)?;
            if !o.ok { return o.fail(); }
        } else {
            // Nothing is committed yet, so what somebody staged earlier is simply gathered again.
            let o = self.run(&["read-tree", "--empty"], &[], QUICK)?;
            if !o.ok { return o.fail(); }
        }
        if let Some((n, m)) = &s.author { self.set_author(n, m)?; }
        self.add_ignore(&plan.ignore)?;
        let out: Vec<String> = plan.risks.iter().filter(|r| !s.accepted.contains(&r.path)).map(|r| r.path.clone()).collect();
        self.exclude(&out)?;
        let files = self.status()?.changes.into_iter().map(|c| c.path).collect();
        log(t("Kaydediliyor…", "Committing…").into());
        self.commit(&files, &s.message, &s.accepted)
    }

    // ---- GitHub -------------------------------------------------------------------------

    /// Asks Git for the sign-in to GitHub; its helper opens a window where there is none yet.
    fn sign_in(&self) -> Result<Login> {
        // From our own folder, so that nothing the project says about sign-ins counts.
        let own = Self { dir: self.tmp.clone(), ..self.clone() };
        fs::create_dir_all(&own.dir)?;
        let mut c = own.online(&own.settings()?);
        c.args(["credential", "fill"]);
        let o = own.wait(c, b"protocol=https\nhost=github.com\n\n", SIGN_IN, &|_| ())?;
        let text = o.text();
        match text.lines().find_map(|l| l.strip_prefix("password=")).filter(|p| o.ok && !p.is_empty()) {
            Some(p) => Ok(Login { token: p.into(), all: text.clone() }),
            None => { let e = clean(o.err.trim()); bail!("{}{}", explain(&e).unwrap_or(t("GitHub oturumu açılmadı.", "You are not signed in to GitHub.")), if e.is_empty() { String::new() } else { format!("\n\n{e}") }) }
        }
    }

    /// Tells the helper whether the sign-in was good, as Git itself does, so it need not ask again.
    fn verdict(&self, l: &Login, good: bool) {
        let own = Self { dir: self.tmp.clone(), ..self.clone() };
        let Ok(set) = own.settings() else { return };
        let mut c = own.online(&set);
        c.args(["credential", if good { "approve" } else { "reject" }]);
        let _ = own.wait(c, format!("{}\n\n", l.all.trim_end()).as_bytes(), QUICK, &|_| ());
    }

    fn call(&self, l: &Login, path: &str, body: Option<&serde_json::Value>) -> Result<(u16, serde_json::Value)> {
        let (url, bearer) = (format!("{}{path}", self.api), format!("Bearer {}", l.token));
        let head = |k| match k { 0 => ("Authorization", bearer.as_str()), 1 => ("Accept", "application/vnd.github+json"), _ => ("X-GitHub-Api-Version", "2022-11-28") };
        let r = match body {
            Some(b) => (0..3).map(head).fold(agent().post(&url), |r, h| r.header(h.0, h.1)).header("Content-Type", "application/json").send(b.to_string()),
            None => (0..3).map(head).fold(agent().get(&url), |r, h| r.header(h.0, h.1)).call(),
        };
        let Ok(mut r) = r else { return Err(Refused::Offline.into()) };
        let code = r.status().as_u16();
        let j = r.body_mut().with_config().limit(4 << 20).lossy_utf8(true).read_to_string().ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
        match code { 401 => self.verdict(l, false), 200..=299 => self.verdict(l, true), _ => {} }
        if code == 401 { return Err(Refused::SignIn.into()); }
        Ok((code, j))
    }

    /// Name, and the address GitHub gives everybody so that commits need not show the real one.
    pub fn account(&self) -> Result<(String, String)> {
        let (code, j) = self.call(&self.sign_in()?, "/user", None)?;
        let (Some(login), Some(id), 200) = (j["login"].as_str().filter(|l| valid_repo(l)), j["id"].as_u64(), code) else { return Err(answer(code, &j)) };
        let name = j["name"].as_str().filter(|n| valid_name(n)).unwrap_or(login);
        Ok((name.into(), format!("{id}+{login}@users.noreply.github.com")))
    }

    fn create(&self, name: &str, public: bool) -> Result<String> {
        let (code, j) = self.call(&self.sign_in()?, "/user/repos", Some(&serde_json::json!({ "name": name, "private": !public })))?;
        match code {
            201 => {
                let url = j["clone_url"].as_str().unwrap_or_default();
                ensure!(url.starts_with("https://github.com/") && web_url(url).is_some(), "{}", t("GitHub beklenmeyen bir yanıt verdi.", "GitHub sent an unexpected response."));
                // Never what was asked to be private in the open.
                ensure!(public || j["private"].as_bool() == Some(true), "{}: {}", t("GitHub depoyu gizli açmadı, bu yüzden bir şey gönderilmedi", "GitHub did not make the repository private, so nothing was sent"), url);
                Ok(url.into())
            }
            422 if j["errors"].as_array().is_some_and(|e| e.iter().any(|e| e["message"].as_str().is_some_and(|m| m.contains("already exists")))) => Err(Refused::Taken(name.into()).into()),
            403 | 404 if !j["message"].as_str().is_some_and(|m| m.contains("rate limit")) => Err(Refused::NoRights.into()),
            _ => Err(answer(code, &j)),
        }
    }
}

/// Sign-in as Git handed it over. Not printable on purpose.
struct Login { token: String, all: String }

pub enum Target { GitHub { name: String, public: bool }, Url(String) }

/// Everything the user decided before pressing "send".
pub struct Order {
    pub to: Target,
    pub message: String,
    /// Name and e-mail to store for this repository; None keeps Git's settings.
    pub author: Option<(String, String)>,
    /// Risky files that go along anyway.
    pub accepted: BTreeSet<String>,
    /// Risky files the user was shown; those not accepted are excluded.
    pub seen: BTreeSet<String>,
    /// Knows about the secrets in older commits.
    pub known: bool,
    /// May replace the present address of the repository.
    pub replace: bool,
}

fn answer(code: u16, j: &serde_json::Value) -> anyhow::Error {
    let m: String = j["message"].as_str().unwrap_or_default().chars().take(200).collect();
    anyhow::anyhow!("{} ({code}) {m}", t("GitHub isteği kabul etmedi", "GitHub did not accept the request"))
}

/// Debug builds can be pointed at a server on this computer.
fn api_address() -> String {
    #[cfg(debug_assertions)]
    if let Ok(a) = std::env::var("SUNUCUK_GITHUB_API") { return a; }
    API.into()
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder().https_only(!cfg!(debug_assertions)).http_status_as_error(false).max_redirects(0).max_redirects_will_error(false).user_agent(concat!("Sunucuk/", env!("CARGO_PKG_VERSION")))
        .timeout_connect(Some(Duration::from_secs(20))).timeout_global(Some(Duration::from_secs(60))).build().new_agent()
}

fn setting(set: &[(String, String, String)], key: &str) -> Option<String> { set.iter().rev().find(|s| s.1 == key).map(|s| s.2.clone()).filter(|v| !v.trim().is_empty()) }

/// Settings inside a project that start programs or lead to other addresses. The user's own settings are trusted.
fn runs_things(scope: &str, key: &str, value: &str) -> bool {
    if !["local", "worktree"].contains(&scope) { return false; }
    let word = |v: &str| v.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
    let last = key.rsplit('.').next().unwrap_or("");
    match key.split('.').next().unwrap_or("") {
        "core" => ["sshcommand", "gitproxy", "askpass", "worktree", "alternaterefscommand"].contains(&last),
        "credential" => last == "helper" && !word(value),
        // What `git lfs install --local` writes.
        "filter" => ["clean", "smudge", "process"].contains(&last) && !(value.starts_with("git-lfs ") && value.bytes().all(|b| b.is_ascii_alphanumeric() || b" -%".contains(&b))),
        "diff" => ["external", "command", "textconv"].contains(&last),
        "merge" => last == "driver",
        "gpg" => ["program", "defaultkeycommand"].contains(&last),
        "remote" => ["uploadpack", "receivepack", "vcs", "proxy"].contains(&last) || last == "pushurl",
        "url" => ["insteadof", "pushinsteadof"].contains(&last),
        "http" => ["proxy", "sslverify", "sslcainfo"].contains(&last),
        "protocol" => last == "allow",
        _ => false,
    }
}

// ---- Names and addresses --------------------------------------------------------------------

fn valid_name(n: &str) -> bool { !n.trim().is_empty() && n.len() <= 200 && !n.contains(['<', '>']) && !n.contains(char::is_control) }
fn valid_mail(m: &str) -> bool { let m = m.trim(); m.len() <= 200 && m.split_once('@').is_some_and(|(a, b)| !a.is_empty() && !b.is_empty()) && !m.contains(['<', '>']) && !m.contains(char::is_whitespace) && !m.contains(char::is_control) }
fn valid_branch(b: &str) -> bool { !b.is_empty() && !b.starts_with('-') && b != "HEAD" && !b.contains(char::is_whitespace) && !b.contains(char::is_control) }
pub fn valid_repo(n: &str) -> bool { !n.is_empty() && n.len() <= 100 && n != "." && n != ".." && !n.to_lowercase().ends_with(".git") && n.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b)) }

/// Name a project gets on GitHub.
pub fn repo_name(site: &str) -> String { if valid_repo(site) { site.into() } else { Some(sites::slug(site)).filter(|s| !s.is_empty()).unwrap_or_else(|| "proje".into()) } }

pub fn check_url(u: &str) -> Result<()> {
    let u = u.trim();
    ensure!(quickapp::valid_git_url(u), "{}", t("Geçerli bir Git adresi girin", "Enter a valid Git URL"));
    // It would be stored as plain text in the project.
    let login = u.strip_prefix("http").and_then(|r| r.split_once("://")).and_then(|r| r.1.split('/').next()).is_some_and(|h| h.contains('@'));
    ensure!(!login, "{}", t("Adresin içine parola ya da kullanıcı adı yazmayın, oturumu Git kendisi sorar.", "Leave the user name and password out of the address; Git asks for them itself."));
    Ok(())
}

/// Page of a repository for the browser, from any way to write its address.
pub fn web_url(remote: &str) -> Option<String> {
    let r = clean(remote.trim());
    let rest = match r.strip_prefix("https://").or_else(|| r.strip_prefix("http://")).or_else(|| r.strip_prefix("ssh://")) { Some(x) => x.to_string(), None => r.strip_prefix("git@")?.replacen(':', "/", 1) };
    let (host, path) = rest.split_once('/')?;
    let (host, path) = (host.strip_prefix("git@").unwrap_or(host), path.trim_end_matches('/'));
    // The port of ssh says nothing about the page.
    let host = if r.starts_with("http") { host } else { host.split(':').next()? };
    let path = path.strip_suffix(".git").unwrap_or(path);
    let ok = |s: &str, more: &[u8]| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || more.contains(&b));
    (ok(host, b".-:") && ok(path, b"._-/~") && !path.contains("..")).then(|| format!("https://{host}/{path}"))
}

// ---- .gitignore -----------------------------------------------------------------------------

/// What each kind of project leaves out. `has` looks a path up in it.
fn ignore_lines(framework: &str, has: impl Fn(&str) -> bool) -> Vec<String> {
    let mut v: Vec<&str> = match framework {
        "Laravel" => vec!["/vendor/", "/node_modules/", "/public/build", "/public/hot", "/public/storage", "/bootstrap/ssr", "/bootstrap/cache/*.php", "/storage/*.key", "/storage/pail", "/storage/logs/*.log",
            "/storage/framework/cache/data/*", "/storage/framework/sessions/*", "/storage/framework/views/*.php", "/.phpunit.cache", ".phpunit.result.cache", "auth.json"],
        "WordPress" => vec!["wp-config.php", "/wp-content/uploads/", "/wp-content/cache/", "/wp-content/upgrade/", "/wp-content/upgrade-temp-backup/", "/wp-content/debug.log", "/wp-content/ai1wm-backups/", "/wp-content/updraft/"],
        "Symfony" => vec!["/var/", "/public/bundles/", "/.env.local", "/.env.local.php", "/.env.*.local", "/config/secrets/prod/prod.decrypt.private.php"],
        "Next.js" => vec!["/.next/", "/out/"],
        "React" | "Vite" => vec!["/dist/", "/build/", "*.local"],
        "Django" => vec!["__pycache__/", "*.pyc", "/venv/", "/.venv/"],
        _ => vec![],
    };
    if has("composer.json") && !v.contains(&"/vendor/") { v.push("/vendor/"); }
    if has("package.json") && !v.contains(&"/node_modules/") { v.push("node_modules/"); }
    if has("package.json") { v.push("npm-debug.log*"); }
    v.extend([".env", ".env.*", "!.env.example", ".idea/", ".DS_Store", "Thumbs.db"]);
    v.into_iter().map(String::from).collect()
}

/// Lines the file does not have yet, whatever way they are written. A line that keeps something in ("!x") counts as well.
fn missing_lines(old: &[u8], want: &[String]) -> Vec<String> {
    let bare = |l: &str| l.trim().trim_start_matches('!').trim_matches('/').to_string();
    let old = String::from_utf8_lossy(old);
    let have: BTreeSet<String> = old.trim_start_matches('\u{feff}').lines().map(bare).collect();
    let exact: BTreeSet<&str> = old.lines().map(str::trim).collect();
    want.iter().filter(|l| if l.starts_with('!') { !exact.contains(l.as_str()) } else { !have.contains(&bare(l)) }).cloned().collect()
}

/// Line that matches exactly this path.
fn ignore_line(path: &str) -> String {
    let mut s = String::from("/");
    for c in path.chars() { if "\\*?[".contains(c) { s.push('\\'); } s.push(c); }
    if s.ends_with(' ') { s.pop(); s.push_str("\\ "); }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    /// A folder with a space and Turkish letters, and a Git that sees none of the user's settings, sign-ins or the internet.
    struct Lab { root: PathBuf, git: Git }

    impl Drop for Lab { fn drop(&mut self) { let _ = fs::remove_dir_all(&self.root); } }

    impl Lab {
        /// None where this computer has no Git. A small script stands in for the credential manager.
        fn new(name: &str, more: &str) -> Option<Self> {
            let exe = std::env::split_paths(&std::env::var_os("PATH")?).map(|d| d.join("git.exe")).find(|p| p.is_file())?;
            let root = std::env::temp_dir().join(format!("sunucuk git ğş {name} {}", std::process::id()));
            let _ = fs::remove_dir_all(&root);
            for d in ["proje", "tmp", "bare/deneme", "xdg"] { fs::create_dir_all(root.join(d)).unwrap(); }
            let at = |f: &str| crate::paths::fwd(&root.join(f));
            fs::write(root.join("helper.sh"), format!("if test \"$1\" = get; then printf 'username=deneme\\npassword=GIZLI-JETON\\n'; else echo $1 >> '{}'; fi\n", at("said"))).unwrap();
            fs::write(root.join("global"), format!("[url \"file:///{}/\"]\n\tinsteadOf = https://github.com/\n[http]\n\tproxy = http://127.0.0.1:9\n[core]\n\tautocrlf = false\n[credential]\n\thelper = \"!sh '{}'\"\n{more}", at("bare"), at("helper.sh"))).unwrap();
            let vars = [("GIT_CONFIG_GLOBAL", root.join("global")), ("GIT_CONFIG_NOSYSTEM", "1".into()), ("XDG_CONFIG_HOME", root.join("xdg")), ("HOME", root.join("xdg"))].map(|(k, v)| (k.to_string(), v.into_os_string())).to_vec();
            Some(Self { git: Git { exe, dir: root.join("proje"), tmp: root.join("tmp"), vars, api: "http://127.0.0.1:9".into(), stop: Default::default() }, root })
        }
        fn known(name: &str) -> Option<Self> { Self::new(name, "[user]\n\tname = Ayşe\n\temail = ayse@example.com\n") }
        fn put(&self, f: &str, text: &str) { let p = self.git.dir.join(f); fs::create_dir_all(p.parent().unwrap()).unwrap(); fs::write(p, text).unwrap(); }
        fn sh(&self, args: &[&str]) -> String { let o = self.git.run(args, &[], QUICK).unwrap(); assert!(o.ok, "{args:?}: {}", o.said()); o.text() }
        /// The place behind https://github.com/deneme/<name>.git.
        fn bare(&self, name: &str) -> PathBuf { let p = self.root.join("bare/deneme").join(format!("{name}.git")); self.sh(&["init", "-q", "--bare", "-b", "main", p.to_str().unwrap()]); p }
        fn repo(&self) -> Repo { match self.git.look("PHP", &[]).unwrap() { Look::Repo(r) => r, o => panic!("{o:?}") } }
        fn all(&self) -> BTreeSet<String> { self.git.status().unwrap().changes.into_iter().map(|c| c.path).collect() }
        fn commit(&self, m: &str) { self.git.commit(&self.all(), m, &BTreeSet::new()).unwrap(); }
        /// Commits past our own checks, as another program would.
        fn raw(&self, m: &str) { self.sh(&["add", "-A", "-f"]); self.sh(&["commit", "-qm", m]); }
        fn tree(&self) -> Vec<String> { self.sh(&["ls-tree", "-r", "--name-only", "-z", "HEAD"]).split('\0').filter(|s| !s.is_empty()).map(String::from).collect() }
    }

    fn order(to: Target) -> Order { Order { to, message: "İlk kayıt".into(), author: None, accepted: BTreeSet::new(), seen: BTreeSet::new(), known: false, replace: false } }
    fn hub(name: &str, public: bool) -> Target { Target::GitHub { name: name.into(), public } }
    fn pasted(name: &str) -> Target { Target::Url(format!("https://github.com/deneme/{name}.git")) }
    fn plan(l: &Lab, f: &str) -> Plan { match l.git.look(f, &[]).unwrap() { Look::New(p) => p, o => panic!("{o:?}") } }
    fn names(r: &[Risk]) -> Vec<&str> { r.iter().map(|r| r.path.as_str()).collect() }
    fn set(f: &[&str]) -> BTreeSet<String> { f.iter().map(|s| s.to_string()).collect() }
    fn quiet(_: String) {}
    // Put together here, so that this file does not look like a leak itself.
    fn stripe() -> String { format!("sk_{}_{}", "live", "a1B2".repeat(6)) }

    /// Answers the requests one after the other and keeps what was asked.
    fn server(answers: Vec<(u16, String)>) -> (String, std::thread::JoinHandle<Vec<String>>) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let at = format!("http://{}", l.local_addr().unwrap());
        (at, std::thread::spawn(move || answers.into_iter().map(|(code, body)| {
            let (mut s, _) = l.accept().unwrap();
            let (mut b, mut buf) = (vec![], [0; 4096]);
            loop {
                let n = s.read(&mut buf).unwrap();
                b.extend_from_slice(&buf[..n]);
                let text = String::from_utf8_lossy(&b).into_owned();
                if n > 0 && !text.contains("\r\n\r\n") { continue; }
                let (head, rest) = text.split_once("\r\n\r\n").unwrap_or((&text, ""));
                let len = head.lines().find_map(|l| l.to_lowercase().strip_prefix("content-length: ").and_then(|v| v.parse().ok())).unwrap_or(0);
                if rest.len() < len && n > 0 { continue; }
                let _ = write!(s, "HTTP/1.1 {code} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
                return text;
            }
        }).collect()))
    }

    fn made(name: &str, private: bool) -> (u16, String) { (201, serde_json::json!({ "clone_url": format!("https://github.com/deneme/{name}.git"), "private": private }).to_string()) }

    #[test]
    fn names_tell_what_stays_here() {
        let r = |p| name_risk(p, true);
        for (p, w) in [(".env", Why::Env), ("a/.ENV.production", Why::Env), ("auth.json", Why::Login), ("wp-config.php", Why::Login), ("storage/oauth-private.key", Why::Key), ("id_rsa", Why::Key), ("yedek/Site.SQL.gz", Why::Dump),
            ("database/database.sqlite", Why::Dump), ("vendor/a/b.php", Why::Packages), ("x/node_modules/a.js", Why::Packages), ("yedek.zip", Why::Archive)] { assert_eq!(r(p), Some(w), "{p}"); }
        for p in [".env.example", ".env.dist", "env.php", "id_rsa.pub", "resources/views/vendor/mail.php", "database/schema/mysql-schema.sql", "src/key.php", "node_modules.md", "wp-config-sample.php"] { assert_eq!(r(p), None, "{p}"); }
        assert_eq!(name_risk("vendor/a.php", false), None);
        let mut out = vec![];
        for p in ["vendor/a", "vendor/b/c", "x/node_modules/y/node_modules/z", "x/node_modules/q"] { group(&mut out, p, Why::Packages); }
        assert_eq!(out.iter().map(|r| (r.path.as_str(), r.files)).collect::<Vec<_>>(), [("vendor/", 2), ("x/node_modules/", 2)]);
    }

    #[test]
    fn keys_are_found_with_their_line_and_nothing_else() {
        let f = |s: &str| key_inside(s.as_bytes());
        let a = "A1".repeat(30);
        for (kind, k) in [("AWS", format!("AKIA{}", &a[..16])), ("GitHub", format!("ghp_{}", &a[..36])), ("GitHub", format!("github_pat_{}", &a[..50])), ("Stripe", stripe()), ("Slack", format!("xoxb-{}", &a[..12])), ("Google", format!("AIza{}", &a[..35]))] {
            assert_eq!(f(&format!("<?php\n\n$k = '{k}';\n")), Some((kind, 3)), "{kind}");
            assert_eq!(f(&format!("\n{k}")), Some((kind, 2)));
        }
        let head = |k: &str| format!("-----BEGIN {k}PRIVATE KEY-----");
        assert_eq!(f(&format!("x\r\n{}\r\nMIIE", head("RSA "))), Some(("PRIVATE KEY", 2)));
        assert_eq!(f(&format!("{{\"private_key\": \"{}\\nMIIEvQIBADAN\"}}", head(""))), Some(("PRIVATE KEY", 1)));
        for ok in [format!("$x = '{}';", head("")), "AKIAKISA".into(), "task_live_abc".into(), "\0".to_string() + &stripe()] { assert_eq!(f(&ok), None, "{ok}"); }
        assert!(!format!("{:?} {}", f(&stripe()), Why::Inside("Stripe", 3).text()).contains("a1B2"));
    }

    #[test]
    fn status_lines_are_read() {
        let s = parse_status("# branch.oid 12\0# branch.head özellik/bir\0# branch.upstream origin/özellik/bir\0# branch.ab +2 -3\01 .M N... 1 1 1 a b yeni dosya ş.txt\01 D. N... 1 0 0 a b .env\02 R. N... 1 1 1 a b R100 b.txt\0a.txt\0u UU N... 1 1 1 1 a b c çakışan.php\0? klasör/x y\0");
        assert_eq!((s.commits, s.branch.as_deref(), s.upstream.as_deref(), s.ahead, s.behind), (true, Some("özellik/bir"), Some("origin/özellik/bir"), 2, 3));
        assert_eq!(s.changes.iter().map(|c| (c.path.as_str(), c.kind)).collect::<Vec<_>>(), [("yeni dosya ş.txt", Kind::Changed), (".env", Kind::Deleted), ("b.txt", Kind::Renamed), ("çakışan.php", Kind::Conflict), ("klasör/x y", Kind::New)]);
        assert_eq!(s.changes[2].from.as_deref(), Some("a.txt"));
        let n = parse_status("# branch.oid (initial)\0# branch.head (detached)\0");
        assert!(!n.commits && n.branch.is_none());
    }

    #[test]
    fn addresses() {
        for (a, b) in [("https://github.com/a/b.git", Some("https://github.com/a/b")), ("git@github.com:a/b.git", Some("https://github.com/a/b")), ("ssh://git@git.firma.com:2222/a/b.git", Some("https://git.firma.com/a/b")),
            ("https://u:gizli@gitlab.com/a/b/", Some("https://gitlab.com/a/b")), ("D:\\depo", None), ("ext::sh -c x", None), ("https://a/../b", None), ("file:///c/x", None)] { assert_eq!(web_url(a).as_deref(), b, "{a}"); }
        assert!(check_url("https://gitlab.com/a/b.git").is_ok() && check_url("git@github.com:a/b.git").is_ok());
        for bad in ["https://u:p@github.com/a/b", "https://jeton@github.com/a/b", "ext::sh", "--upload-pack=x", ""] { assert!(check_url(bad).is_err(), "{bad}"); }
        assert_eq!((repo_name("blog"), repo_name("Çiçek Dükkanı"), repo_name("ş")), ("blog".into(), "cicek-dukkani".into(), "s".into()));
        assert_eq!(clean("fatal: https://u:gizli@x.com/a"), "fatal: https://x.com/a");
    }

    #[test]
    fn ignore_lines_are_added_once() {
        let want = ignore_lines("Laravel", |f| f == "package.json");
        let add = missing_lines(b"/vendor\r\nnode_modules\r\n!.env\r\n", &want);
        assert!(!add.iter().any(|l| ["/vendor/", "/node_modules/", ".env"].contains(&l.as_str())) && add.contains(&"auth.json".to_string()) && add.contains(&"!.env.example".to_string()));
        assert_eq!(ignore_line("a/[x] *.txt"), "/a/\\[x] \\*.txt");
        let Some(l) = Lab::new("ignore", "") else { return };
        fs::write(l.git.dir.join(".gitignore"), b"/a\r\nb").unwrap();
        l.git.add_ignore(&["/c".into()]).unwrap();
        assert_eq!(fs::read(l.git.dir.join(".gitignore")).unwrap(), b"/a\r\nb\r\n/c\r\n");
        fs::write(l.git.dir.join(".gitignore"), b"\xff\xfe/\0a\0").unwrap();
        assert!(l.git.add_ignore(&["/c".into()]).is_err());
    }

    #[test]
    fn a_new_project_goes_up_without_its_secrets() {
        let Some(mut l) = Lab::known("yeni") else { return };
        for (f, s) in [(".env", "APP_KEY=x"), (".env.example", "APP_KEY="), ("artisan", ""), ("composer.json", "{}"), ("vendor/autoload.php", "x"), ("şirket verisi.sql", "INSERT"), ("app/Ödeme Türü.php", "<?php"), ("[a] x.php", "x")] { l.put(f, s); }
        l.put("config/ödeme.php", &format!("<?php\nreturn '{}';", stripe()));
        let p = plan(&l, "Laravel");
        assert_eq!(names(&p.risks), ["config/ödeme.php", "şirket verisi.sql"]);
        assert!(!p.files.iter().any(|f| f == ".env" || f.starts_with("vendor/")) && p.ignore.contains(&".env".to_string()) && p.outer.is_none());
        assert!(!l.git.is_repo() && !l.git.dir.join(".gitignore").exists() && fs::read_dir(l.root.join("tmp")).unwrap().next().is_none(), "looking must not write");

        let bare = l.bare("depom");
        // A risky file the user was not shown stops everything.
        let e = l.git.publish("Laravel", &order(hub("depom", false)), &quiet).unwrap_err();
        assert!(matches!(e.downcast_ref(), Some(Refused::Risky(r)) if r.len() == 2) && !l.git.is_repo());

        let (api, asked) = server(vec![made("depom", true)]);
        l.git.api = api;
        let said = Mutex::new(vec![]);
        let o = Order { seen: p.risks.iter().map(|r| r.path.clone()).collect(), ..order(hub("depom", false)) };
        assert_eq!(l.git.publish("Laravel", &o, &|s| said.lock().unwrap().push(s)).unwrap(), "https://github.com/deneme/depom");
        let asked = asked.join().unwrap().remove(0);
        assert!(asked.starts_with("POST /user/repos ") && asked.contains("Bearer GIZLI-JETON") && asked.contains("\"private\":true"), "{asked}");
        assert_eq!(fs::read_to_string(l.root.join("said")).unwrap().trim(), "store");
        let t = l.tree();
        for f in ["app/Ödeme Türü.php", ".env.example", ".gitignore", "[a] x.php"] { assert!(t.iter().any(|x| x == f), "{f}: {t:?}"); }
        for f in [".env", "vendor/autoload.php", "şirket verisi.sql", "config/ödeme.php"] { assert!(!t.iter().any(|x| x == f) && l.git.dir.join(f).is_file(), "{f}"); }
        let there = l.sh(&["--git-dir", bare.to_str().unwrap(), "ls-tree", "-r", "--name-only", "-z", "main"]);
        assert_eq!(there.split('\0').filter(|s| !s.is_empty()).collect::<Vec<_>>(), t);
        let r = l.repo();
        assert!(r.status.changes.is_empty() && r.status.upstream.as_deref() == Some("origin/main") && r.remote.as_deref() == Some("https://github.com/deneme/depom.git"));
        assert!(!format!("{:?}", said.lock().unwrap()).contains("JETON"));
        assert!(!fs::read_to_string(l.git.dir.join(".git/config")).unwrap().contains("JETON"));
    }

    #[test]
    fn github_refusals_are_told_apart() {
        let Some(mut l) = Lab::known("red") else { return };
        l.put("index.php", "<?php");
        let taken = serde_json::json!({ "message": "Repository creation failed.", "errors": [{ "message": "name already exists on this account" }] }).to_string();
        let (api, _) = server(vec![(422, taken), (401, "{}".into()), (403, r#"{"message":"Resource not accessible"}"#.into()), (500, "<html>".into()), made("x", false), (200, r#"{"login":"ayse","id":42,"name":null}"#.into())]);
        l.git.api = api;
        let go = |l: &Lab| { let e = l.git.publish("PHP", &order(hub("x", false)), &quiet).unwrap_err(); assert!(!format!("{e:#} {e:?}").contains("JETON")); e };
        assert!(matches!(go(&l).downcast_ref(), Some(Refused::Taken(n)) if n == "x"));
        assert!(matches!(go(&l).downcast_ref(), Some(Refused::SignIn)));
        assert!(matches!(go(&l).downcast_ref(), Some(Refused::NoRights)));
        assert!(go(&l).to_string().contains("500"));
        // Asked for a private repository and got an open one.
        assert!(go(&l).to_string().contains("https://github.com/deneme/x.git"));
        assert_eq!(l.git.account().unwrap(), ("ayse".into(), "42+ayse@users.noreply.github.com".into()));
        l.git.api = "http://127.0.0.1:9".into();
        assert!(matches!(go(&l).downcast_ref(), Some(Refused::Offline)));
        // The commit is made, nothing went anywhere.
        assert!(l.repo().status.commits && l.repo().remote.is_none());
        let said = fs::read_to_string(l.root.join("said")).unwrap();
        assert!(said.contains("erase") && said.contains("store"), "{said}");
        // No helper and nobody to ask: an answer instead of a wait.
        fs::write(l.root.join("global"), "[credential]\n\thelper = sunucuk-yok\n").unwrap();
        assert!(l.git.account().is_err());
    }

    #[test]
    fn secrets_in_older_commits_are_not_sent_unasked() {
        let Some(mut l) = Lab::known("eski") else { return };
        l.sh(&["init", "-q", "-b", "main"]);
        l.put(".env", "DB_PASSWORD=x");
        l.put("a.php", &format!("\n\n$k = '{}';", stripe()));
        l.raw("bir");
        fs::remove_file(l.git.dir.join(".env")).unwrap();
        l.put("a.php", "temiz");
        l.raw("iki");
        l.put("b.php", &stripe());
        l.raw("üç");
        let (list, whole) = l.git.sent(EVERYTHING).unwrap();
        assert!(whole);
        assert_eq!(names(&list), [".env", "a.php", "b.php"]);
        assert!(matches!(list[1].why, Why::Inside(_, 0)) && list[2].why == Why::Inside("Stripe", 1));
        l.bare("x");
        let refused = |e: anyhow::Error, open: bool| { assert!(!e.to_string().contains("a1B2")); matches!(e.downcast_ref(), Some(Refused::History { public, .. }) if *public == open) };
        assert!(refused(l.git.publish("PHP", &order(hub("x", true)), &quiet).unwrap_err(), true));
        assert!(refused(l.git.publish("PHP", &Order { known: true, ..order(hub("x", true)) }, &quiet).unwrap_err(), true));
        assert!(refused(l.git.publish("PHP", &order(pasted("x")), &quiet).unwrap_err(), false));
        // The pasted address turns out to be open to everybody.
        let (api, _) = server(vec![(200, "{}".into()), (404, "{}".into()), (404, "{}".into()), (404, "{}".into())]);
        l.git.api = api;
        assert!(refused(l.git.publish("PHP", &Order { known: true, ..order(pasted("x")) }, &quiet).unwrap_err(), true));
        l.git.publish("PHP", &Order { known: true, ..order(pasted("x")) }, &quiet).unwrap();
        // Later pushes look at the new commits only.
        l.put("c.php", "x");
        l.commit("dört");
        l.git.push(false, &quiet).unwrap();
        l.put(".env", "x");
        l.raw("beş");
        assert!(matches!(l.git.push(false, &quiet).unwrap_err().downcast_ref(), Some(Refused::History { list, .. }) if names(list) == [".env"]));
        l.git.push(true, &quiet).unwrap();
    }

    #[test]
    fn commits_take_what_was_chosen() {
        let Some(l) = Lab::known("secim") else { return };
        l.sh(&["init", "-q", "-b", "main"]);
        for f in ["a.php", "b.php", "eski.php", ".env"] { l.put(f, f); }
        l.raw("bir");
        l.put("a.php", "yeni");
        l.put("b.php", "yeni");
        l.sh(&["add", "b.php"]);
        l.sh(&["mv", "eski.php", "taşınan dosya.php"]);
        l.put("dump.sql", "x");
        l.git.commit(&set(&["a.php", "taşınan dosya.php"]), "seçili", &set(&[])).unwrap();
        assert_eq!(l.sh(&["log", "-1", "--format=%s"]).trim(), "seçili");
        assert_eq!(l.sh(&["show", "--format=", "--name-only", "--no-renames", "-z", "HEAD"]).split('\0').filter(|s| !s.is_empty()).collect::<Vec<_>>(), ["a.php", "eski.php", "taşınan dosya.php"]);
        assert_eq!(l.all(), set(&["b.php", "dump.sql"]));
        assert!(matches!(l.git.commit(&l.all(), "x", &set(&[])).unwrap_err().downcast_ref(), Some(Refused::Risky(r)) if names(r) == ["dump.sql"]));
        // .env is in the repository already: it leaves it and stays on the disk.
        l.put(".env", "değişti");
        assert_eq!(names(&l.repo().risks), [".env", "dump.sql"]);
        l.git.exclude(&[".env".into(), "dump.sql".into()]).unwrap();
        assert!(l.repo().risks.is_empty());
        l.commit("hariç");
        assert!(!l.tree().contains(&".env".into()) && !l.tree().contains(&"dump.sql".into()) && fs::read_to_string(l.git.dir.join(".env")).unwrap() == "değişti" && l.all().is_empty());
        l.put("dump2.sql", "x");
        l.git.commit(&set(&["dump2.sql"]), "bilerek", &set(&["dump2.sql"])).unwrap();
        assert!(l.tree().contains(&"dump2.sql".into()));
        fs::remove_file(l.git.dir.join("b.php")).unwrap();
        assert_eq!(l.repo().status.changes[0].kind, Kind::Deleted);
        l.commit("silindi");
        assert!(!l.tree().contains(&"b.php".into()));
    }

    #[test]
    fn a_failing_hook_is_told_and_nothing_is_lost() {
        let Some(l) = Lab::known("hook") else { return };
        l.sh(&["init", "-q", "-b", "main"]);
        l.put("a.php", "x");
        l.put(".git/hooks/pre-commit", "#!/bin/sh\necho 'testler başarısız: 3'\nexit 1\n");
        let e = l.git.commit(&l.all(), "bir", &set(&[])).unwrap_err().to_string();
        assert!(e.contains("testler başarısız: 3") && e.contains("hook"), "{e}");
        assert_eq!(l.git.hooks(&[]), ["pre-commit"]);
        fs::remove_file(l.git.dir.join(".git/hooks/pre-commit")).unwrap();
        l.commit("bir");
        assert_eq!(l.tree(), ["a.php"]);
    }

    #[test]
    fn branches_and_two_sides() {
        let Some(l) = Lab::known("dal") else { return };
        l.put("a.php", "1");
        let e = l.git.publish("PHP", &order(pasted("yok")), &quiet).unwrap_err().to_string();
        assert!(e.contains(explain("repository 'x' not found").unwrap()), "{e}");
        l.sh(&["remote", "remove", "origin"]);
        l.bare("x");
        l.git.publish("PHP", &order(pasted("x")), &quiet).unwrap();
        let other = Git { dir: l.root.join("öteki"), ..l.git.clone() };
        l.sh(&["clone", "-q", "https://github.com/deneme/x.git", other.dir.to_str().unwrap()]);
        fs::write(other.dir.join("a.php"), "2").unwrap();
        other.commit(&set(&["a.php"]), "öteki", &set(&[])).unwrap();
        other.push(false, &quiet).unwrap();
        l.git.fetch(&quiet).unwrap();
        assert_eq!((l.repo().status.ahead, l.repo().status.behind), (0, 1));
        l.put("a.php", "benim");
        let e = l.git.pull(&quiet).unwrap_err().to_string();
        assert!(e.contains(explain("would be overwritten by").unwrap()), "{e}");
        assert_eq!(fs::read_to_string(l.git.dir.join("a.php")).unwrap(), "benim");
        l.sh(&["checkout", "-q", "--", "a.php"]);
        l.git.pull(&quiet).unwrap();
        assert_eq!(fs::read_to_string(l.git.dir.join("a.php")).unwrap(), "2");
        // Now both go their own way.
        fs::write(other.dir.join("b.php"), "x").unwrap();
        other.commit(&set(&["b.php"]), "b", &set(&[])).unwrap();
        other.push(false, &quiet).unwrap();
        l.put("c.php", "x");
        l.commit("c");
        let e = l.git.push(false, &quiet).unwrap_err().to_string();
        assert!(e.contains(explain("(fetch first)").unwrap()), "{e}");
        let e = l.git.pull(&quiet).unwrap_err().to_string();
        assert!(e.contains(explain("Diverging branches").unwrap()), "{e}");
        assert!(l.repo().halfway.is_none());

        l.git.new_branch("özellik/sepet").unwrap();
        for bad in ["-f", "a b", "x..y", ""] { assert!(l.git.new_branch(bad).is_err(), "{bad}"); }
        assert!(l.git.new_branch("main").is_err());
        l.git.push(false, &quiet).unwrap();
        assert_eq!(l.repo().status.upstream.as_deref(), Some("origin/özellik/sepet"));
        l.git.switch("main", false).unwrap();
        l.sh(&["branch", "-q", "-D", "özellik/sepet"]);
        assert_eq!((l.repo().branches, l.repo().away), (vec!["main".to_string()], vec!["özellik/sepet".to_string()]));
        l.git.switch("özellik/sepet", true).unwrap();
        assert_eq!(l.repo().status.branch.as_deref(), Some("özellik/sepet"));
        // Another address only when asked for; the old one is kept under its usual name.
        l.bare("y");
        assert!(l.git.publish("PHP", &order(pasted("y")), &quiet).is_err());
        l.git.publish("PHP", &Order { replace: true, ..order(pasted("y")) }, &quiet).unwrap();
        assert_eq!((l.repo().remote.as_deref(), l.sh(&["config", "remote.upstream.url"]).trim(), l.repo().status.upstream.as_deref()), (Some("https://github.com/deneme/y.git"), "https://github.com/deneme/x.git", Some("origin/özellik/sepet")));
    }

    #[test]
    fn settings_of_a_stranger_run_nothing() {
        let Some(l) = Lab::known("yabanci") else { return };
        l.sh(&["init", "-q", "-b", "main"]);
        l.put("a.php", "x");
        l.commit("bir");
        let marks = ["fsmonitor", "post-index-change", "reference-transaction", "filter", "ssh", "helper"].map(|n| l.root.join(format!("mark-{n}")));
        let mark = |n: &str| format!("touch '{}'", crate::paths::fwd(&l.root.join(format!("mark-{n}"))));
        l.sh(&["config", "core.fsmonitor", &mark("fsmonitor")]);
        for h in ["post-index-change", "reference-transaction"] { l.put(&format!(".git/hooks/{h}"), &format!("#!/bin/sh\n{}\n", mark(h))); }
        l.put("a.php", "y");
        l.put("b.php", "y");
        assert_eq!(l.repo().status.changes.len(), 2);
        l.sh(&["config", "filter.x.clean", &format!("{}; cat", mark("filter"))]);
        l.sh(&["config", "core.sshCommand", &mark("ssh")]);
        l.sh(&["config", "filter.lfs.clean", "git-lfs clean -- %f"]);
        l.sh(&["config", "credential.helper", &format!("!{}", mark("helper"))]);
        l.put(".gitattributes", "*.php filter=x\n");
        // Writing the settings above may set off the hooks; only looking is examined.
        for m in &marks { let _ = fs::remove_file(m); }
        let Look::Ask(odd) = l.git.look("PHP", &[]).unwrap() else { panic!() };
        assert_eq!(odd.len(), 3, "{odd:?}");
        assert!(!marks.iter().any(|m| m.exists()));
        // The sign-in never listens to the project.
        assert!(matches!(l.git.account().unwrap_err().downcast_ref(), Some(Refused::Offline)) && !marks.iter().any(|m| m.exists()));
        assert!(matches!(l.git.look("PHP", &odd).unwrap(), Look::Repo(_)));
        // Agreed to: the filter runs now, the monitor still does not.
        assert!(!marks[0].exists());
    }

    #[test]
    fn a_folder_inside_another_repository_gets_its_own() {
        let Some(l) = Lab::new("ic", "") else { return };
        l.sh(&["init", "-q", l.root.to_str().unwrap()]);
        l.put("a.php", "x");
        l.sh(&["init", "-q", "alt"]);
        l.put("alt/b.php", "x");
        let p = plan(&l, "PHP");
        assert_eq!((p.outer.as_deref(), p.name, p.risks.iter().map(|r| (r.path.as_str(), r.why)).collect::<Vec<_>>()), (Some(l.root.as_path()), None, vec![("alt/", Why::Repo)]));
        l.bare("x");
        let o = |a| Order { author: a, seen: set(&["alt/"]), ..order(pasted("x")) };
        assert!(l.git.publish("PHP", &o(None), &quiet).is_err() && !l.git.is_repo(), "no name, no commit");
        l.git.publish("PHP", &o(Some(("Ayşe Yılmaz".into(), "1+a@users.noreply.github.com".into()))), &quiet).unwrap();
        assert_eq!(l.tree(), [".gitignore", "a.php"]);
        assert_eq!(l.sh(&["log", "-1", "--format=%an|%ae"]).trim(), "Ayşe Yılmaz|1+a@users.noreply.github.com");
        assert!(!l.root.join(".git/index").exists(), "the outer one stays as it is");
        // A broken one is an error, not the repository above.
        fs::remove_dir_all(l.git.dir.join(".git")).unwrap();
        l.put(".git", "gitdir: yok\n");
        assert!(l.git.look("PHP", &[]).is_err());
    }

    #[test]
    fn many_files_and_a_stop() {
        let Some(l) = Lab::known("cok") else { return };
        for i in 0..5000 { l.put(&format!("klasör {}/dosya {i}.php", i % 50), &i.to_string()); }
        let from = Instant::now();
        assert_eq!(plan(&l, "PHP").files.len(), 5000);
        let look = from.elapsed();
        l.sh(&["init", "-q", "-b", "main"]);
        l.commit("hepsi");
        eprintln!("5000 files: look {look:?}, all {:?}", from.elapsed());
        assert_eq!(l.tree().len(), 5000);
        l.git.stop.store(true, Relaxed);
        assert!(l.git.look("PHP", &[]).is_err());
        l.git.stop.store(false, Relaxed);
        l.put(".git/hooks/pre-commit", "#!/bin/sh\nsleep 30\n");
        l.put("x", "x");
        let (g, from) = (l.git.clone(), Instant::now());
        std::thread::spawn({ let s = g.stop.clone(); move || { std::thread::sleep(Duration::from_millis(1500)); s.store(true, Relaxed); } });
        assert!(g.commit(&set(&["x"]), "x", &set(&[])).is_err() && from.elapsed() < Duration::from_secs(12));
    }
}
