//! Puts Sunucuk on a computer and takes it off again: per user, without administrator rights.
//!
//! Installing writes the program, shortcuts and an entry in Windows' list of apps, nothing else; the folder is the same as from the zip.
//! Removing deletes by name only what Sunucuk put there. Folders that hold the user's things are left, or go to the Recycle Bin when the user ticks them.
use crate::{app::App, env, hosts, i18n::t, packages, paths::Paths, places, selfupdate::{self, Version}, shell, sites, ssl, win};
use anyhow::{Context, Result, bail, ensure};
use std::{collections::BTreeSet, ffi::OsString, fs, os::windows::ffi::OsStringExt, path::{Component, Path, PathBuf}, time::{Duration, Instant}};
use winreg::enums::*;

/// What the installer carries.
pub const FILES: [&str; 5] = ["sunucuk.exe", "snc.exe", "README.md", "LICENSE", "UCUNCU-TARAF-LISANSLARI.md"];
const LINK: &str = "Sunucuk.lnk";
const APPS: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall";

// ---- Choosing a folder ------------------------------------------------------------------------

/// Where to suggest installing: over an existing install, else a short path everything can cope with.
pub fn suggested() -> PathBuf {
    entries().into_iter().map(|e| e.1).find(|d| d.join("sunucuk.exe").is_file())
        .unwrap_or_else(|| Path::new(&(std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into()) + "\\")).join("Sunucuk"))
}

fn is_ours(dir: &Path) -> bool { dir.join("sunucuk.exe").is_file() || dir.join("sunucuk.toml").is_file() || is_left(dir) }

/// What a removal leaves when the settings went and the projects stayed: `www`, and nothing but folders of ours beside it.
fn is_left(dir: &Path) -> bool {
    const OURS: [&str; 8] = ["www", "data", "backup", "etc", "logs", "bin", "tmp", "usr"];
    dir.join("www").is_dir() && fs::read_dir(dir).is_ok_and(|d| d.flatten().all(|e| e.path().is_dir() && OURS.iter().any(|o| e.file_name().eq_ignore_ascii_case(o))))
}
fn is_empty(dir: &Path) -> bool { fs::read_dir(dir).map_or(true, |mut d| d.next().is_none()) }

/// A picked folder that holds other things gets a subfolder.
pub fn within(picked: &Path) -> PathBuf { if picked.is_dir() && !is_ours(picked) && (picked.parent().is_none() || !is_empty(picked)) { picked.join("Sunucuk") } else { picked.into() } }

#[derive(Default, Debug)]
pub struct Look {
    /// Version that is there; empty when only its data is left.
    pub have: Option<String>,
    pub running: bool,
    /// Why this folder cannot be used.
    pub stop: Option<String>,
    pub warn: Vec<String>,
}

/// Judges a folder without changing anything. `new` is the version to be installed.
pub fn look(dir: &Path, new: &str) -> Look {
    let mut l = Look::default();
    l.stop = refuse(dir);
    if l.stop.is_some() { return l; }
    if is_ours(dir) {
        let v = version_of(&dir.join("sunucuk.exe")).unwrap_or_default();
        l.running = is_running(dir);
        if let (Some(a), Some(b)) = (Version::parse(&v), Version::parse(new)) && a > b {
            l.stop = Some(format!("{} ({v}). {}", t("Bu klasörde daha yeni bir Sunucuk var", "A newer Sunucuk is in this folder"), t("Eskisine dönmek için önce onu kaldırın; projeleriniz kalır.", "To go back, remove that one first; your projects stay.")));
        }
        l.have = Some(v);
    } else if !is_empty(dir) {
        l.stop = Some(t("Bu klasörde başka dosyalar var. Boş ya da yeni bir klasör yazın.", "This folder holds other files. Enter an empty or new one.").into());
    }
    let s = dir.to_string_lossy();
    if s.contains(' ') { l.warn.push(t("Yolda boşluk var; bazı geliştirme araçları bununla sorun çıkarır.", "The path has a space; some developer tools have trouble with that.").into()); }
    if s.len() > 60 { l.warn.push(t("Yol uzun; derin klasörlü projeler Windows'un yol sınırına takılabilir.", "The path is long; projects with deep folders may hit Windows' limit.").into()); }
    if s.split('\\').any(|p| ["onedrive", "dropbox", "google drive", "googledrive"].iter().any(|c| p.to_lowercase().starts_with(c))) {
        l.warn.push(t("Bu klasör eşitleniyor; çalışan veritabanı dosyaları bozulabilir. Başka bir klasör seçin.", "This folder is synchronised; files of a running database can be damaged. Choose another one.").into());
    }
    if let Some((free, _)) = dir.ancestors().find(|a| a.is_dir()).and_then(win::disk) {
        if free < 200 << 20 { l.stop.get_or_insert(t("Bu sürücüde yeterli yer yok.", "There is not enough space on this drive.").into()); }
        else if free < 2 << 30 { l.warn.push(t("Sürücüde 2 GB'tan az yer var; PHP ve MySQL indirince dolabilir.", "Less than 2 GB is free; PHP and MySQL may fill the drive.").into()); }
    }
    l
}

