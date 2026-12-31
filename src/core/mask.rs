//! Hides passwords, tokens and card numbers in what the watcher receives, before any of it is kept.
use regex::Regex;
use serde_json::Value;
use std::sync::OnceLock;

pub const HIDDEN: &str = "•••";

macro_rules! re { ($s:expr) => {{ static R: OnceLock<Regex> = OnceLock::new(); R.get_or_init(|| Regex::new($s).unwrap()) }}; }

const PARTS: &[&str] = &["password", "passwd", "passphrase", "parola", "sifre", "şifre", "secret", "token", "apikey", "privatekey", "accesskey", "credential", "authorization",
    "cookie", "csrf", "xsrf", "cardnumber", "creditcard", "kartno", "kartnumarasi", "ccnumber", "securitycode", "signature", "sessionid", "recoverycode", "phpauthpw", "tckimlik"];
const WHOLE: &[&str] = &["pass", "pwd", "pin", "otp", "cvv", "cvv2", "cvc", "auth", "cc", "pan", "ssn", "sid", "jwt", "bearer", "iban", "tckn"];

/// Whether a field, header or column of this name holds something nobody should read.
pub fn key(name: &str) -> bool {
    let n: String = name.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).filter(|c| *c != '\u{307}').collect();
    PARTS.iter().any(|p| n.contains(p)) || WHOLE.contains(&n.as_str()) || n.ends_with("pwd")
}

fn luhn(digits: &str) -> bool {
    let d: Vec<u32> = digits.chars().filter_map(|c| c.to_digit(10)).collect();
    (14..=19).contains(&d.len()) && (2..=6).contains(&d[0]) && d.iter().any(|x| *x != d[0]) && d.iter().rev().enumerate().map(|(i, x)| if i % 2 == 1 { let y = x * 2; if y > 9 { y - 9 } else { y } } else { *x }).sum::<u32>() % 10 == 0
}

/// Free text: `password: x`, `"token" => "x"`, `api_key=x`, bearer tokens, password hashes, card numbers, names and passwords in addresses.
pub fn text(s: &str) -> String {
    // The colons in `ResetToken::find(` are not those of `token: x`; a character nobody types stands in for them.
    const CALL: char = '\u{e000}';
    let s = &re!(r"::([A-Za-z_]\w*\()").replace_all(s, format!("{CALL}$1"));
    // Serialized PHP: s:8:"password";s:6:"secret";
    let s = re!(r#"s:\d+:\\?"([^"\\]{1,80})\\?";s:\d+:\\?"[^"]*""#).replace_all(s, |c: &regex::Captures| if key(&c[1]) { format!("\"{}\";{HIDDEN}", &c[1]) } else { c[0].into() });
    let s = re!(r"(?i)\b(bearer|basic|digest)\s+[a-z0-9._~+/=\-]{8,}").replace_all(&s, format!("$1 {HIDDEN}"));
    let s = re!(r#"([\w.\-\[\]ışğüöçİ]{2,80})(\\?["']?\]?\s*(?:=>|[:=])\s*)(b?\\"(?:[^"\\]|\\[^"])*\\"|b?"(?:[^"\\]|\\.)*"?|'(?:[^'\\]|\\.)*'?|[^\s,;&|<>"')}\]]+)"#).replace_all(&s, |c: &regex::Captures| {
        if key(&c[1]) && !["null", "true", "false", "[", "{", "array:0"].contains(&&c[3]) && !c[3].starts_with(['[', '{']) { format!("{}{}{HIDDEN}", &c[1], &c[2]) } else { c[0].into() }
    });
    let s = re!(r"(--[\w\-]{2,60})(\s+)([^\s\-]\S*)").replace_all(&s, |c: &regex::Captures| if key(&c[1]) { format!("{}{}{HIDDEN}", &c[1], &c[2]) } else { c[0].into() });
    let s = re!(r"(://[^\s/:@]{0,100}):[^\s/@]{1,200}@").replace_all(&s, format!("$1:{HIDDEN}@"));
    let s = re!(r"\$2[abxy]\$\d\d\$[./A-Za-z0-9]{20,}|\$argon2\w*\$[^\s\x22']+|\beyJ[\w\-]{8,}\.[\w\-]{8,}(?:\.[\w\-]*)?|\b[srp]k_(?:live|test)_\w{8,}|\bgh[pousr]_\w{20,}|\bAKIA[A-Z0-9]{12,}").replace_all(&s, HIDDEN);
    re!(r"\b\d(?:[ \-]?\d){12,18}\b").replace_all(&s, |c: &regex::Captures| if luhn(&c[0]) { HIDDEN.into() } else { c[0].to_string() }).replace(CALL, "::")
}

