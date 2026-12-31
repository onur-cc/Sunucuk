//! Microsoft's Visual C++ runtime. PHP, Apache and MySQL do not start without it and Windows does not bring it along.
use crate::{app::App, i18n::t, services::Spec, win};
use std::{collections::HashMap, fs::File, io::{Read, Seek, SeekFrom}, path::{Path, PathBuf}, sync::Mutex, time::SystemTime};

/// Microsoft's page with the newest one. The short links end in a year and are too old for later packages.
pub const PAGE: &str = "https://learn.microsoft.com/cpp/windows/latest-supported-vc-redist";

#[derive(Clone, Debug, PartialEq)]
pub enum Lack { Missing(Vec<String>), Old { have: String, need: String } }

/// What a program file says about itself.
#[derive(Clone, Debug, Default, PartialEq)]
struct Image { x64: bool, linker: (u8, u8), imports: Vec<String> }

fn read_image(p: &Path) -> Option<Image> {
    let mut f = File::open(p).ok()?;
    let mut at = |pos: u64, len: usize| { let mut b = vec![]; f.seek(SeekFrom::Start(pos)).ok()?; f.by_ref().take(len as u64).read_to_end(&mut b).ok()?; Some(b) };
    let u16_at = |b: &[u8], i: usize| Some(u16::from_le_bytes(b.get(i..i + 2)?.try_into().ok()?));
    let u32_at = |b: &[u8], i: usize| Some(u32::from_le_bytes(b.get(i..i + 4)?.try_into().ok()?));
    let dos = at(0, 64)?;
    if !dos.starts_with(b"MZ") { return None; }
    let head = at(u32_at(&dos, 60)? as u64, 24 + 240 + 96 * 40)?;
    if !head.starts_with(b"PE\0\0") { return None; }
    let mut image = Image { x64: u16_at(&head, 4)? == 0x8664, linker: (*head.get(26)?, *head.get(27)?), imports: vec![] };
    if !image.x64 { return Some(image); }
    let first = 24 + u16_at(&head, 20)? as usize;
    let sections: Vec<(u32, u32, u32)> = (0..u16_at(&head, 6)?.min(96) as usize).filter_map(|i| { let s = first + i * 40; Some((u32_at(&head, s + 12)?, u32_at(&head, s + 16)?, u32_at(&head, s + 20)?)) }).collect();
    let place = |rva: u32| sections.iter().find(|s| rva >= s.0 && rva - s.0 < s.1).map(|s| (rva - s.0) as u64 + s.2 as u64);
    // The second data directory: one entry of 20 bytes for each DLL, the last one empty.
    let Some(table) = place(u32_at(&head, 24 + 120)?) else { return Some(image) };
    for i in 0..256 {
        let e = at(table + i * 20, 20)?;
        let name = u32_at(&e, 12)?;
        if name == 0 { break; }
        let b = at(place(name)?, 128)?;
        image.imports.push(String::from_utf8_lossy(b.split(|c| *c == 0).next()?).to_lowercase());
    }
    Some(image)
}

fn image(p: &Path) -> Option<Image> {
    static SEEN: Mutex<Option<HashMap<PathBuf, (SystemTime, Option<Image>)>>> = Mutex::new(None);
    let time = p.metadata().ok()?.modified().ok()?;
    let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    let map = seen.get_or_insert_default();
    if let Some((_, i)) = map.get(p).filter(|x| x.0 == time) { return i.clone(); }
    let i = read_image(p);
    map.insert(p.into(), (time, i.clone()));
    i
}

/// Where Windows keeps it. Tests of a debug build look into another folder.
fn system() -> (PathBuf, bool) {
    #[cfg(debug_assertions)]
    if let Some(d) = std::env::var_os("SUNUCUK_SYSTEM32") { return (d.into(), true); }
    (PathBuf::from(std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into())).join("System32"), false)
}

fn is_runtime(dll: &str) -> bool { ["vcruntime140", "msvcp140"].iter().any(|n| dll.starts_with(n)) }

