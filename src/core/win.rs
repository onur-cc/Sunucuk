//! The Win32 calls Sunucuk needs, behind small safe functions.
use anyhow::{Result, bail};
use std::{ffi::OsStr, os::windows::ffi::OsStrExt, path::{Path, PathBuf}, ptr::{null, null_mut}};
use windows_sys::Win32::{
    Foundation::*, Globalization::GetUserDefaultUILanguage, NetworkManagement::IpHelper::*,
    System::{Diagnostics::ToolHelp::*, ProcessStatus::*, SystemInformation::*, Threading::*}, UI::{Shell::*, WindowsAndMessaging::*},
};

pub const NO_WINDOW: u32 = CREATE_NO_WINDOW;
pub const NEW_CONSOLE: u32 = CREATE_NEW_CONSOLE;

pub fn wide(s: impl AsRef<OsStr>) -> Vec<u16> {
    s.as_ref().encode_wide().chain([0]).collect()
}

/// Side of the tray icon in pixels at the present scale.
pub fn tray_icon_size() -> u32 { unsafe { GetSystemMetrics(SM_CXSMICON) }.max(16) as u32 }

pub fn system_is_turkish() -> bool {
    (unsafe { GetUserDefaultUILanguage() } & 0x3ff) == 0x1f
}

struct Handle(HANDLE);
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0) };
    }
}

fn open(pid: u32, access: u32) -> Option<Handle> {
    let h = unsafe { OpenProcess(access, 0, pid) };
    (!h.is_null()).then_some(Handle(h))
}

/// Executable path and creation time: together they identify a process even if Windows reuses its id.
pub fn process_identity(pid: u32) -> Option<(PathBuf, u64)> {
    let h = open(pid, PROCESS_QUERY_LIMITED_INFORMATION)?;
    let mut code = 0;
    if unsafe { GetExitCodeProcess(h.0, &mut code) } == 0 || code != STILL_ACTIVE as u32 {
        return None;
    }
    let (mut buf, mut len) = ([0u16; 1024], 1024u32);
    if unsafe { QueryFullProcessImageNameW(h.0, 0, buf.as_mut_ptr(), &mut len) } == 0 {
        return None;
    }
    let mut t = [FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 }; 4];
    let [c, e, k, u] = &mut t;
    if unsafe { GetProcessTimes(h.0, c, e, k, u) } == 0 {
        return None;
    }
    let started = (c.dwHighDateTime as u64) << 32 | c.dwLowDateTime as u64;
    Some((PathBuf::from(String::from_utf16_lossy(&buf[..len as usize])), started))
}

/// (pid, parent pid, exe name) of every process.
fn all_processes() -> Vec<(u32, u32, String)> {
    let snap = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if snap == INVALID_HANDLE_VALUE {
        return vec![];
    }
    let snap = Handle(snap);
    let mut e: PROCESSENTRY32W = unsafe { std::mem::zeroed() };
    e.dwSize = size_of::<PROCESSENTRY32W>() as u32;
    let mut all = vec![];
    let mut ok = unsafe { Process32FirstW(snap.0, &mut e) };
    while ok != 0 {
        let n = e.szExeFile.iter().position(|&c| c == 0).unwrap_or(e.szExeFile.len());
        all.push((e.th32ProcessID, e.th32ParentProcessID, String::from_utf16_lossy(&e.szExeFile[..n])));
        ok = unsafe { Process32NextW(snap.0, &mut e) };
    }
    all
}

fn children_of(root: u32) -> Vec<u32> {
    let all = all_processes();
    let born = |pid| process_identity(pid).map(|i| i.1);
    let (mut found, mut i) = (vec![root], 0);
    while i < found.len() {
        let parent = found[i];
        for &(pid, ppid, _) in &all {
            // A "child" older than its parent only shares a recycled id.
            if ppid == parent && !found.contains(&pid) && born(pid) >= born(parent) {
                found.push(pid);
            }
        }
        i += 1;
    }
    found.remove(0);
    found
}

