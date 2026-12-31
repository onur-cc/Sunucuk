//! Finds installed packages: `bin/<kind>/<version folder>/…`, in Sunucuk and in linked folders.
use crate::{config::Config, paths::Paths};
use std::path::{Path, PathBuf};

pub struct Kind {
    pub id: &'static str,
    pub title: &'static str,
    /// Executable that proves the package is there, relative to the version folder.
    pub exe: &'static [&'static str],
}

pub const KINDS: &[Kind] = &[
    Kind { id: "apache", title: "Apache", exe: &["bin/httpd.exe"] },
    Kind { id: "nginx", title: "Nginx", exe: &["nginx.exe"] },
    Kind { id: "php", title: "PHP", exe: &["php-cgi.exe"] },
    Kind { id: "mysql", title: "MySQL", exe: &["bin/mysqld.exe"] },
    Kind { id: "mariadb", title: "MariaDB", exe: &["bin/mariadbd.exe", "bin/mysqld.exe"] },
    Kind { id: "postgresql", title: "PostgreSQL", exe: &["bin/postgres.exe"] },
    Kind { id: "mongodb", title: "MongoDB", exe: &["bin/mongod.exe"] },
    Kind { id: "redis", title: "Redis", exe: &["redis-server.exe"] },
    Kind { id: "memcached", title: "Memcached", exe: &["memcached.exe"] },
    Kind { id: "mailpit", title: "Mailpit", exe: &["mailpit.exe"] },
    Kind { id: "meilisearch", title: "Meilisearch", exe: &["meilisearch.exe"] },
    Kind { id: "seaweedfs", title: "SeaweedFS", exe: &["weed.exe"] },
    Kind { id: "nodejs", title: "Node.js", exe: &["node.exe"] },
    Kind { id: "bun", title: "Bun", exe: &["bun.exe"] },
    Kind { id: "deno", title: "Deno", exe: &["deno.exe"] },
    Kind { id: "python", title: "Python", exe: &["python.exe"] },
    Kind { id: "composer", title: "Composer", exe: &["composer.phar"] },
    Kind { id: "wpcli", title: "WP-CLI", exe: &["wp-cli.phar"] },
    Kind { id: "symfony", title: "Symfony CLI", exe: &["symfony.exe"] },
    Kind { id: "git", title: "Git", exe: &["cmd/git.exe"] },
    Kind { id: "phpmyadmin", title: "phpMyAdmin", exe: &["config.sample.inc.php"] },
    Kind { id: "heidisql", title: "HeidiSQL", exe: &["heidisql.exe"] },
    Kind { id: "adminer", title: "Adminer", exe: &["adminer.php"] },
    Kind { id: "dbgate", title: "DbGate", exe: &["DbGate.exe"] },
    Kind { id: "dbeaver", title: "DBeaver", exe: &["dbeaver.exe"] },
    Kind { id: "compass", title: "MongoDB Compass", exe: &["MongoDBCompass.exe"] },
    Kind { id: "redisdesktop", title: "Another Redis Desktop Manager", exe: &["Another Redis Desktop Manager.exe"] },
    Kind { id: "sqlitebrowser", title: "DB Browser for SQLite", exe: &["DB Browser for SQLite.exe"] },
    Kind { id: "cloudflared", title: "Cloudflared", exe: &["cloudflared.exe"] },
    Kind { id: "ngrok", title: "ngrok", exe: &["ngrok.exe"] },
];

pub fn kind(id: &str) -> Option<&'static Kind> {
    KINDS.iter().find(|k| k.id == id)
}

#[derive(Clone, Debug, PartialEq)]
pub struct Package {
    pub kind: &'static str,
    pub name: String,
    pub dir: PathBuf,
    pub exe: PathBuf,
    /// Lives in a linked folder. Sunucuk never writes to or deletes these.
    pub external: bool,
}

impl Package {
    /// "php-8.5.11-Win32-vs17-x64" → "8.5.11"
    pub fn version(&self) -> String {
        version_in(&self.name).unwrap_or_else(|| self.name.clone())
    }
}