fn refuse(dir: &Path) -> Option<String> {
    let s = dir.to_string_lossy();
    let no = |tr: &str, en: &str| Some(t(tr, en).to_string());
    let b = s.as_bytes();
    if s.starts_with(r"\\") { return no("Ağ klasörüne kurulamaz. Bu bilgisayardaki bir klasörü yazın.", "Cannot be installed on the network. Enter a folder on this computer."); }
    if b.len() < 3 || !b[0].is_ascii_alphabetic() || &b[1..3] != b":\\" { return no("Tam yolu yazın, örneğin C:\\Sunucuk", "Enter the full path, for example C:\\Sunucuk"); }
    if dir.components().filter(|c| matches!(c, Component::Normal(_))).count() == 0 { return no("Sürücünün kendisi olmaz; bir klasör adı ekleyin.", "Not the drive itself; add a folder name."); }
    if !s.is_ascii() { return no("Yolda Türkçe karakter olmasın; bazı araçlar böyle bir yolda çalışmıyor.", "Only English letters in the path; some tools do not work with others."); }
    // Apache, nginx, PATH and .cmd files give the others a meaning of their own.
    if let Some(c) = s[3..].chars().find(|c| !(c.is_ascii_alphanumeric() || r"\ -_.()".contains(*c))) { return Some(format!("{} {c}", t("Yolda bu işaret kullanılamaz:", "This character cannot be used in the path:"))); }
    if s[3..].split('\\').any(|p| p.is_empty() || p.ends_with(['.', ' ']) || p.starts_with(' ')) { return no("Bu geçerli bir klasör yolu değil.", "This is not a valid folder path."); }
    let low = s.to_lowercase();
    let under = |v: &str| std::env::var(v).is_ok_and(|p| !p.is_empty() && (low == p.to_lowercase() || low.starts_with(&(p.to_lowercase() + "\\"))));
    if ["SystemRoot", "ProgramFiles", "ProgramFiles(x86)", "ProgramData"].iter().any(|v| under(v)) { return no("Windows bu klasörü korur; Sunucuk orada çalışamaz. C:\\Sunucuk gibi bir yer seçin.", "Windows protects this folder, so Sunucuk cannot work there. Choose a place like C:\\Sunucuk."); }
    match unsafe { windows_sys::Win32::Storage::FileSystem::GetDriveTypeW(win::wide(&s[..3]).as_ptr()) } {
        2 | 3 | 6 => None,
        4 => no("Ağ sürücüsüne kurulamaz. Bu bilgisayardaki bir sürücüyü seçin.", "Cannot be installed on a network drive. Choose a drive of this computer."),
        _ => no("Böyle bir sürücü yok.", "There is no such drive."),
    }
}

/// Version text a program carries.
pub fn version_of(exe: &Path) -> Option<String> {
    use windows_sys::Win32::Storage::FileSystem::*;
    let name = win::wide(exe);
    unsafe {
        let n = GetFileVersionInfoSizeW(name.as_ptr(), std::ptr::null_mut());
        if n == 0 { return None; }
        let mut b = vec![0u8; n as usize];
        if GetFileVersionInfoW(name.as_ptr(), 0, n, b.as_mut_ptr().cast()) == 0 { return None; }
        let (mut p, mut len) = (std::ptr::null_mut(), 0);
        let lang = if VerQueryValueW(b.as_ptr().cast(), win::wide(r"\VarFileInfo\Translation").as_ptr(), &mut p, &mut len) != 0 && len >= 4 { std::slice::from_raw_parts(p.cast::<u16>(), 2).to_vec() } else { vec![0, 1200] };
        let key = win::wide(format!(r"\StringFileInfo\{:04x}{:04x}\ProductVersion", lang[0], lang[1]));
        if VerQueryValueW(b.as_ptr().cast(), key.as_ptr(), &mut p, &mut len) == 0 || len == 0 { return None; }
        Some(OsString::from_wide(std::slice::from_raw_parts(p.cast::<u16>(), len as usize)).to_string_lossy().trim_end_matches('\0').to_string())
    }
}

// ---- A running copy ---------------------------------------------------------------------------

/// Name of the mutex a running window holds.
pub fn instance_key(root: &Path) -> String { format!("Local\\Sunucuk-{}", root.to_string_lossy().to_lowercase().replace('\\', "/")) }

pub fn is_running(root: &Path) -> bool {
    use windows_sys::Win32::{Foundation::CloseHandle, System::Threading::{OpenMutexW, SYNCHRONIZATION_SYNCHRONIZE}};
    let h = unsafe { OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, 0, win::wide(instance_key(root)).as_ptr()) };
    if h.is_null() { return false; }
    unsafe { CloseHandle(h) };
    true
}

