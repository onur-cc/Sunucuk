//! Every folder in the document root is a site.
use crate::{config::Config, hosts, laravel, paths::Paths};
use std::{collections::BTreeSet, path::{Path, PathBuf}};

#[derive(Clone, Debug, PartialEq)]
pub struct Site {
    pub name: String,
    pub dir: PathBuf,
    pub root: PathBuf,
    pub host: String,
    pub aliases: Vec<String>,
    pub framework: &'static str,
    pub php: Option<String>,
    pub proxy: Option<String>,
    pub enabled: bool,
    pub ssl: bool,
}

pub fn slug(name: &str) -> String {
    let mut s = String::new();
    for c in name.chars() {
        let c = match c {
            'ı' | 'İ' => 'i', 'ş' | 'Ş' => 's', 'ğ' | 'Ğ' => 'g', 'ü' | 'Ü' => 'u', 'ö' | 'Ö' => 'o', 'ç' | 'Ç' => 'c',
            c => c.to_ascii_lowercase(),
        };
        if c.is_ascii_alphanumeric() {
            s.push(c);
        } else if !s.is_empty() && !s.ends_with('-') {
            s.push('-');
        }
    }
    s.truncate(60);
    s.trim_end_matches('-').to_string()
}

/// The folder a framework expects to be served, not the project root.
fn detect_root(dir: &Path) -> PathBuf {
    for sub in ["public", "web", "webroot", "public_html", "htdocs", "dist"] {
        let d = dir.join(sub);
        if d.join("index.php").is_file() || (d.join("index.html").is_file() && !dir.join("index.php").is_file()) {
            return d;
        }
    }
    dir.to_path_buf()
}

/// What a project with nothing but a package.json is built with.
fn node_kind(package: &str) -> &'static str {
    let j: serde_json::Value = serde_json::from_str(package.trim_start_matches('\u{feff}')).unwrap_or_default();
    let has = |n: &str| ["dependencies", "devDependencies"].iter().any(|d| j[d].get(n).is_some());
    if has("next") { "Next.js" } else if has("react") { "React" } else if has("vite") { "Vite" } else { "Node.js" }
}

/// Database a project names in its .env.
pub fn env_database(text: &str) -> Option<String> {
    let get = |k| laravel::env_get(text, k).filter(|v| !v.is_empty() && v != "null");
    if get("DB_CONNECTION").is_some_and(|c| c == "sqlite") { return Some("SQLite".into()); }
    get("DB_DATABASE").or_else(|| {
        let url = get("DATABASE_URL").or_else(|| get("DB_URL"))?;
        if url.starts_with("sqlite:") { return Some("SQLite".into()); }
        let (_, rest) = url.split_once("://")?;
        rest.split_once('/').map(|(_, n)| n.split('?').next().unwrap_or("").to_string()).filter(|n| !n.is_empty())
    })
}

/// The same from WordPress's wp-config.php.
pub fn wp_database(text: &str) -> Option<String> {
    text.lines().map(str::trim).filter(|l| l.starts_with("define")).find_map(|l| {
        let mut v = l.split(['\'', '"']).skip(1).step_by(2);
        (v.next() == Some("DB_NAME")).then(|| v.next().map(String::from)).flatten()
    }).filter(|n| !n.is_empty())
}

/// Told by files that only this framework has; `has` looks a path up in the project.
pub fn framework(has: impl Fn(&str) -> bool) -> &'static str {
    if has("artisan") { "Laravel" }
    else if has("wp-config.php") || has("wp-login.php") { "WordPress" }
    else if has("bin/console") && has("composer.json") { "Symfony" }
    else if has("core/lib/Drupal.php") || has("web/core/lib/Drupal.php") { "Drupal" }
    else if has("administrator/index.php") { "Joomla" }
    else if has("spark") { "CodeIgniter" }
    else if has("next.config.js") || has("next.config.mjs") || has("next.config.ts") { "Next.js" }
    else if has("manage.py") { "Django" }
    else if has("package.json") && !has("composer.json") && !has("index.php") { "Node.js" }
    else if has("composer.json") || has("index.php") || has("public/index.php") { "PHP" }
    else { "HTML" }
}

pub fn valid_proxy(url: &str) -> bool {
    let rest = url.strip_prefix("http://").or_else(|| url.strip_prefix("https://"));
    rest.is_some_and(|r| !r.is_empty() && r.bytes().all(|b| b.is_ascii_alphanumeric() || b".:-_/[]".contains(&b)))
}