/// Share of the whole processor (0..100) and memory in bytes.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Usage { pub cpu: f32, pub mem: u64 }

#[derive(Clone, Copy, Debug, Default)]
pub struct Machine { pub cpu: f32, pub mem_used: u64, pub mem_total: u64 }

/// Measures processor use between two calls.
#[derive(Default)]
pub struct Meter { last: std::collections::HashMap<u32, u64>, at: Option<std::time::Instant>, system: Option<(u64, u64)> }

fn ticks(t: FILETIME) -> u64 { (t.dwHighDateTime as u64) << 32 | t.dwLowDateTime as u64 }

impl Meter {
    /// Usage per service: its process and all that came from it.
    pub fn read(&mut self, pids: &std::collections::HashMap<String, u32>) -> std::collections::HashMap<String, Usage> {
        let now = std::time::Instant::now();
        let cores = std::thread::available_parallelism().map_or(1, |n| n.get()) as f64;
        let room = self.at.map(|a| (now - a).as_secs_f64() * 1e7 * cores);
        let all = if pids.is_empty() { vec![] } else { all_processes() };
        let mut seen = std::collections::HashMap::new();
        let out = pids.iter().map(|(id, root)| {
            let (mut tree, mut i) = (vec![*root], 0);
            while i < tree.len() {
                let parent = tree[i];
                for (pid, ppid, _) in &all { if *ppid == parent && !tree.contains(pid) && process_identity(*pid).map(|x| x.1) >= process_identity(parent).map(|x| x.1) { tree.push(*pid); } }
                i += 1;
            }
            let (mut spent, mut mem) = (0u64, 0u64);
            for pid in tree {
                let Some(h) = open(pid, PROCESS_QUERY_LIMITED_INFORMATION) else { continue };
                let z = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
                let (mut c, mut e, mut k, mut u) = (z, z, z, z);
                if unsafe { GetProcessTimes(h.0, &mut c, &mut e, &mut k, &mut u) } != 0 {
                    let used = ticks(k) + ticks(u);
                    if let Some(before) = self.last.get(&pid) { spent += used.saturating_sub(*before); }
                    seen.insert(pid, used);
                }
                let mut m: PROCESS_MEMORY_COUNTERS = unsafe { std::mem::zeroed() };
                m.cb = size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
                if unsafe { K32GetProcessMemoryInfo(h.0, &mut m, m.cb) } != 0 { mem += m.WorkingSetSize as u64; }
            }
            (id.clone(), Usage { cpu: room.map_or(0.0, |r| (spent as f64 / r * 100.0).min(100.0) as f32), mem })
        }).collect();
        (self.last, self.at) = (seen, Some(now));
        out
    }

    pub fn machine(&mut self) -> Machine {
        let z = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
        let (mut idle, mut kernel, mut user) = (z, z, z);
        let mut cpu = 0.0;
        if unsafe { GetSystemTimes(&mut idle, &mut kernel, &mut user) } != 0 {
            // Kernel time includes the idle time.
            let new = (ticks(idle), ticks(kernel) + ticks(user));
            if let Some(old) = self.system && new.1 > old.1 { cpu = (1.0 - new.0.saturating_sub(old.0) as f32 / (new.1 - old.1) as f32).clamp(0.0, 1.0) * 100.0; }
            self.system = Some(new);
        }
        let mut m: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
        m.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
        unsafe { GlobalMemoryStatusEx(&mut m) };
        Machine { cpu, mem_used: m.ullTotalPhys - m.ullAvailPhys, mem_total: m.ullTotalPhys }
    }
}

/// Ends the process and everything it started.
pub fn kill_tree(pid: u32) {
    let kids = children_of(pid);
    for p in std::iter::once(pid).chain(kids) {
        if let Some(h) = open(p, PROCESS_TERMINATE | PROCESS_SYNCHRONIZE) {
            unsafe {
                TerminateProcess(h.0, 1);
                WaitForSingleObject(h.0, 3000);
            }
        }
    }
}

