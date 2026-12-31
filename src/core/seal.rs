//! Encrypted backup files, and secrets that only this Windows user can read.
//!
//! A file is a header of 64 bytes and then pieces of 1 MiB, each with a tag of 16 bytes:
//! `SUNUCUK` + version 1, Argon2id memory (KiB), rounds and lanes, piece size (all u32, little endian), salt (16), nonce prefix (19), password check (5).
//! Argon2id turns the password and the salt into 37 bytes: the XChaCha20-Poly1305 key and the check. The nonce of a piece is the prefix, its number
//! (u32, big endian) and 1 for the last piece, so pieces cannot be swapped, left out or cut off. The header is authenticated with every piece.
//! Inside is an ordinary zip.
use crate::i18n::t;
use anyhow::{Result, bail, ensure};
use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::{KeyInit, XChaCha20Poly1305, aead::{Aead, Payload}};
use std::io::{self, Read, Seek, SeekFrom, Write};

const MAGIC: &[u8; 8] = b"SUNUCUK\x01";
const HEAD: usize = 64;
const TAG: u64 = 16;
const PIECE: u32 = 1 << 20;
/// Size of a file with nothing in it; none is smaller.
pub const SMALLEST: u64 = HEAD as u64 + TAG;
/// 64 MiB, three rounds: a fraction of a second here, slow for somebody who guesses.
const COST: (u32, u32, u32) = (64 << 10, 3, 1);

fn random(b: &mut [u8]) -> Result<()> { getrandom::fill(b).map_err(|e| anyhow::anyhow!("{e}")) }

/// Name for a target and the like; not guessable.
pub fn token() -> Result<String> { let mut b = [0u8; 8]; random(&mut b)?; Ok(b.iter().map(|b| format!("{b:02x}")).collect()) }

/// 125 random bits in letters that are not mistaken for each other.
pub fn new_password() -> Result<String> {
    const ABC: &[u8; 32] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
    let mut b = [0u8; 25];
    random(&mut b)?;
    Ok(b.chunks(5).map(|c| c.iter().map(|x| ABC[(x % 32) as usize] as char).collect::<String>()).collect::<Vec<_>>().join("-"))
}

/// Why a password is not good enough; None when it is.
pub fn weak(p: &str) -> Option<&'static str> {
    if p.chars().count() < 12 { return Some(t("En az 12 karakter olmalı", "It must have at least 12 characters")); }
    if p.trim() != p { return Some(t("Başında ya da sonunda boşluk var", "It begins or ends with a space")); }
    let mut kinds: Vec<char> = p.chars().collect();
    kinds.sort();
    kinds.dedup();
    (kinds.len() < 6).then(|| t("Çok az farklı karakter var", "Too few different characters"))
}

struct Key { cipher: XChaCha20Poly1305, head: [u8; HEAD] }

fn derive(password: &str, salt: &[u8], cost: (u32, u32, u32)) -> Result<[u8; 37]> {
    let mut out = [0u8; 37];
    let p = Params::new(cost.0, cost.1, cost.2, Some(37)).map_err(|e| anyhow::anyhow!("{e}"))?;
    Argon2::new(Algorithm::Argon2id, Version::V0x13, p).hash_password_into(password.as_bytes(), salt, &mut out).map_err(|e| anyhow::anyhow!("{e}"))?;
    Ok(out)
}

impl Key {
    fn new(password: &str) -> Result<Self> {
        let mut head = [0u8; HEAD];
        head[..8].copy_from_slice(MAGIC);
        for (i, n) in [COST.0, COST.1, COST.2, PIECE].iter().enumerate() { head[8 + i * 4..12 + i * 4].copy_from_slice(&n.to_le_bytes()); }
        random(&mut head[24..59])?;
        let k = derive(password, &head[24..40], COST)?;
        head[59..].copy_from_slice(&k[32..]);
        Ok(Self { cipher: XChaCha20Poly1305::new_from_slice(&k[..32]).map_err(|e| anyhow::anyhow!("{e}"))?, head })
    }

    fn open(head: [u8; HEAD], password: &str) -> Result<Self> {
        ensure!(&head[..7] == b"SUNUCUK", "{}", t("Bu bir Sunucuk yedeği değil", "This is not a Sunucuk backup"));
        ensure!(head[7] == 1, "{}", t("Bu yedek daha yeni bir Sunucuk ile alınmış, önce Sunucuk'u güncelleyin", "A newer Sunucuk made this backup; update Sunucuk first"));
        let n = |i: usize| u32::from_le_bytes([head[i], head[i + 1], head[i + 2], head[i + 3]]);
        // A forged header must not take all memory or run for hours.
        ensure!(n(8) <= 1 << 20 && n(12) <= 16 && n(16) <= 16 && n(20) == PIECE, "{}", damaged());
        let k = derive(password, &head[24..40], (n(8), n(12), n(16)))?;
        if head[59..] != k[32..] { return Err(WrongPassword.into()); }
        Ok(Self { cipher: XChaCha20Poly1305::new_from_slice(&k[..32]).map_err(|e| anyhow::anyhow!("{e}"))?, head })
    }