/// Asks the window to close and leaves the services alone. It finishes what it is doing first.
fn close_window(root: &Path) -> Result<()> {
    if !is_running(root) { return Ok(()); }
    let _ = shell::send(root, "leave");
    let until = Instant::now() + Duration::from_secs(20);
    while is_running(root) {
        if Instant::now() > until { bail!("{}", t("Sunucuk açık ve kapanmadı. Tepsi simgesinden çıkıp yeniden deneyin.", "Sunucuk is open and did not close. Quit it from its tray icon and try again.")); }
        std::thread::sleep(Duration::from_millis(200));
    }
    // The mutex goes a moment before the process does.
    std::thread::sleep(Duration::from_millis(500));
    Ok(())
}

// ---- Installing -------------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct Wish { pub dir: PathBuf, pub menu: bool, pub desktop: bool }

/// Shortcuts there now, to begin with the same choice next time.
pub fn shortcuts(dir: &Path) -> (bool, bool) { let has = |at: Result<PathBuf>| at.is_ok_and(|p| link_is_ours(&p.join(LINK), dir)); (has(places::programs()), has(places::desktop())) }

fn link_is_ours(link: &Path, root: &Path) -> bool { places::read_link(link).is_some_and(|p| p.parent().is_some_and(|d| same(d, root))) }
fn same(a: &Path, b: &Path) -> bool { let s = |p: &Path| p.to_string_lossy().trim_end_matches('\\').to_lowercase(); s(a) == s(b) }

/// Copies the program from `files` into the folder. An existing install keeps everything of the user.
pub fn install(files: &Path, w: &Wish, step: &dyn Fn(&str)) -> Result<()> {
    let new = version_of(&files.join("sunucuk.exe")).unwrap_or_else(|| selfupdate::CURRENT.into());
    for f in FILES { ensure!(files.join(f).is_file(), "{f}: {}", t("kurulum dosyası eksik, yeniden indirin", "the installer is incomplete, download it again")); }
    let l = look(&w.dir, &new);
    if let Some(s) = l.stop { bail!("{s}"); }
    if l.running { step(t("Sunucuk kapatılıyor…", "Closing Sunucuk…")); }
    close_window(&w.dir)?;
    step(t("Dosyalar kopyalanıyor…", "Copying files…"));
    let fresh = !w.dir.exists();
    make_root(&w.dir)?;
    let r = (|| {
        let room = selfupdate::lock(&w.dir)?;
        let r = (|| {
            let to = room.room.join("new");
            let _ = fs::remove_dir_all(&to);
            fs::create_dir_all(&to)?;
            for f in FILES { fs::copy(files.join(f), to.join(f)).with_context(|| f.to_string())?; }
            selfupdate::swap(&w.dir, &room, &new)
        })();
        selfupdate::clear(room);
        r
    })();
    if let Err(e) = r { if fresh { let _ = fs::remove_dir(&w.dir); } return Err(e); }
    for p in selfupdate::PROGRAMS { let _ = fs::remove_file(w.dir.join(p.replace(".exe", ".old.exe"))); }
    step(t("Kısayollar ve Windows kaydı…", "Shortcuts and Windows' list…"));
    let exe = w.dir.join("sunucuk.exe");
    for (on, at) in [(w.menu, places::programs()?), (w.desktop, places::desktop()?)] {
        let link = at.join(LINK);
        if on { places::write_link(&link, &exe, t("Yerel geliştirme ortamı", "Local development environment"))?; } else if link_is_ours(&link, &w.dir) { fs::remove_file(&link)?; }
    }
    write_entry(&w.dir, &new)
}

/// Creates the folder for this user alone: what lies directly on a drive could otherwise be changed by everybody who uses the computer.
fn make_root(dir: &Path) -> Result<()> {
    let denied = || format!("{}: {}", dir.display(), t("klasör oluşturulamadı ya da yazılamıyor", "the folder cannot be created or written to"));
    if !dir.exists() {
        if let Some(p) = dir.parent() { fs::create_dir_all(p).with_context(denied)?; }
        create_private(dir).with_context(denied)?;
    }
    let probe = dir.join(format!("yaz-{}.tmp", std::process::id()));
    fs::write(&probe, "").with_context(denied)?;
    fs::remove_file(probe).with_context(denied)
}