pub fn wait_exit(pid: u32, ms: u32) -> bool {
    match open(pid, PROCESS_SYNCHRONIZE) {
        Some(h) => unsafe { WaitForSingleObject(h.0, ms) == WAIT_OBJECT_0 },
        None => true,
    }
}

/// Apache, MySQL and MongoDB on Windows listen for a named event as their clean-shutdown signal.
pub fn signal_event(name: &str) -> bool {
    let h = unsafe { OpenEventW(EVENT_MODIFY_STATE, 0, wide(name).as_ptr()) };
    if h.is_null() {
        return false;
    }
    let h = Handle(h);
    unsafe { SetEvent(h.0) != 0 }
}

/// Process id listening on a TCP port, if any.
pub fn port_owner(port: u16) -> Option<u32> {
    fn table(v6: bool) -> Vec<u32> {
        let family = if v6 { 23 } else { 2 };
        let mut size = 0u32;
        for _ in 0..4 {
            let mut buf = vec![0u32; size as usize / 4 + 1];
            size = buf.len() as u32 * 4;
            let r = unsafe {
                GetExtendedTcpTable(buf.as_mut_ptr().cast(), &mut size, 0, family, TCP_TABLE_OWNER_PID_LISTENER, 0)
            };
            if r == 0 {
                return buf;
            }
        }
        vec![]
    }
    let net = (port as u32).to_be() >> 16;
    // Row layouts in u32s: v4 = state, addr, port, raddr, rport, pid; v6 = addr[4], scope, port, raddr[4], rscope, rport, state, pid
    for (v6, len, port_at, pid_at) in [(false, 6, 2, 5), (true, 14, 5, 13)] {
        let t = table(v6);
        let n = t.first().copied().unwrap_or(0) as usize;
        for row in t.get(1..).unwrap_or(&[]).chunks_exact(len).take(n) {
            if row[port_at] & 0xffff == net {
                return Some(row[pid_at]);
            }
        }
    }
    None
}

pub fn process_name(pid: u32) -> String {
    if pid == 4 {
        return "System (IIS/HTTP.sys)".into();
    }
    // The process list also names services we have no rights to open.
    all_processes().into_iter().find(|p| p.0 == pid).map_or_else(|| format!("PID {pid}"), |p| p.2)
}

/// Keeps services from inheriting our output pipe; otherwise `snc start | more` would wait for them forever.
pub fn keep_stdio_private() {
    use windows_sys::Win32::System::Console::*;
    for id in [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE] {
        unsafe { SetHandleInformation(GetStdHandle(id), HANDLE_FLAG_INHERIT, 0) };
    }
}

/// Many servers read their command line in the ANSI code page and lose letters such as "Ğ".
/// Returns another path to the same place with plain letters only: the 8.3 name, or where Windows keeps none, one through a link (junction).
/// Unchanged if there is neither, on a network drive for instance.
pub fn ascii_path(p: &Path) -> PathBuf {
    if p.to_string_lossy().is_ascii() { return p.to_path_buf(); }
    short_path(p).or_else(|| links_dirs().iter().find_map(|d| through_link(d, p).ok())).unwrap_or_else(|| p.to_path_buf())
}

/// The same, but only what is there already; for those who just want to recognise such a path.
pub fn known_ascii_paths(p: &Path) -> Vec<PathBuf> {
    if p.to_string_lossy().is_ascii() { return vec![]; }
    let links = links_dirs().into_iter().filter_map(|d| { let (target, link) = link_of(&d, p).ok()?; leads_to(&link, target).then(|| link.join(p.strip_prefix(target).unwrap_or(Path::new("")))) });
    short_path(p).into_iter().chain(links).collect()
}

