//! Packs the files of SUNUCUK_PAYLOAD into one block, compressed with Windows' own LZMS, so that unpacking needs no code of ours.
use std::{env, fs, path::Path};
use windows_sys::Win32::Storage::Compression::*;

/// Kept in step with `setup::FILES` of the program, which refuses to install when one is missing.
const FILES: [&str; 5] = ["sunucuk.exe", "snc.exe", "README.md", "LICENSE", "UCUNCU-TARAF-LISANSLARI.md"];

fn compress(data: &[u8]) -> Vec<u8> {
    unsafe {
        let mut h: COMPRESSOR_HANDLE = std::mem::zeroed();
        assert!(CreateCompressor(COMPRESS_ALGORITHM_LZMS, std::ptr::null(), &mut h) != 0, "CreateCompressor");
        // One block for everything finds the most repetition.
        let block: u32 = 64 << 20;
        assert!(SetCompressorInformation(h, COMPRESS_INFORMATION_CLASS_BLOCK_SIZE, (&raw const block).cast(), 4) != 0, "block size");
        let (mut out, mut n) = (vec![0u8; data.len() + (1 << 20)], 0);
        assert!(Compress(h, data.as_ptr().cast(), data.len(), out.as_mut_ptr().cast(), out.len(), &mut n) != 0, "Compress: {}", std::io::Error::last_os_error());
        CloseCompressor(h);
        out.truncate(n);
        out
    }
}

fn main() {
    println!("cargo:rerun-if-env-changed=SUNUCUK_PAYLOAD");
    println!("cargo:rerun-if-changed=../Cargo.toml");
    println!("cargo:rerun-if-changed=../src/assets/brand/sunucuk.ico");
    let mut plain = vec![];
    if let Some(dir) = env::var_os("SUNUCUK_PAYLOAD") {
        for f in FILES {
            let p = Path::new(&dir).join(f);
            println!("cargo:rerun-if-changed={}", p.display());
            let b = fs::read(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()));
            plain.extend((f.len() as u32).to_le_bytes());
            plain.extend(f.as_bytes());
            plain.extend((b.len() as u32).to_le_bytes());
            plain.extend(b);
        }
    }
    // Without the variable an empty one, which only says that it is incomplete.
    let packed = if plain.is_empty() { vec![] } else { compress(&plain) };
    let out = Path::new(&env::var_os("OUT_DIR").unwrap()).join("payload.bin");
    fs::write(out, [&(plain.len() as u64).to_le_bytes()[..], &packed].concat()).unwrap();

    let toml = fs::read_to_string("../Cargo.toml").unwrap();
    let version = toml.lines().find_map(|l| l.strip_prefix("version = \"")?.strip_suffix('"')).unwrap();
    let mut n = version.split('-').next().unwrap().split('.').map(|p| p.parse::<u64>().unwrap());
    let number = n.next().unwrap() << 48 | n.next().unwrap() << 32 | n.next().unwrap() << 16;
    winresource::WindowsResource::new().set_icon("../src/assets/brand/sunucuk.ico").set_manifest(include_str!("setup.manifest"))
        .set("ProductName", "Sunucuk").set("FileDescription", "Sunucuk Kurulum").set("ProductVersion", version).set("FileVersion", version)
        .set_version_info(winresource::VersionInfo::PRODUCTVERSION, number).set_version_info(winresource::VersionInfo::FILEVERSION, number)
        .compile().unwrap();
    // This program is started from the downloads folder: a DLL lying next to it must not be loaded, not even before `main`.
    println!("cargo:rustc-link-arg-bins=/DEPENDENTLOADFLAG:0x800");
}