fn create_private(dir: &Path) -> Result<()> {
    use windows_sys::Win32::{Foundation::*, Security::{Authorization::*, *}, Storage::FileSystem::CreateDirectoryW, System::Threading::{GetCurrentProcess, OpenProcessToken}};
    unsafe {
        let mut token = std::ptr::null_mut();
        ensure!(OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) != 0, "token");
        let (mut buf, mut n) = ([0u64; 32], 0);
        let ok = GetTokenInformation(token, TokenUser, buf.as_mut_ptr().cast(), 256, &mut n) != 0;
        CloseHandle(token);
        ensure!(ok, "user");
        let mut sid = std::ptr::null_mut();
        ensure!(ConvertSidToStringSidW((*buf.as_ptr().cast::<TOKEN_USER>()).User.Sid, &mut sid) != 0, "sid");
        let len = (0..).take_while(|i| *sid.add(*i) != 0).count();
        let user = String::from_utf16_lossy(std::slice::from_raw_parts(sid, len));
        LocalFree(sid.cast());
        // This user, administrators and Windows itself.
        let rule = win::wide(format!("D:P(A;OICI;FA;;;{user})(A;OICI;FA;;;BA)(A;OICI;FA;;;SY)"));
        let mut sd = std::ptr::null_mut();
        ensure!(ConvertStringSecurityDescriptorToSecurityDescriptorW(rule.as_ptr(), SDDL_REVISION_1, &mut sd, std::ptr::null_mut()) != 0, "rule");
        let sa = SECURITY_ATTRIBUTES { nLength: size_of::<SECURITY_ATTRIBUTES>() as u32, lpSecurityDescriptor: sd, bInheritHandle: 0 };
        let made = CreateDirectoryW(win::wide(dir).as_ptr(), &sa) != 0;
        let e = std::io::Error::last_os_error();
        LocalFree(sd);
        if made { Ok(()) } else { Err(e.into()) }
    }
}

// ---- Windows' list of installed apps ----------------------------------------------------------

/// Our entries: name of the key and the folder.
fn entries() -> Vec<(String, PathBuf)> {
    let Ok(k) = places::registry().and_then(|r| r.open_subkey_with_flags(APPS, KEY_READ)) else { return vec![] };
    k.enum_keys().flatten().filter(|n| n == "Sunucuk" || n.starts_with("Sunucuk-")).filter_map(|n| Some((n.clone(), PathBuf::from(k.open_subkey(&n).ok()?.get_value::<String, _>("InstallLocation").ok()?)))).collect()
}

fn write_entry(dir: &Path, version: &str) -> Result<()> {
    let all = entries();
    // A second install next to a living first one gets an entry of its own.
    let name = all.iter().find(|e| same(&e.1, dir)).map(|e| e.0.clone()).unwrap_or_else(|| {
        if all.iter().any(|e| e.0 == "Sunucuk" && e.1.join("sunucuk.exe").is_file()) { format!("Sunucuk-{}", &instance_hash(dir)) } else { "Sunucuk".into() }
    });
    let exe = dir.join("sunucuk.exe");
    let (k, _) = places::registry()?.create_subkey(format!(r"{APPS}\{name}"))?;
    let now = time::OffsetDateTime::now_local().unwrap_or_else(|_| time::OffsetDateTime::now_utc());
    for (n, v) in [("DisplayName", if name == "Sunucuk" { "Sunucuk".to_string() } else { format!("Sunucuk ({})", dir.display()) }), ("DisplayVersion", version.into()), ("Publisher", "Sunucuk".into()), ("DisplayIcon", exe.display().to_string()),
        ("InstallLocation", dir.display().to_string()), ("InstallDate", format!("{:04}{:02}{:02}", now.year(), u8::from(now.month()), now.day())),
        ("UninstallString", format!("\"{}\" --uninstall", exe.display())), ("QuietUninstallString", format!("\"{}\" --uninstall /S", exe.display()))] { k.set_value(n, &v)?; }
    let size = FILES.iter().filter_map(|f| fs::metadata(dir.join(f)).ok()).map(|m| m.len()).sum::<u64>() / 1024;
    for (n, v) in [("EstimatedSize", size as u32), ("NoModify", 1), ("NoRepair", 1)] { k.set_value(n, &v)?; }
    Ok(())
}

fn instance_hash(dir: &Path) -> String { use sha2::Digest; sha2::Sha256::digest(instance_key(dir).as_bytes())[..4].iter().map(|b| format!("{b:02x}")).collect() }

/// After a self-update: Windows' list shows the new version. A portable copy has no entry and gets none.
pub fn note_version(dir: &Path, version: &str) {
    if entries().iter().any(|e| same(&e.1, dir)) { let _ = write_entry(dir, version); }
}

fn drop_entry(dir: &Path) -> Result<()> {
    for e in entries().iter().filter(|e| same(&e.1, dir)) { places::registry()?.delete_subkey_all(format!(r"{APPS}\{}", e.0))?; }
    Ok(())
}

// ---- Packages ---------------------------------------------------------------------------------

fn lists(p: &Paths) -> PathBuf { p.etc().join("installed") }

/// Remembers which files a package brought, so that removing Sunucuk can tell them from the user's.
pub fn note_package(p: &Paths, kind: &str, name: &str, dir: &Path) -> Result<()> {
    fn walk(root: &Path, dir: &Path, out: &mut String) {
        for e in fs::read_dir(dir).into_iter().flatten().flatten() {
            let Ok(m) = e.metadata() else { continue };
            if m.is_dir() { walk(root, &e.path(), out); }
            else if m.is_file() && let Ok(r) = e.path().strip_prefix(root) { *out += &format!("{} {}\n", m.len(), r.display()); }
        }
    }
    let mut s = String::new();
    walk(dir, dir, &mut s);
    let d = lists(p).join(kind);
    fs::create_dir_all(&d)?;
    Ok(fs::write(d.join(format!("{name}.txt")), s)?)
}

