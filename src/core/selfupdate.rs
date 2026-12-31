//! Sunucuk's own updates. A small signed file at a fixed address tells the newest version; nothing is taken without a valid signature.
//!
//! The file is `{"manifest": "<JSON text>", "signatures": ["<base64>"]}`. Ed25519 signs `CONTEXT` and the exact bytes of the text.
//! Address and public keys are built in (`SUNUCUK_FEED`, `SUNUCUK_FEED_KEY`: base64, several with commas while a key is being replaced).
//! Without both there are no updates of this kind and the interface does not mention them.
//!
//! Installing: download → check → unpack into `.update` → try the new program → rename. The running one stays as `sunucuk.old.exe`, waits for its
//! window to close (`finish`), starts the new one and puts the old one back when no window comes up. Everything else in the folder is left alone.
use crate::{download::{self, Progress, rename_patiently}, i18n::{is_turkish, t}, paths::{Paths, write_if_changed}, seal, win};
use anyhow::{Context, Result, bail, ensure};
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use serde::{Deserialize, Serialize};
use std::{cmp::Ordering, fs, io::{Read, Write}, os::windows::{fs::OpenOptionsExt, process::CommandExt}, path::{Path, PathBuf}, process::Command, sync::OnceLock, time::{Duration, Instant}};

pub const CURRENT: &str = env!("CARGO_PKG_VERSION");
const PRODUCT: &str = "sunucuk";
const CONTEXT: &[u8] = b"sunucuk-update-v1\n";
/// What a package must hold.
pub const PROGRAMS: [&str; 2] = ["sunucuk.exe", "snc.exe"];
const ROOM: &str = ".update";

// ---- Versions --------------------------------------------------------------------------------

/// "1.2.0" or "1.2.0-beta.3", ordered like semver does. Anything else is no version.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Version { n: [u64; 3], pre: Vec<String> }

impl Version {
    pub fn parse(s: &str) -> Option<Self> {
        let (n, pre) = s.split_once('-').map_or((s, None), |(n, p)| (n, Some(p)));
        let digits = |p: &str| (!p.is_empty() && p.len() < 10 && p.bytes().all(|b| b.is_ascii_digit())).then(|| p.parse().ok()).flatten();
        let n: Vec<u64> = n.split('.').map(digits).collect::<Option<_>>()?;
        let pre: Vec<String> = pre.map_or(vec![], |p| p.split('.').map(String::from).collect());
        if pre.iter().any(|p| p.is_empty() || p.len() > 20 || !p.bytes().all(|b| b.is_ascii_alphanumeric())) { return None; }
        Some(Self { n: n.try_into().ok()?, pre })
    }
}

impl Ord for Version {
    fn cmp(&self, o: &Self) -> Ordering {
        self.n.cmp(&o.n).then_with(|| match (self.pre.is_empty(), o.pre.is_empty()) {
            (true, true) => Ordering::Equal,
            // 1.0.0 comes after 1.0.0-beta.
            (true, false) => Ordering::Greater,
            (false, true) => Ordering::Less,
            _ => self.pre.iter().zip(&o.pre).map(|(a, b)| match (a.parse::<u64>(), b.parse::<u64>()) {
                (Ok(a), Ok(b)) => a.cmp(&b), (Ok(_), Err(_)) => Ordering::Less, (Err(_), Ok(_)) => Ordering::Greater, _ => a.cmp(b),
            }).find(|c| c.is_ne()).unwrap_or(self.pre.len().cmp(&o.pre.len())),
        })
    }
}
impl PartialOrd for Version { fn partial_cmp(&self, o: &Self) -> Option<Ordering> { Some(self.cmp(o)) } }

// ---- The signed file --------------------------------------------------------------------------

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Notes { pub tr: String, pub en: String }

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Manifest {
    pub product: String,
    pub version: String,
    /// Oldest version that can step to this one by itself; empty means any.
    #[serde(default)]
    pub minimum: String,
    #[serde(default)]
    pub notes: Notes,
    pub url: String,
    pub size: u64,
    pub sha256: String,
}

impl Manifest {
    pub fn notes(&self) -> &str { let (a, b) = if is_turkish() { (&self.notes.tr, &self.notes.en) } else { (&self.notes.en, &self.notes.tr) }; if a.trim().is_empty() { b } else { a } }

