//! `etc/Procfile`: extra programs started with "Start all", one `name: command` per line.
use std::path::Path;

pub const TEMPLATE: &str = "# name: command   (started and stopped together with the other services)\n# queue: php D:\\sites\\shop\\artisan queue:work\n";

#[derive(Clone, Debug, PartialEq)]
pub struct Entry { pub name: String, pub command: String }

pub fn parse(text: &str) -> Vec<Entry> {
    let mut out: Vec<Entry> = vec![];
    for l in text.lines().map(str::trim).filter(|l| !l.starts_with('#')) {
        if let Some((n, c)) = l.split_once(':') {
            let (n, c) = (n.trim(), c.trim());
            let ok = !n.is_empty() && n.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
            if ok && !c.is_empty() && !out.iter().any(|e| e.name == n) {
                out.push(Entry { name: n.into(), command: c.into() });
            }
        }
    }
    out
}

pub fn load(path: &Path) -> Vec<Entry> {
    std::fs::read_to_string(path).map(|s| parse(&s)).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    #[test]
    fn parses_names_and_keeps_colons_in_commands() {
        let e = super::parse("# c\nqueue: php C:\\a\\artisan queue:work\nbad name: x\nqueue: again\nempty:\n");
        assert_eq!(e.len(), 1);
        assert_eq!(e[0].command, "php C:\\a\\artisan queue:work");
    }
}