/// (kind, name, file list) of every package Sunucuk installed itself.
fn noted(p: &Paths) -> Vec<(String, String, PathBuf)> {
    fs::read_dir(lists(p)).into_iter().flatten().flatten().filter(|k| packages::kind(&k.file_name().to_string_lossy()).is_some())
        .flat_map(|k| { let kind = k.file_name().to_string_lossy().into_owned(); fs::read_dir(k.path()).into_iter().flatten().flatten().filter_map(move |f| Some((kind.clone(), f.file_name().to_string_lossy().strip_suffix(".txt")?.to_string(), f.path()))) }).collect()
}

/// Deletes the listed files that still are what was installed, then folders that became empty.
fn drop_package(p: &Paths, kind: &str, name: &str, list: &Path) -> Result<()> {
    let dir = p.bin().join(kind).join(name);
    if !is_link(&dir) {
        // Written right after unpacking: whatever is newer was changed by somebody.
        let noted = fs::metadata(list)?.modified()?;
        for l in fs::read_to_string(list)?.lines() {
            let Some((size, rel)) = l.split_once(' ') else { continue };
            let rel = Path::new(rel);
            if !rel.components().all(|c| matches!(c, Component::Normal(_))) { continue; }
            let at = dir.join(rel);
            if fs::symlink_metadata(&at).is_ok_and(|m| m.is_file() && size.parse() == Ok(m.len()) && m.modified().is_ok_and(|t| t <= noted)) { let _ = fs::remove_file(at); }
        }
        drop_empty(&dir);
    }
    if !dir.exists() { let _ = fs::remove_file(list); }
    Ok(())
}

fn is_link(p: &Path) -> bool { fs::symlink_metadata(p).is_ok_and(|m| std::os::windows::fs::MetadataExt::file_attributes(&m) & 0x400 != 0) }

/// Removes empty folders from the inside out. Does not go through links.
fn drop_empty(dir: &Path) {
    if is_link(dir) { return; }
    for e in fs::read_dir(dir).into_iter().flatten().flatten() { if e.file_type().is_ok_and(|t| t.is_dir()) { drop_empty(&e.path()); } }
    let _ = fs::remove_dir(dir);
}

// ---- Removing ---------------------------------------------------------------------------------

/// What is in the folder besides the program: number of things and bytes.
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Share { pub count: usize, pub bytes: u64 }

#[derive(Clone, Default, Debug)]
pub struct Survey { pub packages: Share, pub projects: Share, pub data: Share, pub backups: Share, pub settings: Share }

/// Reads only; can take a while with many projects.
pub fn survey(root: &Path) -> Survey {
    let p = Paths { root: root.into() };
    let of = |dir: PathBuf| Share { count: visible(&dir).len(), bytes: packages::dir_size(&dir) };
    let n = noted(&p);
    let listed: u64 = n.iter().filter_map(|x| fs::read_to_string(&x.2).ok()).flat_map(|s| s.lines().filter_map(|l| l.split(' ').next()?.parse::<u64>().ok()).collect::<Vec<_>>()).sum();
    let settings = of(p.etc());
    Survey {
        packages: Share { count: n.len(), bytes: listed }, projects: of(p.www()), data: of(p.data()), backups: of(p.backup()),
        settings: Share { count: settings.count + usize::from(p.config().is_file()), bytes: settings.bytes + fs::metadata(p.config()).map_or(0, |m| m.len()) },
    }
}

/// Entries of a folder without the start page Sunucuk writes into `www`.
fn visible(dir: &Path) -> Vec<PathBuf> { fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| !is_start_page(p)).collect() }
fn is_start_page(p: &Path) -> bool { p.file_name().is_some_and(|n| n == "index.php") && fs::read(p).is_ok_and(|b| b == include_bytes!("../assets/index.php")) }

/// Things the user ticked to go as well. Packages are deleted file by file, the rest goes to the Recycle Bin.
#[derive(Clone, Copy, Debug)]
pub struct Also { pub packages: bool, pub projects: bool, pub data: bool, pub backups: bool, pub settings: bool }

impl Default for Also {
    /// Packages can be downloaded again; nothing else can.
    fn default() -> Self { Self { packages: true, projects: false, data: false, backups: false, settings: false } }
}

#[derive(Default, Debug)]
pub struct Report {
    /// Still there, and why.
    pub left: Vec<(String, String)>,
    pub problems: Vec<String>,
    /// Our certificate, while Windows still trusts it.
    pub certificate: Option<Vec<u8>>,
}

/// Whether a folder may be handed to `uninstall`.
pub fn removable(root: &Path) -> bool { root.is_absolute() && root.parent().is_some() && root.join("sunucuk.exe").is_file() }