fn lack_in(exe: &Path, system: &Path, path: &[PathBuf]) -> Option<Lack> {
    let dir = exe.parent()?;
    let main = image(exe).filter(|i| i.x64)?;
    let mut wanted: Vec<String> = main.imports.clone();
    // Its own libraries lie beside it and want the runtime as well.
    for d in &main.imports { if !is_runtime(d) && let Some(i) = image(&dir.join(d)) { wanted.extend(i.imports); } }
    wanted.retain(|d| is_runtime(d));
    wanted.sort();
    wanted.dedup();
    let find = |d: &str| std::iter::once(dir).chain([system]).chain(path.iter().map(|p| &**p)).map(|p| p.join(d)).find(|p| p.is_file());
    let missing: Vec<String> = wanted.iter().filter(|d| find(d).is_none()).cloned().collect();
    if !missing.is_empty() { return Some(Lack::Missing(missing)); }
    // PHP refuses a runtime older than its compiler, by the tens of the version: 14.3x is too old for 14.44. Others do not check.
    let name = exe.file_name()?.to_string_lossy().to_lowercase();
    if !name.starts_with("php") || !wanted.iter().any(|d| d == "vcruntime140.dll") { return None; }
    let (need, have) = (main.linker, image(&find("vcruntime140.dll")?)?.linker);
    (need.0 == 14 && have.0 == 14 && have.1 / 10 < need.1 / 10).then(|| Lack::Old { have: format!("{}.{}", have.0, have.1), need: format!("{}.{}", need.0, need.1) })
}

/// What keeps this service from starting, if it is the runtime.
pub fn lack(spec: &Spec) -> Option<Lack> {
    let (dir, test) = system();
    let path = spec.env.iter().find(|e| e.0.eq_ignore_ascii_case("PATH")).map(|e| e.1.clone()).or_else(|| std::env::var_os("PATH")).filter(|_| !test);
    lack_in(&spec.exe, &dir, &path.map(|p| std::env::split_paths(&p).collect::<Vec<_>>()).unwrap_or_default())
}

/// Version of the runtime in Windows.
pub fn version() -> Option<String> {
    use windows_sys::Win32::Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VS_FIXEDFILEINFO, VerQueryValueW};
    let f = win::wide(system().0.join("vcruntime140.dll"));
    unsafe {
        let size = GetFileVersionInfoSizeW(f.as_ptr(), std::ptr::null_mut());
        if size == 0 { return None; }
        let mut data = vec![0u8; size as usize];
        let (mut at, mut len) = (std::ptr::null_mut(), 0);
        if GetFileVersionInfoW(f.as_ptr(), 0, size, data.as_mut_ptr().cast()) == 0 || VerQueryValueW(data.as_ptr().cast(), win::wide("\\").as_ptr(), &mut at, &mut len) == 0 || (len as usize) < size_of::<VS_FIXEDFILEINFO>() { return None; }
        let i = at.cast::<VS_FIXEDFILEINFO>().read_unaligned();
        Some(format!("{}.{}.{}", i.dwFileVersionMS >> 16, i.dwFileVersionMS & 0xffff, i.dwFileVersionLS >> 16))
    }
}

/// One sentence for the user. `who` are the programs that need it.
pub fn explain(lack: &Lack, who: &str) -> String {
    match lack {
        Lack::Missing(_) => format!("{who}: {}", t("Microsoft Visual C++ çalışma zamanı (x64) bu bilgisayarda yok, onsuz açılmaz.", "Microsoft's Visual C++ runtime (x64) is missing on this computer, and it cannot start without it.")),
        Lack::Old { have, need } => format!("{who}: {} ({have} < {need}).", t("bu bilgisayardaki Microsoft Visual C++ çalışma zamanı (x64) eski, yenisi gerekiyor", "Microsoft's Visual C++ runtime (x64) on this computer is too old, a newer one is needed")),
    }
}

/// The whole message for a program that did not start.
pub fn advice(spec: &Spec) -> Option<String> {
    Some(format!("{}\n{}\n{PAGE}", explain(&lack(spec)?, &spec.title), t("Microsoft'un sayfasından x64 sürümünü kurup yeniden deneyin:", "Install the x64 version from Microsoft's page, then try again:")))
}

/// Windows ends a program with these when a DLL, or something in it, is not there.
pub fn dll_missing(code: Option<i32>) -> bool { matches!(code.map(|c| c as u32), Some(0xC000_0135 | 0xC000_0139)) }