fn short_path(p: &Path) -> Option<PathBuf> {
    // Only existing folders have a short name, so shorten the part that exists.
    let base = p.ancestors().find(|a| a.exists())?;
    let mut buf = [0u16; 1024];
    let n = unsafe { windows_sys::Win32::Storage::FileSystem::GetShortPathNameW(wide(base).as_ptr(), buf.as_mut_ptr(), 1024) } as usize;
    if n == 0 || n >= buf.len() { return None; }
    let short = PathBuf::from(String::from_utf16_lossy(&buf[..n])).join(p.strip_prefix(base).unwrap_or(Path::new("")));
    // Windows leaves parts that have no short name as they are.
    short.to_string_lossy().is_ascii().then_some(short)
}

/// Where the links are kept: the user's own folder, or the common one when the user's name has such letters itself.
fn links_dirs() -> Vec<PathBuf> {
    ["LOCALAPPDATA", "ProgramData"].iter().filter_map(std::env::var_os).map(|d| PathBuf::from(d).join("Sunucuk").join("links"))
        .filter(|d| d.is_absolute() && d.to_string_lossy().is_ascii()).collect()
}

/// The last folder of `p` whose name has other letters, so that one link serves everything below it, and the place of that link in `dir`.
fn link_of<'a>(dir: &Path, p: &'a Path) -> Result<(&'a Path, PathBuf)> {
    let target = p.ancestors().find(|a| a.file_name().is_some_and(|n| !n.to_string_lossy().is_ascii())).filter(|a| a.is_absolute() && a.is_dir()).ok_or_else(|| anyhow::anyhow!("no folder to link to"))?;
    let name = wide(target.to_string_lossy().to_lowercase()).iter().fold(0xcbf29ce484222325u64, |h, c| (h ^ u64::from(*c)).wrapping_mul(0x100000001b3));
    Ok((target, dir.join(format!("{name:016x}"))))
}

fn leads_to(link: &Path, target: &Path) -> bool { std::fs::read_link(link).is_ok_and(|t| t.to_string_lossy().to_lowercase() == target.to_string_lossy().to_lowercase()) }

/// `p` through a link in `dir`, which is made when it is not there.
fn through_link(dir: &Path, p: &Path) -> Result<PathBuf> {
    let (target, link) = link_of(dir, p)?;
    if !leads_to(&link, target) {
        std::fs::create_dir_all(dir)?;
        // Links to folders that were moved or deleted; `remove_dir` takes the link itself, never what it leads to.
        for l in links_in(dir) { if std::fs::read_link(&l).is_ok_and(|t| !t.exists() && t.ancestors().last().is_some_and(Path::exists)) { let _ = std::fs::remove_dir(l); } }
        // Under a name of its own first: another Sunucuk process may be doing the same.
        let new = link.with_extension(format!("{}-{:?}", std::process::id(), std::thread::current().id()).replace(['(', ')'], ""));
        let made = make_junction(&new, target).and_then(|_| { if is_link(&link) { std::fs::remove_dir(&link)?; } Ok(std::fs::rename(&new, &link)?) });
        if made.is_err() { let _ = std::fs::remove_dir(&new); }
        if !leads_to(&link, target) { made?; bail!("{}", link.display()); }
    }
    Ok(link.join(p.strip_prefix(target)?))
}

fn is_link(p: &Path) -> bool { std::fs::read_link(p).is_ok() }

fn links_in(dir: &Path) -> Vec<PathBuf> { std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| is_link(p)).collect() }

/// Takes away the links that lead into `root`.
pub fn drop_links(root: &Path) { for d in links_dirs() { drop_links_in(&d, root); } }

fn drop_links_in(dir: &Path, root: &Path) {
    for l in links_in(dir) { if std::fs::read_link(&l).is_ok_and(|t| t.starts_with(root)) { let _ = std::fs::remove_dir(l); } }
    // Only when they are empty.
    let _ = std::fs::remove_dir(dir).and_then(|_| std::fs::remove_dir(dir.parent().unwrap_or(dir)));
}

