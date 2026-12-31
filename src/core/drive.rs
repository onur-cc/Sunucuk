//! Google Drive as a place for backups, and signing in to it.
//! Sunucuk asks for `drive.file` only: it sees the files it made itself and nothing else in the account.
//! A backup is one file in a folder "Sunucuk". Its name is the key; a mark that only Sunucuk can read and write (`appProperties`) tells what is ours.
use crate::{cloud::{Entry, Feed, Login, Meter, agent, copy, escape}, i18n::t, seal};
use anyhow::{Context, Result, bail, ensure};
use md5::{Digest, Md5};
use serde_json::{Value, json};
use std::{collections::BTreeMap, fs, io::{Read, Seek, SeekFrom, Write}, net::{TcpListener, TcpStream}, path::Path, sync::{Mutex, atomic::Ordering::Relaxed}, time::{Duration, Instant}};

const SCOPE: &str = "https://www.googleapis.com/auth/drive.file";
const MARK: &str = "sunucuk";
const FOLDER: &str = "application/vnd.google-apps.folder";
/// Google takes parts in multiples of 256 KiB.
const PART: u64 = 16 << 20;
/// Tries without any progress, with a pause that grows threefold.
const TRIES: u32 = 5;

/// Sunucuk's own registration at Google and the addresses to use.
#[derive(Clone)]
pub struct App { id: String, secret: String, auth: String, token: String, revoke: String, api: String, upload: String, secure: bool, /// First pause in milliseconds.
    pause: u64 }

impl App {
    fn google(id: &str, secret: &str) -> Option<Self> {
        (!id.trim().is_empty()).then(|| Self { id: id.trim().into(), secret: secret.trim().into(), auth: "https://accounts.google.com/o/oauth2/v2/auth".into(), token: "https://oauth2.googleapis.com/token".into(), revoke: "https://oauth2.googleapis.com/revoke".into(),
            api: "https://www.googleapis.com/drive/v3".into(), upload: "https://www.googleapis.com/upload/drive/v3".into(), secure: true, pause: 1000 })
    }

    /// A stand-in on this computer, for tests.
    #[cfg(any(debug_assertions, test))]
    fn local(base: &str, id: &str, secret: &str, pause: u64) -> Option<Self> {
        base.strip_prefix("http://127.0.0.1:")?.parse::<u16>().ok()?;
        let at = |p: &str| format!("{base}/{p}");
        Some(Self { id: id.into(), secret: secret.into(), auth: at("auth"), token: at("token"), revoke: at("revoke"), api: at("drive/v3"), upload: at("upload/drive/v3"), secure: false, pause })
    }
}

/// None in a build that was made without a registration; Google Drive is then not offered anywhere.
pub fn app() -> Option<App> {
    #[cfg(test)]
    if let Some(a) = tests::LOCAL.with(|a| a.borrow().clone()) { return Some(a); }
    #[cfg(any(debug_assertions, test))]
    if let Ok(base) = std::env::var("SUNUCUK_GOOGLE_API") {
        let v = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty()).unwrap_or("test".into());
        return App::local(&base, &v("SUNUCUK_GOOGLE_CLIENT"), &v("SUNUCUK_GOOGLE_SECRET"), 300);
    }
    App::google(option_env!("SUNUCUK_GOOGLE_CLIENT")?, option_env!("SUNUCUK_GOOGLE_SECRET").unwrap_or(""))
}

pub fn offered() -> bool { app().is_some() }

fn again() -> &'static str { t("Google Drive bağlantısı artık geçerli değil: izin kaldırılmış ya da süresi dolmuş. Yedekleme sayfasında bu yeri düzenleyip yeniden bağlanın.", "The Google Drive connection is no longer valid: the permission was removed or has run out. Edit this place on the Backup page and connect again.") }

fn hex(b: &[u8]) -> String { b.iter().map(|b| format!("{b:02x}")).collect() }

fn base64url(b: &[u8]) -> String {
    const ABC: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    b.chunks(3).flat_map(|c| { let n = c.iter().fold(0u32, |n, b| n << 8 | *b as u32) << (8 * (3 - c.len())); (0..=c.len()).map(move |i| ABC[(n >> (18 - 6 * i) & 63) as usize] as char) }).collect()
}

fn form(v: &[(&str, &str)]) -> String { v.iter().map(|(k, v)| format!("{k}={}", escape(v, false))).collect::<Vec<_>>().join("&") }

