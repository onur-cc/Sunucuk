//! Fixed facts about the known programs: group, licence, home page and where their release notes are.
use crate::packages::version_key;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Group { Web, Database, Runtime, Tool }

pub fn group(kind: &str) -> Group {
    match kind {
        "apache" | "nginx" => Group::Web,
        "mysql" | "mariadb" | "postgresql" | "mongodb" | "redis" | "memcached" => Group::Database,
        "php" | "nodejs" | "python" => Group::Runtime,
        _ => Group::Tool,
    }
}

/// Licence of a version; `None` where it is not certain. PHP and Redis changed theirs along the way.
pub fn license(kind: &str, version: &str) -> Option<&'static str> {
    let v = version_key(version);
    let since = |a: u32, b: u32| v >= vec![a, b];
    Some(match kind {
        "apache" | "cloudflared" => "Apache-2.0",
        "nginx" => "BSD-2-Clause",
        "php" if v.is_empty() => return None,
        "php" => if since(8, 6) { "BSD-3-Clause" } else { "PHP License 3.01" },
        "mysql" | "mariadb" | "git" | "heidisql" => "GPL-2.0",
        "postgresql" => "PostgreSQL License",
        "mongodb" => "SSPL-1.0",
        "redis" if v.is_empty() => return None,
        "redis" => if since(8, 0) { "RSALv2 / SSPLv1 / AGPLv3" } else if since(7, 4) { "RSALv2 / SSPLv1" } else { "BSD-3-Clause" },
        "memcached" => "BSD-3-Clause",
        "mailpit" | "meilisearch" | "nodejs" | "composer" => "MIT",
        "python" => "PSF-2.0",
        "adminer" => "Apache-2.0 / GPL-2.0",
        "ngrok" => crate::i18n::t("Kapalı kaynak", "Proprietary"),
        _ => return None,
    })
}

pub fn home(kind: &str) -> &'static str {
    match kind {
        "apache" => "https://httpd.apache.org",
        "nginx" => "https://nginx.org",
        "php" => "https://www.php.net",
        "mysql" => "https://www.mysql.com",
        "mariadb" => "https://mariadb.org",
        "postgresql" => "https://www.postgresql.org",
        "mongodb" => "https://www.mongodb.com",
        "redis" => "https://redis.io",
        "memcached" => "https://memcached.org",
        "mailpit" => "https://mailpit.axllent.org",
        "meilisearch" => "https://www.meilisearch.com",
        "nodejs" => "https://nodejs.org",
        "python" => "https://www.python.org",
        "composer" => "https://getcomposer.org",
        "git" => "https://git-scm.com",
        "heidisql" => "https://www.heidisql.com",
        "adminer" => "https://www.adminer.org",
        "cloudflared" => "https://github.com/cloudflare/cloudflared",
        "ngrok" => "https://ngrok.com",
        _ => "",
    }
}

/// Page with the project's own release notes, of this version where the address is known to follow it.
pub fn notes(kind: &str, version: &str) -> String {
    let v = version_key(version);
    let two = v.get(..2).map(|p| format!("{}.{}", p[0], p[1]));
    match (kind, two) {
        ("apache", _) => "https://downloads.apache.org/httpd/CHANGES_2.4".into(),
        // The development line has an odd second number and one shared file.
        ("nginx", Some(s)) if v[1] % 2 == 0 => format!("https://nginx.org/en/CHANGES-{s}"),
        ("nginx", _) => "https://nginx.org/en/CHANGES".into(),
        ("php", Some(_)) => format!("https://www.php.net/ChangeLog-{}.php#{version}", v[0]),
        ("php", None) => "https://www.php.net/ChangeLog-8.php".into(),
        ("mysql", Some(s)) => format!("https://dev.mysql.com/doc/relnotes/mysql/{s}/en/"),
        ("mariadb", _) => "https://mariadb.com/docs/release-notes/community-server".into(),
        ("postgresql", Some(_)) => format!("https://www.postgresql.org/docs/release/{version}/"),
        ("mongodb", Some(s)) => format!("https://www.mongodb.com/docs/manual/release-notes/{s}/"),
        ("redis", _) => "https://github.com/redis/redis/releases".into(),
        ("memcached", _) => "https://github.com/memcached/memcached/wiki/ReleaseNotes".into(),
        ("mailpit", Some(_)) if v.len() == 3 => format!("https://github.com/axllent/mailpit/releases/tag/v{version}"),
        ("mailpit", _) => "https://github.com/axllent/mailpit/releases".into(),
        ("meilisearch", Some(_)) if v.len() == 3 => format!("https://github.com/meilisearch/meilisearch/releases/tag/v{version}"),
        ("meilisearch", _) => "https://github.com/meilisearch/meilisearch/releases".into(),
        ("nodejs", _) if v.len() == 3 => format!("https://nodejs.org/en/blog/release/v{version}"),
        ("nodejs", _) => "https://nodejs.org/en/blog/release".into(),
        ("python", Some(s)) => format!("https://docs.python.org/{s}/whatsnew/changelog.html"),
        ("composer", _) if v.len() == 3 => format!("https://github.com/composer/composer/releases/tag/{version}"),
        ("composer", _) => "https://github.com/composer/composer/releases".into(),
        ("git", _) => "https://github.com/git-for-windows/git/releases".into(),
        ("heidisql", _) => "https://github.com/HeidiSQL/HeidiSQL/releases".into(),
        ("adminer", _) => "https://github.com/vrana/adminer/releases".into(),
        ("cloudflared", _) => "https://github.com/cloudflare/cloudflared/releases".into(),
        ("ngrok", _) => "https://ngrok.com/docs/agent/changelog/".into(),
        _ => home(kind).into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::packages::KINDS;

    #[test]
    fn every_program_has_its_facts() {
        for k in KINDS {
            assert!(home(k.id).starts_with("https://") && license(k.id, "1.2.3").is_some(), "{}", k.id);
            for v in ["", "22", "1.2", "1.2.3"] { assert!(notes(k.id, v).starts_with("https://"), "{} {v}", k.id); }
        }
    }

    #[test]
    fn facts_follow_the_version() {
        assert_eq!([license("redis", "5.0.14.1"), license("redis", "7.4.1"), license("redis", ""), license("php", "8.6.1")], [Some("BSD-3-Clause"), Some("RSALv2 / SSPLv1"), None, Some("BSD-3-Clause")]);
        assert_eq!(notes("nginx", "1.31.11"), "https://nginx.org/en/CHANGES");
        assert_eq!(notes("nginx", "1.32.1"), "https://nginx.org/en/CHANGES-1.32");
        assert_eq!(notes("php", "8.4.29"), "https://www.php.net/ChangeLog-8.php#8.4.29");
        assert_eq!(notes("nodejs", "22"), "https://nodejs.org/en/blog/release");
    }
}