    fn nonce(&self, i: u32, last: bool) -> [u8; 24] {
        let mut n = [0u8; 24];
        n[..19].copy_from_slice(&self.head[40..59]);
        n[19..23].copy_from_slice(&i.to_be_bytes());
        n[23] = last as u8;
        n
    }
}

fn damaged() -> &'static str { t("Yedek dosyası hasarlı ya da değiştirilmiş", "The backup file is damaged or was changed") }

#[derive(Debug)]
pub struct WrongPassword;
impl std::fmt::Display for WrongPassword { fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { f.write_str(t("Yedek şifresi yanlış", "Wrong backup password")) } }
impl std::error::Error for WrongPassword {}

/// Encrypts what is written to it. Without `finish` the file cannot be opened.
pub struct Sealer<W: Write> { out: W, key: Key, buf: Vec<u8>, i: u32 }

impl<W: Write> Sealer<W> {
    pub fn new(mut out: W, password: &str) -> Result<Self> {
        let key = Key::new(password)?;
        out.write_all(&key.head)?;
        Ok(Self { out, key, buf: Vec::with_capacity(PIECE as usize), i: 0 })
    }

    fn piece(&mut self, last: bool) -> io::Result<()> {
        let c = self.key.cipher.encrypt(&self.key.nonce(self.i, last).into(), Payload { msg: &self.buf, aad: &self.key.head }).map_err(|_| io::Error::other("encrypt"))?;
        self.i = self.i.checked_add(1).ok_or_else(|| io::Error::other("too large"))?;
        self.buf.clear();
        self.out.write_all(&c)
    }

    pub fn finish(mut self) -> io::Result<W> { self.piece(true)?; self.out.flush()?; Ok(self.out) }
}

impl<W: Write> Write for Sealer<W> {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        // A full piece waits until more comes: only `finish` knows which is the last.
        if self.buf.len() == PIECE as usize { self.piece(false)?; }
        let n = b.len().min(PIECE as usize - self.buf.len());
        self.buf.extend_from_slice(&b[..n]);
        Ok(n)
    }
    fn flush(&mut self) -> io::Result<()> { Ok(()) }
}

/// Reads an encrypted file as if it were not; can jump, as a zip needs.
pub struct Opened<R> { src: R, key: Key, body: u64, len: u64, count: u32, at: u64, piece: Option<u32>, buf: Vec<u8> }

impl<R: Read + Seek> Opened<R> {
    pub fn new(mut src: R, password: &str) -> Result<Self> {
        let size = src.seek(SeekFrom::End(0))?;
        src.seek(SeekFrom::Start(0))?;
        let mut head = [0u8; HEAD];
        ensure!(size >= HEAD as u64 + TAG, "{}", t("Bu bir Sunucuk yedeği değil", "This is not a Sunucuk backup"));
        src.read_exact(&mut head)?;
        let key = Key::open(head, password)?;
        let (body, whole) = (size - HEAD as u64, PIECE as u64 + TAG);
        let count = body.div_ceil(whole);
        if body - (count - 1) * whole < TAG { bail!("{}", damaged()); }
        let mut me = Self { src, key, body, len: body - count * TAG, count: u32::try_from(count)?, at: 0, piece: None, buf: vec![] };
        // The last piece tells at once whether something was cut off.
        me.load(me.count - 1)?;
        Ok(me)
    }

    fn load(&mut self, i: u32) -> io::Result<()> {
        if self.piece == Some(i) { return Ok(()); }
        let whole = PIECE as u64 + TAG;
        let from = i as u64 * whole;
        let mut c = vec![0u8; whole.min(self.body - from) as usize];
        self.piece = None;
        self.src.seek(SeekFrom::Start(HEAD as u64 + from))?;
        self.src.read_exact(&mut c)?;
        self.buf = self.key.cipher.decrypt(&self.key.nonce(i, i + 1 == self.count).into(), Payload { msg: &c, aad: &self.key.head }).map_err(|_| io::Error::new(io::ErrorKind::InvalidData, damaged()))?;
        self.piece = Some(i);
        Ok(())
    }
}

impl<R: Read + Seek> Read for Opened<R> {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        if self.at >= self.len || b.is_empty() { return Ok(0); }
        self.load((self.at / PIECE as u64) as u32)?;
        let from = (self.at % PIECE as u64) as usize;
        let n = b.len().min(self.buf.len() - from);
        b[..n].copy_from_slice(&self.buf[from..from + n]);
        self.at += n as u64;
        Ok(n)
    }
}

