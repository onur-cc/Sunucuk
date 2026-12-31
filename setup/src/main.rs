//! Unpacks Sunucuk to a temporary folder, lets its own installer window do the rest, and cleans up.
#![windows_subsystem = "windows"]
use std::{env, fs, io, os::windows::process::CommandExt, path::{Path, PathBuf}, process::Command, ptr::{null, null_mut}};
use windows_sys::Win32::{Globalization::GetUserDefaultUILanguage, Storage::Compression::*, System::{Environment::GetCommandLineW, LibraryLoader::*}, UI::WindowsAndMessaging::*};

/// Size when unpacked (u64), then the compressed block.
static PAYLOAD: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/payload.bin"));

fn main() {
    unsafe { SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32) };
    let args = own_args();
    let code = run(&args).unwrap_or_else(|e| {
        if !args.split_whitespace().any(|a| a.eq_ignore_ascii_case("/S")) { complain(&e.to_string()); }
        1
    });
    std::process::exit(code);
}

fn run(args: &str) -> io::Result<i32> {
    let files = unpack().ok_or_else(|| io::Error::other(t("Kurulum dosyası eksik ya da bozuk. Yeniden indirin.", "The installer is incomplete or damaged. Download it again.")))?;
    let dir = fresh_dir()?;
    let r = (|| {
        for (name, data) in &files { fs::write(dir.join(name), data)?; }
        // Passed on exactly as given: the folder after /D= may have spaces without quotes.
        Command::new(dir.join("sunucuk.exe")).arg("--setup").raw_arg(args).current_dir(&dir).status()
    })();
    // Only what was written here. A virus scanner may still be looking at it.
    for _ in 0..20 {
        for (name, _) in &files { let _ = fs::remove_file(dir.join(name)); }
        if fs::remove_dir(&dir).is_ok() { break; }
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
    Ok(r?.code().unwrap_or(1))
}

fn unpack() -> Option<Vec<(String, Vec<u8>)>> {
    let (size, packed) = PAYLOAD.split_at_checked(8)?;
    let mut plain = vec![0u8; usize::try_from(u64::from_le_bytes(size.try_into().ok()?)).ok()?];
    if plain.is_empty() { return None; }
    unsafe {
        let mut h: DECOMPRESSOR_HANDLE = std::mem::zeroed();
        if CreateDecompressor(COMPRESS_ALGORITHM_LZMS, null(), &mut h) == 0 { return None; }
        let mut n = 0;
        let ok = Decompress(h, packed.as_ptr().cast(), packed.len(), plain.as_mut_ptr().cast(), plain.len(), &mut n) != 0;
        CloseDecompressor(h);
        if !ok || n != plain.len() { return None; }
    }
    let mut rest = &plain[..];
    let mut take = || -> Option<Vec<u8>> {
        let (n, r) = rest.split_at_checked(4)?;
        let (data, r) = r.split_at_checked(u32::from_le_bytes(n.try_into().ok()?) as usize)?;
        rest = r;
        Some(data.to_vec())
    };
    let mut files = vec![];
    while let Some(name) = take() { files.push((String::from_utf8(name).ok()?, take()?)); }
    Some(files)
}

/// A folder that did not exist before, so nothing foreign can lie in it.
fn fresh_dir() -> io::Result<PathBuf> {
    let base: PathBuf = env::temp_dir();
    let mut last = io::Error::other("temp");
    for i in 0..100u32 {
        let d = Path::new(&base).join(format!("sunucuk-kurulum-{}-{i}", std::process::id()));
        match fs::create_dir(&d) { Ok(()) => return Ok(d), Err(e) => last = e }
    }
    Err(last)
}

/// The command line after the name of the program.
fn own_args() -> String {
    let line = unsafe { let p = GetCommandLineW(); let n = (0..).take_while(|i| *p.add(*i) != 0).count(); String::from_utf16_lossy(std::slice::from_raw_parts(p, n)) };
    match line.strip_prefix('"') { Some(r) => r.split_once('"').map_or("", |x| x.1), None => line.split_once(' ').map_or("", |x| x.1) }.trim().to_string()
}

fn t<'a>(tr: &'a str, en: &'a str) -> &'a str { if unsafe { GetUserDefaultUILanguage() } & 0x3ff == 0x1f { tr } else { en } }

fn complain(text: &str) {
    let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    unsafe { MessageBoxW(null_mut(), wide(text).as_ptr(), wide("Sunucuk").as_ptr(), MB_ICONERROR | MB_OK) };
}