    fn check(&self) -> Result<()> {
        ensure!(self.product == PRODUCT, "this is an update of another program: {}", self.product);
        ensure!(Version::parse(&self.version).is_some(), "not a version: {}", self.version);
        ensure!(self.minimum.is_empty() || Version::parse(&self.minimum).is_some(), "not a version: {}", self.minimum);
        ensure!(allowed(&self.url), "not a secure address: {}", self.url);
        ensure!((1..=512 << 20).contains(&self.size), "not a plausible size: {}", self.size);
        ensure!(self.sha256.len() == 64 && self.sha256.bytes().all(|b| b.is_ascii_hexdigit()), "not a SHA-256: {}", self.sha256);
        Ok(())
    }
}

#[derive(Serialize, Deserialize)]
struct Signed { manifest: String, signatures: Vec<String> }

fn allowed(url: &str) -> bool { url.strip_prefix("https://").is_some_and(|h| !h.is_empty() && !h.starts_with('/')) || download::is_local(url) }

fn message(text: &str) -> Vec<u8> { [CONTEXT, text.as_bytes()].concat() }

/// Reads the file; one good signature of one known key is enough.
pub fn verify(text: &str, keys: &[VerifyingKey]) -> Result<Manifest> {
    let s: Signed = serde_json::from_str(text).context(t("Güncelleme bilgisi okunamadı", "The update information is not readable"))?;
    let good = s.signatures.iter().filter_map(|x| Signature::from_slice(&unbase64(x)?).ok()).any(|x| keys.iter().any(|k| k.verify_strict(&message(&s.manifest), &x).is_ok()));
    ensure!(good, "{}", t("Güncelleme bilgisinin imzası geçersiz, kullanılmadı", "The signature of the update information is not valid; it was not used"));
    let m: Manifest = serde_json::from_str(&s.manifest).context(t("Güncelleme bilgisi okunamadı", "The update information is not readable"))?;
    m.check()?;
    Ok(m)
}

pub struct Feed { pub url: String, pub keys: Vec<VerifyingKey> }

/// Where this build looks for updates, if it was told at all.
pub fn feed() -> Option<&'static Feed> {
    static FEED: OnceLock<Option<Feed>> = OnceLock::new();
    FEED.get_or_init(|| {
        let (url, key) = built_in()?;
        let keys: Vec<_> = key.split(',').filter_map(|k| public_key(k.trim())).collect();
        (allowed(&url) && !keys.is_empty()).then_some(Feed { url, keys })
    }).as_ref()
}

fn built_in() -> Option<(String, String)> {
    #[cfg(debug_assertions)]
    if let (Ok(u), Ok(k)) = (std::env::var("SUNUCUK_FEED"), std::env::var("SUNUCUK_FEED_KEY")) && download::is_local(&u) { return Some((u, k)); }
    Some((option_env!("SUNUCUK_FEED")?.into(), option_env!("SUNUCUK_FEED_KEY")?.into()))
}

fn public_key(s: &str) -> Option<VerifyingKey> { VerifyingKey::from_bytes(&unbase64(s)?.try_into().ok()?).ok().filter(|k| !k.is_weak()) }

pub fn fetch(f: &Feed) -> Result<(String, Manifest)> {
    let text = download::text(&f.url)?;
    ensure!(text.len() < 256 << 10, "the update information is too long");
    let m = verify(&text, &f.keys)?;
    Ok((text, m))
}

#[derive(Clone, Debug, PartialEq)]
pub enum Offer { None, Ready(Manifest), /// This version cannot step there by itself.
    ByHand(Manifest) }

/// What a manifest means for `current`. Never an equal or lower version, whatever the file says.
pub fn offer(m: Manifest, current: &str) -> Offer {
    let (Some(new), Some(mine)) = (Version::parse(&m.version), Version::parse(current)) else { return Offer::None };
    if new <= mine { return Offer::None; }
    if Version::parse(&m.minimum).is_some_and(|min| mine < min) { Offer::ByHand(m) } else { Offer::Ready(m) }
}

