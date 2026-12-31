//! Windows shell integration: messages between instances, the global shortcut, the taskbar's Jump List and badge, and popup placement.
use crate::win::wide;
use anyhow::{Context, Result, bail};
use std::{io::{Read, Write}, os::windows::io::{AsRawHandle, FromRawHandle}, path::Path, ptr::{null, null_mut}, sync::mpsc::channel, time::Duration};
use windows_sys::Win32::{
    Foundation::*, Graphics::{Dwm::DwmSetWindowAttribute, Gdi::*}, Storage::FileSystem::{FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_INBOUND},
    System::{Pipes::*, Threading::GetCurrentThreadId}, UI::{HiDpi::GetDpiForMonitor, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};

// ---- One instance -----------------------------------------------------------------------------

/// Commands are short ids like `site:blog`; anything longer is not one.
const MAX_COMMAND: u64 = 512;

fn pipe_name(root: &Path) -> String {
    use sha2::Digest;
    let who = format!("{}|{}", root.to_string_lossy().to_lowercase(), std::env::var("USERNAME").unwrap_or_default());
    let hash: String = sha2::Sha256::digest(who.as_bytes())[..12].iter().map(|b| format!("{b:02x}")).collect();
    format!(r"\\.\pipe\Sunucuk-{hash}")
}

/// Hands every command another instance sends to `on`. Windows' default rights let only this user (and administrators) write to the pipe.
pub fn listen(root: &Path, on: impl Fn(String) + Send + 'static) {
    let name = wide(pipe_name(root));
    std::thread::spawn(move || loop {
        let h = unsafe { CreateNamedPipeW(name.as_ptr(), PIPE_ACCESS_INBOUND | FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_TYPE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS, 1, 0, 1024, 0, null()) };
        if h == INVALID_HANDLE_VALUE { std::thread::sleep(Duration::from_secs(2)); continue; }
        let pipe = unsafe { std::fs::File::from_raw_handle(h) };
        if unsafe { ConnectNamedPipe(h, null_mut()) } == 0 && unsafe { GetLastError() } != ERROR_PIPE_CONNECTED { continue; }
        let mut s = String::new();
        if pipe.take(MAX_COMMAND).read_to_string(&mut s).is_ok() && !s.is_empty() { on(s); }
    });
}

/// Passes a command to the running instance, together with the right to come to the front.
pub fn send(root: &Path, command: &str) -> Result<()> {
    let name = pipe_name(root);
    for _ in 0..20 {
        if let Ok(mut f) = std::fs::OpenOptions::new().write(true).open(&name) {
            let mut pid = 0;
            unsafe { if GetNamedPipeServerProcessId(f.as_raw_handle(), &mut pid) != 0 { AllowSetForegroundWindow(pid); } }
            return f.write_all(command.as_bytes()).map_err(Into::into);
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    bail!("the running instance does not answer")
}

// ---- Global shortcut --------------------------------------------------------------------------

/// "ctrl+alt+space" → modifiers and virtual key. Needs Ctrl, Alt or Win, so plain typing can never be taken over.
pub fn parse_hotkey(s: &str) -> Option<(u32, u32)> {
    let (mut mods, mut key) = (0, None);
    for p in s.to_ascii_lowercase().split('+').map(str::trim) {
        match p {
            "ctrl" => mods |= MOD_CONTROL,
            "alt" => mods |= MOD_ALT,
            "shift" => mods |= MOD_SHIFT,
            "win" => mods |= MOD_WIN,
            _ if key.is_some() => return None,
            "space" => key = Some(0x20),
            _ => key = Some(match p.as_bytes() {
                [c] if c.is_ascii_alphanumeric() => c.to_ascii_uppercase() as u32,
                // F12 belongs to the debugger.
                [b'f', n @ ..] => std::str::from_utf8(n).ok()?.parse::<u32>().ok().filter(|n| (1..=11).contains(n))? + 0x6f,
                _ => return None,
            }),
        }
    }
    (mods & (MOD_CONTROL | MOD_ALT | MOD_WIN) != 0).then_some((mods, key?))
}

/// "ctrl+alt+space" → "Ctrl+Alt+Space"
pub fn hotkey_label(s: &str) -> String {
    s.split('+').map(|p| { let mut c = p.trim().chars(); c.next().map(|f| f.to_ascii_uppercase().to_string() + c.as_str()).unwrap_or_default() }).collect::<Vec<_>>().join("+")
}

/// A registered shortcut; dropping it gives the keys back.
pub struct Hotkey { thread: u32, join: Option<std::thread::JoinHandle<()>> }

impl Hotkey {
    /// Fails when another program already holds the keys.
    pub fn register(keys: &str, on: impl Fn() + Send + 'static) -> Result<Self> {
        let (mods, vk) = parse_hotkey(keys).context("not a valid shortcut")?;
        let (tx, rx) = channel();
        let join = std::thread::spawn(move || unsafe {
            let mut m: MSG = std::mem::zeroed();
            // Creates the message queue, so a WM_QUIT sent right after registering is not lost.
            PeekMessageW(&mut m, null_mut(), 0, 0, PM_NOREMOVE);
            let ok = RegisterHotKey(null_mut(), 1, mods | MOD_NOREPEAT, vk) != 0;
            let _ = tx.send((ok, GetCurrentThreadId()));
            if !ok { return; }
            while GetMessageW(&mut m, null_mut(), 0, 0) > 0 { if m.message == WM_HOTKEY { on(); } }
            UnregisterHotKey(null_mut(), 1);
        });
        let (ok, thread) = rx.recv()?;
        if !ok { bail!("{}", crate::i18n::t("Bu kısayolu başka bir program kullanıyor", "Another program is using this shortcut")); }
        Ok(Self { thread, join: Some(join) })
    }
}

impl Drop for Hotkey {
    fn drop(&mut self) {
        unsafe { PostThreadMessageW(self.thread, WM_QUIT, 0, 0) };
        if let Some(j) = self.join.take() { let _ = j.join(); }
    }
}

// ---- Popup windows ----------------------------------------------------------------------------

/// This process's top-level window with that title. Another copy of Sunucuk may show the same titles.
pub fn own_window(title: &str) -> HWND {
    struct Find { title: Vec<u16>, found: HWND }
    unsafe extern "system" fn each(h: HWND, p: LPARAM) -> i32 {
        let f = unsafe { &mut *(p as *mut Find) };
        let (mut pid, mut buf) = (0, [0u16; 128]);
        unsafe { GetWindowThreadProcessId(h, &mut pid) };
        // Not GetWindowTextW: that sends a message and would wait forever for a window whose thread is busy.
        let n = unsafe { InternalGetWindowText(h, buf.as_mut_ptr(), buf.len() as i32) }.max(0) as usize;
        if pid == std::process::id() && buf[..n] == f.title[..f.title.len() - 1] { f.found = h; return 0; }
        1
    }
    let mut f = Find { title: wide(title), found: null_mut() };
    unsafe { EnumWindows(Some(each), &raw mut f as LPARAM) };
    f.found
}

/// Brings one of our windows to the front, restoring it if minimised.
pub fn focus(title: &str) -> bool {
    let h = own_window(title);
    if h.is_null() { return false; }
    unsafe {
        ShowWindow(h, if IsIconic(h) != 0 { SW_RESTORE } else { SW_SHOW });
        SetForegroundWindow(h) != 0
    }
}

pub struct Area { pub left: i32, pub top: i32, pub right: i32, pub bottom: i32, pub scale: f32 }

/// Usable part of the monitor around a point (the mouse without one), in pixels.
pub fn work_area(at: Option<(i32, i32)>) -> Area {
    unsafe {
        let mut p = POINT { x: 0, y: 0 };
        match at { Some((x, y)) => p = POINT { x, y }, None => { GetCursorPos(&mut p); } }
        let m = MonitorFromPoint(p, MONITOR_DEFAULTTONEAREST);
        let mut i: MONITORINFO = std::mem::zeroed();
        i.cbSize = size_of::<MONITORINFO>() as u32;
        GetMonitorInfoW(m, &mut i);
        let (mut dx, mut dy) = (96, 96);
        GetDpiForMonitor(m, 0, &mut dx, &mut dy);
        Area { left: i.rcWork.left, top: i.rcWork.top, right: i.rcWork.right, bottom: i.rcWork.bottom, scale: dx as f32 / 96.0 }
    }
}

/// Puts a popup at an exact pixel position, rounds its corners (Windows 11) and gives it the keyboard.
pub fn place_popup(title: &str, x: i32, y: i32) -> bool {
    let h = own_window(title);
    if h.is_null() { return false; }
    unsafe {
        SetWindowPos(h, null_mut(), x, y, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
        let round: u32 = 2; // DWMWCP_ROUND for DWMWA_WINDOW_CORNER_PREFERENCE
        DwmSetWindowAttribute(h, 33, (&raw const round).cast(), 4);
        SetForegroundWindow(h) != 0
    }
}

// ---- Notifications ----------------------------------------------------------------------------

/// Shows a Windows notification from our tray icon. `tray` is its window. The library numbers its icons from a counter
/// it also uses for other things and does not tell the number, so try the first few; Windows refuses the wrong ones.
pub fn notify(tray: HWND, title: &str, text: &str) -> bool {
    use windows_sys::Win32::UI::Shell::*;
    let mut n: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
    (n.cbSize, n.hWnd, n.uID, n.uFlags, n.dwInfoFlags) = (size_of::<NOTIFYICONDATAW>() as u32, tray, 0, NIF_INFO, NIIF_INFO | NIIF_RESPECT_QUIET_TIME);
    let put = |to: &mut [u16], s: &str| { let last = to.len() - 1; for (d, c) in to[..last].iter_mut().zip(s.encode_utf16()) { *d = c; } };
    put(&mut n.szInfoTitle, title);
    put(&mut n.szInfo, text);
    (1..=8).any(|id| { n.uID = id; unsafe { Shell_NotifyIconW(NIM_MODIFY, &n) != 0 } })
}

/// Runs `on` when a notification is clicked. The tray library does not report that, so this listens on its window; call it on the window's thread.
pub fn on_notification_click(tray: HWND, on: Box<dyn Fn()>) {
    use windows_sys::Win32::UI::Shell::{DefSubclassProc, NIN_BALLOONUSERCLICK, SetWindowSubclass};
    /// tray-icon's callback message.
    const TRAY_MESSAGE: u32 = 6002;
    unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM, _: usize, data: usize) -> LRESULT {
        if m == TRAY_MESSAGE && l as u32 == NIN_BALLOONUSERCLICK { unsafe { (*(data as *const Box<dyn Fn()>))() }; }
        unsafe { DefSubclassProc(h, m, w, l) }
    }
    // Lives as long as the program, like the tray icon.
    unsafe { SetWindowSubclass(tray, Some(proc), 1, Box::into_raw(Box::new(on)) as usize) };
}

// ---- Taskbar ----------------------------------------------------------------------------------

/// Runs shell COM calls on a thread of their own, away from the UI.
fn with_com(work: impl FnOnce() -> windows::core::Result<()> + Send + 'static) -> std::thread::JoinHandle<Result<()>> {
    use windows::Win32::System::Com::*;
    std::thread::spawn(move || unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        let r = work();
        CoUninitialize();
        #[cfg(debug_assertions)]
        if let Err(e) = &r { eprintln!("shell: {e}"); }
        r.map_err(Into::into)
    })
}

/// Coloured dot on our taskbar button; `None` removes it.
pub fn taskbar_badge(title: &str, color: Option<[u8; 3]>, text: &str) {
    use windows::{Win32::{Foundation::HWND, System::Com::*, UI::{Shell::*, WindowsAndMessaging as wm}}, core::PCWSTR};
    let (h, text) = (own_window(title) as isize, wide(text));
    if h == 0 { return; }
    with_com(move || unsafe {
        let bar: ITaskbarList3 = CoCreateInstance(&TaskbarList, None, CLSCTX_INPROC_SERVER)?;
        bar.HrInit()?;
        let icon = match color {
            Some([r, g, b]) => {
                let (mut px, mut mask) = (vec![0u8; 16 * 16 * 4], vec![0u8; 16 * 2]);
                for (i, p) in px.chunks_mut(4).enumerate() {
                    let d = ((i % 16) as f32 - 7.5).hypot((i / 16) as f32 - 7.5);
                    let (fill, ring) = ((5.5 - d).clamp(0.0, 1.0), (7.5 - d).clamp(0.0, 1.0));
                    let mix = |c: u8| (c as f32 * fill + 20.0 * (1.0 - fill)) as u8;
                    p.copy_from_slice(&[mix(b), mix(g), mix(r), (ring * 255.0) as u8]);
                }
                mask.fill(0);
                Some(wm::CreateIcon(None, 16, 16, 1, 32, mask.as_ptr(), px.as_ptr())?)
            }
            None => None,
        };
        let r = bar.SetOverlayIcon(HWND(h as *mut _), icon.unwrap_or_default(), PCWSTR(text.as_ptr()));
        if let Some(i) = icon { let _ = wm::DestroyIcon(i); }
        r
    });
}

#[derive(Clone, Debug, PartialEq)]
pub enum Jump {
    /// Title and command id.
    Task(String, String),
    Separator,
}

/// Replaces the menu Windows shows when the taskbar button is right-clicked. `category` holds the projects.
pub fn jump_list(category: String, projects: Vec<(String, String)>, tasks: Vec<Jump>) -> std::thread::JoinHandle<Result<()>> {
    use windows::{Win32::{Foundation::PROPERTYKEY, Storage::EnhancedStorage::*, System::{Com::{StructuredStorage::*, *}, Variant::VT_LPWSTR}, UI::Shell::{*, Common::*, PropertiesSystem::*}}, core::{HSTRING, Interface, PWSTR}};
    let exe = std::env::current_exe().unwrap_or_default();
    with_com(move || unsafe {
        let mut tasks = tasks;
        let exe = HSTRING::from(exe.as_os_str());
        let set = |l: &IShellLinkW, key: &PROPERTYKEY, v: PROPVARIANT| -> windows::core::Result<()> {
            let s: IPropertyStore = l.cast()?;
            s.SetValue(key, &v)?;
            s.Commit()
        };
        let link = |title: &str, command: &str, icon: (&HSTRING, i32)| -> windows::core::Result<IShellLinkW> {
            let l: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
            l.SetPath(&exe)?;
            l.SetArguments(&HSTRING::from(format!("--do \"{command}\"")))?;
            l.SetIconLocation(icon.0, icon.1)?;
            let mut v = PROPVARIANT::default();
            let text: PWSTR = SHStrDupW(&HSTRING::from(title))?;
            (*v.Anonymous.Anonymous).vt = VT_LPWSTR;
            (*v.Anonymous.Anonymous).Anonymous.pwszVal = text;
            set(&l, &PKEY_Title, v)?;
            Ok(l)
        };
        let list: ICustomDestinationList = CoCreateInstance(&DestinationList, None, CLSCTX_INPROC_SERVER)?;
        let mut slots = 0;
        let removed: IObjectArray = list.BeginList(&mut slots)?;
        // Windows rejects a category that brings back something the user just removed from it.
        let mut gone = vec![];
        for i in 0..removed.GetCount()? {
            let mut args = [0u16; 600];
            if let Ok(l) = removed.GetAt::<IShellLinkW>(i) && l.GetArguments(&mut args).is_ok() { gone.push(String::from_utf16_lossy(&args).trim_end_matches('\0').to_string()); }
        }
        let folder = HSTRING::from(r"%SystemRoot%\System32\imageres.dll");
        let items: IObjectCollection = CoCreateInstance(&EnumerableObjectCollection, None, CLSCTX_INPROC_SERVER)?;
        let mut n = 0;
        for (title, command) in projects.iter().filter(|p| !gone.contains(&format!("--do \"{}\"", p.1))) {
            if n == slots.max(4) { break; }
            items.AddObject(&link(title, command, (&folder, 3))?)?;
            n += 1;
        }
        // Windows refuses categories when the user has switched off recent items. Tasks are always allowed, so the projects go there.
        if n > 0 && list.AppendCategory(&HSTRING::from(category), &items.cast::<IObjectArray>()?).is_err() {
            if !tasks.is_empty() { tasks.insert(0, Jump::Separator); }
            tasks.splice(0..0, projects.iter().take(6).map(|(t, c)| Jump::Task(t.clone(), c.clone())));
        }
        if !tasks.is_empty() {
            let items: IObjectCollection = CoCreateInstance(&EnumerableObjectCollection, None, CLSCTX_INPROC_SERVER)?;
            for t in &tasks {
                match t {
                    Jump::Task(title, command) => items.AddObject(&link(title, command, (&exe, 0))?)?,
                    Jump::Separator => {
                        let l: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
                        set(&l, &PKEY_AppUserModel_IsDestListSeparator, PROPVARIANT::from(true))?;
                        items.AddObject(&l)?;
                    }
                }
            }
            list.AddUserTasks(&items.cast::<IObjectArray>()?)?;
        }
        list.CommitList()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortcuts_need_a_modifier_and_one_key() {
        assert_eq!(parse_hotkey("ctrl+alt+space"), Some((MOD_CONTROL | MOD_ALT, 0x20)));
        assert_eq!(parse_hotkey("Win+Shift+K"), Some((MOD_WIN | MOD_SHIFT, 0x4b)));
        assert_eq!(parse_hotkey("ctrl+f5"), Some((MOD_CONTROL, 0x74)));
        for bad in ["", "space", "shift+a", "ctrl", "ctrl+a+b", "ctrl+f12", "alt+ş"] { assert_eq!(parse_hotkey(bad), None, "{bad}"); }
        assert_eq!(hotkey_label("ctrl+alt+space"), "Ctrl+Alt+Space");
    }

    #[test]
    fn a_shortcut_is_exclusive_and_given_back() {
        let keys = "ctrl+alt+shift+win+f9";
        let a = Hotkey::register(keys, || ()).unwrap();
        assert!(Hotkey::register(keys, || ()).is_err());
        drop(a);
        assert!(Hotkey::register(keys, || ()).is_ok());
    }

    #[test]
    fn commands_reach_the_running_instance_in_order() {
        let root = std::env::temp_dir().join(format!("sunucuk-pipe-{}", std::process::id()));
        let (tx, rx) = channel();
        listen(&root, move |c| { let _ = tx.send(c); });
        for c in ["site:çiçek dükkanı", "start"] { send(&root, c).unwrap(); }
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)).unwrap(), "site:çiçek dükkanı");
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)).unwrap(), "start");
    }
}
