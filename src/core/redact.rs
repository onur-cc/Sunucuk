//! Takes private things out of text that may end up in public. When in doubt, it goes.
//! It knows some values by heart (passwords of the settings, everything in `.env` files) and the rest by its looks.
use crate::i18n::t;
use regex::{Captures, Regex};
use std::{collections::HashMap, sync::OnceLock};

macro_rules! re { ($s:expr) => {{ static R: OnceLock<Regex> = OnceLock::new(); R.get_or_init(|| Regex::new($s).expect("fixed pattern")) }} }

/// What the user decided to leave in.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Keep { pub names: bool, pub sql: bool }

#[derive(Clone, Debug, Default)]
pub struct Known {
    /// Passwords, keys and all values of `.env` files.
    pub secrets: Vec<String>,
    pub users: Vec<String>,
    pub computers: Vec<String>,
    /// Folder name of each project and its addresses, in the order they are numbered.
    pub sites: Vec<(String, Vec<String>)>,
    pub databases: Vec<String>,
    /// Folders that are shown by a label, e.g. "[www]"; that one holds the projects.
    pub roots: Vec<(String, String)>,
    /// What follows the project's name in an address, ".test".
    pub host_end: String,
}

pub const WWW: &str = "[www]";

/// Words that say nothing about anybody. As a site's name, a user or a value in `.env` they are left alone in running text.
const PLAIN: &[&str] = &["admin", "administrator", "alert", "api", "app", "array", "auto", "bin", "bool", "client", "cookie", "critical", "daily", "data", "database", "debug", "default", "demo", "development", "dev", "emergency", "error", "etc", "false", "file", "guest",
    "home", "http", "https", "index", "info", "laravel", "lax", "local", "localhost", "log", "logs", "main", "memcached", "meilisearch", "mailpit", "mongodb", "mariadb", "mysql", "new", "nginx", "apache", "none", "null", "off", "old", "pgsql", "php", "phpredis", "postgres", "postgresql",
    "predis", "production", "public", "pusher", "redis", "reverb", "root", "server", "session", "single", "site", "smtp", "sqlite", "stack", "staging", "storage", "strict", "sunucuk", "sync", "system", "test", "testing", "tls", "ssl", "tmp", "true", "user", "users", "utf8", "utf8mb4", "utf8mb4_unicode_ci",
    "utf8mb4_0900_ai_ci", "vendor", "vite", "warning", "web", "windows", "www", "yes", "no", "nodejs", "node", "python", "composer", "git", "adminer", "heidisql", "phpmyadmin", "seaweedfs", "dbgate", "dbeaver", "compass", "sqlitebrowser", "bun", "deno", "symfony", "wpcli", "s3", "ngrok", "cloudflared", "europe/istanbul", "utc", "null://null", "en_us", "tr_tr"];

pub fn is_plain(word: &str) -> bool { let w = fold(word); PLAIN.contains(&w.as_str()) }

/// Lower case; the four Turkish forms of "i" are one.
fn fold_char(c: char) -> char { match c { 'İ' | 'I' | 'ı' => 'i', c => c.to_lowercase().next().unwrap_or(c) } }
fn fold(s: &str) -> String { s.chars().map(fold_char).collect() }

// ---- Words known by heart -----------------------------------------------------------------------

struct Word { text: Vec<char>, to: String, /** Also inside other words. */ anywhere: bool }

#[derive(Default)]
struct Words { list: Vec<Word>, by_first: HashMap<char, Vec<usize>> }

impl Words {
    fn add(&mut self, text: &str, to: &str, anywhere: bool) {
        for form in spellings(text) {
            let form: Vec<char> = form.chars().map(fold_char).collect();
            let Some(first) = form.first().copied() else { continue };
            if self.list.iter().any(|w| w.text == form) { continue; }
            self.list.push(Word { text: form, to: to.into(), anywhere });
            let list = &self.list;
            let ids = self.by_first.entry(first).or_default();
            ids.push(list.len() - 1);
            // The longest wins: "shop-admin" before "shop".
            ids.sort_by_key(|i| std::cmp::Reverse(list[*i].text.len()));
        }
    }

    fn apply(&self, s: &str) -> String {
        if self.list.is_empty() { return s.into(); }
        let c: Vec<char> = s.chars().collect();
        let mut out = String::with_capacity(s.len());
        let mut i = 0;
        // The "n" of a written "\n" is not part of the word after it.
        let before = |i: usize| i == 0 || !c[i - 1].is_alphanumeric() || i > 1 && c[i - 2] == '\\' && matches!(c[i - 1], 'n' | 'r' | 't');
        while i < c.len() {
            let hit = self.by_first.get(&fold_char(c[i])).and_then(|ids| ids.iter().map(|k| &self.list[*k]).find(|w| {
                let end = i + w.text.len();
                end <= c.len() && w.text.iter().zip(&c[i..end]).all(|(a, b)| *a == fold_char(*b))
                    && (w.anywhere || (!c[i].is_alphanumeric() || before(i)) && (!c[end - 1].is_alphanumeric() || end == c.len() || !c[end].is_alphanumeric()))
            }));
            match hit { Some(w) => { out += &w.to; i += w.text.len(); } None => { out.push(c[i]); i += 1; } }
        }
        out
    }
}