/// The programs that cannot start because of the runtime, in a sentence or two.
pub fn problem(app: &App) -> Option<String> {
    let mut found: Vec<(Lack, Vec<String>)> = vec![];
    for id in app.known().iter().filter(|i| !i.starts_with("lara:") && !i.starts_with("proc:")) {
        let Ok(s) = app.spec(id) else { continue };
        let Some(l) = lack(&s) else { continue };
        match found.iter_mut().find(|f| std::mem::discriminant(&f.0) == std::mem::discriminant(&l)) {
            Some((_, who)) => who.push(s.title),
            None => found.push((l, vec![s.title])),
        }
    }
    let text = found.iter().map(|(l, who)| explain(l, &who.join(", "))).collect::<Vec<_>>().join("\n");
    (!text.is_empty()).then_some(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    /// A tiny program file that imports the given DLLs.
    fn program(linker: u8, dlls: &[&str]) -> Vec<u8> {
        let mut b = vec![0u8; 0x600];
        let mut put = |i: usize, v: &[u8]| b[i..i + v.len()].copy_from_slice(v);
        put(0, b"MZ");
        put(60, &0x80u32.to_le_bytes());
        put(0x80, b"PE\0\0");
        put(0x84, &0x8664u16.to_le_bytes());
        put(0x86, &1u16.to_le_bytes());
        put(0x94, &240u16.to_le_bytes());
        put(0x9a, &[14, linker]);
        put(0x80 + 24 + 120, &0x1000u32.to_le_bytes());
        let s = 0x80 + 24 + 240;
        put(s + 12, &0x1000u32.to_le_bytes());
        put(s + 16, &0x400u32.to_le_bytes());
        put(s + 20, &0x200u32.to_le_bytes());
        for (i, d) in dlls.iter().enumerate() {
            put(0x200 + i * 20 + 12, &(0x1100 + i as u32 * 32).to_le_bytes());
            put(0x300 + i * 32, d.as_bytes());
        }
        b
    }

    #[test]
    fn tells_a_missing_and_an_old_runtime() {
        let root = std::env::temp_dir().join(format!("sunucuk-vcrt-{}", std::process::id()));
        let (bin, sys) = (root.join("bin"), root.join("sys"));
        fs::create_dir_all(&bin).unwrap();
        fs::create_dir_all(&sys).unwrap();
        fs::write(bin.join("php-cgi.exe"), program(44, &["KERNEL32.dll", "php8.dll", "VCRUNTIME140.dll"])).unwrap();
        fs::write(bin.join("php8.dll"), program(44, &["MSVCP140.dll"])).unwrap();
        fs::write(bin.join("mysqld.exe"), program(44, &["VCRUNTIME140.dll"])).unwrap();
        fs::write(bin.join("other.exe"), program(44, &["KERNEL32.dll"])).unwrap();
        fs::write(bin.join("text.exe"), "not a program").unwrap();
        let see = |exe: &str| lack_in(&bin.join(exe), &sys, &[]);
        assert_eq!(see("php-cgi.exe"), Some(Lack::Missing(vec!["msvcp140.dll".into(), "vcruntime140.dll".into()])));
        for none in ["other.exe", "text.exe", "nowhere.exe"] { assert_eq!(see(none), None); }
        fs::write(sys.join("msvcp140.dll"), program(38, &[])).unwrap();
        assert_eq!(see("php-cgi.exe"), Some(Lack::Missing(vec!["vcruntime140.dll".into()])));
        fs::write(sys.join("vcruntime140.dll"), program(38, &[])).unwrap();
        assert_eq!(see("php-cgi.exe"), Some(Lack::Old { have: "14.38".into(), need: "14.44".into() }));
        assert_eq!(see("mysqld.exe"), None);
        // One that comes with the program wins.
        fs::write(bin.join("vcruntime140.dll"), program(40, &[])).unwrap();
        assert_eq!(see("php-cgi.exe"), None);
        assert!(dll_missing(Some(0xC000_0135_u32 as i32)) && !dll_missing(Some(1)) && !dll_missing(None));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn reads_a_real_program() {
        let i = read_image(&crate::env::comspec()).unwrap();
        assert!(i.x64 && i.imports.iter().any(|d| d == "ntdll.dll" || d == "kernel32.dll" || d.starts_with("api-ms")), "{i:?}");
    }
}