/// A junction needs no administrator rights, unlike a symbolic link.
fn make_junction(link: &Path, target: &Path) -> Result<()> {
    use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
    let (real, shown) = (wide(format!(r"\??\{}", target.display())), wide(target));
    let (a, b) = ((real.len() * 2) as u16, (shown.len() * 2) as u16);
    let mut data: Vec<u8> = 0xA000_0003u32.to_le_bytes().to_vec();
    // Length of what follows, unused, then place and length of both names without their closing zero.
    for v in [8 + a + b, 0, 0, a - 2, a, b - 2] { data.extend(v.to_le_bytes()); }
    data.extend(real.iter().chain(&shown).flat_map(|c| c.to_le_bytes()));
    std::fs::create_dir(link)?;
    // FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT, then FSCTL_SET_REPARSE_POINT
    let done = std::fs::OpenOptions::new().write(true).custom_flags(0x0220_0000).open(link).and_then(|f| {
        let mut n = 0;
        let ok = unsafe { windows_sys::Win32::System::IO::DeviceIoControl(f.as_raw_handle() as _, 0x900A4, data.as_ptr() as _, data.len() as u32, null_mut(), 0, &mut n, null_mut()) };
        if ok == 0 { Err(std::io::Error::last_os_error()) } else { Ok(()) }
    });
    if done.is_err() { let _ = std::fs::remove_dir(link); }
    Ok(done?)
}

/// Text of a file that may be UTF-8, UTF-16 with a mark, or in the system's own code page as older Windows programs write it.
pub fn read_text(p: &Path) -> Option<String> {
    let b = std::fs::read(p).ok()?;
    if let Some(r) = b.strip_prefix(&[0xff, 0xfe]) { return Some(String::from_utf16_lossy(&r.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect::<Vec<_>>())); }
    let b = match String::from_utf8(b) { Ok(s) => return Some(s.trim_start_matches('\u{feff}').into()), Err(e) => e.into_bytes() };
    use windows_sys::Win32::Globalization::{CP_ACP, MultiByteToWideChar};
    let mut w = vec![0u16; b.len()];
    let n = unsafe { MultiByteToWideChar(CP_ACP, 0, b.as_ptr(), b.len() as i32, w.as_mut_ptr(), w.len() as i32) };
    Some(String::from_utf16_lossy(&w[..n.max(0) as usize]))
}

/// Roots of the hard disks, "C:\". Network drives could keep a caller waiting.
pub fn fixed_drives() -> Vec<PathBuf> {
    ('A'..='Z').map(|c| format!("{c}:\\")).filter(|d| unsafe { windows_sys::Win32::Storage::FileSystem::GetDriveTypeW(wide(d).as_ptr()) } == 3).map(PathBuf::from).collect()
}

/// Programs in a job end with it, also when this program is killed.
pub struct Job(Handle);
unsafe impl Send for Job {}

impl Job {
    pub fn new() -> Result<Self> {
        use windows_sys::Win32::System::JobObjects::*;
        let h = unsafe { CreateJobObjectW(null(), null()) };
        if h.is_null() { bail!("CreateJobObject: {}", std::io::Error::last_os_error()); }
        let job = Self(Handle(h));
        let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { std::mem::zeroed() };
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        if unsafe { SetInformationJobObject(h, JobObjectExtendedLimitInformation, (&raw const info).cast(), size_of_val(&info) as u32) } == 0 { bail!("SetInformationJobObject: {}", std::io::Error::last_os_error()); }
        Ok(job)
    }

    pub fn add(&self, child: &std::process::Child) -> Result<()> {
        use std::os::windows::io::AsRawHandle;
        if unsafe { windows_sys::Win32::System::JobObjects::AssignProcessToJobObject(self.0.0, child.as_raw_handle()) } == 0 {
            // One that has already ended needs no job.
            if process_identity(child.id()).is_some() { bail!("AssignProcessToJobObject: {}", std::io::Error::last_os_error()); }
        }
        Ok(())
    }