/// Kept between runs in `etc/selfupdate.json`. The signed text is checked again whenever it is read.
#[derive(Clone, Default, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Store {
    pub checked: u64,
    pub signed: String,
    /// Announced with a Windows notification.
    pub told: String,
    /// Installed once, but it did not start here.
    pub failed: String,
}

impl Store {
    fn file(p: &Paths) -> PathBuf { p.etc().join("selfupdate.json") }
    pub fn load(p: &Paths) -> Self { fs::read(Self::file(p)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default() }
    pub fn save(&self, p: &Paths) { if let Ok(s) = serde_json::to_string_pretty(self) { let _ = write_if_changed(&Self::file(p), &s); } }
    pub fn offer(&self) -> Offer { feed().and_then(|f| verify(&self.signed, &f.keys).ok()).map_or(Offer::None, |m| offer(m, CURRENT)) }
}

// ---- Installing -------------------------------------------------------------------------------

/// Folder of the running program. Not the data folder: SUNUCUK_HOME can put that elsewhere.
pub fn program_dir() -> Result<PathBuf> { Ok(std::env::current_exe()?.parent().context("exe has no parent folder")?.to_path_buf()) }

/// Only one at a time may change the programs in a folder. The file goes with the handle.
pub struct Lock { _file: fs::File, pub room: PathBuf }

pub fn lock(dir: &Path) -> Result<Lock> {
    const DELETE_ON_CLOSE: u32 = 0x0400_0000;
    let room = dir.join(ROOM);
    let denied = || format!("{}: {}", dir.display(), t("bu klasöre yazılamıyor. Program Files gibi korunan bir klasördeyse Sunucuk'u D:\\Sunucuk gibi bir yere taşıyın.", "this folder cannot be written to. If it is a protected one such as Program Files, move Sunucuk to a place like D:\\Sunucuk."));
    fs::create_dir_all(&room).with_context(denied)?;
    match fs::OpenOptions::new().read(true).write(true).create(true).truncate(true).share_mode(0).custom_flags(DELETE_ON_CLOSE).access_mode(0xC001_0000).open(room.join("lock")) {
        Ok(f) => Ok(Lock { _file: f, room }),
        Err(e) if e.raw_os_error() == Some(32) => bail!("{}", t("Başka bir güncelleme sürüyor", "Another update is running")),
        Err(e) => Err(e).with_context(denied),
    }
}

fn old_name(name: &str) -> String { name.strip_suffix(".exe").map_or_else(|| format!("{name}.old"), |s| format!("{s}.old.exe")) }

/// Runs a fresh program once: it must start on this computer and be the version it claims to be.
pub fn try_out(exe: &Path, version: &str) -> Result<()> {
    let name = exe.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let mut c = Command::new(exe).args(["--selftest", version]).creation_flags(win::NO_WINDOW).spawn()
        .with_context(|| format!("{name}: {}", t("yeni sürüm çalıştırılamadı (antivirüs engellemiş olabilir)", "the new version could not be run (an antivirus may be blocking it)")))?;
    let until = Instant::now() + Duration::from_secs(40);
    let code = loop {
        if let Some(s) = c.try_wait()? { break s.code(); }
        if Instant::now() > until { let _ = c.kill(); let _ = c.wait(); break None; }
        std::thread::sleep(Duration::from_millis(50));
    };
    ensure!(code == Some(0), "{name}: {} ({})", t("yeni sürüm bu bilgisayarda çalışmadı, hiçbir şey değiştirilmedi", "the new version does not run on this computer; nothing was changed"), code.map_or("-".into(), |c| format!("{c:#x}")));
    Ok(())
}

/// Downloads and checks an update. Nothing of the running version has changed when this returns.
pub fn prepare(dir: &Path, m: &Manifest, prog: &Progress) -> Result<Lock> {
    ensure!(matches!(offer(m.clone(), CURRENT), Offer::Ready(_)), "{}", t("Bu sürüm kurulu olandan yeni değil", "This version is not newer than the installed one"));
    for p in PROGRAMS { ensure!(p == "snc.exe" || dir.join(p).is_file(), "{}: {}", dir.join(p).display(), t("bulunamadı", "not found")); }
    let l = lock(dir)?;
    let r = (|| {
        let need = m.size * 5;
        if let Some((free, _)) = win::disk(dir) && free < need { bail!("{}: {} MB {}", t("Diskte yeterli yer yok", "Not enough space on the disk"), need.div_ceil(1 << 20), t("gerekiyor", "needed")); }
        let (zip, new) = (l.room.join("new.zip"), l.room.join("new"));
        let _ = fs::remove_dir_all(&new);
        download::file(&m.url, &zip, Some(&m.sha256), prog)?;
        ensure!(fs::metadata(&zip)?.len() == m.size, "{}", t("İndirilen dosyanın boyutu tutmuyor, kullanılmadı", "The downloaded file has a different size; it was not used"));
        download::unzip(&zip, &new, None)?;
        let _ = fs::remove_file(&zip);
        for p in PROGRAMS {
            ensure!(new.join(p).is_file(), "{p}: {}", t("beklenen dosya pakette yok", "expected file is not in the package"));
            try_out(&new.join(p), &m.version)?;
        }
        if prog.cancel.load(std::sync::atomic::Ordering::Relaxed) { bail!("{}", t("İndirme iptal edildi", "Download cancelled")); }
        anyhow::Ok(())
    })();
    match r { Ok(()) => Ok(l), Err(e) => { clear(l); Err(e) } }
}

/// Removes our working folder.
pub fn clear(l: Lock) {
    let room = l.room.clone();
    drop(l);
    let _ = fs::remove_dir_all(room);
}

/// Leftovers of an update that was interrupted.
pub fn sweep(dir: &Path) { if dir.join(ROOM).is_dir() && let Ok(l) = lock(dir) { clear(l); } }

#[derive(Default, Serialize, Deserialize)]
struct Swapped { from: String, to: String, /// Name, and whether there was one before.
    files: Vec<(String, bool)> }

/// Puts every program from `.update/new` in its place; what was there stays as `*.old.exe`. All or nothing.
pub fn swap(dir: &Path, l: &Lock, to: &str) -> Result<()> {
    let mut s = Swapped { from: CURRENT.into(), to: to.into(), files: vec![] };
    for name in PROGRAMS {
        let (at, old, new) = (dir.join(name), dir.join(old_name(name)), l.room.join("new").join(name));
        let had = at.exists();
        let r = (|| {
            if had {
                // One that is still running cannot be deleted, but it can be moved away.
                if old.exists() && fs::remove_file(&old).is_err() { rename_patiently(&old, &l.room.join(format!("gone-{}-{name}", std::process::id())))?; }
                rename_patiently(&at, &old)?;
            }
            rename_patiently(&new, &at).inspect_err(|_| if had { let _ = rename_patiently(&old, &at); })
        })();
        if let Err(e) = r {
            undo(dir, l, &s)?;
            return Err(e.context(t("Dosyalar değiştirilemedi, eski sürüm olduğu gibi duruyor", "The files could not be replaced; the old version is still in place")));
        }
        s.files.push((name.into(), had));
    }
    if let Err(e) = fs::write(l.room.join("state.json"), serde_json::to_vec(&s)?) { undo(dir, l, &s)?; return Err(e.into()); }
    for f in ["README.md", "LICENSE", "UCUNCU-TARAF-LISANSLARI.md"] { let _ = fs::copy(l.room.join("new").join(f), dir.join(f)); }
    Ok(())
}

fn undo(dir: &Path, l: &Lock, s: &Swapped) -> Result<()> {
    for (name, had) in s.files.iter().rev() {
        let at = dir.join(name);
        if at.exists() && fs::remove_file(&at).is_err() { rename_patiently(&at, &l.room.join(format!("bad-{}-{name}", std::process::id())))?; }
        if *had { rename_patiently(&dir.join(old_name(name)), &at)?; }
    }
    Ok(())
}

/// Takes a swap back.
pub fn revert(dir: &Path, l: &Lock) -> Result<()> { undo(dir, l, &serde_json::from_slice(&fs::read(l.room.join("state.json"))?)?) }

/// Whether an update is in place and waits for a restart.
pub fn waiting(dir: &Path) -> bool { dir.join(ROOM).join("state.json").is_file() }

/// Starts the old program as the one that watches over the restart. The caller has to end soon after.
pub fn hand_over(dir: &Path) -> Result<()> {
    Command::new(dir.join(old_name(PROGRAMS[0]))).args(["--finish-update", &std::process::id().to_string()]).current_dir(dir).spawn().context("sunucuk.old.exe")?;
    Ok(())
}

/// Runs as `sunucuk.old.exe`: waits for the window to close, starts the new version and goes back when it shows none.
pub fn finish(dir: &Path, pid: u32) -> Result<()> {
    // Still open after that: the user kept it. The next start uses the new files anyway.
    if !win::wait_exit(pid, 120_000) { return Ok(()); }
    let l = (0..50).find_map(|_| lock(dir).ok().or_else(|| { std::thread::sleep(Duration::from_millis(200)); None })).context("another update is running")?;
    let s: Swapped = serde_json::from_slice(&fs::read(l.room.join("state.json"))?)?;
    let sign = l.room.join("started");
    let _ = fs::remove_file(&sign);
    let exe = dir.join(PROGRAMS[0]);
    let good = Command::new(&exe).args(["--updated", &s.from]).current_dir(dir).spawn().is_ok_and(|mut c| {
        let until = Instant::now() + Duration::from_secs(60);
        loop {
            if sign.exists() { return true; }
            if c.try_wait().is_ok_and(|s| s.is_some()) { return false; }
            if Instant::now() > until {
                // Only itself: services it may have started are not to be cut off.
                let _ = c.kill();
                let _ = c.wait();
                return false;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    });
    if good { clear(l); return Ok(()); }
    undo(dir, &l, &s)?;
    clear(l);
    Command::new(&exe).args(["--update-failed", &s.to]).current_dir(dir).spawn()?;
    Ok(())
}

/// The new version tells that its window is up.
pub fn started(dir: &Path) { let _ = fs::write(dir.join(ROOM).join("started"), CURRENT); }

// ---- For whoever publishes --------------------------------------------------------------------

/// Makes a key pair. The private one is encrypted with the password; returns the public one.
pub fn new_key(file: &Path, password: &str) -> Result<String> {
    ensure!(password.chars().count() >= 12, "the password needs at least 12 characters");
    let mut seed = [0u8; 32];
    getrandom::fill(&mut seed).map_err(|e| anyhow::anyhow!("{e}"))?;
    let key = SigningKey::from_bytes(&seed);
    let mut s = seal::Sealer::new(vec![], password)?;
    s.write_all(&seed)?;
    seed.fill(0);
    // Never over an existing one: whoever has that key built in could not be updated any more.
    fs::OpenOptions::new().write(true).create_new(true).open(file).with_context(|| file.display().to_string())?.write_all(&s.finish()?)?;
    Ok(base64(key.verifying_key().as_bytes()))
}

pub fn open_key(file: &Path, password: &str) -> Result<SigningKey> {
    let mut seed = vec![];
    let sealed = seal::Opened::new(fs::File::open(file).with_context(|| file.display().to_string())?, password).map_err(|e| if e.is::<seal::WrongPassword>() { anyhow::anyhow!("wrong password") } else { e })?;
    sealed.take(64).read_to_end(&mut seed)?;
    Ok(SigningKey::from_bytes(&seed.try_into().map_err(|_| anyhow::anyhow!("{}: not a key", file.display()))?))
}

pub fn sign(m: &Manifest, key: &SigningKey) -> Result<String> {
    m.check()?;
    let manifest = serde_json::to_string(m)?;
    let signatures = vec![base64(&key.sign(&message(&manifest)).to_bytes())];
    Ok(serde_json::to_string_pretty(&Signed { manifest, signatures })? + "\n")
}

/// The manifest of a finished package.
pub fn describe(zip: &Path, version: &str, minimum: &str, url: &str, notes: Notes) -> Result<Manifest> {
    use sha2::Digest;
    let mut hash = sha2::Sha256::new();
    let size = std::io::copy(&mut fs::File::open(zip).with_context(|| zip.display().to_string())?, &mut HashInto(&mut hash))?;
    Ok(Manifest { product: PRODUCT.into(), version: version.into(), minimum: minimum.into(), notes, url: url.into(), size, sha256: hash.finalize().iter().map(|b| format!("{b:02x}")).collect() })
}

struct HashInto<'a>(&'a mut sha2::Sha256);
impl Write for HashInto<'_> {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> { sha2::Digest::update(self.0, b); Ok(b.len()) }
    fn flush(&mut self) -> std::io::Result<()> { Ok(()) }
}

pub fn public_text(key: &SigningKey) -> String { base64(key.verifying_key().as_bytes()) }

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn base64(b: &[u8]) -> String {
    b.chunks(3).flat_map(|c| {
        let n = (c[0] as u32) << 16 | (c.get(1).copied().unwrap_or(0) as u32) << 8 | c.get(2).copied().unwrap_or(0) as u32;
        (0..4).map(move |i| if i <= c.len() { B64[(n >> (18 - 6 * i) & 63) as usize] as char } else { '=' })
    }).collect()
}

fn unbase64(s: &str) -> Option<Vec<u8>> {
    let (mut out, mut acc, mut bits) = (vec![], 0u32, 0);
    for c in s.trim_end_matches('=').bytes() {
        acc = acc << 6 | B64.iter().position(|b| *b == c)? as u32;
        bits += 6;
        if bits >= 8 { bits -= 8; out.push((acc >> bits) as u8); acc &= (1 << bits) - 1; }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> PathBuf { let d = std::env::temp_dir().join(format!("sunucuk-self-{name}-{}", std::process::id())); let _ = fs::remove_dir_all(&d); fs::create_dir_all(&d).unwrap(); d }
    fn manifest(version: &str) -> Manifest { Manifest { product: PRODUCT.into(), version: version.into(), minimum: String::new(), notes: Notes { tr: "Yenilikler".into(), en: "News".into() }, url: "https://example.com/a.zip".into(), size: 10, sha256: "a".repeat(64) } }
    fn key(n: u8) -> SigningKey { SigningKey::from_bytes(&[n; 32]) }

    #[test]
    fn versions_are_ordered() {
        let v = |s| Version::parse(s).unwrap();
        let l = ["0.9.0", "0.10.0-alpha", "0.10.0-beta.2", "0.10.0-beta.11", "0.10.0-beta.11.a", "0.10.0", "0.10.1", "1.0.0-rc", "1.0.0", "2.0.0"].map(v);
        for w in l.windows(2) { assert!(w[0] < w[1], "{w:?}"); }
        for bad in ["", "1", "1.2", "1.2.3.4", "v1.2.3", "1.2.x", "1.2.3-", "1.2.3-a..b", "1.-2.3", "1.2.3 ", "99999999999.0.0"] { assert_eq!(Version::parse(bad), None, "{bad}"); }
    }

    #[test]
    fn only_a_newer_version_is_offered() {
        let m = |v: &str, min: &str| Manifest { minimum: min.into(), ..manifest(v) };
        assert_eq!(offer(m("1.0.0", ""), "1.0.0"), Offer::None);
        assert_eq!(offer(m("0.9.9", ""), "1.0.0"), Offer::None);
        assert_eq!(offer(m("1.0.0-beta.1", ""), "1.0.0"), Offer::None);
        assert!(matches!(offer(m("1.0.0", ""), "1.0.0-beta.1"), Offer::Ready(_)));
        assert!(matches!(offer(m("2.0.0", "1.5.0"), "1.0.0"), Offer::ByHand(_)));
        assert!(matches!(offer(m("2.0.0", "1.0.0"), "1.0.0"), Offer::Ready(_)));
    }

    #[test]
    fn only_a_signed_manifest_is_believed() {
        let m = manifest("9.9.9");
        let text = sign(&m, &key(1)).unwrap();
        let keys = [key(1).verifying_key()];
        assert_eq!(verify(&text, &keys).unwrap(), m);
        // While a key is replaced, builds know both.
        assert!(verify(&text, &[key(2).verifying_key(), key(1).verifying_key()]).is_ok());
        assert!(verify(&text, &[key(2).verifying_key()]).is_err());
        assert!(verify(&text, &[]).is_err());
        assert!(verify(&text.replace("9.9.9", "9.9.8"), &keys).is_err());
        let mut s: Signed = serde_json::from_str(&text).unwrap();
        s.signatures.clear();
        assert!(verify(&serde_json::to_string(&s).unwrap(), &keys).is_err());
        // A signature made for something else by the same key does not count.
        s.signatures = vec![base64(&key(1).sign(s.manifest.as_bytes()).to_bytes())];
        assert!(verify(&serde_json::to_string(&s).unwrap(), &keys).is_err());
        assert!(verify("{}", &keys).is_err() && verify("<html>", &keys).is_err());
    }

    #[test]
    fn a_signed_manifest_must_still_make_sense() {
        for m in [Manifest { product: "other".into(), ..manifest("1.0.0") }, Manifest { url: "http://example.com/a.zip".into(), ..manifest("1.0.0") }, Manifest { url: "file:///c:/a.zip".into(), ..manifest("1.0.0") },
            Manifest { size: 0, ..manifest("1.0.0") }, Manifest { sha256: "12".into(), ..manifest("1.0.0") }, manifest("newest")] { assert!(sign(&m, &key(1)).is_err(), "{m:?}"); }
    }

    #[test]
    fn keys_are_stored_with_a_password() {
        let d = dir("key");
        let f = d.join("k");
        let public = new_key(&f, "test-only-password").unwrap();
        assert_eq!(public_text(&open_key(&f, "test-only-password").unwrap()), public);
        assert_eq!(public_key(&public).unwrap().as_bytes(), open_key(&f, "test-only-password").unwrap().verifying_key().as_bytes());
        assert!(open_key(&f, "test-only-passwort").is_err() && new_key(&f, "test-only-password").is_err() && new_key(&d.join("l"), "short").is_err());
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn base64_works_both_ways() {
        for (a, b) in [("", ""), ("f", "Zg=="), ("fo", "Zm8="), ("foo", "Zm9v"), ("foobar", "Zm9vYmFy")] { assert_eq!((base64(a.as_bytes()), unbase64(b).unwrap()), (b.to_string(), a.as_bytes().to_vec())); }
        assert_eq!(unbase64("a b"), None);
    }

    fn read(p: PathBuf) -> String { fs::read_to_string(p).unwrap_or_default() }

    fn ready(name: &str, snc: bool) -> (PathBuf, Lock) {
        let d = dir(name);
        fs::write(d.join("sunucuk.exe"), "old gui").unwrap();
        fs::write(d.join("sunucuk.old.exe"), "older gui").unwrap();
        if snc { fs::write(d.join("snc.exe"), "old snc").unwrap(); }
        fs::write(d.join("sunucuk.toml"), "mine").unwrap();
        let l = lock(&d).unwrap();
        fs::create_dir_all(l.room.join("new")).unwrap();
        for p in PROGRAMS { fs::write(l.room.join("new").join(p), format!("new {p}")).unwrap(); }
        (d, l)
    }

    #[test]
    fn a_swap_keeps_the_old_ones_and_can_be_taken_back() {
        for had in [true, false] {
            let (d, l) = ready("swap", had);
            assert!(lock(&d).is_err(), "only one at a time");
            swap(&d, &l, "9.9.9").unwrap();
            assert!(waiting(&d));
            assert_eq!((read(d.join("sunucuk.exe")), read(d.join("sunucuk.old.exe")), read(d.join("snc.exe"))), ("new sunucuk.exe".into(), "old gui".into(), "new snc.exe".into()));
            revert(&d, &l).unwrap();
            assert_eq!((read(d.join("sunucuk.exe")), d.join("snc.exe").exists(), read(d.join("sunucuk.toml"))), ("old gui".into(), had, "mine".into()));
            clear(l);
            assert!(!d.join(ROOM).exists());
            fs::remove_dir_all(d).unwrap();
        }
    }

    #[test]
    fn a_failed_swap_changes_nothing() {
        let (d, l) = ready("held", true);
        // Someone holds the second file and does not let go.
        let held = fs::OpenOptions::new().read(true).share_mode(1).open(d.join("snc.exe")).unwrap();
        assert!(swap(&d, &l, "9.9.9").is_err());
        drop(held);
        assert_eq!((read(d.join("sunucuk.exe")), read(d.join("snc.exe"))), ("old gui".into(), "old snc".into()));
        assert!(!waiting(&d));
        clear(l);
        fs::remove_dir_all(d).unwrap();
    }
}