impl<R> Seek for Opened<R> {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let at = match to { SeekFrom::Start(n) => Some(n), SeekFrom::End(n) => self.len.checked_add_signed(n), SeekFrom::Current(n) => self.at.checked_add_signed(n) };
        self.at = at.ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?;
        Ok(self.at)
    }
}

// ---- Secrets of this Windows user -----------------------------------------------------------

/// Encrypted by Windows with keys of the signed-in user (DPAPI); useless on another computer or for another user.
pub fn protect(data: &[u8]) -> Result<Vec<u8>> { dpapi(data, true) }
pub fn unprotect(data: &[u8]) -> Result<Vec<u8>> { dpapi(data, false) }

fn dpapi(data: &[u8], hide: bool) -> Result<Vec<u8>> {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::{Foundation::LocalFree, Security::Cryptography::*};
    let from = CRYPT_INTEGER_BLOB { cbData: u32::try_from(data.len())?, pbData: data.as_ptr().cast_mut() };
    let mut to = CRYPT_INTEGER_BLOB { cbData: 0, pbData: null_mut() };
    let ok = unsafe {
        if hide { CryptProtectData(&from, null(), null(), null(), null(), CRYPTPROTECT_UI_FORBIDDEN, &mut to) }
        else { CryptUnprotectData(&from, null_mut(), null(), null(), null(), CRYPTPROTECT_UI_FORBIDDEN, &mut to) }
    };
    if ok == 0 { bail!("DPAPI: {}", io::Error::last_os_error()); }
    let v = unsafe { std::slice::from_raw_parts(to.pbData, to.cbData as usize) }.to_vec();
    unsafe { LocalFree(to.pbData.cast()) };
    Ok(v)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn seal(data: &[u8], pw: &str) -> Vec<u8> { let mut s = Sealer::new(vec![], pw).unwrap(); s.write_all(data).unwrap(); s.finish().unwrap() }
    fn open(c: &[u8], pw: &str) -> Result<Vec<u8>> { let mut v = vec![]; Opened::new(Cursor::new(c), pw)?.read_to_end(&mut v)?; Ok(v) }

    #[test]
    fn what_goes_in_comes_out() {
        let big: Vec<u8> = (0..(PIECE as usize * 2 + 777)).map(|i| (i * 7 % 251) as u8).collect();
        for n in [0, 1, PIECE as usize - 1, PIECE as usize, PIECE as usize + 1, big.len()] {
            let c = seal(&big[..n], "doğru şifre 123");
            assert!(open(&c, "doğru şifre 123").unwrap() == big[..n], "{n}");
        }
        let c = seal(&big, "doğru şifre 123");
        assert!(!c.windows(16).any(|w| w == &big[..16]), "nothing readable is left");
        let mut o = Opened::new(Cursor::new(&c), "doğru şifre 123").unwrap();
        let mut b = [0u8; 100];
        o.seek(SeekFrom::Start(PIECE as u64 - 50)).unwrap();
        o.read_exact(&mut b).unwrap();
        assert_eq!(b, big[PIECE as usize - 50..][..100]);
    }

    #[test]
    fn a_changed_file_is_refused() {
        let data = vec![5u8; PIECE as usize * 2 + 10];
        let c = seal(&data, "doğru şifre 123");
        assert!(open(&c, "yanlış şifre 12").unwrap_err().is::<WrongPassword>());
        let whole = PIECE as usize + 16;
        for at in [9, 41, 70, HEAD + whole + 3, c.len() - 1] { let mut x = c.clone(); x[at] ^= 1; assert!(open(&x, "doğru şifre 123").is_err(), "{at}"); }
        // Cut at the end of a piece, and pieces in another order.
        for n in [HEAD + whole, HEAD + 2 * whole, HEAD, 10] { assert!(open(&c[..n], "doğru şifre 123").is_err(), "{n}"); }
        let swapped = [&c[..HEAD], &c[HEAD + whole..HEAD + 2 * whole], &c[HEAD..HEAD + whole], &c[HEAD + 2 * whole..]].concat();
        assert!(open(&swapped, "doğru şifre 123").is_err());
    }

    #[test]
    fn passwords() {
        let (a, b) = (new_password().unwrap(), new_password().unwrap());
        assert!(a != b && a.len() == 29 && weak(&a).is_none());
        for bad in ["kısa", "aaaaaaaaaaaaaaaa", " baştaboşluk123"] { assert!(weak(bad).is_some(), "{bad}"); }
    }

    #[test]
    fn windows_keeps_secrets() {
        let c = protect("gizli anahtar".as_bytes()).unwrap();
        assert!(!c.windows(5).any(|w| w == b"gizli"));
        assert_eq!(unprotect(&c).unwrap(), "gizli anahtar".as_bytes());
        assert!(unprotect(&c[..c.len() - 1]).is_err());
    }
}