pub fn uninstall(root: &Path, also: Also, step: &dyn Fn(&str)) -> Result<Report> {
    ensure!(removable(root), "{}: {}", root.display(), t("burada kurulu bir Sunucuk yok", "there is no Sunucuk installed here"));
    let p = Paths { root: root.into() };
    let mut r = Report::default();
    let used = p.config().is_file() || p.run().is_dir();
    step(t("Sunucuk ve servisler durduruluyor…", "Stopping Sunucuk and its services…"));
    close_window(root)?;
    if used {
        r.certificate = ssl::is_trusted(&p).then(|| fs::read(ssl::ca_cert(&p)).ok()).flatten();
        let ours = match App::open(p.clone()) {
            Ok(a) => { a.stop_all(&|_| ()); Some(sites::host_names(&a.sites)) }
            // Damaged settings must not keep anyone from removing the program.
            Err(e) => { r.problems.push(format!("{e:#}")); stop_recorded(&p); None }
        };
        step(t("Windows ayarları geri alınıyor…", "Taking back Windows settings…"));
        take_back_hosts(ours, &mut r);
    }
    let mut must = |what: &str, x: Result<()>| if let Err(e) = x { r.problems.push(format!("{what}: {e:#}")); };
    must("PATH", if env::in_user_path(&p) { env::edit_user_path(&p, false) } else { Ok(()) });
    must(t("Windows ile başlama", "Start with Windows"), env::forget_autostart(root).map(|_| ()));
    for at in [places::programs(), places::desktop()] {
        must(t("Kısayol", "Shortcut"), at.and_then(|d| { let l = d.join(LINK); if link_is_ours(&l, root) { fs::remove_file(l)?; } Ok(()) }));
    }

    step(t("Dosyalar kaldırılıyor…", "Removing files…"));
    if also.packages { for (k, n, list) in noted(&p) { must(&n, drop_package(&p, &k, &n, &list)); } }
    for (on, path) in [(also.projects, p.www()), (also.data, p.data()), (also.backups, p.backup()), (also.settings, p.etc()), (also.settings, p.config())] {
        if on && path.exists() { must(&path.display().to_string(), if path.is_file() || !is_empty(&path) { places::recycle(&path) } else { Ok(()) }); }
    }
    drop_scratch(&p);
    win::drop_links(root);
    for e in fs::read_dir(p.www()).into_iter().flatten().flatten().filter(|_| visible(&p.www()).is_empty()) { let _ = fs::remove_file(e.path()); }
    let room = root.join(".update");
    if room.is_dir() { selfupdate::sweep(root); }
    // The program itself last: as long as it is there, removing can be tried again from Windows' list.
    let mut gone = true;
    for f in ["README.md", "LICENSE", "UCUNCU-TARAF-LISANSLARI.md", "snc.old.exe", "sunucuk.old.exe", "snc.exe", "sunucuk.exe"] {
        let at = root.join(f);
        let mut last = Ok(());
        for _ in 0..20 { last = if at.exists() { fs::remove_file(&at) } else { Ok(()) }; if last.is_ok() { break; } std::thread::sleep(Duration::from_millis(250)); }
        if let Err(e) = last { gone = false; r.problems.push(format!("{f}: {e}")); }
    }
    if gone && let Err(e) = drop_entry(root) { r.problems.push(format!("{}: {e:#}", t("Yüklü uygulamalar", "Installed apps"))); }
    // Our folders, each only when nothing is in it.
    for k in packages::KINDS { let _ = fs::remove_dir(p.bin().join(k.id)); }
    let used_dirs = [p.shims(), root.join("usr"), p.bin(), p.www(), p.run(), p.tmp(), p.logs(), p.data(), p.backup(), root.into()];
    if !used || also.settings { drop_empty(&p.etc()); }
    for d in used_dirs { let _ = fs::remove_dir(d); }
    r.left = left_over(&p);
    Ok(r)
}

fn left_over(p: &Paths) -> Vec<(String, String)> {
    let why = |n: &str| match n {
        "www" => t("projeleriniz", "your projects"), "data" => t("veritabanlarınız", "your databases"), "backup" => t("yedekleriniz", "your backups"),
        "etc" | "sunucuk.toml" => t("ayarlarınız, sertifika ve yedekleme anahtarları", "your settings, certificate and backup keys"),
        "bin" => t("Sunucuk'un kurmadığı ya da sonradan değişen paket dosyaları", "package files that Sunucuk did not install or that changed since"),
        "tmp" | "logs" | "usr" => t("Sunucuk'un tanımadığı dosyalar", "files that Sunucuk does not know"),
        _ => t("size ait", "yours"),
    };
    let mut l: Vec<(String, String)> = fs::read_dir(&p.root).into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).map(|n| { let y = why(&n); (p.root.join(n).display().to_string(), y.into()) }).collect();
    l.sort();
    l
}

/// Names in the hosts file that belong to this install; another one on this computer shares the same block.
fn take_back_hosts(ours: Option<BTreeSet<String>>, r: &mut Report) {
    let all = hosts::listed();
    if all.is_empty() { return; }
    let keep: BTreeSet<String> = ours.map_or(all.clone(), |o| all.difference(&o).cloned().collect());
    if keep != all && let Err(e) = hosts::apply(&keep, &std::env::temp_dir()) { r.problems.push(format!("hosts: {e:#}")); }
    let still = hosts::listed();
    if !still.is_empty() { r.left.push((hosts::hosts_file().display().to_string(), format!("{} {}", t("bu kurulumun tanımadığı adresler:", "addresses this install does not know:"), still.into_iter().collect::<Vec<_>>().join(", ")))); }
}