pub fn scan(paths: &Paths, cfg: &Config) -> Vec<Site> {
    let mut used = BTreeSet::new();
    let mut dirs: Vec<_> = std::fs::read_dir(cfg.www(paths)).into_iter().flatten().flatten()
        .filter(|e| e.path().is_dir()).collect();
    dirs.sort_by_key(|e| e.file_name().to_string_lossy().to_lowercase());
    let mut out = vec![];
    for e in dirs {
        let name = e.file_name().to_string_lossy().into_owned();
        let id = slug(&name);
        // Quotes cannot occur in Windows names; `$` and `%` would be expanded inside server configs.
        if name.starts_with(['.', '_']) || name.contains(['$', '%']) || id.is_empty() {
            continue;
        }
        let host = cfg.hostname.replace("{name}", &id).to_lowercase();
        if !hosts::valid_hostname(&host) || !used.insert(host.clone()) {
            continue;
        }
        let dir = e.path();
        let sc = cfg.sites.get(&name).cloned().unwrap_or_default();
        let root = sc.root.as_deref().filter(|r| crate::project::inside(r)).map(|r| dir.join(r)).filter(|r| r.is_dir())
            .unwrap_or_else(|| detect_root(&dir));
        out.push(Site {
            framework: match framework(|p| dir.join(p).exists()) { "Node.js" => node_kind(&std::fs::read_to_string(dir.join("package.json")).unwrap_or_default()), f => f },
            aliases: sc.aliases.into_iter().map(|a| a.to_lowercase()).filter(|a| hosts::valid_hostname(a)).collect(),
            php: sc.php,
            proxy: sc.proxy.filter(|p| valid_proxy(p)),
            enabled: !sc.disabled,
            ssl: sc.ssl.unwrap_or(cfg.ssl),
            name, dir, root, host,
        });
    }
    out
}

impl Site {
    pub fn names(&self) -> Vec<String> {
        std::iter::once(self.host.clone()).chain(self.aliases.iter().cloned()).collect()
    }

    pub fn url(&self, cfg: &Config) -> String {
        address(&self.host, self.ssl, cfg)
    }
}

/// Address of a name that has no settings of its own, such as localhost.
pub fn url(host: &str, cfg: &Config) -> String { address(host, cfg.ssl, cfg) }

pub fn address(host: &str, ssl: bool, cfg: &Config) -> String {
    match (ssl, cfg.ports.http, cfg.ports.https) {
        (true, _, 443) => format!("https://{host}/"),
        (true, _, p) => format!("https://{host}:{p}/"),
        (false, 80, _) => format!("http://{host}/"),
        (false, p, _) => format!("http://{host}:{p}/"),
    }
}

/// Names the hosts file must contain.
pub fn host_names(sites: &[Site]) -> BTreeSet<String> {
    sites.iter().filter(|s| s.enabled).flat_map(|s| s.names()).filter(|h| hosts::needs_entry(h)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folder_names_become_hostnames() {
        assert_eq!(slug("Çiçek Dükkanı"), "cicek-dukkani");
        assert_eq!(slug("my_shop.v2"), "my-shop-v2");
        assert_eq!(slug("---"), "");
    }

    #[test]
    fn package_json_tells_the_framework() {
        assert_eq!(node_kind(r#"{"dependencies":{"react":"^19"},"devDependencies":{"vite":"^7"}}"#), "React");
        assert_eq!(node_kind(r#"{"devDependencies":{"vite":"^7"}}"#), "Vite");
        assert_eq!(node_kind(r#"{"dependencies":{"react":"19","next":"16"}}"#), "Next.js");
        for bad in ["", "not json", "[]", r#"{"dependencies":["react"]}"#] { assert_eq!(node_kind(bad), "Node.js"); }
    }

    #[test]
    fn databases_are_read_from_project_settings() {
        let e = |s: &str| env_database(s);
        assert_eq!(e("DB_CONNECTION=mysql\nDB_DATABASE=\"haber_db\"\n").as_deref(), Some("haber_db"));
        assert_eq!(e("DB_CONNECTION=sqlite\n# DB_DATABASE=laravel\n").as_deref(), Some("SQLite"));
        assert_eq!(e("DATABASE_URL=\"mysql://root:a@127.0.0.1:3306/shop?serverVersion=8\"").as_deref(), Some("shop"));
        assert_eq!(e("DATABASE_URL=\"sqlite:///%kernel.project_dir%/var/data.db\"").as_deref(), Some("SQLite"));
        assert_eq!((e("APP_NAME=x"), e("DB_DATABASE="), e("DATABASE_URL=mysql://root@127.0.0.1")), (None, None, None));
        assert_eq!(wp_database("<?php\n// define('DB_NAME', 'old');\ndefine( 'DB_NAME', 'wp_site' );\n").as_deref(), Some("wp_site"));
        assert_eq!(wp_database("define(\"DB_NAME\", \"x\");").as_deref(), Some("x"));
        assert_eq!(wp_database("define('DB_USER', 'root');"), None);
    }

    #[test]
    fn proxy_targets_cannot_carry_config_syntax() {
        assert!(valid_proxy("http://127.0.0.1:3000"));
        assert!(!valid_proxy("http://x\n</VirtualHost>") && !valid_proxy("http://a; evil") && !valid_proxy("3000"));
    }
}
