//! Keeps one marked block in the Windows hosts file. Lines outside the block are never touched.
use anyhow::{Context, Result, bail};
use std::{collections::BTreeSet, path::{Path, PathBuf}};

const BEGIN: &str = "# >>> sunucuk (managed, do not edit)";
const END: &str = "# <<< sunucuk";

pub fn hosts_file() -> PathBuf {
    if let Some(p) = std::env::var_os("SUNUCUK_HOSTS_FILE") {
        return p.into();
    }
    if let Some(d) = crate::places::test() { return d.join("hosts"); }
    let win = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
    Path::new(&win).join(r"System32\drivers\etc\hosts")
}

pub fn valid_hostname(h: &str) -> bool {
    !h.is_empty() && h.len() <= 253 && h != "localhost" && h.contains('.')
        && h.split('.').all(|l| {
            !l.is_empty() && l.len() <= 63 && !l.starts_with('-') && !l.ends_with('-')
                && l.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
}

/// `*.localhost` already resolves to this machine, so it needs no entry (and no admin rights).
pub fn needs_entry(h: &str) -> bool {
    valid_hostname(h) && !h.ends_with(".localhost")
}

pub fn render(current: &str, names: &BTreeSet<String>) -> String {
    let mut out: Vec<&str> = vec![];
    let mut inside = false;
    let closed = current.lines().any(|l| l.trim() == END);
    for l in current.lines() {
        match l.trim() {
            BEGIN if closed => inside = true,
            END => inside = false,
            BEGIN => {}
            _ if !inside => out.push(l),
            _ => {}
        }
    }
    while out.last().is_some_and(|l| l.trim().is_empty()) {
        out.pop();
    }
    let mut s = out.join("\r\n");
    s.push_str("\r\n");
    if !names.is_empty() {
        s.push_str(&format!("\r\n{BEGIN}\r\n"));
        for n in names {
            s.push_str(&format!("127.0.0.1 {n}\r\n::1 {n}\r\n"));
        }
        s.push_str(&format!("{END}\r\n"));
    }
    s
}

/// Names in the block, whoever put them there.
pub fn listed() -> BTreeSet<String> { std::fs::read(hosts_file()).map(|b| managed(&String::from_utf8_lossy(&b))).unwrap_or_default() }

fn managed(current: &str) -> BTreeSet<String> {
    current.lines().skip_while(|l| l.trim() != BEGIN).skip(1).take_while(|l| l.trim() != END)
        .filter_map(|l| l.split_whitespace().nth(1)).map(String::from).collect()
}

pub fn is_current(names: &BTreeSet<String>) -> bool {
    std::fs::read(hosts_file()).is_ok_and(|b| &managed(&String::from_utf8_lossy(&b)) == names)
}

pub fn write(names: &BTreeSet<String>) -> Result<()> {
    if let Some(bad) = names.iter().find(|n| !needs_entry(n)) {
        bail!("invalid hostname: {bad}");
    }
    let path = hosts_file();
    let bytes = match std::fs::read(&path) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => vec![],
        Err(e) => return Err(e).context("cannot read the hosts file"),
    };
    // Refuse rather than damage a file in an encoding we would not write back faithfully.
    let current = String::from_utf8(bytes).context("the hosts file is not UTF-8/ASCII; not changing it")?;
    std::fs::write(&path, render(&current, names)).context("cannot write the hosts file")
}

/// Updates the block, asking for elevation only if a plain write is refused.
pub fn apply(names: &BTreeSet<String>, tmp: &Path) -> Result<()> {
    if is_current(names) || write(names).is_ok() {
        return Ok(());
    }
    let list = tmp.join("hosts.list");
    std::fs::write(&list, names.iter().cloned().collect::<Vec<_>>().join("\n"))?;
    let code = crate::win::run_elevated(&std::env::current_exe()?, &format!("--apply-hosts \"{}\"", list.display()))?;
    if code != 0 || !is_current(names) {
        bail!("{}", crate::i18n::t(
            "hosts dosyası güncellenemedi (antivirüs engellemiş olabilir)",
            "the hosts file could not be updated (an antivirus may be blocking it)"));
    }
    Ok(())
}

/// Entry point of the elevated helper; `write` re-checks every name before touching the file.
pub fn apply_from_list(list: &Path) -> Result<()> {
    let names = std::fs::read_to_string(list)?.lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect();
    write(&names)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(n: &[&str]) -> BTreeSet<String> { n.iter().map(|s| s.to_string()).collect() }

    #[test]
    fn only_the_managed_block_changes() {
        let user = "# mine\r\n10.0.0.5 nas.local\r\n";
        let one = render(user, &set(&["a.test"]));
        assert!(one.starts_with(user) && one.contains("127.0.0.1 a.test"));
        let two = render(&one, &set(&["b.test"]));
        assert!(!two.contains("a.test") && two.contains("b.test") && two.contains("nas.local"));
        assert_eq!(render(&two, &set(&[])), user);
        assert_eq!(managed(&two), set(&["b.test"]));
    }

    #[test]
    fn an_unclosed_block_never_swallows_user_lines() {
        let broken = format!("{BEGIN}\r\n127.0.0.1 a.test\r\n10.0.0.5 nas.local\r\n");
        assert!(render(&broken, &set(&[])).contains("nas.local"));
    }

    #[test]
    fn hostnames_are_checked() {
        for bad in ["", "localhost", "a b.test", "a.test\n1.1.1.1 bank.com", "-a.test", "a..test", "nodot"] {
            assert!(!valid_hostname(bad), "{bad:?}");
        }
        assert!(valid_hostname("my-shop.test") && !needs_entry("x.localhost"));
    }
}
