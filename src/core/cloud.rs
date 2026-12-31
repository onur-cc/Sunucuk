//! Places a backup can go to: a folder (also one that Google Drive, OneDrive or Dropbox keeps in step), every service that speaks S3, and Google Drive itself (`drive.rs`).
//! Keys are "computer/item/time.sncb"; only letters that need no care in any of the places.
use crate::{drive::{self, Drive}, i18n::t};
use anyhow::{Context, Result, bail, ensure};
use hmac::{Hmac, KeyInit, Mac};
use regex::Regex;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{fs, io::{Read, Seek, SeekFrom, Write}, path::{Path, PathBuf}, sync::{LazyLock, atomic::{AtomicBool, AtomicU64, Ordering::Relaxed}}, time::Duration};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Place {
    /// Backups go to a folder "Sunucuk" inside it.
    Folder { path: PathBuf },
    S3 { endpoint: String, region: String, bucket: String, prefix: String },
    /// Mail address of the account; empty when Google did not tell it.
    Drive { #[serde(default)] account: String },
}

/// Access key of an S3 service; for Google Drive only `secret`, the refresh token. Not printable on purpose.
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Login { pub key: String, pub secret: String }

#[derive(Clone, Debug, PartialEq)]
pub struct Entry { pub key: String, pub size: u64 }

/// How far a transfer is, and the way to end it.
#[derive(Default)]
pub struct Meter { pub done: AtomicU64, pub total: AtomicU64, pub stop: AtomicBool }

impl Meter {
    pub fn go_on(&self) -> Result<()> { if self.stop.load(Relaxed) { bail!("{}", t("Durduruldu", "Stopped")) } Ok(()) }
    fn start(&self, total: u64) { self.done.store(0, Relaxed); self.total.store(total, Relaxed); }
}

/// A place that is ready to be used.
pub enum Store { Folder(PathBuf), S3(S3), Drive(Box<Drive>) }

pub fn valid_key(k: &str) -> bool { !k.is_empty() && k.len() <= 700 && k.split('/').all(|p| !p.is_empty() && p != "." && p != ".." && p.bytes().all(plain)) }
fn plain(b: u8) -> bool { b.is_ascii_alphanumeric() || b"-_.~".contains(&b) }

impl Store {
    pub fn open(p: &Place, login: Option<&Login>) -> Result<Self> {
        Ok(match p {
            Place::Folder { path } => {
                ensure!(path.is_absolute(), "{}", t("Klasörün tam yolunu yazın", "Give the full path of the folder"));
                // Never made anew: an unplugged drive must not turn into a folder on another one.
                ensure!(path.is_dir(), "{}: {}", path.display(), t("klasör şu an yok. Disk takılı mı, bulut programı açık mı?", "the folder is not there right now. Is the drive plugged in, and is the sync program running?"));
                Self::Folder(path.join("Sunucuk"))
            }
            Place::S3 { endpoint, region, bucket, prefix } => Self::S3(S3::new(endpoint, region, bucket, prefix, login.context(t("Bu hedefin erişim anahtarı yok. Yeniden girin.", "The access key for this place is missing. Enter it again."))?)?),
            Place::Drive { .. } => Self::Drive(Box::new(Drive::new(drive::app().context(t("Bu Sunucuk sürümünde Google Drive yok", "This version of Sunucuk has no Google Drive"))?, login.context(t("Google Drive bağlı değil. Yeri düzenleyip bağlanın.", "Google Drive is not connected. Edit the place and connect."))?)?)),
        })
    }

    /// Puts a file there and makes sure it arrived whole.
    pub fn put(&self, key: &str, file: &Path, m: &Meter) -> Result<()> {
        ensure!(valid_key(key), "{key}");
        let size = file.metadata()?.len();
        m.start(size);
        match self {
            Self::Folder(root) => {
                let to = root.join(key);
                fs::create_dir_all(to.parent().context("no parent")?)?;
                let part = to.with_extension("part");
                let r = (|| {
                    let mut out = fs::File::create(&part)?;
                    let want = copy(&mut fs::File::open(file)?, &mut out, m)?;
                    // On the disk itself, not only on its way there, before it gets its name. Some network and cloud drives do not know this.
                    out.sync_all().or_else(|e| if matches!(e.raw_os_error(), Some(1 | 50)) { Ok(()) } else { Err(e) })?;
                    drop(out);
                    m.done.store(0, Relaxed);
                    ensure!(copy(&mut fs::File::open(&part)?, &mut std::io::sink(), m)? == want, "{}", t("Yazılan dosya geri okunduğunda farklı çıktı", "The file that was read back differs from the one written"));
                    Ok(fs::rename(&part, &to)?)
                })();
                if r.is_err() { let _ = fs::remove_file(&part); }
                r
            }
            Self::S3(s) => {
                s.put(key, file, size, m)?;
                let there = s.size(key)?;
                ensure!(there == Some(size), "{}", t("Gönderilen dosyanın boyu tutmuyor", "The size of the uploaded file does not match"));
                Ok(())
            }
            Self::Drive(d) => d.put(key, file, size, m),
        }
    }

    pub fn get(&self, key: &str, to: &Path, m: &Meter) -> Result<()> {
        ensure!(valid_key(key), "{key}");
        match self {
            Self::Folder(root) => {
                let mut f = fs::File::open(root.join(key))?;
                m.start(f.metadata()?.len());
                copy(&mut f, &mut fs::File::create(to)?, m).map(|_| ())
            }
            Self::S3(s) => s.get(key, to, m),
            Self::Drive(d) => d.get(key, to, m),
        }
    }

    /// Everything of ours in there; other files are left out.
    pub fn list(&self) -> Result<Vec<Entry>> {
        let mut v = match self {
            Self::Folder(root) => {
                fn walk(d: &Path, rel: &str, depth: u8, out: &mut Vec<Entry>) -> Result<()> {
                    for e in fs::read_dir(d).with_context(|| d.display().to_string())? {
                        let (e, n) = { let e = e?; let n = format!("{rel}{}", e.file_name().to_string_lossy()); (e, n) };
                        let k = e.file_type()?;
                        if k.is_dir() && depth > 0 { walk(&e.path(), &format!("{n}/"), depth - 1, out)?; } else if k.is_file() { out.push(Entry { key: n, size: e.metadata()?.len() }); }
                    }
                    Ok(())
                }
                let mut v = vec![];
                if root.is_dir() { walk(root, "", 2, &mut v)?; }
                v
            }
            Self::S3(s) => s.list()?,
            Self::Drive(d) => d.list()?,
        };
        v.retain(|e| valid_key(&e.key));
        v.sort_by(|a, b| a.key.cmp(&b.key));
        Ok(v)
    }

    pub fn delete(&self, key: &str) -> Result<()> {
        ensure!(valid_key(key), "{key}");
        match self { Self::Folder(root) => Ok(fs::remove_file(root.join(key)).or_else(|e| if e.kind() == std::io::ErrorKind::NotFound { Ok(()) } else { Err(e) })?), Self::S3(s) => s.delete(key), Self::Drive(d) => d.delete(key) }
    }

    /// Writes, reads, lists and removes a small file. `Ok(false)`: everything but removing is allowed.
    pub fn check(&self, tmp: &Path) -> Result<bool> {
        let id = crate::seal::token()?;
        let (key, from, back, m) = (format!("deneme-{id}.txt"), tmp.join(format!("backup-check-{id}")), tmp.join(format!("backup-check-{id}.back")), Meter::default());
        let r = (|| {
            fs::write(&from, format!("Sunucuk {id}"))?;
            self.put(&key, &from, &m)?;
            let read = self.get(&key, &back, &m).and_then(|_| ensure_same(&from, &back)).and_then(|_| {
                // Google may need a moment for this.
                for i in 0..if matches!(self, Self::Drive(_)) { 8 } else { 1 } { if i > 0 { std::thread::sleep(Duration::from_secs(1)); } if self.list()?.iter().any(|e| e.key == key) { return Ok(()); } }
                bail!("{}", t("Yazılan dosya listede görünmüyor", "The uploaded file does not show up in the list"))
            });
            let gone = self.delete(&key).is_ok();
            read.map(|_| gone)
        })();
        let _ = (fs::remove_file(&from), fs::remove_file(&back));
        r
    }
}

fn ensure_same(a: &Path, b: &Path) -> Result<()> { ensure!(fs::read(a)? == fs::read(b)?, "{}", t("Yazılan dosya geri okunduğunda farklı çıktı", "The file that was read back differs from the one written")); Ok(()) }

pub(crate) fn copy(r: &mut dyn Read, w: &mut dyn Write, m: &Meter) -> Result<[u8; 32]> {
    let (mut h, mut b) = (Sha256::new(), vec![0u8; 1 << 20]);
    loop {
        m.go_on()?;
        let n = r.read(&mut b)?;
        if n == 0 { break; }
        w.write_all(&b[..n])?;
        h.update(&b[..n]);
        m.done.fetch_add(n as u64, Relaxed);
    }
    w.flush()?;
    Ok(h.finalize().into())
}

// ---- S3 -------------------------------------------------------------------------------------

/// Services with a fixed form of address: name, what the user has to give, address. "{}" is what they gave.
/// Folders of sync programs on this computer.
pub fn folders() -> Vec<(&'static str, PathBuf)> {
    let var = |k: &str| std::env::var_os(k).map(PathBuf::from);
    let mut v: Vec<(&'static str, PathBuf)> = vec![];
    if let Some(home) = var("USERPROFILE") { v.push(("Google Drive", home.join("Google Drive"))); }
    // The desktop program shows the account as a drive of its own.
    for d in crate::win::fixed_drives() { for n in ["My Drive", "Drive'ım"] { v.push(("Google Drive", d.join(n))); } }
    for k in ["OneDrive", "OneDriveCommercial"] { v.extend(var(k).map(|p| ("OneDrive", p))); }
    for k in ["APPDATA", "LOCALAPPDATA"] {
        let info = var(k).and_then(|p| fs::read(p.join("Dropbox/info.json")).ok()).and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok());
        for a in info.iter().filter_map(|i| i.as_object()).flat_map(|o| o.values()) { v.extend(a["path"].as_str().map(|p| ("Dropbox", PathBuf::from(p)))); }
    }
    let mut seen: Vec<PathBuf> = vec![];
    v.retain(|(_, p)| p.is_dir() && !seen.contains(p) && { seen.push(p.clone()); true });
    v
}

pub const SERVICES: &[(&str, &str, &str, &str)] = &[
    ("Amazon S3", "region", "https://s3.{}.amazonaws.com", "eu-central-1"),
    ("Cloudflare R2", "account", "https://{}.r2.cloudflarestorage.com", ""),
    ("Backblaze B2", "region", "https://s3.{}.backblazeb2.com", "eu-central-003"),
    ("Wasabi", "region", "https://s3.{}.wasabisys.com", "eu-central-1"),
];

pub struct S3 { secure: bool, host: String, region: String, bucket: String, prefix: String, login: Login, agent: ureq::Agent, clock: fn() -> time::OffsetDateTime }

/// Files up to this size go in one request, larger ones in parts.
const PART: u64 = 16 << 20;
/// Tries of one request, with a pause that grows.
const TRIES: u32 = 4;

fn hex(b: &[u8]) -> String { b.iter().map(|b| format!("{b:02x}")).collect() }
fn sha(b: &[u8]) -> String { hex(&Sha256::digest(b)) }
fn mac(key: &[u8], data: &str) -> Vec<u8> { let mut m = Hmac::<Sha256>::new_from_slice(key).expect("any length"); m.update(data.as_bytes()); m.finalize().into_bytes().to_vec() }

pub(crate) fn escape(s: &str, slash: bool) -> String {
    s.bytes().map(|b| if plain(b) || slash && b == b'/' { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

/// `Authorization` for a request (AWS Signature Version 4). `query` is in its final form, `headers` in small letters and sorted.
fn sign(login: &Login, region: &str, at: time::OffsetDateTime, method: &str, path: &str, query: &str, headers: &[(&str, String)], body: &str) -> String {
    let (day, stamp) = stamps(at);
    let names = headers.iter().map(|h| h.0).collect::<Vec<_>>().join(";");
    let list: String = headers.iter().map(|h| format!("{}:{}\n", h.0, h.1.trim())).collect();
    let scope = format!("{day}/{region}/s3/aws4_request");
    let text = format!("AWS4-HMAC-SHA256\n{stamp}\n{scope}\n{}", sha(format!("{method}\n{path}\n{query}\n{list}\n{names}\n{body}").as_bytes()));
    let key = [region, "s3", "aws4_request"].iter().fold(mac(format!("AWS4{}", login.secret).as_bytes(), &day), |k, s| mac(&k, s));
    format!("AWS4-HMAC-SHA256 Credential={}/{scope},SignedHeaders={names},Signature={}", login.key, hex(&mac(&key, &text)))
}

fn stamps(at: time::OffsetDateTime) -> (String, String) {
    let u = at.to_offset(time::UtcOffset::UTC);
    let day = format!("{:04}{:02}{:02}", u.year(), u8::from(u.month()), u.day());
    (day.clone(), format!("{day}T{:02}{:02}{:02}Z", u.hour(), u.minute(), u.second()))
}

/// Addresses that never leave the house, where a service may do without HTTPS.
fn at_home(host: &str) -> bool {
    let h = host.rsplit_once(':').map_or(host, |x| x.0);
    h == "localhost" || h.parse::<std::net::Ipv4Addr>().is_ok_and(|i| i.is_loopback() || i.is_private())
}

/// Scheme and host of an address as people paste it.
fn endpoint(e: &str) -> Result<(bool, String)> {
    let e = e.trim().trim_end_matches('/');
    let (secure, host) = match e.split_once("://") { Some(("https", h)) => (true, h), Some(("http", h)) => (false, h), None => (true, e), _ => bail!("{}", t("Adres https:// ile başlamalı", "The address must begin with https://")) };
    ensure!(!host.contains('/'), "{}", t("Adresin sonuna kova adını eklemeyin, onu kendi kutusuna yazın", "Leave the bucket out of the address; it has a field of its own"));
    ensure!(!host.is_empty() && host.bytes().all(|b| b.is_ascii_alphanumeric() || b".-:".contains(&b)), "{}", t("Hizmet adresi geçersiz", "The address of the service is not valid"));
    ensure!(secure || at_home(host), "{}", t("https:// gerekli. http:// yalnızca bu bilgisayar ve ev ağı için olur.", "https:// is needed; http:// is only for this computer and the home network."));
    let host = host.to_lowercase();
    Ok((secure, host.strip_suffix(if secure { ":443" } else { ":80" }).unwrap_or(&host).to_string()))
}

fn tag(xml: &str, name: &str) -> Option<String> {
    let from = xml.find(&format!("<{name}>"))? + name.len() + 2;
    let s = &xml[from..from + xml[from..].find(&format!("</{name}>"))?];
    Some(s.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&#39;", "'").replace("&apos;", "'").replace("&amp;", "&"))
}

struct Answer { code: u16, text: String, size: Option<u64>, region: Option<String>, etag: Option<String> }

/// Feeds a part to the connection, counts it and ends it when asked to.
pub(crate) struct Feed<'a> { pub data: &'a [u8], pub m: &'a Meter }
impl Read for Feed<'_> {
    fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
        if self.m.stop.load(Relaxed) { return Err(std::io::Error::other("stopped")); }
        let n = self.data.len().min(b.len()).min(64 << 10);
        b[..n].copy_from_slice(&self.data[..n]);
        self.data = &self.data[n..];
        self.m.done.fetch_add(n as u64, Relaxed);
        Ok(n)
    }
}

/// Never follows to another address, where the keys would go along.
pub(crate) fn agent(secure: bool) -> ureq::Agent {
    ureq::Agent::config_builder().https_only(secure).http_status_as_error(false).max_redirects(0).max_redirects_will_error(false).user_agent(concat!("Sunucuk/", env!("CARGO_PKG_VERSION")))
        .timeout_connect(Some(Duration::from_secs(20))).timeout_send_body(Some(Duration::from_secs(1200))).timeout_recv_response(Some(Duration::from_secs(120))).build().new_agent()
}

impl S3 {
    fn new(address: &str, region: &str, bucket: &str, prefix: &str, login: &Login) -> Result<Self> {
        let (secure, host) = endpoint(address)?;
        let (bucket, region, prefix) = (bucket.trim(), region.trim(), prefix.trim().trim_matches('/'));
        ensure!((3..=63).contains(&bucket.len()) && bucket.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b".-_".contains(&b) || b.is_ascii_uppercase()), "{}", t("Kova (bucket) adı geçersiz", "The bucket name is not valid"));
        ensure!(prefix.is_empty() || valid_key(prefix), "{}", t("Klasör adında yalnızca harf, rakam, - _ . ve / olabilir", "The folder name may contain letters, digits, - _ . and / only"));
        let login = Login { key: login.key.trim().into(), secret: login.secret.trim().into() };
        ensure!(!login.key.is_empty() && !login.secret.is_empty() && login.key.bytes().all(|b| b.is_ascii_graphic()), "{}", t("Erişim anahtarını ve gizli anahtarı girin", "Enter the access key and the secret key"));
        let region = if region.is_empty() { "us-east-1" } else { region };
        ensure!(region.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'), "{}", t("Bölge geçersiz", "The region is not valid"));
        // Amazon wants the bucket in the host name; the others take it in the path.
        let own = host.ends_with(".amazonaws.com") && !bucket.contains(['.', '_']) && !bucket.bytes().any(|b| b.is_ascii_uppercase());
        Ok(Self { secure, host: if own { format!("{bucket}.{host}") } else { host }, region: region.into(), bucket: if own { String::new() } else { bucket.into() },
            prefix: if prefix.is_empty() { String::new() } else { format!("{prefix}/") }, login, agent: agent(secure), clock: time::OffsetDateTime::now_utc })
    }

    fn path(&self, key: &str) -> String {
        let b = if self.bucket.is_empty() { String::new() } else { format!("/{}", escape(&self.bucket, false)) };
        format!("{b}/{}", escape(key, true))
    }

    /// One signed request. `query` must be sorted.
    fn send(&self, method: &str, path: &str, query: &[(&str, &str)], body: &[u8], m: &Meter) -> Result<ureq::http::Response<ureq::Body>> {
        let q = query.iter().map(|(k, v)| format!("{}={}", escape(k, false), escape(v, false))).collect::<Vec<_>>().join("&");
        let (at, sum) = ((self.clock)(), sha(body));
        let headers = [("host", self.host.clone()), ("x-amz-content-sha256", sum.clone()), ("x-amz-date", stamps(at).1)];
        let auth = sign(&self.login, &self.region, at, method, path, &q, &headers, &sum);
        let url = format!("{}://{}{path}{}{q}", if self.secure { "https" } else { "http" }, self.host, if q.is_empty() { "" } else { "?" });
        let mut r = ureq::http::Request::builder().method(method).uri(&url).header("authorization", auth);
        for (k, v) in &headers { r = r.header(*k, v); }
        Ok(if method == "PUT" || method == "POST" {
            let mut feed = Feed { data: body, m };
            self.agent.run(r.header("content-length", body.len()).body(ureq::SendBody::from_reader(&mut feed))?)?
        } else { self.agent.run(r.body(())?)? })
    }

    /// A request with its whole answer, tried again when the line or the service has a bad moment.
    fn ask(&self, method: &str, path: &str, query: &[(&str, &str)], body: &[u8], m: &Meter) -> Result<Answer> {
        let mut last = None;
        for i in 0..TRIES {
            m.go_on()?;
            if i > 0 { for _ in 0..(10 * 3u32.pow(i - 1)) { m.go_on()?; std::thread::sleep(Duration::from_millis(100)); } }
            let before = m.done.load(Relaxed);
            let r = self.send(method, path, query, body, m).and_then(|mut r| {
                let h = |n: &str| r.headers().get(n).and_then(|v| v.to_str().ok()).map(String::from);
                let (size, region, etag) = (h("content-length").and_then(|v| v.parse().ok()), h("x-amz-bucket-region"), h("etag"));
                Ok(Answer { code: r.status().as_u16(), size, region, etag, text: if method == "HEAD" { String::new() } else { r.body_mut().with_config().limit(16 << 20).lossy_utf8(true).read_to_string()? } })
            });
            match r {
                Ok(a) if a.code < 500 && a.code != 429 && !a.text.contains("<Code>RequestTimeout</Code>") => return Ok(a),
                Ok(a) => last = Some(self.refused(&a)),
                Err(e) => { m.go_on()?; last = Some(anyhow::anyhow!("{}: {e:#}", t("Hizmete ulaşılamadı", "Could not reach the service"))); }
            }
            m.done.store(before, Relaxed);
        }
        Err(last.expect("tried"))
    }

    fn refused(&self, a: &Answer) -> anyhow::Error {
        let code = tag(&a.text, "Code").unwrap_or_default();
        let region = a.region.clone().or_else(|| tag(&a.text, "Region")).filter(|r| *r != self.region);
        let why = match code.as_str() {
            "InvalidAccessKeyId" | "InvalidAccessKey" => t("Erişim anahtarı bu hizmette yok.", "The service does not know this access key."),
            "SignatureDoesNotMatch" => t("Gizli anahtar yanlış.", "The secret key is wrong."),
            "NoSuchBucket" => t("Bu adda bir kova yok. Kovayı önce hizmetin kendi sayfasında açın.", "There is no such bucket. Create it on the service's own page first."),
            "AccessDenied" | "AllAccessDisabled" | "Unauthorized" => t("Anahtarın bu kovaya izni yok.", "This key has no access to this bucket."),
            "RequestTimeTooSkewed" => t("Bilgisayarın saati yanlış, düzeltip yeniden deneyin.", "The clock of this computer is wrong; correct it and try again."),
            "QuotaExceeded" | "StorageCapExceeded" | "cap_exceeded" => t("Hizmetteki yer doldu.", "The storage there is full."),
            _ if region.is_some() => t("Kova başka bir bölgede. Doğrusu:", "The bucket is in another region:"),
            _ if a.code == 403 => t("Anahtarın bu kovaya izni yok.", "This key has no access to this bucket."),
            _ if a.code == 404 => t("Kova ya da dosya bulunamadı.", "The bucket or the file was not found."),
            _ => t("Hizmet isteği kabul etmedi.", "The service did not accept the request."),
        };
        let more: String = tag(&a.text, "Message").unwrap_or_default().chars().take(200).collect();
        let at = region.map(|r| format!(" {r}")).unwrap_or_default();
        anyhow::anyhow!("{why}{at}\n({} {code} {more})", a.code)
    }

    fn good(&self, a: Answer) -> Result<Answer> { if (200..300).contains(&a.code) && !a.text.contains("<Error>") { Ok(a) } else { Err(self.refused(&a)) } }

    fn put(&self, key: &str, file: &Path, size: u64, m: &Meter) -> Result<()> {
        let path = self.path(&format!("{}{key}", self.prefix));
        let mut f = fs::File::open(file)?;
        let mut read = |at: u64, n: u64| -> Result<Vec<u8>> { let mut b = vec![0u8; n as usize]; f.seek(SeekFrom::Start(at))?; f.read_exact(&mut b)?; Ok(b) };
        if size <= PART { return self.good(self.ask("PUT", &path, &[], &read(0, size)?, m)?).map(|_| ()); }
        let a = self.good(self.ask("POST", &path, &[("uploads", "")], &[], m)?)?;
        let id = tag(&a.text, "UploadId").context("UploadId")?;
        let r = (|| {
            // 10,000 parts at most, all of one size but the last.
            let part = PART.max(size.div_ceil(9000).next_multiple_of(1 << 20));
            let mut done = String::from("<CompleteMultipartUpload>");
            for i in 0..size.div_ceil(part) {
                let n = (i + 1).to_string();
                let a = self.good(self.ask("PUT", &path, &[("partNumber", &n), ("uploadId", &id)], &read(i * part, part.min(size - i * part))?, m)?)?;
                done += &format!("<Part><PartNumber>{n}</PartNumber><ETag>{}</ETag></Part>", a.etag.context("ETag")?.replace('"', "&quot;"));
            }
            self.good(self.ask("POST", &path, &[("uploadId", &id)], format!("{done}</CompleteMultipartUpload>").as_bytes(), m)?).map(|_| ())
        })();
        // Parts that never become a file would still cost money.
        if r.is_err() { let _ = self.ask("DELETE", &path, &[("uploadId", &id)], &[], &Meter::default()); }
        r
    }

    fn size(&self, key: &str) -> Result<Option<u64>> {
        let a = self.ask("HEAD", &self.path(&format!("{}{key}", self.prefix)), &[], &[], &Meter::default())?;
        match a.code { 200 => Ok(a.size), 404 => Ok(None), _ => Err(self.refused(&a)) }
    }

    fn get(&self, key: &str, to: &Path, m: &Meter) -> Result<()> {
        let path = self.path(&format!("{}{key}", self.prefix));
        let mut last = None;
        for i in 0..TRIES {
            m.go_on()?;
            if i > 0 { std::thread::sleep(Duration::from_secs(3u64.pow(i - 1))); }
            let r = (|| -> Result<Option<anyhow::Error>> {
                let mut r = self.send("GET", &path, &[], &[], m)?;
                let code = r.status().as_u16();
                if code != 200 {
                    let text = r.body_mut().with_config().limit(1 << 20).lossy_utf8(true).read_to_string().unwrap_or_default();
                    let e = self.refused(&Answer { code, text, size: None, region: None, etag: None });
                    return if code >= 500 || code == 429 { Err(e) } else { Ok(Some(e)) };
                }
                let size = r.headers().get("content-length").and_then(|v| v.to_str().ok()?.parse().ok()).unwrap_or(0);
                m.start(size);
                copy(&mut r.into_body().into_with_config().limit(u64::MAX).reader(), &mut fs::File::create(to)?, m)?;
                ensure!(size == 0 || m.done.load(Relaxed) == size, "{}", t("İndirme yarım kaldı", "The download is incomplete"));
                Ok(None)
            })();
            match r { Ok(None) => return Ok(()), Ok(Some(e)) => return Err(e), Err(e) => last = Some(e) }
        }
        m.go_on()?;
        Err(last.expect("tried"))
    }

    fn list(&self) -> Result<Vec<Entry>> {
        static ONE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s)<Contents>(.*?)</Contents>").expect("fixed pattern"));
        let (mut v, mut next) = (vec![], None::<String>);
        loop {
            let mut q = vec![("list-type", "2"), ("prefix", self.prefix.as_str())];
            if let Some(n) = &next { q.insert(0, ("continuation-token", n)); }
            let path = if self.bucket.is_empty() { "/".into() } else { format!("/{}", escape(&self.bucket, false)) };
            let a = self.good(self.ask("GET", &path, &q, &[], &Meter::default())?)?;
            v.extend(ONE.captures_iter(&a.text).filter_map(|c| Some(Entry { key: tag(&c[1], "Key")?.strip_prefix(&self.prefix)?.into(), size: tag(&c[1], "Size")?.parse().ok()? })));
            next = tag(&a.text, "NextContinuationToken").filter(|n| tag(&a.text, "IsTruncated").as_deref() == Some("true") && Some(n) != next.as_ref());
            if next.is_none() { return Ok(v); }
        }
    }

    fn delete(&self, key: &str) -> Result<()> { self.good(self.ask("DELETE", &self.path(&format!("{}{key}", self.prefix)), &[], &[], &Meter::default())?).map(|_| ()) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::macros::datetime;

    /// The worked examples of Amazon's own documentation ("Signature Calculations for the Authorization Header").
    #[test]
    fn signs_like_amazons_examples() {
        let login = Login { key: "AKIAIOSFODNN7EXAMPLE".into(), secret: "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY".into() };
        let host = ("host", "examplebucket.s3.amazonaws.com".to_string());
        let date = ("x-amz-date", "20130524T000000Z".to_string());
        let sum = |b: &str| ("x-amz-content-sha256", sha(b.as_bytes()));
        let of = |method: &str, path: &str, query: &str, headers: &[(&str, String)], body: &str| {
            sign(&login, "us-east-1", datetime!(2013-05-24 0:00 UTC), method, path, query, headers, &sha(body.as_bytes())).rsplit_once('=').unwrap().1.to_string()
        };
        assert_eq!(of("GET", "/test.txt", "", &[host.clone(), ("range", "bytes=0-9".into()), sum(""), date.clone()], ""), "f0e8bdb87c964420e857bd35b5d6ed310bd44f0170aba48dd91039c6036bdb41");
        assert_eq!(of("PUT", &format!("/{}", escape("test$file.text", true)), "", &[("date", "Fri, 24 May 2013 00:00:00 GMT".into()), host.clone(), sum("Welcome to Amazon S3."), date.clone(), ("x-amz-storage-class", "REDUCED_REDUNDANCY".into())], "Welcome to Amazon S3."),
            "98ad721746da40c64f1a55b78f14c238d841ea1380cd77a1b5971af0ece108bd");
        assert_eq!(of("GET", "/", "lifecycle=", &[host.clone(), sum(""), date.clone()], ""), "fea454ca298b7da1c68078a5d1bdbfbbe0d65c699e0f91ac7a200a0136783543");
        assert_eq!(of("GET", "/", "max-keys=2&prefix=J", &[host, sum(""), date], ""), "34b48302e7b5fa45bde8084f4b7868a86f0a534bc59db6670ed5711ef69dc6f7");
    }

    #[test]
    fn addresses() {
        assert_eq!(endpoint("https://s3.eu-central-1.amazonaws.com/").unwrap(), (true, "s3.eu-central-1.amazonaws.com".into()));
        assert_eq!(endpoint("abc.r2.cloudflarestorage.com").unwrap(), (true, "abc.r2.cloudflarestorage.com".into()));
        assert_eq!(endpoint("http://localhost:9000").unwrap(), (false, "localhost:9000".into()));
        assert!(endpoint("http://192.168.1.5:9000").is_ok());
        for bad in ["http://s3.example.com", "https://x.com/kova", "ftp://x", "https://a b", "", "https://user@x.com"] { assert!(endpoint(bad).is_err(), "{bad}"); }
        let l = Login { key: "k".into(), secret: "s".into() };
        let s = |e: &str, b: &str| { let s = S3::new(e, "eu-central-1", b, "yedek/ev", &l).unwrap(); (s.host.clone(), s.path("yedek/ev/a~20.sncb")) };
        assert_eq!(s("https://s3.eu-central-1.amazonaws.com", "kova"), ("kova.s3.eu-central-1.amazonaws.com".into(), "/yedek/ev/a~20.sncb".into()));
        assert_eq!(s("https://s3.eu-central-1.amazonaws.com", "a.b.c"), ("s3.eu-central-1.amazonaws.com".into(), "/a.b.c/yedek/ev/a~20.sncb".into()));
        assert_eq!(s("https://x.r2.cloudflarestorage.com", "kova"), ("x.r2.cloudflarestorage.com".into(), "/kova/yedek/ev/a~20.sncb".into()));
        assert!(S3::new("https://x.com", "", "ko/va", "", &l).is_err() && S3::new("https://x.com", "", "kova", "../x", &l).is_err());
    }

    #[test]
    fn keys_stay_inside() {
        for good in ["ev/project-blog/20261225T100000Z.sncb", "a", "db~20x"] { assert!(valid_key(good), "{good}"); }
        for bad in ["", "../a", "a/../b", "/a", "a//b", "a\\b", "C:/x", "a b", "ç"] { assert!(!valid_key(bad), "{bad}"); }
    }

    #[test]
    fn a_folder_keeps_files() {
        let d = std::env::temp_dir().join(format!("sunucuk-cloud-{}", std::process::id()));
        fs::create_dir_all(&d).unwrap();
        let place = Place::Folder { path: d.join("disk") };
        assert!(Store::open(&place, None).is_err(), "a missing folder is not made");
        fs::create_dir_all(d.join("disk")).unwrap();
        let s = Store::open(&place, None).unwrap();
        assert!(s.list().unwrap().is_empty() && s.check(&d).unwrap());
        fs::write(d.join("a"), "merhaba").unwrap();
        s.put("ev/project-blog/x.sncb", &d.join("a"), &Meter::default()).unwrap();
        assert_eq!(s.list().unwrap(), [Entry { key: "ev/project-blog/x.sncb".into(), size: 7 }]);
        s.get("ev/project-blog/x.sncb", &d.join("b"), &Meter::default()).unwrap();
        assert_eq!(fs::read(d.join("b")).unwrap(), b"merhaba");
        let stopped = Meter { stop: true.into(), ..Default::default() };
        assert!(s.put("ev/project-blog/y.sncb", &d.join("a"), &stopped).is_err());
        assert_eq!(s.list().unwrap().len(), 1, "nothing half is left");
        s.delete("ev/project-blog/x.sncb").unwrap();
        assert!(s.put("../dışarı", &d.join("a"), &Meter::default()).is_err());
        fs::remove_dir_all(&d).unwrap();
    }
}