/// An address: secrets in the query, and long random parts of the path such as those of a password reset link.
pub fn url(s: &str) -> String {
    let long = |p: &str| p.len() >= 40 && p.bytes().all(|b| b.is_ascii_alphanumeric()) && p.bytes().any(|b| b.is_ascii_digit()) && p.bytes().any(|b| b.is_ascii_alphabetic());
    re!(r"[A-Za-z0-9]{40,}").replace_all(&text(s), |c: &regex::Captures| if long(&c[0]) { HIDDEN.into() } else { c[0].to_string() }).into_owned()
}

/// The text of a mail: like other text, and every address in it.
pub fn mail(s: &str) -> String { re!(r#"https?://[^\s<>"]+"#).replace_all(&text(s), |c: &regex::Captures| url(&c[0])).into_owned() }

pub fn json(v: &mut Value) {
    match v {
        Value::Object(m) => for (k, x) in m.iter_mut() {
            if key(k) && !x.is_null() && x != "" { *x = HIDDEN.into(); } else if k.eq_ignore_ascii_case("referer") && let Some(s) = x.as_str() { *x = url(s).into(); } else { json(x); }
        },
        Value::Array(l) => l.iter_mut().for_each(json),
        Value::String(s) => *s = text(s),
        _ => {}
    }
}

/// SQL without secret values written into it, and for each `?` whether its value has to stay hidden.
pub fn sql(sql: &str) -> (String, Vec<bool>) {
    const CLEAR: &[&str] = &["and", "or", "where", "set", "order", "group", "by", "limit", "offset", "having", "select", "returning", "union", "on"];
    const PLAIN: &[&str] = &["not", "in", "is", "null", "like", "ilike", "between", "as", "then", "else", "when", "case", "end", "true", "false", "binary", "any", "all", "regexp", "rlike", "similar", "to", "escape", "cast", "distinct", "asc", "desc"];
    let b: Vec<char> = sql.chars().collect();
    let (mut out, mut hide) = (String::with_capacity(sql.len()), vec![]);
    let (mut col, mut table, mut last) = (String::new(), String::new(), String::new());
    // Columns of an insert, then the place inside each group of values.
    let (mut cols, mut in_cols, mut in_values, mut depth, mut at): (Vec<String>, bool, bool, i32, usize) = (vec![], false, false, 0, 0);
    let mut i = 0;
    let secret = |col: &str, table: &str| key(col) || (table == "sessions" && ["id", "payload"].contains(&col));
    let quoted = |from: usize, end: char| { let mut j = from + 1; while j < b.len() { if b[j] == '\\' && end == '\'' { j += 2; continue; } if b[j] == end { if b.get(j + 1) == Some(&end) && end != ']' { j += 2; continue; } break; } j += 1; } j.min(b.len()) };
    while i < b.len() {
        let c = b[i];
        let here = |cols: &[String], col: &str, at: usize| if in_values && depth > 0 { cols.get(at).cloned().unwrap_or_default() } else { col.to_string() };
        match c {
            '\'' => {
                let e = quoted(i, '\'');
                let inner: String = b[i + 1..e].iter().collect();
                if last == "->" || last == "->>" || inner.starts_with("$.") || inner.starts_with("$\"") { col = inner.rsplit('.').next().unwrap_or("").trim_matches(['"', '$']).into(); out.extend(&b[i..(e + 1).min(b.len())]); }
                else if secret(&here(&cols, &col, at), &table) { out += &format!("'{HIDDEN}'"); }
                else { out.push('\''); out += &text(&inner); if e < b.len() { out.push('\''); } }
                last = "value".into();
                i = e + 1;
            }
            '"' | '`' | '[' if c != '[' || b.get(i + 1).is_some_and(|x| x.is_alphabetic() || *x == '_') => {
                let e = quoted(i, if c == '[' { ']' } else { c });
                let inner: String = b[i + 1..e].iter().collect();
                let compared = ["=", "<", ">", "like"].contains(&last.as_str()) || (in_values && depth > 0);
                if c == '"' && compared && b.get(e + 1) != Some(&'.') && secret(&here(&cols, &col, at), &table) { out += &format!("\"{HIDDEN}\""); }
                else {
                    out.extend(&b[i..(e + 1).min(b.len())]);
                    let low = inner.to_lowercase();
                    if ["from", "into", "update", "join"].contains(&last.as_str()) { table = low.clone(); }
                    if in_cols { cols.push(low.clone()); }
                    // The right side of "a = b" names no new column to hide values of.
                    if !compared { col = low; }
                }
                last = "name".into();
                i = e + 1;
            }
            '?' => { if b.get(i + 1) == Some(&'?') { out += "??"; i += 2; continue; } hide.push(secret(&here(&cols, &col, at), &table)); out.push('?'); last = "value".into(); i += 1; }
            ':' if b.get(i + 1).is_some_and(|x| x.is_alphabetic() || *x == '_') && i > 0 && b[i - 1] != ':' => {
                let e = (i + 1..b.len()).find(|j| !(b[*j].is_alphanumeric() || b[*j] == '_')).unwrap_or(b.len());
                let name: String = b[i + 1..e].iter().collect();
                hide.push(key(&name) || secret(&here(&cols, &col, at), &table));
                out.extend(&b[i..e]);
                last = "value".into();
                i = e;
            }
            _ if c.is_alphabetic() || c == '_' => {
                let e = (i..b.len()).find(|j| !(b[*j].is_alphanumeric() || b[*j] == '_' || b[*j] == '$')).unwrap_or(b.len());
                let word: String = b[i..e].iter().collect::<String>().to_lowercase();
                out.extend(&b[i..e]);
                if CLEAR.contains(&word.as_str()) { col.clear(); if word == "on" || word == "returning" { in_values = false; } }
                else if word == "values" || word == "value" { in_values = !cols.is_empty(); depth = 0; }
                else if ["from", "into", "update", "join"].contains(&word.as_str()) || PLAIN.contains(&word.as_str()) || b.get(e) == Some(&'(') && !["from", "into", "update", "join"].contains(&last.as_str()) {}
                else {
                    if ["from", "into", "update", "join"].contains(&last.as_str()) { table = word.clone(); }
                    if in_cols { cols.push(word.clone()); }
                    col = word.clone();
                }
                last = word;
                i = e;
            }
            _ => {
                match c {
                    '(' => { if in_values { depth += 1; if depth == 1 { at = 0; } } else if cols.is_empty() && !table.is_empty() && out.to_lowercase().trim_start().starts_with("insert") && !out.contains('(') { in_cols = true; } }
                    ')' => { if in_values { depth -= 1; } in_cols = false; }
                    ',' if in_values && depth == 1 => at += 1,
                    _ => {}
                }
                if !c.is_whitespace() { last = if c == '>' && last == "-" { "->".into() } else if c == '>' && last == "->" { "->>".into() } else { c.to_string() }; }
                out.push(c);
                i += 1;
            }
        }
    }
    (out, hide)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn names_that_hold_secrets() {
        for k in ["password", "password_confirmation", "Authorization", "X-CSRF-TOKEN", "x-xsrf-token", "_token", "Cookie", "set-cookie", "api_key", "X-Api-Key", "client_secret", "card_number", "cvv", "remember_token", "db_pwd", "şifre", "PHP_AUTH_PW", "pin", "two_factor_recovery_codes"] { assert!(key(k), "{k}"); }
        for k in ["name", "email", "title", "shipping", "opinion", "id", "accept", "user-agent", "keyboard", "panel", "passenger"] { assert!(!key(k), "{k}"); }
    }

    #[test]
    fn free_text() {
        for (from, to) in [
            ("login failed password=hunter2 for ali", "login failed password=••• for ali"),
            (r#"{"email":"a@b.c","password":"p\"x","n":1}"#, r#"{"email":"a@b.c","password":•••,"n":1}"#),
            ("  \"password\" => \"gizli değer\"\n  \"name\" => \"Ali\"", "  \"password\" => •••\n  \"name\" => \"Ali\""),
            ("  #remember_token: \"abcdef\"", "  #remember_token: •••"),
            ("Authorization: Bearer abcdef123456", "Authorization: ••• •••"),
            ("got bearer abcdef123456.x", "got bearer •••"),
            ("hash $2y$12$abcdefghijklmnopqrstuuABCDEFGHIJKLMNOPQRSTUVWXYZ01234 end", "hash ••• end"),
            ("card 4242 4242 4242 4242 ok", "card ••• ok"),
            ("order 1234567890123456 ok", "order 1234567890123456 ok"),
            ("mysql://root:pw@127.0.0.1/db", "mysql://root:•••@127.0.0.1/db"),
            ("user:create ali --password geheim --admin", "user:create ali --password ••• --admin"),
            ("a:1:{s:8:\"password\";s:6:\"secret\";}", "a:1:{\"password\";•••;}"),
            ("password: null", "password: null"),
            ("App\\ResetToken::find(): Argument #1", "App\\ResetToken::find(): Argument #1"), ("Token::make(password=abc) token: x", "Token::make(password=•••) token: •••"), ("password::abc", "password:•••"),
        ] { assert_eq!(text(from), to); }
        let long = "a1".repeat(32);
        assert_eq!(url(&format!("/reset-password/{long}?email=a%40b.c&signature=ff00")), "/reset-password/•••?email=a%40b.c&signature=•••");
        assert_eq!(url("/posts/9b2f8a10-7a3e-4a55-9a0a-1c2d3e4f5a6b?page=2"), "/posts/9b2f8a10-7a3e-4a55-9a0a-1c2d3e4f5a6b?page=2");
        assert_eq!(mail(&format!("Click https://x.test/r/{long} now")), "Click https://x.test/r/••• now");
    }

    #[test]
    fn nested_data() {
        let mut v = json!({ "user": { "name": "Ali", "password": "x", "cards": [{ "cvv": 123 }] }, "note": "token=abc", "cookie": "laravel_session=1", "api_key": null, "tokens": ["a", "b"] });
        json(&mut v);
        assert_eq!(v, json!({ "user": { "name": "Ali", "password": HIDDEN, "cards": [{ "cvv": HIDDEN }] }, "note": "token=•••", "cookie": HIDDEN, "api_key": null, "tokens": HIDDEN }));
    }

    #[test]
    fn bindings_follow_their_columns() {
        let hide = |s: &str| sql(s).1;
        assert_eq!(hide("select * from `users` where `email` = ? and `password` = ? limit 1"), [false, true]);
        assert_eq!(hide("insert into \"users\" (\"name\", \"password\", \"created_at\") values (?, ?, ?), (?, ?, ?)"), [false, true, false, false, true, false]);
        assert_eq!(hide("insert into `t` (`a`, `token`) values (?, ?) on duplicate key update `a` = values(`a`), `token` = ?, `a` = ?"), [false, true, true, false]);
        assert_eq!(hide("insert into t (a, secret, b) values (coalesce(?, 1), lower(?), ?)"), [false, true, false]);
        assert_eq!(hide("update [users] set [remember_token] = ?, [name] = ? where [id] = ?"), [true, false, false]);
        assert_eq!(hide("select * from a where api_token in (?, ?) and id between ? and ? limit ?"), [true, true, false, false, false]);
        assert_eq!(hide("select * from \"sessions\" where \"id\" = ? limit 1"), [true]);
        assert_eq!(hide("select * from \"posts\" where \"id\" = ? limit 1"), [false]);
        assert_eq!(hide("select * from a where name = :name and x = :password"), [false, true]);
        assert_eq!(hide("select * from a where json_extract(\"data\", '$.\"password\"') = ? and data->'token' = ? and n = ?"), [true, true, false]);
        assert_eq!(hide("select a::text from a where tags ?? 'x' and id = ?"), [false]);
        assert_eq!(sql("select * from u where password = 'x''y' and name = 'ali'").0, "select * from u where password = '•••' and name = 'ali'");
        assert_eq!(sql("insert into u (name, token) values ('ali', \"t\")").0, "insert into u (name, token) values ('ali', \"•••\")");
        // Broken or odd SQL must not trip it.
        for s in ["", "'", "\"", "select '", "insert into", "values (", ")))", "?", "ş'ğ\\"] { sql(s); }
    }
}
