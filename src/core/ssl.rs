//! A local certificate authority and one certificate per site.
use crate::paths::Paths;
use anyhow::{Context, Result, bail};
use rcgen::*;
use std::{os::windows::process::CommandExt, path::PathBuf, process::Command};
use time::{Duration, OffsetDateTime};

pub struct CertPair { pub cert: PathBuf, pub key: PathBuf }

pub fn ca_cert(paths: &Paths) -> PathBuf { paths.ssl().join("sunucuk-ca.crt") }
fn ca_key(paths: &Paths) -> PathBuf { paths.ssl().join("sunucuk-ca.key") }

fn ensure_ca(paths: &Paths) -> Result<Issuer<'static, KeyPair>> {
    let (crt, key) = (ca_cert(paths), ca_key(paths));
    if !crt.is_file() || !key.is_file() {
        let kp = KeyPair::generate()?;
        let mut p = CertificateParams::new(Vec::<String>::new())?;
        let machine = std::env::var("COMPUTERNAME").unwrap_or_default();
        p.distinguished_name = DistinguishedName::new();
        p.distinguished_name.push(DnType::OrganizationName, "Sunucuk");
        p.distinguished_name.push(DnType::CommonName, format!("Sunucuk Local CA {machine}").trim());
        p.is_ca = IsCa::Ca(BasicConstraints::Constrained(0));
        p.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
        p.not_before = OffsetDateTime::now_utc() - Duration::days(1);
        p.not_after = OffsetDateTime::now_utc() + Duration::days(3650);
        let cert = p.self_signed(&kp)?;
        std::fs::create_dir_all(paths.ssl())?;
        std::fs::write(&key, kp.serialize_pem())?;
        std::fs::write(&crt, cert.pem())?;
    }
    let kp = KeyPair::from_pem(&std::fs::read_to_string(&key)?)?;
    Issuer::from_ca_cert_pem(&std::fs::read_to_string(&crt)?, kp).context("the local CA is damaged")
}

/// Certificate covering `names`; reissued when names change, the CA changes or 30 days remain.
pub fn site_cert(paths: &Paths, id: &str, names: &[String]) -> Result<CertPair> {
    let issuer = ensure_ca(paths)?;
    let dir = paths.ssl().join("sites");
    std::fs::create_dir_all(&dir)?;
    let pair = CertPair { cert: dir.join(format!("{id}.crt")), key: dir.join(format!("{id}.key")) };
    let ca_id = std::fs::metadata(ca_cert(paths))?.modified()?.duration_since(std::time::UNIX_EPOCH)?.as_secs();
    let stamp = format!("{}\nca={ca_id}\n", names.join(","));
    let meta = dir.join(format!("{id}.meta"));
    let fresh = std::fs::metadata(&pair.cert).and_then(|m| m.modified()).ok()
        .and_then(|m| m.elapsed().ok()).is_some_and(|age| age.as_secs() < 367 * 86400);
    if fresh && pair.key.is_file() && std::fs::read_to_string(&meta).is_ok_and(|m| m == stamp) {
        return Ok(pair);
    }
    let kp = KeyPair::generate()?;
    let mut p = CertificateParams::new(names.to_vec())?;
    p.distinguished_name = DistinguishedName::new();
    p.distinguished_name.push(DnType::CommonName, names.first().context("no hostname")?.as_str());
    p.key_usages = vec![KeyUsagePurpose::DigitalSignature];
    p.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
    p.use_authority_key_identifier_extension = true;
    p.not_before = OffsetDateTime::now_utc() - Duration::days(1);
    p.not_after = OffsetDateTime::now_utc() + Duration::days(396);
    let cert = p.signed_by(&kp, &issuer)?;
    std::fs::write(&pair.key, kp.serialize_pem())?;
    std::fs::write(&pair.cert, cert.pem())?;
    std::fs::write(&meta, stamp)?;
    Ok(pair)
}

fn certutil(args: &[&str]) -> Result<bool> {
    Ok(Command::new("certutil").args(args).creation_flags(crate::win::NO_WINDOW).output()?.status.success())
}

