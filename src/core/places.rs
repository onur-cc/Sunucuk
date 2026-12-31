//! Where Windows keeps things of this user: registry, Start menu, desktop, trusted certificates, Recycle Bin.
//! Debug builds take all of it from the folder in SUNUCUK_TEST_PLACES, so that tests never touch the real ones. Release builds do not know the variable.
use anyhow::{Context, Result};
use std::{io, path::{Path, PathBuf}};
use winreg::{RegKey, enums::*};

#[cfg(debug_assertions)]
pub fn test() -> Option<PathBuf> {
    // Unit tests have a folder of their own, whether the variable is set or not.
    let dir = if cfg!(test) { std::env::temp_dir().join("sunucuk-unit-tests") } else { std::env::var_os("SUNUCUK_TEST_PLACES")?.into() };
    std::fs::create_dir_all(&dir).ok()?;
    Some(dir)
}
#[cfg(not(debug_assertions))]
pub fn test() -> Option<PathBuf> { None }

/// HKEY_CURRENT_USER, or a hive file in tests.
pub fn registry() -> io::Result<RegKey> {
    match test() {
        Some(d) => {
            let k = RegKey::load_app_key(d.join("user.dat"), false)?;
            k.create_subkey("Environment")?;
            Ok(k)
        }
        None => Ok(RegKey::predef(HKEY_CURRENT_USER)),
    }
}

fn known(id: &windows_sys::core::GUID, test_name: &str) -> Result<PathBuf> {
    if let Some(d) = test() {
        let d = d.join(test_name);
        std::fs::create_dir_all(&d)?;
        return Ok(d);
    }
    use windows_sys::Win32::{System::Com::CoTaskMemFree, UI::Shell::SHGetKnownFolderPath};
    use std::os::windows::ffi::OsStringExt;
    let mut p = std::ptr::null_mut();
    unsafe {
        let r = SHGetKnownFolderPath(id, 0, std::ptr::null_mut(), &mut p);
        let s = (r == 0 && !p.is_null()).then(|| { let n = (0..).take_while(|i| *p.add(*i) != 0).count(); std::ffi::OsString::from_wide(std::slice::from_raw_parts(p, n)) });
        CoTaskMemFree(p.cast());
        s.map(PathBuf::from).context("Windows does not tell the folder")
    }
}

/// The Start menu's list of programs.
pub fn programs() -> Result<PathBuf> { known(&windows_sys::Win32::UI::Shell::FOLDERID_Programs, "Programs") }
pub fn desktop() -> Result<PathBuf> { known(&windows_sys::Win32::UI::Shell::FOLDERID_Desktop, "Desktop") }

/// Moves a file or folder to the Recycle Bin. What does not fit there Windows asks about itself.
pub fn recycle(p: &Path) -> Result<()> {
    if let Some(d) = test() {
        let bin = d.join("RecycleBin");
        std::fs::create_dir_all(&bin)?;
        let n = std::fs::read_dir(&bin)?.count();
        return Ok(std::fs::rename(p, bin.join(format!("{n} {}", p.file_name().context("no name")?.to_string_lossy())))?);
    }
    use windows_sys::Win32::UI::Shell::*;
    let mut from = crate::win::wide(p);
    from.push(0);
    let mut op: SHFILEOPSTRUCTW = unsafe { std::mem::zeroed() };
    (op.wFunc, op.pFrom, op.fFlags) = (FO_DELETE, from.as_ptr(), (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_WANTNUKEWARNING) as u16);
    let r = unsafe { SHFileOperationW(&mut op) };
    anyhow::ensure!(r == 0 && op.fAnyOperationsAborted == 0 && !p.exists(), "{}: {}", p.display(), crate::i18n::t("Geri Dönüşüm Kutusu'na taşınamadı", "could not be moved to the Recycle Bin"));
    Ok(())
}

/// Shortcut to a program.
pub fn write_link(at: &Path, exe: &Path, about: &str) -> Result<()> {
    use windows::{Win32::{System::Com::*, UI::Shell::*}, core::{HSTRING, Interface}};
    let (at, exe, about) = (at.to_path_buf(), exe.to_path_buf(), about.to_string());
    com(move || unsafe {
        let l: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        l.SetPath(&HSTRING::from(exe.as_os_str()))?;
        l.SetWorkingDirectory(&HSTRING::from(exe.parent().unwrap_or(&exe).as_os_str()))?;
        l.SetIconLocation(&HSTRING::from(exe.as_os_str()), 0)?;
        l.SetDescription(&HSTRING::from(about))?;
        l.cast::<IPersistFile>()?.Save(&HSTRING::from(at.as_os_str()), true)
    })
}

/// What a shortcut points to.
pub fn read_link(at: &Path) -> Option<PathBuf> {
    use windows::{Win32::{System::Com::*, UI::Shell::*}, core::{HSTRING, Interface}};
    if !at.is_file() { return None; }
    let at = at.to_path_buf();
    com(move || unsafe {
        let l: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        l.cast::<IPersistFile>()?.Load(&HSTRING::from(at.as_os_str()), STGM_READ)?;
        let mut b = [0u16; 1024];
        l.GetPath(&mut b, std::ptr::null_mut(), SLGP_RAWPATH.0 as u32)?;
        let n = b.iter().position(|c| *c == 0).unwrap_or(b.len());
        Ok(PathBuf::from(String::from_utf16_lossy(&b[..n])))
    }).ok().filter(|p| !p.as_os_str().is_empty())
}

/// COM wants a thread of its own that nobody has set up differently.
fn com<T: Send + 'static>(work: impl FnOnce() -> windows::core::Result<T> + Send + 'static) -> Result<T> {
    use windows::Win32::System::Com::*;
    std::thread::spawn(move || unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        let r = work();
        CoUninitialize();
        r.map_err(Into::into)
    }).join().unwrap_or_else(|_| Err(anyhow::anyhow!("COM")))
}