    pub fn end(&self) { unsafe { windows_sys::Win32::System::JobObjects::TerminateJobObject(self.0.0, 1) }; }
}

/// Free and total bytes of the drive a folder is on.
pub fn disk(p: &Path) -> Option<(u64, u64)> {
    let (mut free, mut total) = (0, 0);
    (unsafe { windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW(wide(p).as_ptr(), &mut free, &mut total, null_mut()) } != 0).then_some((free, total))
}

/// Open a file, folder or URL with its default program.
pub fn shell_open(target: impl AsRef<OsStr>) {
    let (verb, target) = (wide("open"), wide(target));
    unsafe { ShellExecuteW(null_mut(), verb.as_ptr(), target.as_ptr(), null(), null(), SW_SHOWNORMAL) };
}

/// Runs `exe` elevated (one UAC prompt) and waits for its exit code.
pub fn run_elevated(exe: &Path, args: &str) -> Result<u32> {
    let (verb, file, args) = (wide("runas"), wide(exe), wide(args));
    let mut info: SHELLEXECUTEINFOW = unsafe { std::mem::zeroed() };
    info.cbSize = size_of::<SHELLEXECUTEINFOW>() as u32;
    info.fMask = SEE_MASK_NOCLOSEPROCESS;
    info.lpVerb = verb.as_ptr();
    info.lpFile = file.as_ptr();
    info.lpParameters = args.as_ptr();
    info.nShow = SW_HIDE;
    if unsafe { ShellExecuteExW(&mut info) } == 0 {
        bail!("{}", crate::i18n::t("Yönetici izni verilmedi", "Administrator permission was not granted"));
    }
    let h = Handle(info.hProcess);
    let mut code = 1;
    unsafe {
        WaitForSingleObject(h.0, 60_000);
        GetExitCodeProcess(h.0, &mut code);
    }
    Ok(code)
}

/// Tell running programs that the user's PATH changed.
pub fn broadcast_environment() {
    let s = wide("Environment");
    unsafe {
        SendMessageTimeoutW(HWND_BROADCAST, WM_SETTINGCHANGE, 0, s.as_ptr() as isize, SMTO_ABORTIFHUNG, 2000, null_mut())
    };
}

/// True when this is the first instance for `key`. The mutex lives until the process ends.
pub fn single_instance(key: &str) -> bool {
    let h = unsafe { CreateMutexW(null(), 0, wide(key).as_ptr()) };
    h.is_null() || unsafe { GetLastError() } != ERROR_ALREADY_EXISTS
}