/// `%41` and `+` of a query back into text.
fn unescape(s: &str) -> String {
    let (b, mut out, mut i) = (s.as_bytes(), vec![], 0);
    while i < b.len() {
        match (b[i], s.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok())) { (b'%', Some(c)) => { out.push(c); i += 2; } (b'+', _) => out.push(b' '), (c, _) => out.push(c) }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn md5_of(f: &Path, m: &Meter) -> Result<String> {
    let (mut f, mut h, mut b) = (fs::File::open(f)?, Md5::new(), vec![0u8; 1 << 20]);
    loop { m.go_on()?; let n = f.read(&mut b)?; if n == 0 { return Ok(hex(&h.finalize())); } h.update(&b[..n]); }
}

// ---- Requests -------------------------------------------------------------------------------

struct Answer { code: u16, text: String, to: Option<String>, /// First byte that has not arrived yet.
    next: u64 }

impl Answer {
    fn json(&self) -> Value { serde_json::from_str(&self.text).unwrap_or_default() }
    fn reason(&self) -> String {
        let j = self.json();
        let e = &j["error"];
        e["errors"][0]["reason"].as_str().or(e["status"].as_str()).or(e.as_str()).unwrap_or_default().into()
    }
    /// Worth another try after a pause.
    fn passing(&self) -> bool { self.code >= 500 || self.code == 429 || self.code == 408 || self.code == 403 && ["rateLimitExceeded", "userRateLimitExceeded", "RESOURCE_EXHAUSTED"].contains(&self.reason().as_str()) }

    fn refused(&self) -> anyhow::Error {
        let (reason, j) = (self.reason(), self.json());
        let why = match reason.as_str() {
            "storageQuotaExceeded" | "teamDriveFileLimitExceeded" => t("Google hesabındaki yer doldu. Drive'da yer açın ya da saklanan yedek sayısını azaltın.", "The storage of the Google account is full. Free some space in Drive or keep fewer copies."),
            "rateLimitExceeded" | "userRateLimitExceeded" | "RESOURCE_EXHAUSTED" => t("Google şu an çok fazla istek aldı. Biraz sonra yeniden deneyin.", "Google has had too many requests just now. Try again a little later."),
            "dailyLimitExceeded" | "quotaExceeded" => t("Google'ın günlük sınırına ulaşıldı. Yarın yeniden deneyin.", "Google's daily limit is reached. Try again tomorrow."),
            "insufficientPermissions" | "insufficientFilePermissions" | "appNotAuthorizedToFile" | "PERMISSION_DENIED" => t("Google, Sunucuk'un bu dosyaya erişmesine izin vermiyor. Yeri düzenleyip yeniden bağlanın.", "Google does not let Sunucuk use this file. Edit the place and connect again."),
            "accessNotConfigured" => t("Sunucuk'un Google kaydında Drive API açık değil. Bu, sizin hesabınızla ilgili bir sorun değil.", "The Drive API is not switched on in Sunucuk's Google registration. This is no problem of your account."),
            "domainPolicy" => t("Kurumunuzun yöneticisi Drive uygulamalarını kapatmış.", "The administrator of your organisation has switched off Drive apps."),
            _ if self.code == 401 => again(),
            _ if self.code == 403 => t("Google bu isteğe izin vermedi.", "Google did not allow this request."),
            _ if self.code == 404 => t("Dosya Google Drive'da bulunamadı, silinmiş olabilir.", "The file was not found in Google Drive; it may have been deleted."),
            _ if self.code >= 500 => t("Google Drive şu an yanıt veremiyor. Biraz sonra yeniden deneyin.", "Google Drive cannot answer just now. Try again a little later."),
            _ => t("Google Drive isteği kabul etmedi.", "Google Drive did not accept the request."),
        };
        let more: String = j["error"]["message"].as_str().or(j["error_description"].as_str()).unwrap_or_default().chars().take(200).collect();
        anyhow::anyhow!("{why}\n({} {reason} {more})", self.code)
    }
}

fn unreached(e: anyhow::Error) -> anyhow::Error { anyhow::anyhow!("{}: {e:#}", t("Google'a ulaşılamadı", "Could not reach Google")) }

/// Waits before the `n`th try; none before the first.
fn rest(pause: u64, n: u32, m: &Meter) -> Result<()> {
    let until = Instant::now() + Duration::from_millis(if n == 0 { 0 } else { pause * 3u64.pow(n - 1) });
    while Instant::now() < until { m.go_on()?; std::thread::sleep(Duration::from_millis(100).min(until.saturating_duration_since(Instant::now()))); }
    m.go_on()
}

/// A form sent to one of the sign-in addresses.
fn post_form(app: &App, agent: &ureq::Agent, to: &str, body: &str, m: &Meter) -> Result<Answer> {
    let mut last = None;
    for i in 0..TRIES {
        rest(app.pause, i, m)?;
        let r = agent.post(to).header("content-type", "application/x-www-form-urlencoded").send(body).map_err(anyhow::Error::from)
            .and_then(|mut r| Ok(Answer { code: r.status().as_u16(), text: r.body_mut().with_config().limit(1 << 20).lossy_utf8(true).read_to_string()?, to: None, next: 0 }));
        match r { Ok(a) if !a.passing() => return Ok(a), Ok(a) => last = Some(a.refused()), Err(e) => last = Some(unreached(e)) }
    }
    Err(last.expect("tried"))
}

// ---- Files ----------------------------------------------------------------------------------

pub struct Drive { app: App, login: Login, agent: ureq::Agent, access: Mutex<Option<String>>, folder: Mutex<Option<String>>, /// Files by key, as far as they are known. A new one takes a moment to show up in searches.
    ids: Mutex<BTreeMap<String, String>> }

impl Drive {
    pub fn new(app: App, login: &Login) -> Result<Self> {
        ensure!(!login.secret.is_empty(), "{}", again());
        Ok(Self { agent: agent(app.secure), app, login: login.clone(), access: Mutex::default(), folder: Mutex::default(), ids: Mutex::default() })
    }

    /// The short-lived key for requests, asked for anew where needed.
    fn access(&self, m: &Meter) -> Result<String> {
        let mut a = self.access.lock().unwrap();
        if let Some(a) = &*a { return Ok(a.clone()); }
        let r = post_form(&self.app, &self.agent, &self.app.token, &form(&[("client_id", &self.app.id), ("client_secret", &self.app.secret), ("refresh_token", &self.login.secret), ("grant_type", "refresh_token")]), m)?;
        if r.reason() == "invalid_grant" { bail!("{}", again()); }
        if r.code != 200 { return Err(r.refused()); }
        let new = r.json()["access_token"].as_str().context("access_token")?.to_string();
        *a = Some(new.clone());
        Ok(new)
    }

    fn send(&self, access: &str, method: &str, url: &str, head: &[(&str, String)], body: &[u8], feed: Option<&Meter>) -> Result<ureq::http::Response<ureq::Body>> {
        let mut r = ureq::http::Request::builder().method(method).uri(url).header("authorization", format!("Bearer {access}"));
        for (k, v) in head { r = r.header(*k, v); }
        Ok(match (method, feed) {
            ("GET" | "DELETE", _) => self.agent.run(r.body(())?)?,
            (_, Some(m)) => self.agent.run(r.header("content-length", body.len()).body(ureq::SendBody::from_reader(&mut Feed { data: body, m }))?)?,
            _ => self.agent.run(r.header("content-length", body.len()).body(body)?)?,
        })
    }

    fn once(&self, access: &str, method: &str, url: &str, head: &[(&str, String)], body: &[u8], feed: Option<&Meter>) -> Result<Answer> {
        let mut r = self.send(access, method, url, head, body, feed)?;
        let h = |n: &str| r.headers().get(n).and_then(|v| v.to_str().ok()).map(String::from);
        // "bytes=0-99": a hundred have arrived.
        let (to, next) = (h("location"), h("range").and_then(|v| v.rsplit('-').next()?.parse::<u64>().ok()).map_or(0, |n| n.saturating_add(1)));
        Ok(Answer { code: r.status().as_u16(), to, next, text: r.body_mut().with_config().limit(16 << 20).lossy_utf8(true).read_to_string()? })
    }

    /// A request with its whole answer; renews the access key and tries again when the line or Google has a bad moment.
    fn ask(&self, method: &str, url: &str, head: &[(&str, String)], body: &[u8], m: &Meter) -> Result<Answer> {
        let (mut last, mut i, mut renewed) = (None, 0, false);
        while i < TRIES {
            rest(self.app.pause, i, m)?;
            let access = self.access(m)?;
            match self.once(&access, method, url, head, body, None) {
                Ok(a) if a.code == 401 && !renewed => { renewed = true; self.access.lock().unwrap().take(); continue; }
                Ok(a) if !a.passing() => return Ok(a),
                Ok(a) => last = Some(a.refused()),
                Err(e) => last = Some(unreached(e)),
            }
            i += 1;
        }
        Err(last.expect("tried"))
    }

    fn good(&self, a: Answer) -> Result<Value> { if (200..300).contains(&a.code) { Ok(a.json()) } else { Err(a.refused()) } }

    /// Our files that fit, newest first. `what` is "folder" or "backup".
    fn find(&self, what: &str, more: &str, m: &Meter) -> Result<Vec<Value>> {
        let q = format!("appProperties has {{ key='{MARK}' and value='{what}' }} and trashed=false and 'me' in owners{more}");
        let (mut v, mut next) = (vec![], None::<String>);
        loop {
            let page = next.as_ref().map(|n| format!("&pageToken={}", escape(n, false))).unwrap_or_default();
            let j = self.good(self.ask("GET", &format!("{}/files?q={}&spaces=drive&orderBy={}&pageSize=1000&fields={}{page}", self.app.api, escape(&q, false), escape("createdTime desc", false), escape("nextPageToken,files(id,name,size,md5Checksum)", false)), &[], &[], m)?)?;
            v.extend(j["files"].as_array().context("files")?.iter().cloned());
            let after = j["nextPageToken"].as_str().map(String::from);
            // Half a list must not pass for a whole one.
            ensure!(after.is_none() || after != next, "nextPageToken");
            next = after;
            if next.is_none() { return Ok(v); }
        }
    }

    /// The folder "Sunucuk" that we made; one of the user's own with this name is not touched. Two computers may have made one each: the older counts.
    fn folder(&self, m: &Meter) -> Result<String> {
        let mut f = self.folder.lock().unwrap();
        if let Some(f) = &*f { return Ok(f.clone()); }
        let id = match self.find("folder", &format!(" and mimeType='{FOLDER}'"), m)?.last() {
            Some(x) => x["id"].as_str().map(String::from),
            None => {
                let body = json!({ "name": "Sunucuk", "mimeType": FOLDER, "appProperties": { MARK: "folder" } }).to_string();
                self.good(self.ask("POST", &format!("{}/files?fields=id", self.app.api), &[("content-type", "application/json; charset=UTF-8".into())], body.as_bytes(), m)?)?["id"].as_str().map(String::from)
            }
        }.context("folder id")?;
        *f = Some(id.clone());
        Ok(id)
    }

    /// Google shows a file only once all of it has arrived; it is then compared with what was sent.
    pub fn put(&self, key: &str, file: &Path, size: u64, m: &Meter) -> Result<()> {
        let (folder, sum) = (self.folder(m)?, md5_of(file, m)?);
        let mut f = fs::File::open(file)?;
        // Google may forget an upload that was interrupted; then it begins anew.
        for _ in 0..3 {
            let Some(there) = self.session(&folder, key, &mut f, size, m)? else { continue };
            let id = there["id"].as_str().context("file id")?.to_string();
            let same = |x: &Value| x["size"].as_str() == Some(size.to_string().as_str()) && x["md5Checksum"].as_str() == Some(&sum);
            if !same(&there) {
                let now = self.ask("GET", &format!("{}/files/{}?fields=id,size,md5Checksum", self.app.api, escape(&id, false)), &[], &[], m).and_then(|a| self.good(a));
                if !now.as_ref().is_ok_and(same) {
                    let _ = self.remove(&id);
                    return Err(now.err().unwrap_or_else(|| anyhow::anyhow!("{}", t("Google Drive'a giden dosya, gönderilenle aynı değil.", "The file in Google Drive is not the one that was sent."))));
                }
            }
            let old = self.ids.lock().unwrap().insert(key.into(), id.clone());
            if let Some(old) = old.filter(|o| *o != id) { self.remove(&old)?; }
            return Ok(());
        }
        bail!("{}", t("Google yüklemeyi üç kez yarıda bıraktı", "Google gave up the upload three times"))
    }

    /// One upload in parts; None when Google no longer knows it.
    fn session(&self, folder: &str, key: &str, f: &mut fs::File, size: u64, m: &Meter) -> Result<Option<Value>> {
        let body = json!({ "name": key, "parents": [folder], "appProperties": { MARK: "backup" } }).to_string();
        let head = [("content-type", "application/json; charset=UTF-8".to_string()), ("x-upload-content-type", "application/octet-stream".into()), ("x-upload-content-length", size.to_string())];
        let a = self.ask("POST", &format!("{}/files?uploadType=resumable&fields=id,size,md5Checksum", self.app.upload), &head, body.as_bytes(), m)?;
        let to = a.to.clone();
        self.good(a)?;
        let to = to.context("Location")?;
        // Our key goes along, so it must not lead elsewhere.
        let host = |u: &str| u.splitn(4, '/').take(3).collect::<Vec<_>>().join("/");
        ensure!(host(&to) == host(&self.app.upload), "Location");
        let r = self.parts(&to, f, size, m);
        if !matches!(r, Ok(Some(_))) && let Some(access) = self.access.lock().unwrap().clone() { let _ = self.once(&access, "DELETE", &to, &[], &[], None); }
        r
    }

    fn parts(&self, to: &str, f: &mut fs::File, size: u64, m: &Meter) -> Result<Option<Value>> {
        // `asking`: how much has arrived is not known and has to be asked first.
        let (mut at, mut bad, mut asking, mut last) = (0u64, 0u32, size == 0, None);
        while bad < TRIES {
            m.done.store(at, Relaxed);
            rest(self.app.pause, bad, m)?;
            let access = self.access(m)?;
            let r = if asking { self.once(&access, "PUT", to, &[("content-range", format!("bytes */{size}"))], &[], None) } else {
                let mut b = vec![0u8; PART.min(size - at) as usize];
                f.seek(SeekFrom::Start(at))?;
                f.read_exact(&mut b)?;
                self.once(&access, "PUT", to, &[("content-range", format!("bytes {at}-{}/{size}", at + b.len() as u64 - 1))], &b, Some(m))
            };
            match r {
                Ok(a) if a.code == 200 || a.code == 201 => { m.done.store(size, Relaxed); return Ok(Some(a.json())); }
                Ok(a) if a.code == 308 => {
                    let next = a.next.min(size);
                    if next > at { bad = 0; } else if !asking { bad += 1; }
                    // All of it there but no file yet: ask until there is one.
                    asking = next == size;
                    if asking { bad += 1; }
                    at = next;
                }
                Ok(a) if a.code == 404 || a.code == 410 => return Ok(None),
                Ok(a) if a.code == 401 => { self.access.lock().unwrap().take(); (bad, asking, last) = (bad + 1, true, Some(a.refused())); }
                Ok(a) if a.passing() => (bad, asking, last) = (bad + 1, true, Some(a.refused())),
                Ok(a) => return Err(a.refused()),
                Err(e) => { m.go_on()?; (bad, asking, last) = (bad + 1, true, Some(unreached(e))); }
            }
        }
        Err(last.unwrap_or_else(|| anyhow::anyhow!("{}", t("Google yüklemeyi tamamlamadı", "Google did not finish the upload"))))
    }

    fn by_key(&self, key: &str, m: &Meter) -> Result<Vec<Value>> { self.find("backup", &format!(" and name='{key}'"), m) }

    pub fn get(&self, key: &str, to: &Path, m: &Meter) -> Result<()> {
        let known = self.ids.lock().unwrap().get(key).cloned();
        let id = match known { Some(i) => i, None => self.by_key(key, m)?.first().and_then(|x| x["id"].as_str()).map(String::from).with_context(|| t("Yedek Google Drive'da bulunamadı, silinmiş olabilir.", "The backup was not found in Google Drive; it may have been deleted."))? };
        let url = format!("{}/files/{}", self.app.api, escape(&id, false));
        let about = self.good(self.ask("GET", &format!("{url}?fields=size,md5Checksum"), &[], &[], m)?)?;
        let size: u64 = about["size"].as_str().and_then(|s| s.parse().ok()).context("size")?;
        m.total.store(size, Relaxed);
        let mut out = fs::File::create(to)?;
        let (mut at, mut bad, mut last) = (0u64, 0u32, None);
        while at < size && bad < TRIES {
            m.done.store(at, Relaxed);
            rest(self.app.pause, bad, m)?;
            let access = self.access(m)?;
            let r = (|| -> Result<Option<Answer>> {
                let head = [("range", format!("bytes={at}-"))];
                let mut r = self.send(&access, "GET", &format!("{url}?alt=media"), if at > 0 { &head } else { &[] }, &[], None)?;
                let code = r.status().as_u16();
                if code != 200 && code != 206 { return Ok(Some(Answer { code, text: r.body_mut().with_config().limit(1 << 20).lossy_utf8(true).read_to_string()?, to: None, next: 0 })); }
                // Without the part it was asked for, it is the whole file again.
                if code == 200 { at = 0; m.done.store(0, Relaxed); }
                out.set_len(at)?;
                out.seek(SeekFrom::Start(at))?;
                copy(&mut r.into_body().into_with_config().limit(u64::MAX).reader(), &mut out, m)?;
                Ok(None)
            })();
            let had = at;
            at = out.metadata()?.len();
            match r {
                Ok(Some(a)) if a.code == 401 => { self.access.lock().unwrap().take(); last = Some(a.refused()); }
                Ok(Some(a)) if !a.passing() => return Err(a.refused()),
                Ok(Some(a)) => last = Some(a.refused()),
                Ok(None) => {}
                Err(e) => { m.go_on()?; last = Some(unreached(e)); }
            }
            bad = if at > had { 0 } else { bad + 1 };
        }
        drop(out);
        if at < size { return Err(last.unwrap_or_else(|| anyhow::anyhow!("{}", t("İndirme yarım kaldı", "The download is incomplete")))); }
        ensure!(at == size && about["md5Checksum"].as_str() == Some(&md5_of(to, m)?), "{}", t("İnen dosya, Google Drive'dakiyle aynı değil", "The downloaded file is not the one in Google Drive"));
        Ok(())
    }

    pub fn list(&self) -> Result<Vec<Entry>> {
        let mut ids = BTreeMap::new();
        let v = self.find("backup", "", &Meter::default())?.iter().filter_map(|x| {
            let (key, id) = (x["name"].as_str()?, x["id"].as_str()?);
            // The newest of two with one name.
            (!ids.contains_key(key)).then(|| ids.insert(key.to_string(), id.to_string()));
            (ids[key] == id).then_some(Entry { key: key.into(), size: x["size"].as_str()?.parse().ok()? })
        }).collect();
        *self.ids.lock().unwrap() = ids;
        Ok(v)
    }

    fn remove(&self, id: &str) -> Result<()> {
        let a = self.ask("DELETE", &format!("{}/files/{}", self.app.api, escape(id, false)), &[], &[], &Meter::default())?;
        if a.code == 404 { Ok(()) } else { self.good(a).map(|_| ()) }
    }

    pub fn delete(&self, key: &str) -> Result<()> {
        let mut all: Vec<String> = self.by_key(key, &Meter::default())?.iter().filter_map(|x| x["id"].as_str().map(String::from)).collect();
        if let Some(id) = self.ids.lock().unwrap().remove(key) && !all.contains(&id) { all.push(id); }
        all.iter().try_for_each(|id| self.remove(id))
    }

    /// Mail address of the account, where Google tells it with this permission.
    fn account(&self, m: &Meter) -> Option<String> { self.good(self.ask("GET", &format!("{}/about?fields=user(emailAddress)", self.app.api), &[], &[], m).ok()?).ok()?["user"]["emailAddress"].as_str().map(String::from) }
}

// ---- Signing in -----------------------------------------------------------------------------

/// A sign-in that waits for the browser: Google sends the answer to a port that is open on this computer only as long as this lives.
pub struct SignIn { app: App, door: TcpListener, /// Page to open in the browser.
    pub url: String, back: String, state: String, verifier: String }

impl SignIn {
    pub fn new(app: App) -> Result<Self> {
        let door = TcpListener::bind(("127.0.0.1", 0))?;
        door.set_nonblocking(true)?;
        let back = format!("http://127.0.0.1:{}", door.local_addr()?.port());
        let long = || Ok::<_, anyhow::Error>((0..4).map(|_| seal::token()).collect::<Result<Vec<_>>>()?.concat());
        let (state, verifier) = (long()?, long()?);
        let url = format!("{}?{}", app.auth, form(&[("client_id", &app.id), ("redirect_uri", &back), ("response_type", "code"), ("scope", SCOPE), ("state", &state), ("code_challenge", &challenge(&verifier)), ("code_challenge_method", "S256"), ("access_type", "offline"), ("prompt", "consent")]));
        Ok(Self { app, door, url, back, state, verifier })
    }

    pub fn open(&self) {
        #[cfg(debug_assertions)]
        if !self.app.secure {
            // In tests a script takes the place of the browser.
            if let Some(js) = std::env::var_os("SUNUCUK_GOOGLE_BROWSER") { let _ = std::process::Command::new("node").arg(js).arg(&self.url).spawn(); }
            return;
        }
        crate::win::shell_open(&self.url);
    }

    /// Until the user has agreed, refused, or `m` is stopped. Gives the login to keep and the mail address where known.
    pub fn wait(&self, m: &Meter) -> Result<(Login, String)> {
        let until = Instant::now() + Duration::from_secs(600);
        loop {
            m.go_on()?;
            ensure!(Instant::now() < until, "{}", t("Google girişi on dakika içinde tamamlanmadı. Yeniden deneyin.", "The Google sign-in was not finished within ten minutes. Try again."));
            let Ok((mut c, _)) = self.door.accept() else { std::thread::sleep(Duration::from_millis(100)); continue };
            let Some(query) = asked(&mut c) else { continue };
            let get = |k: &str| query.split('&').filter_map(|p| p.split_once('=')).find(|p| p.0 == k).map(|p| unescape(p.1));
            // Another page or program may knock too; only Google knows the state.
            if get("state").as_deref() != Some(&self.state) { tell(&mut c, 400, t("Bu istek Sunucuk'un başlattığı girişe ait değil.", "This request does not belong to the sign-in Sunucuk began.")); continue; }
            let r = match (get("code"), get("error")) {
                (Some(code), None) => self.finish(&code, m),
                (_, Some(e)) if e == "access_denied" => Err(anyhow::anyhow!("{}", t("Google'da izin verilmedi. Bağlanmak için izin vermeniz gerekir.", "Permission was not given at Google. It is needed to connect."))),
                (_, e) => Err(anyhow::anyhow!("{} ({})", t("Google girişi tamamlanamadı.", "The Google sign-in could not be finished."), e.unwrap_or_default().chars().take(80).collect::<String>())),
            };
            match &r { Ok(_) => tell(&mut c, 200, t("Google Drive bağlandı. Bu sekmeyi kapatıp Sunucuk'a dönebilirsiniz.", "Google Drive is connected. You can close this tab and go back to Sunucuk.")), Err(e) => tell(&mut c, 200, &format!("{e:#}")) }
            return r;
        }
    }

    fn finish(&self, code: &str, m: &Meter) -> Result<(Login, String)> {
        let agent = agent(self.app.secure);
        let a = post_form(&self.app, &agent, &self.app.token, &form(&[("client_id", &self.app.id), ("client_secret", &self.app.secret), ("code", code), ("code_verifier", &self.verifier), ("grant_type", "authorization_code"), ("redirect_uri", &self.back)]), m)?;
        ensure!(a.code == 200, "{}\n({} {})", t("Google girişi tamamlanamadı. Yeniden deneyin.", "The Google sign-in could not be finished. Try again."), a.code, a.reason());
        let j = a.json();
        // The user may agree to the sign-in but leave the box for Drive empty.
        ensure!(j["scope"].as_str().is_some_and(|s| s.split(' ').any(|s| s == SCOPE)), "{}", t("Giriş yapıldı ama Drive izni verilmedi. Yeniden bağlanıp izin kutusunu işaretleyin.", "You signed in but did not allow Drive. Connect again and tick the box for it."));
        let login = Login { key: String::new(), secret: j["refresh_token"].as_str().context("refresh_token")?.into() };
        let d = Drive::new(self.app.clone(), &login)?;
        *d.access.lock().unwrap() = j["access_token"].as_str().map(String::from);
        let account = d.account(m).unwrap_or_default();
        Ok((login, account))
    }
}

fn challenge(verifier: &str) -> String { base64url(&sha2::Sha256::digest(verifier.as_bytes())) }

/// Query of a request for the page "/"; other requests get their answer here.
fn asked(c: &mut TcpStream) -> Option<String> {
    c.set_nonblocking(false).ok()?;
    // Browsers open connections they may never use.
    c.set_read_timeout(Some(Duration::from_secs(2))).ok()?;
    c.set_write_timeout(Some(Duration::from_secs(2))).ok()?;
    let (mut got, mut b) = (vec![], [0u8; 4096]);
    while !got.windows(4).any(|w| w == b"\r\n\r\n") {
        let n = c.read(&mut b).ok().filter(|n| *n > 0)?;
        got.extend_from_slice(&b[..n]);
        if got.len() > 32 << 10 { return None; }
    }
    let text = String::from_utf8_lossy(&got);
    let mut line = text.lines().next()?.split(' ');
    match (line.next()?, line.next()?.split_once('?')) { ("GET", Some(("/", q))) => Some(q.into()), _ => { tell(c, 404, "–"); None } }
}

fn tell(c: &mut TcpStream, code: u16, text: &str) {
    let text = text.replace('&', "&amp;").replace('<', "&lt;").replace('\n', "<br>");
    let page = format!("<!doctype html><meta charset=utf-8><title>Sunucuk</title><body style=\"background:#161412;color:#eee;font:18px 'Segoe UI',sans-serif;display:grid;place-items:center;height:90vh;margin:0\"><p style=\"max-width:32em;text-align:center\">{text}</p>");
    let _ = write!(c, "HTTP/1.1 {code} {}\r\ncontent-type: text/html; charset=utf-8\r\ncontent-length: {}\r\ncache-control: no-store\r\nreferrer-policy: no-referrer\r\nconnection: close\r\n\r\n{page}", if code == 200 { "OK" } else { "Not here" }, page.len());
}

/// Gives the permission back to Google. It ends for every computer of this account.
pub fn sign_out(login: &Login) -> Result<()> { revoke(&app().context("Google Drive")?, login) }

fn revoke(app: &App, login: &Login) -> Result<()> {
    let a = post_form(app, &agent(app.secure), &app.revoke, &form(&[("token", &login.secret)]), &Meter::default())?;
    // Already gone is as good.
    if a.code == 200 || a.reason() == "invalid_token" { Ok(()) } else { Err(a.refused()) }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::cloud::Store;
    use std::{io::{BufRead, BufReader}, path::PathBuf, process::{Child, Command, Stdio}, sync::Arc};

    /// scripts/drive-stand-in.mjs, with a folder for files. None where there is no Node.js.
    pub(crate) struct Stand { child: Child, base: String, pub dir: PathBuf }
    // What `app` gives on this thread.
    thread_local! { pub(crate) static LOCAL: std::cell::RefCell<Option<App>> = const { std::cell::RefCell::new(None) }; }
    impl Drop for Stand { fn drop(&mut self) { let _ = self.child.kill(); let _ = self.child.wait(); let _ = fs::remove_dir_all(&self.dir); } }

    impl Stand {
        pub(crate) fn new(name: &str) -> Option<Self> {
            let js = Path::new(env!("CARGO_MANIFEST_DIR")).join("scripts/drive-stand-in.mjs");
            let Ok(mut child) = Command::new("node").arg(js).stdout(Stdio::piped()).spawn() else { eprintln!("not tested: no Node.js"); return None };
            let mut l = String::new();
            BufReader::new(child.stdout.take().unwrap()).read_line(&mut l).unwrap();
            let dir = std::env::temp_dir().join(format!("sunucuk-drive-{name}-{}", std::process::id()));
            fs::create_dir_all(&dir).unwrap();
            Some(Self { child, base: format!("http://127.0.0.1:{}", l.trim().strip_prefix("listening ").unwrap()), dir })
        }
        pub(crate) fn app(&self) -> App { App::local(&self.base, "test", "test", 5).unwrap() }
        pub(crate) fn post(&self, to: &str, j: Value) { ureq::post(format!("{}/{to}", self.base)).send(j.to_string()).unwrap(); }
        pub(crate) fn set(&self, j: Value) { self.post("_set", j) }
        pub(crate) fn fault(&self, j: Value) { self.set(json!({ "faults": [j] })) }
        pub(crate) fn state(&self) -> Value { serde_json::from_str(&ureq::get(format!("{}/_state", self.base)).call().unwrap().body_mut().read_to_string().unwrap()).unwrap() }
        /// Requests so far that begin like this.
        pub(crate) fn seen(&self, what: &str) -> usize { self.state()["log"].as_array().unwrap().iter().filter(|l| l.as_str().unwrap().starts_with(what)).count() }
        pub(crate) fn calm(&self) { let s = self.state(); assert_eq!(s["wrong"], json!([]), "Google would have refused this"); }
        /// Signs in, with a thread in the place of the browser.
        pub(crate) fn sign_in(&self) -> Result<(Login, String)> {
            let s = SignIn::new(self.app())?;
            let url = s.url.clone();
            let b = std::thread::spawn(move || ureq::get(url).config().http_status_as_error(false).build().call().map(|mut r| r.body_mut().read_to_string().unwrap()));
            let r = s.wait(&Meter::default());
            drop(s);
            let page = b.join().unwrap().unwrap();
            assert_eq!(r.is_ok(), page.contains("bağlandı") || page.contains("is connected"), "{page}");
            r
        }
        fn store(&self) -> Store { Store::Drive(Box::new(Drive::new(self.app(), &self.sign_in().unwrap().0).unwrap())) }
        fn file(&self, size: usize) -> PathBuf { let f = self.dir.join(format!("f{size}")); fs::write(&f, (0..size).map(|i| (i * 31 % 253) as u8).collect::<Vec<_>>()).unwrap(); f }
        fn back(&self, s: &Store, key: &str, was: &Path) { let to = self.dir.join("back"); s.get(key, &to, &Meter::default()).unwrap(); assert!(fs::read(&to).unwrap() == fs::read(was).unwrap(), "comes back as it was"); }
    }

    const KEY: &str = "ev/project-~C3~87i~C3~A7ek/20261225T100000Z.sncb";
    const MB: usize = 1 << 20;

    #[test]
    fn small_things() {
        // RFC 7636, appendix B.
        assert_eq!(challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"), "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM");
        assert_eq!([&b""[..], b"f", b"fo", b"foo", b"foob"].map(base64url), ["", "Zg", "Zm8", "Zm9v", "Zm9vYg"]);
        assert_eq!((unescape("4%2F0Ab%C3%A7+x%"), form(&[("a", "b c&d"), ("e", "ç")])), ("4/0Abç x%".into(), "a=b%20c%26d&e=%C3%A7".into()));
        assert!(App::google("", "x").is_none() && App::google(" ", "").is_none() && App::google("id", "").is_some_and(|a| a.secure && a.api.starts_with("https://")));
        for bad in ["http://example.com:80", "https://127.0.0.1:80", "http://127.0.0.1", "http://127.0.0.1:80/x", "http://127.0.0.1:80@example.com"] { assert!(App::local(bad, "a", "b", 1).is_none(), "{bad}"); }
    }

    #[test]
    fn files_go_there_and_back() {
        let Some(g) = Stand::new("files") else { return };
        // The user's own folder of the same name, and slow searches.
        g.post("_do", json!({ "foreign": "Sunucuk" }));
        g.set(json!({ "lag": 1, "page": 2 }));
        let s = g.store();
        assert!(s.list().unwrap().is_empty() && s.check(&g.dir).unwrap());
        g.set(json!({ "lag": 0 }));
        let (small, big) = (g.file(700), g.file(33 * MB + 5));
        s.put(KEY, &small, &Meter::default()).unwrap();
        let m = Meter::default();
        s.put("ev/db-mysql-a/20261225T100000Z.sncb", &big, &m).unwrap();
        assert_eq!((m.done.load(Relaxed), m.total.load(Relaxed)), (33 * MB as u64 + 5, 33 * MB as u64 + 5));
        s.put("ev/x/1.sncb", &small, &Meter::default()).unwrap();
        assert_eq!(s.list().unwrap().iter().map(|e| (e.key.as_str(), e.size)).collect::<Vec<_>>(), [("ev/db-mysql-a/20261225T100000Z.sncb", 33 * MB as u64 + 5), (KEY, 700), ("ev/x/1.sncb", 700)], "over several pages");
        g.back(&s, KEY, &small);
        g.back(&s, "ev/db-mysql-a/20261225T100000Z.sncb", &big);
        // Another computer with the same account finds the same folder and files.
        let two = g.store();
        g.back(&two, KEY, &small);
        two.put("is/project-a/20261225T100000Z.sncb", &small, &Meter::default()).unwrap();
        assert_eq!(s.list().unwrap().len(), 4);
        // The same key again takes the place of the old file.
        s.put(KEY, &g.file(800), &Meter::default()).unwrap();
        assert_eq!(s.list().unwrap().iter().filter(|e| e.key == KEY).map(|e| e.size).collect::<Vec<_>>(), [800]);
        s.delete(KEY).unwrap();
        s.delete(KEY).unwrap();
        assert!(s.get(KEY, &g.dir.join("x"), &Meter::default()).is_err() && s.list().unwrap().len() == 3);
        let st = g.state();
        let all = st["files"].as_array().unwrap();
        assert_eq!((all.iter().filter(|f| f["mimeType"] == FOLDER).count(), all.iter().filter(|f| f["foreign"] == true).count()), (2, 1), "one folder of ours, and the user's own still there");
        let ours = all.iter().find(|f| f["mimeType"] == FOLDER && f["foreign"] == false).unwrap()["id"].clone();
        assert!(all.iter().filter(|f| f["mimeType"] != FOLDER).all(|f| f["parents"] == json!([ours])));
        g.calm();
    }

    #[test]
    fn a_folder_in_the_bin_is_left_there() {
        let Some(g) = Stand::new("bin") else { return };
        let (s, f) = (g.store(), g.file(700));
        s.put(KEY, &f, &Meter::default()).unwrap();
        g.post("_do", json!({ "trash": "Sunucuk" }));
        let s = g.store();
        assert!(s.list().unwrap().is_empty(), "nothing in the bin counts as a backup");
        s.put(KEY, &f, &Meter::default()).unwrap();
        assert_eq!(s.list().unwrap().len(), 1);
        g.calm();
    }

    #[test]
    fn uploads_go_on_where_they_broke_off() {
        let Some(g) = Stand::new("resume") else { return };
        let (s, f) = (g.store(), g.file(40 * MB));
        let put = |fault: Value| { g.fault(fault); let r = s.put(KEY, &f, &Meter::default()); if r.is_ok() { g.back(&s, KEY, &f); } r };
        // The line breaks within the second part: what arrived is not sent again.
        put(json!({ "on": "line", "skip": 1, "after": 5 * MB })).unwrap();
        let cut = g.state()["log"].as_array().unwrap().iter().find_map(|l| l.as_str().unwrap().strip_prefix("cut ").map(|n| n.parse::<u64>().unwrap())).expect("the line was cut");
        assert!(cut >= 21 * MB as u64, "{cut}");
        assert_eq!((g.seen(&format!("PUT /upload/drive/v3/files bytes */{}", 40 * MB)), g.seen(&format!("PUT /upload/drive/v3/files bytes {cut}-"))), (1, 1));
        // Google keeps less than was sent, has a bad moment, too many requests, forgets the upload, or its last answer is lost.
        for fault in [json!({ "on": "PUT part", "keep": MB }), json!({ "on": "PUT part", "keep": 0, "times": 2 }), json!({ "on": "PUT part", "skip": 1, "times": 3, "code": 503 }), json!({ "on": "PUT part", "code": 403, "reason": "userRateLimitExceeded", "times": 2 }), json!({ "on": "PUT part", "code": 429 }),
            json!({ "on": "PUT part", "skip": 1, "forget": true }), json!({ "on": "PUT part", "skip": 2, "lose": true }), json!({ "on": "POST upload", "code": 500, "times": 2 }), json!({ "on": "PUT part", "skip": 1, "code": 401, "reason": "authError" })] {
            put(fault.clone()).unwrap_or_else(|e| panic!("{fault}: {e:#}"));
            assert_eq!(s.list().unwrap().len(), 1, "{fault}");
        }
        // Google is away for longer: an error, and nothing half in the list.
        s.delete(KEY).unwrap();
        for fault in [json!({ "on": "PUT part", "skip": 1, "times": 99, "code": 503 }), json!({ "on": "line", "after": 1, "times": 99 }), json!({ "on": "PUT part", "times": 99, "forget": true }), json!({ "on": "POST upload", "code": 502, "times": 99 })] {
            assert!(put(fault.clone()).is_err(), "{fault}");
            assert!(s.list().unwrap().is_empty() && g.state()["uploads"] == 0, "{fault}");
        }
        g.calm();
    }

    #[test]
    fn a_file_that_arrives_different_is_not_taken() {
        let Some(g) = Stand::new("spoil") else { return };
        let (s, f) = (g.store(), g.file(MB));
        g.fault(json!({ "on": "PUT part", "spoil": true }));
        assert!(s.put(KEY, &f, &Meter::default()).is_err());
        assert!(s.list().unwrap().is_empty(), "and it does not stay");
        s.put(KEY, &f, &Meter::default()).unwrap();
        g.calm();
    }

    #[test]
    fn a_broken_download_goes_on() {
        let Some(g) = Stand::new("get") else { return };
        let (s, f) = (g.store(), g.file(9 * MB));
        s.put(KEY, &f, &Meter::default()).unwrap();
        g.fault(json!({ "on": "GET media", "drop": 3 * MB, "times": 2 }));
        g.back(&s, KEY, &f);
        assert!(g.seen("GET /drive/v3/files/") >= 3 && g.state()["log"].to_string().contains("bytes="), "with the rest only");
        g.fault(json!({ "on": "GET media", "code": 503, "times": 99 }));
        assert!(s.get(KEY, &g.dir.join("x"), &Meter::default()).is_err());
        g.calm();
    }

    #[test]
    fn a_full_account_says_so() {
        let Some(g) = Stand::new("quota") else { return };
        g.set(json!({ "quota": MB }));
        let (s, f) = (g.store(), g.file(MB - 5));
        s.put(KEY, &f, &Meter::default()).unwrap();
        let before = g.seen("POST /upload");
        let e = format!("{:#}", s.put("ev/x/2.sncb", &f, &Meter::default()).unwrap_err());
        assert!((e.contains("yer doldu") || e.contains("is full")) && e.contains("storageQuotaExceeded"), "{e}");
        assert_eq!(g.seen("POST /upload"), before + 1, "asking again is no use");
        assert_eq!(s.list().unwrap().len(), 1, "what was there stays");
        g.calm();
    }

    #[test]
    fn stopping_ends_the_upload() {
        let Some(g) = Stand::new("stop") else { return };
        let (s, f, m) = (Arc::new(g.store()), g.file(40 * MB), Arc::new(Meter::default()));
        // Google does not take anything for a while, so there is time to stop.
        g.fault(json!({ "on": "PUT part", "skip": 1, "times": 99, "code": 503 }));
        let w = std::thread::spawn({ let (s, m) = (s.clone(), m.clone()); move || s.put(KEY, &f, &m) });
        while g.seen("PUT /upload") < 2 { std::thread::sleep(Duration::from_millis(5)); }
        m.stop.store(true, Relaxed);
        assert!(w.join().unwrap().is_err());
        assert!(s.list().unwrap().is_empty() && g.state()["uploads"] == 0);
        g.calm();
    }

    #[test]
    fn the_key_is_renewed_and_a_lost_permission_is_told() {
        let Some(g) = Stand::new("token") else { return };
        let (login, account) = g.sign_in().unwrap();
        assert_eq!(account, "deneme@example.com");
        let (s, f) = (Store::Drive(Box::new(Drive::new(g.app(), &login).unwrap())), g.file(700));
        s.put(KEY, &f, &Meter::default()).unwrap();
        g.post("_do", json!({ "expire": true }));
        g.back(&s, KEY, &f);
        assert_eq!(g.seen("POST /token"), 3, "signed in, first key, second key");
        g.fault(json!({ "on": "token", "code": 503, "times": 2 }));
        g.post("_do", json!({ "expire": true }));
        assert_eq!(s.list().unwrap().len(), 1);
        g.post("_do", json!({ "revokeAll": true }));
        let e = format!("{:#}", s.list().unwrap_err());
        assert!(e.contains("yeniden bağlanın") || e.contains("connect again"), "{e}");
        assert!(!e.contains(&login.secret));
        // Signing out: also when it is gone already, and not when Google cannot be asked.
        let (login, _) = g.sign_in().unwrap();
        g.fault(json!({ "on": "revoke", "code": 503, "times": 99 }));
        assert!(revoke(&g.app(), &login).is_err() && g.state()["grants"] == 1);
        g.set(json!({ "faults": [] }));
        revoke(&g.app(), &login).unwrap();
        assert_eq!(g.state()["grants"], 0);
        revoke(&g.app(), &login).unwrap();
        g.calm();
    }

    #[test]
    fn sign_ins_that_go_wrong() {
        let Some(g) = Stand::new("sign") else { return };
        for (mode, tr, en) in [("deny", "izin verilmedi", "not given"), ("noscope", "Drive izni verilmedi", "did not allow Drive")] {
            g.set(json!({ "sign": mode }));
            let e = format!("{:#}", g.sign_in().err().unwrap());
            assert!(e.contains(tr) || e.contains(en), "{mode}: {e}");
        }
        g.set(json!({ "sign": "yes", "mail": "" }));
        assert_eq!(g.sign_in().unwrap().1, "", "no address is no problem");
        // Other knocks at the door end nothing; stopping does.
        let s = SignIn::new(g.app()).unwrap();
        let (back, m) = (s.back.clone(), Arc::new(Meter::default()));
        let w = std::thread::spawn({ let m = m.clone(); move || s.wait(&m).map(|_| ()) });
        let idle = TcpStream::connect(back.strip_prefix("http://").unwrap()).unwrap();
        let ask = |p: &str| ureq::get(format!("{back}{p}")).config().http_status_as_error(false).build().call().unwrap().status().as_u16();
        assert_eq!((ask("/?state=x&code=y"), ask("/?code=y"), ask("/favicon.ico"), ask("/?error=access_denied&state=")), (400, 400, 404, 400));
        assert!(!w.is_finished());
        drop(idle);
        m.stop.store(true, Relaxed);
        assert!(w.join().unwrap().is_err() && TcpStream::connect(back.strip_prefix("http://").unwrap()).is_err(), "the door is shut");
        g.calm();
    }
}