/// Without settings there is still the record of what was started.
fn stop_recorded(p: &Paths) {
    for e in fs::read_dir(p.run()).into_iter().flatten().flatten() {
        if let Some(id) = e.file_name().to_string_lossy().strip_suffix(".json") && let Some(pid) = crate::services::running(p, id) { win::kill_tree(pid); }
    }
}

/// Files Sunucuk and the programs it runs leave in `tmp`, `logs` and `usr\bin`; known by name, others stay.
fn drop_scratch(p: &Paths) {
    const TMP: &[&str] = &["sess_", "sf_proc_", "hosts.list", "cacert.part", "download-", "install-", "backup-work-", "backup.lock", "import-", "laragon-", "ini-", "phpinfo-", "ext-", "quick-", "ssl_scache"];
    let names = |d: PathBuf| fs::read_dir(d).into_iter().flatten().flatten().map(|e| (e.file_name().to_string_lossy().into_owned(), e.path()));
    for (n, at) in names(p.tmp()) {
        if is_link(&at) || !(["nginx", "run"].contains(&n.as_str()) || TMP.iter().any(|t| n.starts_with(t)) || n.starts_with("php") && n.ends_with(".tmp")) { continue; }
        let _ = if at.is_dir() { fs::remove_dir_all(&at) } else { fs::remove_file(&at) };
    }
    for (n, at) in names(p.logs()) { if [".log", ".log.old", ".pid"].iter().any(|e| n.ends_with(e)) || n.starts_with("crash-") && n.ends_with(".txt") { let _ = fs::remove_file(at); } }
    for (_, at) in names(p.shims()) { if at.extension().is_some_and(|e| e == "cmd") && fs::read_to_string(&at).is_ok_and(|s| is_shim(&s, p)) { let _ = fs::remove_file(at); } }
}