pub fn version_in(name: &str) -> Option<String> {
    let start = name.char_indices().find(|&(i, c)| {
        c.is_ascii_digit() && (i == 0 || !name.as_bytes()[i - 1].is_ascii_alphanumeric() || name.as_bytes()[i - 1] == b'v')
    })?.0;
    let v: String = name[start..].chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
    Some(v.trim_end_matches('.').to_string())
}

pub fn version_key(v: &str) -> Vec<u32> {
    version_in(v).unwrap_or_default().split('.').filter_map(|p| p.parse().ok()).collect()
}

fn probe(k: &Kind, dir: &Path) -> Option<PathBuf> {
    k.exe.iter().map(|e| dir.join(e.replace('/', "\\"))).find(|p| p.is_file())
}

/// All installed packages, newest version first within a kind.
pub fn scan(paths: &Paths, cfg: &Config) -> Vec<Package> {
    let mut out: Vec<Package> = vec![];
    let roots = std::iter::once((paths.bin(), false)).chain(cfg.external_bins.iter().cloned().map(|p| (p, true)));
    for (root, external) in roots {
        for k in KINDS {
            let base = root.join(k.id);
            let mut add = |dir: PathBuf, name: String| {
                if let Some(exe) = probe(k, &dir) {
                    if !out.iter().any(|p| p.kind == k.id && p.name == name) {
                        out.push(Package { kind: k.id, name, dir, exe, external });
                    }
                }
            };
            add(base.clone(), k.id.to_string());
            for e in std::fs::read_dir(&base).into_iter().flatten().flatten() {
                if e.path().is_dir() {
                    add(e.path(), e.file_name().to_string_lossy().into_owned());
                }
            }
        }
    }
    let order = |id: &str| KINDS.iter().position(|k| k.id == id);
    out.sort_by(|a, b| {
        order(a.kind).cmp(&order(b.kind)).then_with(|| version_key(&b.name).cmp(&version_key(&a.name)))
    });
    out
}

/// Bytes a folder takes. Links are not followed.
pub fn dir_size(dir: &Path) -> u64 {
    std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| match e.metadata() {
        Ok(m) if m.is_symlink() => 0,
        Ok(m) if m.is_dir() => dir_size(&e.path()),
        Ok(m) => m.len(),
        Err(_) => 0,
    }).sum()
}

/// Programs with a window of their own, started from the Packages page.
pub fn has_window(kind: &str) -> bool { matches!(kind, "heidisql" | "dbgate" | "dbeaver" | "compass" | "redisdesktop" | "sqlitebrowser") }

/// The selected package of a kind, or the newest one.
pub fn active<'a>(pkgs: &'a [Package], cfg: &Config, kind: &str) -> Option<&'a Package> {
    let of_kind = || pkgs.iter().filter(|p| p.kind == kind);
    cfg.versions.get(kind).and_then(|v| of_kind().find(|p| &p.name == v)).or_else(|| of_kind().next())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folder_size_adds_up_subfolders() {
        let d = std::env::temp_dir().join(format!("sunucuk-size-{}", std::process::id()));
        std::fs::create_dir_all(d.join("a/b")).unwrap();
        std::fs::write(d.join("x"), [0; 100]).unwrap();
        std::fs::write(d.join("a/b/y"), [0; 23]).unwrap();
        assert_eq!((dir_size(&d), dir_size(&d.join("missing"))), (123, 0));
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn versions_are_read_from_folder_names() {
        for (name, v) in [
            ("php-8.5.11-Win32-vs17-x64", "8.5.11"), ("httpd-2.4.68-260617-Win64-VS18", "2.4.68"),
            ("node-v22", "22"), ("redis-x64-5.0.14.1", "5.0.14.1"), ("1.22.3", "1.22.3"),
        ] {
            assert_eq!(version_in(name).as_deref(), Some(v), "{name}");
        }
        assert_eq!(version_in("mailpit"), None);
        assert!(version_key("php-8.10.0") > version_key("php-8.9.9"));
    }
}