/// Adds the CA to the current user's trusted roots. Windows shows its own confirmation.
pub fn trust_ca(paths: &Paths) -> Result<()> {
    ensure_ca(paths)?;
    if crate::places::test().is_some() { in_store(&std::fs::read(ca_cert(paths))?, Act::Add); return Ok(()); }
    if !certutil(&["-user", "-addstore", "Root", &ca_cert(paths).to_string_lossy()])? {
        bail!("{}", crate::i18n::t("Sertifika güvenilenlere eklenmedi", "The certificate was not added to the trusted ones"));
    }
    Ok(())
}

fn ca_serial_name() -> String {
    format!("Sunucuk Local CA {}", std::env::var("COMPUTERNAME").unwrap_or_default()).trim().to_string()
}

/// Whether Windows trusts exactly this certificate. Another install's certificate has the same name, so names prove nothing.
pub fn is_trusted(paths: &Paths) -> bool { std::fs::read(ca_cert(paths)).is_ok_and(|pem| in_store(&pem, Act::Find)) }

/// Removes exactly this certificate; Windows asks for confirmation itself. For when the file it came from may be gone already.
pub fn untrust(pem: &[u8]) -> Result<()> {
    if !in_store(pem, Act::Remove) || in_store(pem, Act::Find) {
        bail!("{}", crate::i18n::t("Sertifika kaldırılamadı", "The certificate could not be removed"));
    }
    Ok(())
}

#[derive(PartialEq)]
enum Act { Find, Remove, Add }

fn in_store(pem: &[u8], act: Act) -> bool {
    use windows_sys::Win32::Security::Cryptography::*;
    unsafe {
        let mut der = vec![0u8; pem.len()];
        let mut len = der.len() as u32;
        if CryptStringToBinaryA(pem.as_ptr(), pem.len() as u32, CRYPT_STRING_BASE64HEADER, der.as_mut_ptr(), &mut len, std::ptr::null_mut(), std::ptr::null_mut()) == 0 { return false; }
        let cert = CertCreateCertificateContext(X509_ASN_ENCODING, der.as_ptr(), len);
        if cert.is_null() { return false; }
        let root = match crate::places::test() {
            Some(d) => CertOpenStore(CERT_STORE_PROV_FILENAME_W, X509_ASN_ENCODING, 0, CERT_FILE_STORE_COMMIT_ENABLE_FLAG, crate::win::wide(d.join("root.sst")).as_ptr().cast()),
            None => CertOpenSystemStoreW(0, crate::win::wide("Root").as_ptr()),
        };
        let found = if root.is_null() { std::ptr::null_mut() } else { CertFindCertificateInStore(root, X509_ASN_ENCODING, 0, CERT_FIND_EXISTING, cert.cast(), std::ptr::null()) };
        let mut yes = !found.is_null();
        match act {
            // Deleting frees the context, whether it works or not.
            Act::Remove if yes => yes = CertDeleteCertificateFromStore(found) != 0,
            Act::Add if !yes && !root.is_null() => yes = CertAddCertificateContextToStore(root, cert, CERT_STORE_ADD_ALWAYS, std::ptr::null_mut()) != 0,
            _ => if yes { CertFreeCertificateContext(found); }
        }
        if !root.is_null() { CertCloseStore(root, 0); }
        CertFreeCertificateContext(cert);
        yes
    }
}

pub fn untrust_ca() -> Result<()> {
    if crate::places::test().is_some() { bail!("not in tests"); }
    if !certutil(&["-user", "-delstore", "Root", &ca_serial_name()])? {
        bail!("{}", crate::i18n::t("Sertifika kaldırılamadı", "The certificate could not be removed"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exactly_our_certificate_is_taken_back() {
        let make = |n: &str| { let p = Paths { root: std::env::temp_dir().join(format!("sunucuk-ca-{n}-{}", std::process::id())) }; trust_ca(&p).unwrap(); p };
        // Two installs on one computer: same name, different keys.
        let (a, b) = (make("a"), make("b"));
        assert!(is_trusted(&a) && is_trusted(&b));
        let pem = std::fs::read(ca_cert(&a)).unwrap();
        untrust(&pem).unwrap();
        assert!(!is_trusted(&a) && is_trusted(&b));
        assert!(untrust(&pem).is_err());
        for p in [a, b] { std::fs::remove_dir_all(p.root).unwrap(); }
    }
}