/// Our `.cmd` files call something below our folder or a linked one, in one of two forms.
fn is_shim(s: &str, p: &Paths) -> bool {
    let root = p.root.to_string_lossy().to_lowercase();
    s.lines().count() <= 3 && (s.starts_with("@\"") && (s.starts_with("@\"%~dp0") || s.to_lowercase().contains(&root)) || s.starts_with("@call \"") || s.starts_with("@echo off\r\nset \"PHPRC="))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> PathBuf { let d = std::env::temp_dir().join(format!("sunucuk-setup-{name}-{}", std::process::id())); let _ = fs::remove_dir_all(&d); fs::create_dir_all(&d).unwrap(); d }
    fn put(p: PathBuf, s: &str) { fs::create_dir_all(p.parent().unwrap()).unwrap(); fs::write(p, s).unwrap(); }

    #[test]
    fn folders_are_checked() {
        let bad = |s: &str| refuse(Path::new(s)).is_some();
        for s in ["", "Sunucuk", r"C:", r"C:\", r"C:Sunucuk", r"\\nas\share\Sunucuk", r"C:\Kullanıcı\Sunucuk", r"C:\Program Files\Sunucuk", r"C:\Program Files", r"C:\Windows\x", r"C:\a%b", r"C:\a;b", r"C:\a&b", r"C:\a\\b", r"C:\a.", r"C:\a \b", r"C:\a\..\b", "C:/Sunucuk", r"C:\a:b", r"C:\CON|x"] { assert!(bad(s), "{s}"); }
        for s in [r"C:\Sunucuk", r"C:\Program FilesX\Sunucuk", r"C:\My Folder\Sunucuk (2)", r"C:\dev_tools\sunucuk-1.0"] { assert!(!bad(s), "{s}"); }
    }

    #[test]
    fn a_folder_with_other_things_is_not_used() {
        let d = dir("look");
        assert!(look(&d, "1.0.0").stop.is_none());
        assert_eq!(within(&d), d);
        put(d.join("photo.jpg"), "x");
        assert!(look(&d, "1.0.0").stop.is_some());
        assert_eq!(within(&d), d.join("Sunucuk"));
        // What an earlier uninstall left is ours again.
        put(d.join("sunucuk.toml"), "");
        assert_eq!((look(&d, "1.0.0").stop, look(&d, "1.0.0").have), (None, Some(String::new())));
        assert_eq!(within(Path::new(r"C:\")), Path::new(r"C:\Sunucuk"));
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn projects_left_by_a_removal_are_taken_up_again() {
        let d = dir("left");
        put(d.join("www/blog/index.php"), "mine");
        put(d.join("data/mysql/ibdata1"), "mine");
        assert!(look(&d, "1.0.0").stop.is_none());
        assert_eq!(within(&d), d);
        // Something foreign beside it: not a folder of ours.
        put(d.join("notes.txt"), "mine");
        assert!(look(&d, "1.0.0").stop.is_some());
        fs::remove_dir_all(&d).unwrap();
    }

    /// The whole way with a folder a person has worked in.
    #[test]
    fn install_update_and_removal_leave_the_users_things() {
        let (from, base) = (dir("from"), dir("to"));
        for f in FILES { put(from.join(f), &format!("first {f}")); }
        let root = base.join("Sunucuk");
        let w = Wish { dir: root.clone(), menu: true, desktop: true };
        install(&from, &w, &|_| ()).unwrap();
        assert_eq!(fs::read_to_string(root.join("snc.exe")).unwrap(), "first snc.exe");
        assert!(!root.join(".update").exists());
        assert_eq!(shortcuts(&root), (true, true));
        assert!(entries().iter().any(|e| same(&e.1, &root)));

        let p = Paths { root: root.clone() };
        put(p.config(), "language = \"tr\"\n");
        put(p.www().join("blog/index.php"), "mine");
        put(p.data().join("mysql-8.4/ibdata1"), "mine");
        put(p.bin().join("php/php-8.4.1/php.exe"), "theirs");
        put(p.bin().join("php/php-8.4.1/ext/a.dll"), "theirs");
        note_package(&p, "php", "php-8.4.1", &p.bin().join("php/php-8.4.1")).unwrap();
        put(p.bin().join("php/php-8.4.1/ext/mine.dll"), "mine");
        put(p.bin().join("redis/redis-5/redis-server.exe"), "copied by hand");
        put(p.shims().join("snc.cmd"), &format!("@\"{}\" %*\r\n", root.join("snc.exe").display()));
        put(p.shims().join("deploy.cmd"), "echo mine");
        put(p.logs().join("nginx.log"), "x");
        put(p.logs().join("notes.txt"), "mine");
        put(p.tmp().join("sess_1"), "x");
        put(root.join("todo.txt"), "mine");
        env::edit_user_path(&p, true).unwrap();
        assert!(env::in_user_path(&p));

        for f in FILES { put(from.join(f), &format!("second {f}")); }
        install(&from, &Wish { desktop: false, ..w }, &|_| ()).unwrap();
        assert_eq!((fs::read_to_string(root.join("sunucuk.exe")).unwrap(), shortcuts(&root)), ("second sunucuk.exe".into(), (true, false)));
        assert_eq!(fs::read_to_string(p.www().join("blog/index.php")).unwrap(), "mine");

        let r = uninstall(&root, Also::default(), &|_| ()).unwrap();
        assert!(r.problems.is_empty(), "{:?}", r.problems);
        for gone in ["sunucuk.exe", "snc.exe", "README.md", "LICENSE", "bin/php/php-8.4.1/php.exe", "bin/php/php-8.4.1/ext/a.dll", "usr/bin/snc.cmd", "logs/nginx.log", "tmp"] { assert!(!root.join(gone).exists(), "{gone}"); }
        for kept in ["sunucuk.toml", "www/blog/index.php", "data/mysql-8.4/ibdata1", "bin/php/php-8.4.1/ext/mine.dll", "bin/redis/redis-5/redis-server.exe", "usr/bin/deploy.cmd", "logs/notes.txt", "todo.txt"] { assert!(root.join(kept).exists(), "{kept}"); }
        assert!(!env::in_user_path(&p) && shortcuts(&root) == (false, false) && !entries().iter().any(|e| same(&e.1, &root)));

        // Again, this time with everything ticked: it goes to the (stand-in) Recycle Bin.
        install(&from, &Wish { dir: root.clone(), menu: false, desktop: false }, &|_| ()).unwrap();
        fs::remove_file(root.join("todo.txt")).unwrap();
        let r = uninstall(&root, Also { packages: true, projects: true, data: true, backups: true, settings: true }, &|_| ()).unwrap();
        assert!(!p.www().exists() && !p.data().exists() && !p.config().exists() && !p.etc().exists());
        let bin = places::test().unwrap().join("RecycleBin");
        assert!(fs::read_dir(&bin).unwrap().flatten().any(|e| e.path().join("blog/index.php").is_file()));
        assert_eq!(r.left.len(), 3, "{:?}", r.left);
        for d in [from, base, bin] { let _ = fs::remove_dir_all(d); }
    }

    #[test]
    fn a_fresh_install_leaves_nothing_behind() {
        let (from, base) = (dir("from2"), dir("to2"));
        for f in FILES { put(from.join(f), f); }
        let root = base.join("Sunucuk");
        install(&from, &Wish { dir: root.clone(), menu: false, desktop: false }, &|_| ()).unwrap();
        // Not a folder with nothing of ours in it, whatever is asked for.
        assert!(uninstall(&base, Also::default(), &|_| ()).is_err());
        let r = uninstall(&root, Also::default(), &|_| ()).unwrap();
        assert!(!root.exists() && r.left.is_empty() && r.problems.is_empty(), "{r:?}");
        for d in [from, base] { let _ = fs::remove_dir_all(d); }
    }
}