/// The same value as it stands in addresses, JSON and HTML.
fn spellings(s: &str) -> Vec<String> {
    let mut v = vec![s.to_string()];
    let mut more = |x: String| if x != s && !v.contains(&x) { v.push(x); };
    let percent = |keep: &str| s.bytes().map(|b| if b.is_ascii_alphanumeric() || keep.as_bytes().contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect::<String>();
    more(percent("-_.~"));
    more(percent("-_.~/:@"));
    more(percent("-_.~ ").replace(' ', "+"));
    let json = serde_json::to_string(s).unwrap_or_default();
    let json = json.get(1..json.len().saturating_sub(1)).unwrap_or("").to_string();
    more(json.replace('/', "\\/"));
    more(json.chars().map(|c| if c.is_ascii() { c.to_string() } else { let mut b = [0; 2]; c.encode_utf16(&mut b).iter().map(|u| format!("\\u{u:04x}")).collect() }).collect());
    more(json);
    more(s.replace('\'', "\\'"));
    for quote in ["&#039;", "&#39;"] { more(s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('\'', quote)); }
    v
}

// ---- The redactor -------------------------------------------------------------------------------

struct Marks { hidden: &'static str, mail: &'static str, user: &'static str, pc: &'static str, address: &'static str, values: &'static str, database: &'static str, project: &'static str }

pub struct Redactor { keep: Keep, m: Marks, secrets: Words, people: Words, names: Words, sites: Vec<String>, roots: Vec<(Regex, String)>, hosts: Regex,
    /// Inside a statement or message that goes on in the next lines.
    open: bool }

/// Where the readable part of a line goes on after a statement or a project's own message.
fn resume(s: &str) -> Option<usize> {
    re!(r#"\{"exception":"\[object\] |\)+ at (?:[A-Za-z]:|/)[^:"]+:\d+\)| in (?:[A-Za-z]:|/)[^:"]+(?::\d+| on line \d+)|" while |', referer"#).find(s).map(|m| m.start())
}

/// The first line of a new entry, whatever program wrote it.
pub fn is_head(l: &str) -> bool {
    re!(r#"^\s*(?:\[?\d{4}[-/]\d\d[-/]\d\d|\[[A-Z][a-z]{2} [A-Z][a-z]{2} |\[\d\d-[A-Z][a-z]{2}-\d{4}|\d\d:\d\d:\d\d|\d+:[A-Z] \d|time="|\{"t":|#\d+ |\[stacktrace\]|Stack trace:|\s*thrown in |PHP [A-Z])"#).is_match(l)
}

/// PHP's own messages of its error log. What a project wrote there itself can be anything, so it stays out.
pub fn php_engine_only(text: &str) -> String {
    let (mut out, mut own): (Vec<&str>, bool) = (vec![], true);
    let left_out = t("[bir projenin kendi yazdığı satırlar çıkarıldı]", "[lines written by a project were left out]");
    for l in text.lines() {
        let ok = match re!(r"^\[\d\d-[A-Z][a-z]{2}-\d{4} [\d:]+(?: [^\]]+)?\] ?(.*)$").captures(l) {
            Some(c) => { own = re!(r"^(?:PHP [A-Z][A-Za-z ]+:|Xdebug|PHP Startup|PHP Stack trace|PHP +\d+\. )").is_match(&c[1]); own }
            None => own && re!(r"^(?:Stack trace:|#\d+ |\s+thrown in )").is_match(l),
        };
        if ok { out.push(l); } else if out.last() != Some(&left_out) { out.push(left_out); }
    }
    out.join("\n")
}

/// "dbPassword", "DB_PASSWORD", "db.password", "[password]" → db, password
fn parts(key: &str) -> Vec<String> {
    let (mut v, mut last) = (vec![String::new()], ' ');
    for c in key.chars() {
        if !c.is_alphanumeric() || c.is_uppercase() && last.is_lowercase() { v.push(String::new()); }
        if c.is_alphanumeric() { v.last_mut().unwrap().push(match fold_char(c) { 'ş' => 's', 'ç' => 'c', 'ğ' => 'g', 'ü' => 'u', 'ö' => 'o', c => c }); }
        last = c;
    }
    v.retain(|p| !p.is_empty());
    v
}

fn secret_key(key: &str) -> bool {
    let p = parts(key);
    const INSIDE: &[&str] = &["password", "passwd", "passphrase", "passcode", "parola", "sifre", "secret", "token", "credential", "apikey", "accesskey", "privatekey", "authoriz", "gizli", "anahtar", "signature", "webhook", "cookie", "crypt"];
    const WHOLE: &[&str] = &["pass", "pw", "pwd", "key", "keys", "auth", "sid", "sig", "pin", "otp", "cvv", "cvc", "csrf", "xsrf", "jwt", "session", "sessionid", "salt", "nonce", "bearer", "dsn", "hash", "iban", "tckn", "tc", "ssn", "card", "kart", "login", "uid", "user", "username", "userid",
        "kullanici", "email", "mail", "eposta", "phone", "telefon", "tel", "gsm", "mobile", "cert", "certificate", "code", "state", "oauth", "sas", "license", "lisans"];
    let whole = p.concat();
    INSIDE.iter().any(|w| whole.contains(w)) || p.iter().any(|x| WHOLE.contains(&x.as_str()) || x.ends_with("pass"))
}

/// Fields of a person; only counted where the key stands in quotes or brackets, as in dumped data.
fn personal_key(key: &str) -> bool {
    parts(key).iter().any(|x| ["name", "ad", "adi", "isim", "soyad", "soyadi", "surname", "firstname", "lastname", "fullname", "address", "adres", "city", "sehir", "birthday", "birth", "dogum", "note", "notes", "message", "mesaj", "body", "subject", "konu", "to", "from", "cc", "bcc", "company", "firma"].contains(&x.as_str()))
}

/// Letters and digits change places far more often in a key than in any name.
fn noisy(s: &str) -> bool {
    let (mut n, mut turns, mut digits, mut last) = (0usize, 0usize, 0usize, ' ');
    for c in s.chars() {
        if c.is_ascii_alphanumeric() {
            n += 1;
            digits += usize::from(c.is_ascii_digit());
            let kind = |c: char| if c.is_ascii_digit() { 'd' } else if c.is_ascii_uppercase() { 'u' } else { 'l' };
            // A capital at the start of a word is no change.
            if last.is_ascii_alphanumeric() && kind(last) != kind(c) && (kind(last), kind(c)) != ('u', 'l') { turns += 1; }
        }
        last = c;
    }
    let hex = n >= 32 && s.chars().all(|c| c.is_ascii_hexdigit() || c == '-');
    hex || n >= 16 && turns * 100 >= n * if digits > 0 { 21 } else { 28 }
}

/// Hosts whose addresses are public downloads and pages.
fn public_host(h: &str) -> bool {
    ["php.net", "nginx.org", "apachelounge.com", "apache.org", "mysql.com", "mariadb.org", "mariadb.com", "postgresql.org", "enterprisedb.com", "mongodb.com", "mongodb.org", "redis.io", "nodejs.org", "python.org", "getcomposer.org", "packagist.org", "adminer.org", "heidisql.com", "ngrok.com", "xdebug.org", "laravel.com",
        "phpmyadmin.net", "dbgate.org", "dbeaver.io", "sqlitebrowser.org", "bun.sh", "deno.com", "wp-cli.org", "symfony.com", "wordpress.org", "npmjs.org", "npmjs.com", "meilisearch.com", "git-scm.com", "microsoft.com", "rust-lang.org", "github.com", "githubusercontent.com"].iter().any(|p| h == *p || h.ends_with(&format!(".{p}")))
}

fn local_host(h: &str) -> bool { h == "localhost" || h.starts_with("127.") || h == "0.0.0.0" || h == "[::1]" || h == "::1" }

impl Redactor {
    pub fn new(known: &Known, keep: Keep) -> Self {
        let m = Marks { hidden: t("[gizli]", "[hidden]"), mail: t("[e-posta]", "[e-mail]"), user: t("[kullanıcı]", "[user]"), pc: t("[bilgisayar]", "[computer]"), address: t("[adres]", "[address]"),
            values: t("[değerler çıkarıldı]", "[values left out]"), database: t("[veritabanı]", "[database]"), project: t("[projenin kendi mesajı]", "[message of a project]") };
        let (mut secrets, mut people) = (Words::default(), Words::default());
        for s in known.secrets.iter().filter(|s| s.chars().count() > 1) { secrets.add(s, m.hidden, s.chars().count() >= 8); }
        for (list, to) in [(&known.users, m.user), (&known.computers, m.pc)] { for s in list.iter().filter(|s| s.chars().count() > 1 && !is_plain(s)) { people.add(s, to, false); } }
        let mut roots: Vec<&(String, String)> = known.roots.iter().collect();
        roots.sort_by_key(|r| std::cmp::Reverse(r.0.len()));
        let roots = roots.into_iter().filter_map(|(path, label)| {
            let steps: Vec<String> = path.split(['\\', '/']).filter(|p| !p.is_empty()).map(regex::escape).collect();
            (!steps.is_empty()).then(|| Regex::new(&format!(r"(?i){}", steps.join(r"[\\/]+"))).ok()).flatten().map(|r| (r, label.clone()))
        }).collect();
        let ends: Vec<String> = // Also the endings a project may have had before.
            [known.host_end.as_str(), ".test", ".localhost", ".local", ".lan", ".loc"].iter().filter(|e| e.len() > 1).map(|e| regex::escape(e)).collect();
        let hosts = Regex::new(&format!(r"(?i)((?:[\p{{L}}\p{{N}}_-]+\.)*[\p{{L}}\p{{N}}_-]+)({})\b", ends.join("|"))).expect("escaped pattern");
        let mut r = Self { keep, m, secrets, people, names: Words::default(), sites: vec![], roots, hosts, open: false };
        if !keep.names {
            for (name, addresses) in &known.sites {
                let to = r.site(name);
                for a in addresses {
                    let end = a.find('.').map_or("", |i| &a[i..]);
                    let own = !known.host_end.is_empty() && a.ends_with(&known.host_end);
                    r.names.add(a, &if own { format!("{to}{}", known.host_end) } else if [".test", ".localhost"].contains(&end) { format!("{to}{end}") } else { to.clone() }, false);
                }
            }
            for (i, d) in known.databases.iter().filter(|d| !is_plain(d)).enumerate() { r.names.add(d, &format!("db-{}", i + 1), false); }
        }
        r
    }

    /// "site-3" for a project's name; an unknown one, e.g. of a deleted project, gets the next number.
    pub fn site(&mut self, name: &str) -> String {
        if self.keep.names { return name.into(); }
        let slug = |s: &str| crate::sites::slug(s);
        if let Some(i) = self.sites.iter().position(|s| fold(s) == fold(name) || !slug(s).is_empty() && slug(s) == slug(name)) { return format!("site-{}", i + 1); }
        self.sites.push(name.into());
        let to = format!("site-{}", self.sites.len());
        if !is_plain(name) && name.chars().count() > 1 {
            for form in [name.to_string(), slug(name), slug(name).replace('-', "_")] { if form.len() > 1 && !is_plain(&form) { self.names.add(&form, &to, false); } }
        }
        to
    }

    pub fn text(&mut self, s: &str) -> String {
        let s = crate::svclog::plain(s);
        // Characters nobody sees could hide something from the patterns.
        let s: String = s.chars().filter(|c| !c.is_control() || matches!(c, '\n' | '\t')).filter(|c| !matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2064}' | '\u{feff}' | '\u{ad}')).collect();
        let s = self.secrets.apply(&s);
        let s = re!(r"(?s)-----BEGIN [^-\n]*-----.*?(?:-----END [^-\n]*-----|\z)").replace_all(&s, self.m.hidden).into_owned();
        // The end of a key whose beginning was cut away.
        let s = re!(r"(?s)\A(?:[A-Za-z0-9+/=]*\n)*?[A-Za-z0-9+/=]*\n?-----END [^-\n]*-----").replace(&s, self.m.hidden).into_owned();
        self.open = false;
        let mut out: Vec<String> = vec![];
        for l in s.lines() {
            let mut l = l;
            if self.open {
                if is_head(l) { self.open = false; } else if let Some(i) = resume(l) { self.open = false; l = &l[i..]; } else { continue; }
            }
            out.push(self.line(l));
        }
        out.join("\n")
    }

    /// Once more over the finished text, with every name met on the way.
    pub fn last(&self, s: &str) -> String { self.people.apply(&self.names.apply(&self.secrets.apply(s))) }

    fn line(&mut self, l: &str) -> String {
        const MOST: usize = 1500;
        let mut s: String = l.chars().take(16_000).collect();
        s = self.messages(&s);
        s = re!(r"(#\d+ (?:[^#]*?\(\d+\)|\[internal function\]|\{main\}): ?[^(\s]*\()(?:[^\\]|\\[^n]|\\n[^#])*").replace_all(&s, "$1…)").into_owned();
        if !self.keep.sql { s = self.sql(&s); }
        s = self.requests(&s);
        s = self.addresses(&s);
        s = self.keyed(&s);
        s = self.accounts(&s);
        s = self.paths(&s);
        if !self.keep.names { s = self.site_names(&s); }
        s = self.people.apply(&s);
        s = self.shapes(&s);
        s = self.secrets.apply(&s);
        if s.chars().count() > MOST { s = s.chars().take(MOST).collect::<String>() + " …"; }
        s
    }

    /// "PHP message: …" of the web servers: only what PHP itself says stays.
    fn messages(&mut self, s: &str) -> String {
        const MARK: &str = "PHP message: ";
        let Some(i) = s.find(MARK) else { return s.into() };
        let (head, rest) = s.split_at(i + MARK.len());
        let next = rest.find("; PHP message: ").map(|n| n + 2);
        let end = next.or_else(|| rest.rfind("\" while ")).or_else(|| rest.rfind("', referer")).or_else(|| rest.ends_with('\'').then(|| rest.len() - 1));
        let (own, tail) = rest.split_at(end.unwrap_or(rest.len()));
        let keep = re!(r"^PHP [A-Z][A-Za-z ]+:").is_match(own);
        if !keep && end.is_none() { self.open = true; }
        format!("{head}{}{}", if keep { own } else { self.m.project }, self.messages(tail))
    }

    fn sql(&mut self, s: &str) -> String {
        let v = self.m.values;
        let mut s = re!(r"(?i)(Duplicate entry ').*?(' for key)").replace_all(s, |c: &Captures| format!("{}{v}{}", &c[1], &c[2])).into_owned();
        s = re!(r#"(?i)((?:incorrect|invalid|truncated)[\w ]* value: ')(?:.*?(' for |' in )|.*)"#).replace_all(&s, |c: &Captures| format!("{}{v}{}", &c[1], c.get(2).map_or("", |x| x.as_str()))).into_owned();
        s = re!(r"(?i)(near ['\x22]).*?(['\x22] at line \d+|['\x22]: syntax error)").replace_all(&s, |c: &Captures| format!("{}{v}{}", &c[1], &c[2])).into_owned();
        s = re!(r"(Key \([^)]*\)=\().*?(\) )").replace_all(&s, |c: &Captures| format!("{}{v}{}", &c[1], &c[2])).into_owned();
        s = re!(r"(Failing row contains \().*").replace_all(&s, |c: &Captures| format!("{}{v})", &c[1])).into_owned();
        s = re!(r#"(?i)(invalid input (?:syntax|value) for [\w ]+: ").*"#).replace_all(&s, |c: &Captures| format!("{}{v}\"", &c[1])).into_owned();
        if let Some(m) = re!(r"(?i)syntax to use near '").find(&s) && !s[m.end()..].contains(v) { self.open = true; s.truncate(m.end()); s += v; return s; }
        let start = re!(r#"(?i)\bSQL: |\b(?:STATEMENT|QUERY|statement|execute [^:]*):  ?|\b(?:insert|replace)\s+(?:\w+\s+){0,2}into\b|\bupdate\s+(?:\w+\s+)?[`"\[\]\w.]+\s+set\b|\bdelete\s+from\b|\bselect\s.*\sfrom\b|\b(?:alter|create)\s+(?:user|role)\b|\bset\s+password\b|\bcall\s+[\w`.]+\s*\("#);
        let Some(m) = start.find(&s) else { return s };
        // The kind of statement and its table say enough.
        let verb = re!(r"(?i)^\s*(?:SQL: |[a-z]+: *)?(?:insert|replace|update|delete|select|alter|create|set|call)\b").find(&s[m.start()..]).map_or(0, |v| v.end());
        let from = m.start() + verb;
        let cut = re!(r"(?i)\s(?:values?|set|where|having|limit|on|like|returning|identified|with|using|password|union|as)\b|[(']|=").find(&s[from..]).map_or(s.len(), |c| from + c.start());
        // The columns of an insert are no values.
        let columns = re!(r"^\s*\([`\x22\w\s,.]*\)\s*(?i:values?|select|returning)\b").find(&s[cut..]).filter(|_| re!(r"(?i)\binto\b").is_match(&s[m.start()..cut])).map(|c| cut + c.end());
        let cut = columns.unwrap_or(cut);
        let (head, tail) = (s[..cut].trim_end().to_string(), s[cut..].to_string());
        if tail.trim().is_empty() { return s; }
        match resume(&tail) {
            Some(i) => { let after = self.sql(&tail[i..]); format!("{head} {v}{}{after}", if after.starts_with([')', ' ', '"', '\'']) { "" } else { " " }) }
            None => { self.open = true; format!("{head} {v}") }
        }
    }

    fn requests(&self, s: &str) -> String {
        let s = re!(r#"\b(GET|POST|PUT|PATCH|DELETE|HEAD|OPTIONS)( +)/[^\s"']+"#).replace_all(s, "$1$2/…");
        let s = re!(r#"(?i)(referr?er: ?)(?:"[^"]*"|.*)"#).replace_all(&s, |c: &Captures| format!("{}{}", &c[1], self.m.address));
        let s = re!(r#"\?[\w.%\[\]~-]+=[^\s"'<>]*"#).replace_all(&s, "?…");
        re!(r#"(?i)(open\(\) |script |rewritten data: |requesting )"/[^"]*""#).replace_all(&s, "$1\"/…\"").into_owned()
    }

    fn addresses(&self, s: &str) -> String {
        // With a login: the whole address goes, up to the next space, because a password can hold any character.
        let s = re!(r"\b([A-Za-z][A-Za-z0-9+.-]{1,20}):(?:\\?/){2}\S*@\S*").replace_all(s, |c: &Captures| format!("{}://{}", &c[1], self.m.address));
        re!(r#"\b([A-Za-z][A-Za-z0-9+.-]{1,20}):(?:\\?/){2}((?:\[[0-9A-Fa-f:]+\]|[^\s"'<>`|/\\:?#,;)\[\]]+))(:\d+)?((?:\\?/)[^\s"'<>`|,;)\]?#]*)?([?#][^\s"'<>`|)]*)?"#).replace_all(&s, |c: &Captures| {
            let (host, port, path) = (fold(&c[2]), c.get(3).map_or("", |p| p.as_str()), c.get(4).map_or("", |p| p.as_str()));
            let ours = self.hosts.is_match(&host);
            if public_host(&host) {
                // A repository can be anybody's; only downloads are of use here.
                let open = !host.contains("github") || path.contains("/releases/");
                return format!("{}://{host}{port}{}", &c[1], if open { path } else { "/…" });
            }
            if local_host(&host) || ours { return format!("{}://{}{port}{}", &c[1], &c[2], if path.len() > 1 { "/…" } else { path }); }
            format!("{}://{}", &c[1], self.m.address)
        }).into_owned()
    }

    /// "name = value" in all its forms, where the name says that the value is private.
    fn keyed(&self, s: &str) -> String {
        let hidden = self.m.hidden;
        let named = |k: &str| secret_key(k) || personal_key(k);
        // serialize() of PHP, and XML that names the key in an attribute.
        let s = re!(r#"(s:\d+:\\?"([^"\\]+)\\?";s:\d+:)\\?".*?\\?";"#).replace_all(s, |c: &Captures| if named(&c[2]) { format!("{}{hidden};", &c[1]) } else { c[0].into() });
        let s = re!(r#"(?i)\b((?:name|key)=["']([^"']+)["']\s+(?:value|content)=)["'][^"']*["']"#).replace_all(&s, |c: &Captures| if named(&c[2]) { format!("value={hidden}") } else { c[0].into() });
        let s = &*s;
        let mut out = String::with_capacity(s.len());
        let mut at = 0;
        while let Some(c) = re!(r#"([\[(]?)([\p{L}\p{N}_$][\p{L}\p{N}_.$-]*)([\])]?)(\\*["'`]?)([\])]?)(\s*(?:=>|:=|=|:)\s*)"#).captures_at(s, at) {
            let (all, key, sep) = (c.get(0).unwrap(), &c[2], c[6].trim());
            let quoted = c[4].ends_with(['"', '\'']) || !c[3].is_empty() || !c[5].is_empty();
            let rest = &s[all.end()..];
            // "::" and "://" are no assignments.
            if !(secret_key(key) || quoted && personal_key(key)) || sep == ":" && rest.starts_with(':') || rest.starts_with("//") || rest.trim_start_matches('(').starts_with(self.m.values) {
                // The value may be a key itself: "attributes: password=x".
                out += &s[at..all.end()];
                at = all.end();
                continue;
            }
            if rest.starts_with(hidden) {
                out += &s[at..all.end()];
                out += hidden;
                at = all.end() + rest.find(char::is_whitespace).unwrap_or(rest.len());
                continue;
            }
            let (len, value) = value(rest, sep, key, quoted, s[..all.start()].trim().is_empty());
            out += &s[at..all.end()];
            let say = harmless(value, key);
            out += if say { &rest[..len] } else { hidden };
            at = all.end() + len;
        }
        out += &s[at..];
        let s = re!(r"(?i)\b((?:proxy-)?authorization|(?:set-)?cookie)\b([^\w\[]{1,6})([^\[\s].*)").replace_all(&out, |c: &Captures| format!("{}{}{hidden}", &c[1], &c[2]));
        let s = re!(r"(?i)\b(bearer|basic|digest)(\s+)[A-Za-z0-9+/=._~-]{8,}").replace_all(&s, |c: &Captures| format!("{}{}{hidden}", &c[1], &c[2]));
        // Command lines: --password x, -px, -u name:x
        let s = re!(r#"(--?[A-Za-z][\w-]*)(\s+)("[^"]*"|'[^']*'|[^\s-]\S*)"#).replace_all(&s, |c: &Captures| if secret_key(&c[1]) { format!("{}{}{hidden}", &c[1], &c[2]) } else { c[0].into() });
        let s = re!(r"(?i)\b((?:mysql\w*|mariadb[\w-]*|sshpass|plink|pscp)(?:\.exe)?\b.*?\s-p)(\S+)").replace_all(&s, |c: &Captures| format!("{}{hidden}", &c[1]));
        let s = re!(r"(\s-(?:u|U)\s*)[^\s:]+:\S+").replace_all(&s, |c: &Captures| format!("{}{hidden}", &c[1]));
        // The user and, at the end, the database.
        let s = re!(r"(?i)\b((?:mysql\w*|mariadb[\w-]*|psql|pg_dump\w*)(?:\.exe)?\b[^;|&]*?\s-u\s*)([^\s;|&\[]+)").replace_all(&s, |c: &Captures| if is_plain(&c[2]) || &c[2] == "root" { c[0].into() } else { format!("{}{}", &c[1], self.m.user) });
        let s = re!(r"(?i)\b((?:mysql\w*|mariadb[\w-]*)(?:\.exe)?\b[^;|&]*?\s-p\S*\s+)([\p{L}\p{N}_$][\p{L}\p{N}_$-]*)").replace_all(&s, |c: &Captures| if self.keep.names { c[0].into() } else { format!("{}{}", &c[1], self.m.database) });
        let s = re!(r"(?i)\b(user id|user name|uid)(\s*=\s*)([^\s;,\[]+)").replace_all(&s, |c: &Captures| format!("{}{}{}", &c[1], &c[2], self.m.user));
        let s = re!(r"(?i)\b(password for )([^\s:'\x22\[]+)(:)").replace_all(&s, |c: &Captures| format!("{}{}{}", &c[1], self.m.user, &c[3]));
        let s = re!(r"(?i)\b(redis-cli\b[^;|&]*?\s-a\s+|login\b[^;|&]*?\s-p\s+)(\S+)").replace_all(&s, |c: &Captures| format!("{}{hidden}", &c[1]));
        let s = re!(r"(?i)\b(login\b[^;|&]*?\s-u\s+)([^\s\[]+)").replace_all(&s, |c: &Captures| format!("{}{}", &c[1], self.m.user));
        // Without quotes: "parola Kedi12", "password is Kedi12", "the password for x: Kedi12".
        let s = re!(r"(?i)\b((?:password|passwd|passphrase|parola\w*|şifre\w*|sifre\w*|token)(?:\s+(?:is|was|to|olarak))?\s+)([^\s'\x22`(\[\\/]{4,})").replace_all(&s, |c: &Captures| if c[2].chars().any(|c| c.is_ascii_digit()) { format!("{}{hidden}", &c[1]) } else { c[0].into() });
        let s = re!(r"(?i)\b((?:password|passwd|passphrase|parola\w*|şifre\w*|sifre\w*)\b[^:=\x22]{1,40}[:=]\s+)([^\s\[]\S*)").replace_all(&s, |c: &Captures| if harmless(&c[2], "") { c[0].into() } else { format!("{}{hidden}", &c[1]) });
        // "password is 'x'", "IDENTIFIED BY 'x'", PASSWORD('x')
        let s = re!(r#"(?i)((?:password|passwd|pass phrase|parola\w*|şifre\w*|sifre\w*|secret|token|api key|identified (?:with \S+ )?by|passphrase|anahtar\w*)(?:\s+(?:is|was|as|by|to|olarak))?\s*[( ]\s*)("[^"]*"|'[^']*'|`[^`]*`)"#)
            .replace_all(&s, |c: &Captures| if c[2].chars().any(char::is_alphanumeric) { format!("{}{hidden}", &c[1]) } else { c[0].into() });
        let s = re!(r"(?i)<(\w[\w:.-]*)>([^<]+)</").replace_all(&s, |c: &Captures| if secret_key(&c[1]) || personal_key(&c[1]) { format!("<{}>{hidden}</", &c[1]) } else { c[0].into() });
        // phpdotenv shows the line it could not read.
        re!(r"(?i)(failed to parse dotenv file\.? .*? at \[).*").replace_all(&s, |c: &Captures| format!("{}{hidden}]", &c[1])).into_owned()
    }

    /// E-mail addresses and the names of accounts and databases in messages of database servers.
    fn accounts(&self, s: &str) -> String {
        let fine = |n: &str| is_plain(n) || n.is_empty();
        let s = re!(r"(?i)\buser (['`\x22])([^'`\x22]*)['`\x22]@['`\x22]([^'`\x22]*)['`\x22]").replace_all(s, |c: &Captures| {
            let q = &c[1];
            format!("user {q}{}{q}@{q}{}{q}", if fine(&c[2]) { &c[2] } else { self.m.user }, if local_host(&c[3]) || &c[3] == "%" { &c[3] } else { self.m.pc })
        });
        let s = re!(r#"(?i)\b(user|role|login|username|kullanıcı|account|owner)(\s+)(\\?["'`])([^"'`\\]+)(\\?["'`])"#).replace_all(&s, |c: &Captures| format!("{}{}{}{}{}", &c[1], &c[2], &c[3], if fine(&c[4]) { &c[4] } else { self.m.user }, &c[5]));
        let s = re!(r"[^\s@'\x22`<>()\[\]{},;:=|]+@[\w.-]+:[^\s'\x22]+").replace_all(&s, self.m.address);
        let s = re!(r"[^\s@'\x22`<>()\[\]{},;:=|/\\]+(?:@|%40|&#64;|\\u0040)[\p{L}\p{N}][\p{L}\p{N}.-]*").replace_all(&s, self.m.mail);
        let s = re!(r#"(?i)\b(subject["']?\s*[:=]\s*\\?["'])[^"'\\]+"#).replace_all(&s, |c: &Captures| format!("{}{}", &c[1], self.m.hidden));
        if self.keep.names { return s.into_owned(); }
        let s = re!(r#"(?i)\b(authenticationDatabase|database|dbname|db|ns|namespace)(["']?\s*[:=]\s*["'])([^"']+)"#).replace_all(&s, |c: &Captures| format!("{}{}{}", &c[1], &c[2], if fine(&c[3]) || c[3].starts_with('[') { &c[3] } else { self.m.database }));
        let s = re!(r#"(?i)\b(database|schema|veritabanı)(\s+)(\\?["'`])([^"'`\\]+)(\\?["'`])"#).replace_all(&s, |c: &Captures| format!("{}{}{}{}{}", &c[1], &c[2], &c[3], if fine(&c[4]) || ["information_schema", "performance_schema", "sys"].contains(&&c[4]) { &c[4] } else { self.m.database }, &c[5]));
        re!(r"(?i)\b(table )(['`\x22])(\.[\\/])?([^'`\x22.\\/]+)([.\\/])").replace_all(&s, |c: &Captures| format!("{}{}{}{}{}", &c[1], &c[2], c.get(3).map_or("", |x| x.as_str()), if fine(&c[4]) { &c[4] } else { self.m.database }, &c[5])).into_owned()
    }

    fn paths(&mut self, s: &str) -> String {
        let mut s = s.to_string();
        for (r, label) in &self.roots {
            let text = s.clone();
            s = r.replace_all(&text, |c: &Captures| {
                let m = c.get(0).unwrap();
                let whole = !text[m.end()..].starts_with(|c: char| c.is_alphanumeric() || matches!(c, '-' | '_' | '~')) && !text[..m.start()].ends_with(|c: char| c.is_alphanumeric());
                if whole { label.clone() } else { m.as_str().into() }
            }).into_owned();
        }
        // The folder below [www] is a project, also one that is no longer there.
        if !self.keep.names {
            let (mut out, mut at) = (String::new(), 0);
            while let Some(c) = re!(r#"\[www\]([\\/]+)((?:[^\\/:*?"'<>|]+)(?:[\\/])|[^\\/\s:*?"'<>|,;()]+)"#).captures_at(&s, at) {
                let m = c.get(2).unwrap();
                let (name, end) = match m.as_str().strip_suffix(['\\', '/']) { Some(n) => (n, m.end() - 1), None => (m.as_str(), m.end()) };
                let file = end == m.end() && re!(r"\.(?:php|html?|css|js|txt|ico|json)$").is_match(name);
                out += &s[at..m.start()];
                out += &if file { "….".to_string() + name.rsplit('.').next().unwrap_or("") } else { self.site(name.trim_end_matches('.')) };
                at = end;
            }
            s = out + &s[at..];
        }
        // Code may be named, but an upload is called "ayse-yilmaz.pdf".
        let s = re!(r#"(\[www\][\\/]+[^\\/"'<>|:*?]+)((?:[\\/]+[^\\/"'<>|:*?\s,;()]*)+)"#).replace_all(&s, |c: &Captures| {
            let (dir, last) = c[2].rsplit_once(['\\', '/']).unwrap_or(("", &c[2]));
            if last.is_empty() || re!(r"(?i)^(?:[\w.-]+\.(?:php|phtml|[cm]?jsx?|tsx?|vue|s?css|html?|conf|ini|log|lock|json|ya?ml|sqlite)|\.[\w.]+|artisan|public|vendor|storage|bootstrap|config|resources|cache|views|sessions|node_modules|wp-\w+)\.?$").is_match(last) { return c[0].into(); }
            let sep = if c[2].starts_with('/') { "/" } else { "\\" };
            let end = last.rsplit_once('.').filter(|e| (1..6).contains(&e.1.len()) && e.1.is_ascii()).map_or(String::new(), |e| format!(".{}", e.1));
            format!("{}{sep}{}…{end}", &c[1], if dir.is_empty() { "" } else { "…" }.to_string() + if dir.is_empty() { "" } else { sep })
        }).into_owned();
        let s = re!(r#"[A-Za-z]:(?:[\\/]+[^\\/:*?"<>|]*)+"#).replace_all(&s, |c: &Captures| {
            let m = c.get(0).unwrap();
            if s[..m.start()].ends_with(|c: char| c.is_alphanumeric()) { return m.as_str().into(); }
            self.path(m.as_str())
        }).into_owned();
        let s = re!(r"(?i)([\\/](?:users|home|documents and settings)[\\/]+)([^\\/:*?\x22'<>|\s\[\]]+)").replace_all(&s, |c: &Captures| format!("{}{}", &c[1], self.m.user));
        // A home folder in the spelling of Git Bash or Linux.
        let s = re!(r"(?i)(/(?:users|home)/\[[^\]]+\]/)(?:[^/\s'\x22:]+/)+").replace_all(&s, "$1…/");
        let s = re!(r"(OneDrive - )[^\\/:]+").replace_all(&s, |c: &Captures| format!("{}{}", &c[1], self.m.hidden));
        re!(r"(^|[\s'\x22=(])(\\\\(?:\\\\)?)[\w.$-]+((?:\\+)[^\\/:*?\x22'<>|]*)*").replace_all(&s, |c: &Captures| format!("{}{}{}\\…", &c[1], &c[2], self.m.pc)).into_owned()
    }

    /// An absolute path outside the folders we know: its drive and, for programs and code, the file's name.
    fn path(&self, p: &str) -> String {
        let sep = if p.contains("\\\\") { "\\\\" } else if p.contains('\\') { "\\" } else { "/" };
        let mut steps: Vec<&str> = p.split(['\\', '/']).filter(|x| !x.is_empty()).collect();
        if steps.len() < 2 { return p.into(); }
        let first = fold(steps[1]);
        if ["windows", "program files", "program files (x86)", "programdata", "laragon", "xampp"].contains(&first.as_str()) { return p.into(); }
        let last = steps.pop().unwrap_or("");
        let end = if let Some(m) = re!(r"(?i)^[^,;()]*?\.(?:php|exe|dll|so|log|ini|conf|cnf|phar|bat|cmd|js|rs|lock)\b").find(last) { format!("{}{}", m.as_str(), &last[m.end()..]) }
            else if let Some(m) = re!(r"^[^,;()]*?(\.[A-Za-z0-9]{1,6})\b").captures(last) { format!("…{}{}", &m[1], &last[m.get(0).unwrap().end()..]) }
            // Without an ending nobody can tell where the name stops; what follows a bracket or comma is no longer part of it.
            else { format!("…{}", last.find([',', ';', '(', ')', '\'']).map_or("", |i| &last[i..])) };
        let home = ["users", "documents and settings"].contains(&first.as_str());
        let middle = steps.len() > if home { 3 } else { 1 };
        let mut out = steps[0].to_string();
        if home { out = format!("{out}{sep}{}{sep}{}", steps.get(1).copied().unwrap_or("Users"), self.m.user); if steps.len() < 3 { return out + &end[end.find([',', ';', '(', ')', '\'']).unwrap_or(end.len())..]; } }
        if middle { out += &format!("{sep}…"); }
        out + sep + &end
    }

    fn site_names(&mut self, s: &str) -> String {
        let s = self.names.apply(s);
        let (mut out, mut at) = (String::new(), 0);
        let hosts = self.hosts.clone();
        while let Some(c) = hosts.captures_at(&s, at) {
            let (all, name) = (c.get(0).unwrap(), c[1].to_string());
            out += &s[at..all.start()];
            let known = ["env", "settings", "config"].contains(&name.as_str()) || name.starts_with("site-") && name[5..].bytes().all(|b| b.is_ascii_digit());
            out += &if known { name } else { self.site(&name) };
            out += &c[2];
            at = all.end();
        }
        out + &s[at..]
    }

    /// Things that give themselves away by their form.
    fn shapes(&self, s: &str) -> String {
        let hidden = self.m.hidden;
        let s = re!(r"\b\d+\|[A-Za-z0-9]{20,}|\beyJ[\w-]{6,}(?:\.[\w-]*){0,2}|\$2[aby]\$\d\d\$[./A-Za-z0-9]+|\$argon2\S+|\bbase64:[A-Za-z0-9+/=]+|\bS-1-5-21[-\d]+").replace_all(s, hidden);
        let s = re!(r"\b(?:(?:sk|pk|rk)[_-](?:live|test|proj|ant)?[\w-]{8,}|gh[pousr]_\w{10,}|github_pat_\w+|gl(?:pat|dt|rt)-[\w-]{8,}|xox[a-z]-[\w-]+|(?:AKIA|ASIA|AROA|AIDA)[A-Z0-9]{8,}|AIza[\w-]{10,}|ya29\.[\w.-]+|1//[\w-]{10,}|npm_\w{10,}|pypi-[\w-]{10,}|SG\.[\w.-]{10,}|whsec_\w+|hf_\w{10,}|dop_v1_\w+|GOCSPX-[\w-]+|key-[0-9a-f]{16,}|EAA[A-Za-z0-9]{20,})").replace_all(&s, hidden);
        let s = re!(r"(?i)\b[0-9a-f]{8}-(?:[0-9a-f]{4}-){3}[0-9a-f]{12}\b|\b(?:[0-9a-f]{2}[:-]){5}[0-9a-f]{2}\b").replace_all(&s, hidden);
        let s = re!(r"[A-Za-z0-9+/_=~-]{16,}").replace_all(&s, |c: &Captures| {
            let run = &c[0];
            if !run.contains('/') { return if noisy(run) { hidden.into() } else { run.to_string() }; }
            let steps: Vec<&str> = run.split('/').collect();
            let bad: Vec<bool> = steps.iter().map(|p| noisy(p)).collect();
            if !bad.contains(&true) { return if noisy(run) && !run.contains(['_', '-']) { hidden.into() } else { run.to_string() }; }
            // Pieces of the same key beside it go too, words stay.
            let word = |p: &str| p.len() < 2 && p.is_empty() || p.chars().skip(1).all(|c| c.is_ascii_lowercase() || matches!(c, '_' | '-'));
            steps.iter().zip(&bad).map(|(p, b)| if *b || !word(p) { hidden } else { p }).collect::<Vec<_>>().join("/")
        });
        let s = re!(r"\b[A-Z]{2}\d{2}(?: ?[A-Z0-9]{4}){3,7}(?: ?[A-Z0-9]{1,3})?\b|\b\d{4}[ -]\d{4}[ -]\d{4}[ -]\d{2,4}\b|\b\d{11,}\b|\+\d[\d ()-]{8,16}\d\b|\(?\b0?\d{3}\)?[ -]\d{3}[ -]\d{2}[ -]?\d{2}\b|\b0?5\d{9}\b").replace_all(&s, hidden);
        let s = re!(r"\b\d{1,3}(?:\.\d{1,3}){3}\b").replace_all(&s, |c: &Captures| {
            let n: Vec<u16> = c[0].split('.').filter_map(|p| p.parse().ok()).collect();
            if n.iter().any(|x| *x > 255) || n[0] == 127 || n.iter().all(|x| *x == 0) { c[0].into() } else { self.m.address.to_string() }
        });
        let s = { let text = s.into_owned(); re!(r"[0-9A-Fa-f]*:[0-9A-Fa-f:]*[0-9A-Fa-f](?:%\w+)?").replace_all(&text, |c: &Captures| {
            let m = c.get(0).unwrap();
            let v = m.as_str();
            let edge = |c: char| c.is_alphanumeric() || c == ':' || c == '_';
            let colons = v.matches(':').count();
            let ip = (v.contains("::") || colons >= 6) && v.chars().any(|c| c.is_ascii_digit()) && v != "::1" && !v.starts_with(":::") && !text[..m.start()].ends_with(edge) && !text[m.end()..].starts_with(edge);
            if ip { self.m.address.into() } else { v.to_string() }
        }).into_owned() };
        re!(r"(?i)[\p{L}\p{N}](?:[\p{L}\p{N}.-]*[\p{L}\p{N}])?\.(?:com|net|org|io|dev|co|biz|info|cloud|online|site|shop|store|xyz|tech|agency|istanbul|tr|de|uk|fr|nl|eu|us|ru|az|it|es|ch|at|be|gov|edu|k12|bel|ai)\b(?:\.[a-z]{2}\b)?").replace_all(&s, |c: &Captures| {
            // "production.INFO" is the level of a Laravel log.
            if public_host(&fold(&c[0])) || c[0].ends_with(".INFO") { c[0].into() } else { self.m.address.to_string() }
        }).into_owned()
    }
}

/// Length of the value at the beginning of `rest`, and the value without its quotes.
fn value<'a>(rest: &'a str, sep: &str, key: &str, quoted: bool, first: bool) -> (usize, &'a str) {
    let slashes = rest.len() - rest.trim_start_matches('\\').len();
    if let Some(q) = rest[slashes..].chars().next().filter(|c| matches!(c, '"' | '\'' | '`')) {
        let open = &rest[..slashes + q.len_utf8()];
        let mut at = open.len();
        while let Some(i) = rest[at..].find(open) {
            let i = at + i;
            // One backslash more than at the opening means that the quote belongs to the value.
            if !rest[..i].ends_with('\\') { return (i + open.len(), &rest[open.len()..i]); }
            at = i + open.len();
        }
        return (rest.len(), &rest[open.len()..]);
    }
    if rest.starts_with(['[', '{', '(']) || rest.starts_with("array") || rest.starts_with("Array") {
        let empty = ["[]", "{}", "()", "array()"].iter().find(|e| rest.starts_with(**e));
        return empty.map_or((rest.len(), rest), |e| (e.len(), ""));
    }
    let end = |stop: &dyn Fn(char) -> bool| rest.find(stop).unwrap_or(rest.len());
    // JSON numbers and words end at a comma, a line of .env only with the line, everything else at a space.
    let bare_json = quoted && rest.starts_with(|c: char| c.is_ascii_digit() || matches!(c, 't' | 'f' | 'n' | '-'));
    let n = if bare_json { end(&|c| matches!(c, ',' | '}' | ']') || c.is_whitespace()) }
        else if matches!(parts(key).last().map(String::as_str), Some("code" | "state")) { end(&|c| c.is_whitespace() || matches!(c, ')' | ',')) }
        else if sep == "=" && !(first && key.chars().all(|c| c.is_uppercase() || c.is_ascii_digit() || c == '_')) { end(&char::is_whitespace) }
        else { rest.len() };
    let v = &rest[..n];
    // "(using password: YES)" is worth knowing.
    if let Some(m) = re!(r"(?i)^(?:yes|no|true|false|null|none|empty|\d{1,3})\b[),.;]?").find(v) && sep != "=" { return (m.end(), m.as_str().trim_end_matches([')', ',', '.', ';'])); }
    (n, v)
}

/// Values that tell something about the problem and nothing about the user.
fn harmless(v: &str, key: &str) -> bool {
    let w = fold(v.trim());
    if w.is_empty() || ["yes", "no", "true", "false", "null", "none", "empty", "set", "var", "boş", "on", "off", "[]", "''", "\"\""].contains(&w.as_str()) { return true; }
    let p = parts(key);
    let last = p.last().map_or("", String::as_str);
    if ["user", "username"].contains(&last) { return ["root", "postgres", "mysql"].contains(&w.as_str()); }
    ["code", "state"].contains(&last) && (w.len() <= 5 && w.trim_end_matches([')', ',', '.', ';', ':']).bytes().all(|b| b.is_ascii_digit()) || w.starts_with("0x"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: &str = "Zx9-gizli!Parola";

    fn known() -> Known {
        Known {
            secrets: vec![S.into(), "kisa7".into(), "p@ss/w\"rd 'x'".into(), "Müşteri Takip Sistemi".into()], users: vec!["Ali Veli".into(), "aliveli".into()], computers: vec!["DESKTOP-7KQ2".into()],
            sites: vec![("blog".into(), vec!["blog.test".into(), "blog.musteri.com.tr".into()]), ("Çiçek Dükkanı".into(), vec!["cicek-dukkani.test".into()]), ("api".into(), vec!["api.test".into()]), ("blog-admin".into(), vec!["blog-admin.test".into()])],
            databases: vec!["cicek_db".into(), "mysql".into()], roots: vec![(r"D:\Sunucuk".into(), "[Sunucuk]".into()), (r"D:\Sunucuk\www".into(), WWW.into()), (r"C:\laragon\bin".into(), "[bin 1]".into())], host_end: ".test".into(),
        }
    }
    fn red() -> Redactor { Redactor::new(&known(), Keep::default()) }
    fn run(s: &str) -> String { red().text(s) }

    /// None of `gone` may be left, all of `stay` must be.
    fn check(line: &str, gone: &[&str], stay: &[&str]) {
        let r = run(line);
        for g in gone { assert!(!r.to_lowercase().contains(&g.to_lowercase()), "{g:?} is still in\n  {r}\nfrom\n  {line}"); }
        for k in stay { assert!(r.contains(k), "{k:?} is missing in\n  {r}\nfrom\n  {line}"); }
    }

    #[test]
    fn passwords_and_keys_after_their_name() {
        for l in [
            "DB_PASSWORD=hunter2secret", "DB_PASSWORD=\"hunter2 with spaces\"", "DB_PASSWORD=hunter2 with spaces", "db_password: hunter2", "'password' => 'hunter2',", "\"password\":\"hunter2\"", "{\"a\":1,\"password\":\"hunter\\\"2\",\"b\":2}",
            r#"{\"password\":\"hunter2\"}"#, r#"{\\\"password\\\":\\\"hunter2\\\"}"#, "[password] => hunter2 abc", "password = hunter2", "Password: hunter2", "PASSWORD := 'hunter2'", "\"dbPassword\": \"hunter2\"", "db.password=hunter2", "mysql_pwd=hunter2", "MYSQL_PWD=hunter2 mysqldump",
            "parola: hunter2", "Şifre: hunter2", "ŞİFRE=hunter2", "sifre=>hunter2", "MAIL_PASSWORD='hunter2", "api_key=hunter2", "apiKey: \"hunter2\"", "x-api-key: hunter2", "X-CSRF-TOKEN: hunter2", "client_secret=hunter2&grant_type=x", "refresh_token\":\"hunter2\"",
            "AWS_SECRET_ACCESS_KEY=hunter2/abc+def", "PUSHER_APP_KEY=hunter2", "private_key: hunter2", "passphrase=hunter2", "\"pin\": \"hunter8812\", 1", "\"otp\":\"hunter2\"", "PGPASSWORD=hunter2", "Pwd=hunter2;Server=x", "--password=hunter2", "--password hunter2", "--db-password \"hunter2 b\"",
            "mysqldump -u root -phunter2 --all", "curl -u admin:hunter2 http://127.0.0.1", "IDENTIFIED BY 'hunter2'", "SET PASSWORD FOR 'x' = PASSWORD('hunter2')", "the password is 'hunter2'", "wrong token \"hunter2\"", "<password>hunter2</password>", "<ApiToken>hunter2</ApiToken>",
            "Failed to parse dotenv file. Encountered unexpected whitespace at [hunter2 abc].", "\"password\": [\"hunter2\"]", "\"token\": {\"access\": \"hunter2\"}", "token => array('hunter2')", "session: hunter2", "webhook_url=hunter2", "$password = 'hunter2';", "requirepass=hunter2 ",
        ] { check(l, &["hunter"], &[]); }
        check("Pwd=hunter2 Server=x", &["hunter2"], &["Server=x"]);
        check("{\"password\":\"hunter2\",\"port\":3306}", &["hunter2"], &["\"port\":3306"]);
        check("Access denied for user 'root'@'localhost' (using password: YES)", &[], &["'root'@'localhost'", "(using password: YES)"]);
        check("password: null", &[], &["null"]);
        check("DB_PASSWORD=", &[], &["DB_PASSWORD="]);
        check("PHP Parse error:  syntax error, unexpected token \"}\", expecting \";\"", &[], &["unexpected token \"}\", expecting \";\""]);
        check("App\\Http\\Token::create failed", &[], &["Token::create failed"]);
    }

    #[test]
    fn headers_cookies_and_tokens() {
        for l in [
            "Authorization: Bearer abcDEF123.zzz", "authorization: Basic YWxpOmh1bnRlcjI=", "'Authorization' => 'Bearer abcDEF123'", "\"authorization\":[\"Bearer abcDEF123\"]", "Proxy-Authorization: Digest username=\"abcDEF123\"", "Cookie: a=abcDEF123; laravel_session=abcDEF123", "set-cookie: XSRF-TOKEN=abcDEF123; path=/; samesite=lax",
            "Cookie abcDEF123=1", "sent Bearer abcDEF123xyz", "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxabcDEF123In0.abcDEF123", "abcDEF123abcDEF123", "sk_live_abcDEF123", "ghp_abcDEF123abcDEF123", "github_pat_abcDEF123_x", "AKIAABCDEF123ABCDEF1", "AIzaSyabcDEF123abcDEF", "xoxb-12-abcDEF123", "glpat-abcDEF123x",
            "base64:abcDEF123=", "$2y$12$abcDEF123abcDEF123abcDEF123", "$argon2id$v=19$m=65536$abcDEF123", "9f86d081884c7d659a2feaa0c55ad015a3bf4f1babcdef123822cd15d6c15b0f00a08", "id 550e8400-e29b-41d4-a716-4466abcdef12 x", "wJalrXUtnFEMI/K7MDENG/bPxRfiCYabcDEF123",
        ] { check(l, &["abcDEF123", "abcdef12", "K7MDENG", "wJalr", "YWxp"], &[]); }
        check("-----BEGIN RSA PRIVATE KEY-----\nMIIabc\nxyz\n-----END RSA PRIVATE KEY-----\nafter", &["MIIabc", "xyz"], &["after"]);
        check("-----BEGIN PRIVATE KEY-----\nMIIabc\nnever closed", &["MIIabc", "never"], &[]);
        check("QUJDREVG\nMIIabc\n-----END PRIVATE KEY-----\nafter", &["MIIabc", "QUJD"], &["after"]);
        check("\"private_key\": \"-----BEGIN PRIVATE KEY-----\\nMIIabc\\n-----END PRIVATE KEY-----\\n\", \"x\": 1", &["MIIabc"], &[]);
    }

    #[test]
    fn addresses_mails_and_numbers() {
        check("mysql://ali:hunter2@db.musteri.com:3306/app failed", &["hunter2", "musteri", "ali"], &["mysql://", "failed"]);
        check("redis://:hun/ter@2#x@10.0.0.5:6379", &["hun", "ter", "10.0.0.5"], &["redis://"]);
        check("https://user@bitbucket.org/musteri/repo.git", &["musteri", "user@"], &[]);
        check("https:\\/\\/ali:hunter2@api.musteri.com\\/v1", &["hunter2", "musteri"], &[]);
        check("git@github.com:musteri/gizli-repo.git", &["musteri", "gizli-repo"], &[]);
        check("GET https://api.musteri.com/v1/orders?key=1", &["musteri", "orders", "key=1"], &["https://"]);
        check("↓ https://windows.php.net/downloads/releases/php-8.4.29-nts-Win32-vs17-x64.zip", &[], &["https://windows.php.net/downloads/releases/php-8.4.29-nts-Win32-vs17-x64.zip"]);
        check("↓ https://github.com/axllent/mailpit/releases/download/v1.21/mailpit-windows-amd64.zip", &[], &["mailpit-windows-amd64.zip"]);
        check("cloning https://github.com/musteri/gizli", &["musteri"], &["https://github.com/"]);
        check("to=<ali.veli+x@musteri.com.tr>, from=ayşe@örnek.com, a%40b.com", &["ali.veli", "ayşe", "örnek", "b.com", "musteri"], &["to=<"]);
        check("Could not resolve host: api.musteri.com.tr", &["musteri"], &["Could not resolve host: "]);
        check("client 192.168.1.44, 88.241.3.9 and 2a02:e0:1234::7 and fe80::1ff:fe23:4567:890a%12", &["192.168", "88.241", "2a02", "fe80"], &["client"]);
        check("listening on 127.0.0.1:9100, 0.0.0.0:80 and [::1]:80 at 10:37:20", &[], &["127.0.0.1:9100", "0.0.0.0:80", "[::1]:80", "10:37:20"]);
        check("TC 12345678901, tel +90 532 123 45 67, 0532 123 45 67, 05321234567, (0212) 555 12 34", &["12345678901", "123 45", "0532", "555"], &["TC"]);
        check("card 4111 1111 1111 1111 iban TR33 0006 1005 1978 6457 8413 26", &["4111", "0006", "6457"], &["card"]);
        check("00-1A-2B-3C-4D-5E and S-1-5-21-1004336348-1177238915-682003330-512", &["1A-2B", "1177238915"], &[]);
        check("Windows 11 Pro 10.0.26300.7462, nginx/1.29.4, Cache::add(), PHP 8.4.29", &[], &["10.0.26300.7462", "nginx/1.29.4", "Cache::add()", "PHP 8.4.29"]);
    }

    #[test]
    fn known_values_in_every_spelling() {
        check(&format!("before {S} after"), &["Parola"], &["before", "after"]);
        check(&format!("x{}y", S.to_uppercase()), &["PAROLA"], &[]);
        check("Zx9-gizli%21Parola", &["Parola"], &[]);
        check(r#"p@ss/w\"rd 'x' and p@ss\/w\"rd 'x' and p%40ss%2Fw%22rd%20%27x%27 and p@ss/w&quot;rd &#039;x&#039;"#, &["w\\\"rd", "p@ss", "w%22rd", "&quot;"], &["and"]);
        check("kisa7 is hidden, kisa77 is another word", &["kisa7 "], &["kisa77"]);
        check("M\\u00fc\\u015fteri Takip Sistemi · MÜŞTERİ TAKİP SİSTEMİ", &["takip", "TAKİP"], &["·"]);
    }

    #[test]
    fn people_and_paths() {
        check(r"C:\Users\Ali Veli\Desktop\işler\teklif.docx not found", &["Ali", "Veli", "işler", "teklif"], &[r"C:\Users\", ".docx not found"]);
        check(r"C:\\Users\\aliveli\\AppData\\Local\\Temp\\x.php:12", &["aliveli"], &["x.php:12"]);
        check("c:/users/ALIVEL~1/AppData/Local/x.log", &["ALIVEL"], &["x.log"]);
        check(r"C:\Users\Someone Else", &["Someone", "Else"], &[r"C:\Users\"]);
        check("/home/musteri/public_html/index.php and /mnt/c/Users/aliveli/x", &["musteri", "aliveli"], &["index.php"]);
        check("DESKTOP-7KQ2\\aliveli logged on to desktop-7kq2", &["7KQ2", "aliveli"], &["logged on to"]);
        check(r"\\NAS-OFIS\projeler\musteri", &["NAS", "projeler", "musteri"], &[]);
        check(r"D:\Müşteriler\Acme Ltd\site\app.php on line 5", &["Müşteri", "Acme"], &["app.php on line 5"]);
        check(r"cannot open D:\Müşteriler\Acme Ltd", &["Müşteri", "Acme"], &["cannot open D:"]);
        check(r"D:\Müşteriler\acme-dump.sql", &["acme"], &[".sql"]);
        check(r"D:\Sunucuk\logs\nginx_error.log and d:/sunucuk/etc/nginx/nginx.conf and C:\laragon\bin\php\php-8.3\php.exe", &["D:", "laragon"], &[r"[Sunucuk]\logs\nginx_error.log", "[Sunucuk]/etc/nginx/nginx.conf", r"[bin 1]\php\php-8.3\php.exe"]);
        check(r"D:\Sunucuk2\gizli\x.php", &["gizli", "Sunucuk2"], &["x.php"]);
        check(r"C:\Windows\System32\drivers\etc\hosts and C:\Program Files\Git\cmd\git.exe", &[], &[r"C:\Windows\System32\drivers\etc\hosts", r"C:\Program Files\Git\cmd\git.exe"]);
        check(r"C:\Users\aliveli\OneDrive - Acme Holding\x\y.ini", &["Acme"], &["y.ini"]);
        check("is not a char boundary\u{200b}; ali\u{200b}veli", &["aliveli"], &[]);
    }

    #[test]
    fn command_lines_and_homes() {
        check("Authorization: Basic YWxpOmdpemxp", &["YWxp"], &[t("Authorization: [gizli]", "Authorization: [hidden]")]);
        check("mysql -uayse -pKedi12 salon ; done", &["ayse", "Kedi12", "salon"], &["; done"]);
        check("mysqldump -uroot -pKedi12 salon > x", &["Kedi12", "salon"], &["-uroot"]);
        check("Server=x;User ID=ayse;Password=Kedi12;Encrypt=True", &["ayse", "Kedi12"], &["User ID="]);
        check("/c/Users/ayse/isler/gizem/x.php", &["ayse", "isler", "gizem"], &["/x.php"]);
    }

    #[test]
    fn values_without_an_equals_sign() {
        check("client: ::1, server: ayse-kuafor.local, request: x, host: \"ayse-kuafor.local\" .env.local", &["ayse", "kuafor"], &["server: site-", ".env.local"]);
        for l in ["password is Kedi12", "parola Kedi12 oldu", "the password for ayse: Kedi12", "redis-cli -a Kedi12 ping", "docker login -u ayse -p Kedi12 x", r#"a:1:{s:8:"password";s:6:"Kedi12";}"#, r#"<add key="ApiKey" value="Kedi12" />"#] { check(l, &["Kedi12", "ayse"], &[]); }
        check("12|abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMN", &["abcdef"], &[]);
        check("listen EADDRINUSE: address already in use :::5173", &[], &[":::5173"]);
        check("password authentication failed for user \"x\" (using password: YES)", &[], &["password authentication failed for user", "(using password: YES)"]);
        check("syntax error, unexpected token \"<\", expecting end of file", &[], &["unexpected token \"<\", expecting end of file"]);
    }

    #[test]
    fn uploads_subjects_and_databases() {
        check(r#"CreateFile() "D:/Sunucuk/www/dukkan/ozel/ayse-yilmaz.pdf" failed (2: x)"#, &["ayse", "ozel"], &["[www]/site-", ".pdf", "failed (2: x)"]);
        check(r#"open() "D:/Sunucuk/www/dukkan/randevu/ayse-yilmaz" failed"#, &["ayse"], &["failed"]);
        check(r"in D:\Sunucuk\www\dukkan\app\Http\kernel.php:12", &[], &[r"app\Http\kernel.php:12"]);
        check(r#"D:\Sunucuk\www\dukkan\public is missing"#, &[], &[r"\public is missing"]);
        check(r#"from:x subject:\"Randevunuz Ayse\" size:12"#, &["Ayse"], &["size:12"]);
        check(r#"{"authenticationDatabase":"salon","ns":"salon.uyeler","db":"admin"}"#, &["salon"], &[r#""db":"admin""#]);
    }

    #[test]
    fn sites_get_numbers() {
        check(r"D:\Sunucuk\www\blog\app\Models\User.php and blog.test, blog_db, 'blog', BLOG", &["blog"], &[r"[www]\site-1\app\Models\User.php", "site-1.test", "site-1_db"]);
        check("blog-admin.test and blog-admin and Blogger", &["blog-admin"], &["site-4.test and site-4", "Blogger"]);
        check(r"D:\\Sunucuk\\www\\Çiçek Dükkanı\\x.php · cicek-dukkani · cicek_dukkani · cicek_db", &["çiçek", "cicek"], &[r"[www]\\site-2\\x.php", "db-1"]);
        check("https://blog.musteri.com.tr/a and http://blog.test/gizli/yol?x=1", &["musteri", "gizli", "x=1"], &["http://site-1.test/…"]);
        // A name that is an ordinary word stays one, except where it is the project's.
        check(r"the api of D:\Sunucuk\www\api\x.php at api.test", &["www]\\api"], &["the api of", r"[www]\site-3\x.php", "site-3.test"]);
        let mut r = red();
        let first = r.text(r"D:\Sunucuk\www\eski-proje\index.php");
        assert!(first.contains(r"[www]\site-5\index.php"), "{first}");
        assert!(r.text("eski-proje.test and eski_proje").contains("site-5.test and site-5"));
        assert_eq!(r.last("eski-proje, blog"), "site-5, site-1");
        let mut r = Redactor::new(&known(), Keep { names: true, sql: false });
        let kept = r.text(&format!(r"D:\Sunucuk\www\blog\x.php blog.test {S} C:\Users\aliveli\x"));
        assert!(kept.contains(r"[www]\blog\x.php blog.test") && !kept.contains("Parola") && !kept.contains("aliveli"), "{kept}");
    }

    #[test]
    fn values_of_statements() {
        let long = r#"[2026-12-30 10:00:00] local.ERROR: SQLSTATE[23000]: Integrity constraint violation: 1062 Duplicate entry 'Veli Can' for key 'users.name' (Connection: mysql, SQL: insert into `users` (`name`, `city`) values (Veli Can, Bursa)) {"exception":"[object] (Illuminate\\Database\\QueryException(code: 23000): SQLSTATE[23000]: 1062 Duplicate entry 'Veli Can' for key 'users.name' (Connection: mysql, SQL: insert into `users` (`name`, `city`) values (Veli Can, Bursa)) at D:\\Sunucuk\\www\\blog\\vendor\\laravel\\framework\\src\\Illuminate\\Database\\Connection.php:825)"#;
        check(long, &["Veli", "Bursa"], &["QueryException(code: 23000)", "insert into `users` (`name`, `city`) values", "Connection.php:825", "for key 'users.name'"]);
        check("SQL: insert into `notes` (`body`) values (first line\nVeli Can\n\nBursa)) at C:\\x\\Connection.php:825)\nnext", &["first line", "Veli", "Bursa"], &["Connection.php:825", "next"]);
        check("SQL: insert into `notes` (`body`) values (first\nVeli\n[2026-12-30 10:00:01] local.INFO: ok", &["first", "Veli"], &["local.INFO: ok"]);
        check("SQL: select * from `users` where `city` = Bursa and `name` like %Veli% limit 1)", &["Bursa", "Veli"], &["select * from `users`"]);
        check("STATEMENT:  UPDATE \"users\" SET \"city\" = 'Bursa'\n\tWHERE name = 'Veli'\n2026-12-30 10:00:00.000 +03 [1] LOG:  ready", &["Bursa", "Veli"], &["UPDATE \"users\"", "LOG:  ready"]);
        check("DELETE FROM users WHERE city='Bursa'", &["Bursa"], &["DELETE FROM users"]);
        check("DETAIL:  Key (city)=(Bursa) already exists.", &["Bursa"], &["Key (city)=", "already exists"]);
        check("DETAIL:  Failing row contains (1, Veli, Bursa).", &["Veli", "Bursa"], &["Failing row"]);
        check("check the manual for the right syntax to use near 'Bursa' and 1' at line 3", &["Bursa"], &["at line 3"]);
        check("the right syntax to use near 'x\nBursa' at line 3", &["Bursa"], &[]);
        check("Incorrect integer value: 'Bursa' for column 'x' at row 1", &["Bursa"], &["for column 'x' at row 1"]);
        check("Unknown database 'musteri_db' and table './musteri_db/users' is marked as crashed", &["musteri"], &["marked as crashed", "users"]);
        check("password authentication failed for user \"musteri\"", &["musteri"], &["authentication failed"]);
        check("Access denied for user 'musteri'@'ofis-pc' (using password: YES)", &["musteri", "ofis"], &["YES"]);
        check("Please select a version from the list; update the settings", &[], &["update the settings"]);
        let mut r = Redactor::new(&known(), Keep { names: false, sql: true });
        let kept = r.text("SQL: select * from `t` where `city` = Bursa and `mail` = a@b.com");
        assert!(kept.contains("Bursa") && !kept.contains("a@b.com"), "{kept}");
    }

    #[test]
    fn traces_requests_and_messages_of_projects() {
        check("#0 D:\\Sunucuk\\www\\blog\\db.php(12): PDO->__construct('mysql:host=127....', 'root', 'hunter2', Array)", &["hunter2", "blog"], &["db.php(12): PDO->__construct(…)"]);
        check("#3 [internal function]: App\\Mail->send('hunter2 (x)', Object(Y))\n#4 {main}", &["hunter2"], &["App\\Mail->send(…)", "#4 {main}"]);
        check(r#"x\n#0 C:\\a\\b.php(1): login('hunter2')\n#1 C:\\a\\c.php(2): run('hunter2')\n#2 {main}"#, &["hunter2"], &["b.php(1): login(…)", "c.php(2): run(…)"]);
        check("#0 C:\\a\\b.php(1): {closure:App\\X::y():12}('hunter2')", &["hunter2"], &["{closure:App\\X::y("]);
        let nginx = r#"2026/12/30 10:00:00 [error] 1234#5678: *9 FastCGI sent in stderr: "PHP message: Veli girdi; PHP message: PHP Warning:  Undefined variable $x in D:/Sunucuk/www/blog/a.php on line 3" while reading response header from upstream, client: 127.0.0.1, server: blog.test, request: "POST /musteri/veli?token=abc HTTP/1.1", upstream: "fastcgi://127.0.0.1:9100", host: "blog.test", referrer: "http://blog.test/musteri""#;
        check(nginx, &["veli", "musteri", "token=abc", "blog"], &["Undefined variable $x", "[www]/site-1/a.php on line 3", "\" while reading response header", "POST /… HTTP/1.1", "fastcgi://127.0.0.1:9100"]);
        check("2026/12/30 10:00:00 [error] 1#2: *9 FastCGI sent in stderr: \"PHP message: Veli\nBursa\" while reading upstream", &["Veli", "Bursa"], &["while reading upstream"]);
        check("2026/12/30 10:00:00 [error] 1#2: *9 FastCGI sent in stderr: \"Primary script unknown\" while reading", &[], &["Primary script unknown"]);
        check("[Wed Dec 30 10:00:00.1 2026] [proxy_fcgi:error] [pid 1:tid 2] [client 127.0.0.1:5] AH01071: Got error 'PHP message: Veli', referer: http://blog.test/musteri", &["Veli", "musteri"], &["AH01071"]);
        check("2026/12/30 10:00:00 [error] 1#2: *9 open() \"D:/Sunucuk/www/blog/x.css\" failed (2: The system cannot find the file specified)", &["blog"], &["failed (2: The system cannot find the file specified)"]);
        let php = "[30-Dec-2026 10:00:00 Europe/Istanbul] PHP Fatal error:  Uncaught Error: x in C:\\a.php:3\nStack trace:\n#0 {main}\n  thrown in C:\\a.php on line 3\n[30-Dec-2026 10:00:01 UTC] sepet: Veli\nArray\n(\n    [ad] => Veli\n)\n[30-Dec-2026 10:00:02 UTC] PHP Warning:  y";
        let r = php_engine_only(php);
        assert!(!r.contains("Veli") && !r.contains("Array") && r.contains("thrown in") && r.contains("PHP Warning:  y") && r.lines().count() == 6, "{r}");
    }

    /// Lines as the services really write them come through unharmed.
    #[test]
    fn ordinary_lines_stay_readable() {
        for l in [
            "2026-12-30T08:30:09.123456Z 0 [System] [MY-010931] [Server] C:\\laragon\\x: ready for connections. Version: '8.4.8'  socket: ''  port: 14706  MySQL Community Server - GPL.",
            "2026-12-30T08:30:09.123456Z 0 [ERROR] [MY-010119] [Server] Aborting",
            "2026-12-30 10:00:00.000 +03 [1234] LOG:  listening on IPv4 address \"127.0.0.1\", port 6832",
            "1234:M 30 Dec 2026 10:00:00.123 * Ready to accept connections tcp",
            "nginx: [emerg] bind() to 127.0.0.1:80 failed (10013: An attempt was made to access a socket in a way forbidden by its access permissions)",
            "time=\"2026/12/30 10:00:00\" level=info msg=\"[smtpd] starting on 127.0.0.1:12425 (no encryption)\"",
            "[30-Dec-2026 10:00:00 UTC] PHP Warning:  PHP Startup: Unable to load dynamic library 'intl' (tried: ext\\intl (The specified module could not be found)) in Unknown on line 0",
            "10:24:19  [php] ✓ PHP 8.4.29 hazır :20500", "nginx: port 80 is in use by httpd.exe. Pick another port in Settings.", "php-8.4.29-nts-Win32-vs17-x64 · httpd-2.4.66-260131-Win64-VS18 · mysql-8.4.8-winx64",
            "PHP Fatal error:  Allowed memory size of 134217728 bytes exhausted (tried to allocate 20480 bytes)", "Maximum execution time of 30 seconds exceeded", "utf8mb4_unicode_ci and utf8mb4_0900_ai_ci", "2026_01_01_000000_create_personal_access_tokens_table",
        ] { let r = run(l); assert_eq!(r, l.replace("C:\\laragon\\x", "C:\\laragon\\x")); }
    }

    #[test]
    fn long_and_odd_input_does_no_harm() {
        let l = format!("{} password={S}", "ş".repeat(20_000));
        let r = run(&l);
        assert!(r.chars().count() < 1600 && !r.contains("Parola"));
        for l in ["", "\\", "\"", "password", "password=", "password=\\", "password=\\\"", "'password' =>", "C:\\", "C:\\Users\\", "http://", "://@", "[www]\\", "#0 ", "PHP message: ", "SQL: ", "values (", "🙂 password: 🙂🙂", "a@", "@b", "İ", "::", "%40"] { run(l); run(&l.repeat(3)); }
        // A second pass changes nothing.
        let once = run(r"C:\Users\aliveli\a\x.php password=abc a@b.com blog.test https://x.com/y 10.1.2.3 DELETE FROM x WHERE a=1");
        assert_eq!(run(&once), once);
    }
}