/// The class is winit's: a folder window in Explorer can have the same title as our own window.
pub fn show_window_titled(title: &str) -> bool {
    let h = unsafe { FindWindowW(wide("Window Class").as_ptr(), wide(title).as_ptr()) };
    if h.is_null() {
        return false;
    }
    unsafe {
        ShowWindow(h, SW_SHOW);
        if IsIconic(h) != 0 {
            ShowWindow(h, SW_RESTORE);
        }
        SetForegroundWindow(h);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn meter_sees_work_and_memory_of_a_process() {
        let me = std::collections::HashMap::from([("me".to_string(), std::process::id())]);
        let mut m = Meter::default();
        assert_eq!(m.read(&me)["me"].cpu, 0.0);
        let from = std::time::Instant::now();
        let mut x = 1u64;
        while from.elapsed().as_millis() < 300 { x = std::hint::black_box(x.wrapping_mul(31)); }
        let u = m.read(&me)["me"];
        assert!(u.cpu > 0.0 && u.cpu <= 100.0 && u.mem > 1 << 20, "{u:?}");
        assert!(m.read(&Default::default()).is_empty());
        let a = m.machine();
        assert!(a.mem_used > 0 && a.mem_used < a.mem_total);
    }

    #[test]
    fn finds_who_listens_on_a_port() {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        assert_eq!(port_owner(port), Some(std::process::id()));
        drop(l);
        assert_eq!(port_owner(port), None);
    }

    #[test]
    fn a_job_takes_its_programs_along() {
        let mut c = std::process::Command::new("ping").args(["-n", "30", "127.0.0.1"]).stdout(std::process::Stdio::null()).spawn().unwrap();
        let job = Job::new().unwrap();
        job.add(&c).unwrap();
        assert!(process_identity(c.id()).is_some());
        drop(job);
        assert!(wait_exit(c.id(), 5000));
        c.wait().unwrap();
    }

    #[test]
    fn reads_text_in_any_encoding() {
        let f = std::env::temp_dir().join(format!("sunucuk-text-{}", std::process::id()));
        for b in ["Çiçek".as_bytes().to_vec(), [b"\xef\xbb\xbf", "Çiçek".as_bytes()].concat(), [0xff, 0xfe].into_iter().chain("Çiçek".encode_utf16().flat_map(u16::to_le_bytes)).collect()] {
            std::fs::write(&f, b).unwrap();
            assert_eq!(read_text(&f).as_deref(), Some("Çiçek"));
        }
        // What the code page makes of it depends on the computer, but the rest of the file stays readable.
        std::fs::write(&f, b"DataDir=C:\\\xc7\r\nPort=80").unwrap();
        assert!(read_text(&f).unwrap().ends_with("Port=80"));
        std::fs::remove_file(&f).unwrap();
        assert_eq!(read_text(&f), None);
    }

    #[test]
    fn identifies_and_kills_only_a_live_process() {
        let mut c = std::process::Command::new("ping").args(["-n", "30", "127.0.0.1"])
            .stdout(std::process::Stdio::null()).spawn().unwrap();
        let (exe, born) = process_identity(c.id()).unwrap();
        assert!(exe.to_string_lossy().to_lowercase().ends_with("ping.exe") && born > 0);
        kill_tree(c.id());
        c.wait().unwrap();
        assert_eq!(process_identity(c.id()), None);
    }

    #[test]
    fn plain_path_through_a_link() {
        let top = std::env::temp_dir().join(format!("sunucuk-links-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&top);
        let (links, home, gone) = (top.join("links"), top.join("Çalışma Ğ Проба"), top.join("eski ş"));
        std::fs::create_dir_all(home.join("data")).unwrap();
        std::fs::create_dir_all(&gone).unwrap();
        std::fs::write(home.join("data").join("a.txt"), "x").unwrap();
        let old = through_link(&links, &gone).unwrap();
        std::fs::remove_dir(&gone).unwrap();
        // One link serves the folder and what is not there yet; the link of a folder that is gone goes too.
        let data = through_link(&links, &home.join("data")).unwrap();
        assert!(data.starts_with(&links) && data.ends_with("data"), "{}", data.display());
        assert_eq!(std::fs::read_to_string(data.join("a.txt")).unwrap(), "x");
        assert_eq!(through_link(&links, &home.join("tmp").join("new")).unwrap(), data.with_file_name("tmp").join("new"));
        assert_eq!((links_in(&links).len(), is_link(&old)), (1, false));
        // A link that leads elsewhere is put right.
        let link = data.parent().unwrap().to_path_buf();
        std::fs::remove_dir(&link).unwrap();
        make_junction(&link, &top).unwrap();
        assert_eq!(std::fs::read_to_string(through_link(&links, &home.join("data")).unwrap().join("a.txt")).unwrap(), "x");
        drop_links_in(&links, &top.join("other"));
        assert!(is_link(&link));
        drop_links_in(&links, &home);
        assert!(!links.exists() && home.join("data").join("a.txt").is_file());
        std::fs::remove_dir_all(&top).unwrap();
    }
}
