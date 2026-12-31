//! Looks up current releases at each project's own download source. Nothing is mirrored or bundled.
use crate::download::{head, json, text};
use anyhow::{Context, Result, bail};
use regex::Regex;
use serde_json::Value;

#[derive(Clone, Debug, PartialEq)]
pub enum Archive { Zip, ZipSub(&'static str), File(&'static str) }

#[derive(Clone, Debug)]
pub struct Release {
    pub kind: &'static str,
    pub version: String,
    /// Folder name under `bin/<kind>/`.
    pub name: String,
    pub url: String,
    /// `None` when the project publishes no SHA-256; the download is then protected by HTTPS only.
    pub sha256: Option<String>,
    pub archive: Archive,
}

pub const DOWNLOADABLE: &[&str] = &[
    "apache", "nginx", "php", "mysql", "mariadb", "postgresql", "mongodb", "redis", "mailpit", "meilisearch", "seaweedfs", "nodejs", "bun", "deno", "python",
    "composer", "wpcli", "symfony", "git", "phpmyadmin", "heidisql", "adminer", "dbgate", "dbeaver", "compass", "redisdesktop", "sqlitebrowser", "cloudflared", "ngrok",
];

fn rel(kind: &'static str, version: &str, url: String, sha256: Option<String>, archive: Archive) -> Release {
    Release { kind, version: version.into(), name: format!("{kind}-{version}"), url, sha256, archive }
}

fn s<'a>(v: &'a Value, k: &str) -> &'a str { v[k].as_str().unwrap_or("") }

fn github(kind: &'static str, repo: &str, asset: &str, archive: Archive) -> Result<Vec<Release>> {
    let j = json(&format!("https://api.github.com/repos/{repo}/releases/latest"))?;
    let re = Regex::new(asset)?;
    let a = j["assets"].as_array().into_iter().flatten().find(|a| re.is_match(s(a, "name"))).context("no matching release file")?;
    let sha = s(a, "digest").strip_prefix("sha256:").map(String::from);
    let v = s(&j, "tag_name").trim_start_matches("bun-").trim_start_matches('v').replace(".windows", "");
    Ok(vec![rel(kind, &v, s(a, "browser_download_url").into(), sha, archive)])
}

pub fn php_releases(j: &Value) -> Vec<Release> {
    let mut out = vec![];
    for (_, b) in j.as_object().into_iter().flatten() {
        let build = b.as_object().into_iter().flatten().find(|(k, _)| k.starts_with("nts-") && k.ends_with("-x64"));
        if let Some((_, build)) = build {
            let path = s(&build["zip"], "path");
            out.push(Release {
                name: path.trim_end_matches(".zip").into(),
                ..rel("php", s(b, "version"), format!("https://downloads.php.net/~windows/releases/{path}"),
                    build["zip"]["sha256"].as_str().map(String::from), Archive::Zip)
            });
        }
    }
    out
}

/// What to install when the user just wants the program. For PHP one series behind the newest: most frameworks and extensions support it already.
pub fn starter<'a>(kind: &str, list: &'a [Release]) -> &'a Release {
    let series = |r: &Release| crate::updates::series(kind, &r.version);
    list.iter().find(|r| match kind {
        "php" => series(r) < series(&list[0]),
        // The development line has an odd second number.
        "nginx" => series(r).get(1).is_some_and(|n| n % 2 == 0),
        _ => true,
    }).unwrap_or(&list[0])
}

pub fn fetch(kind: &str) -> Result<Vec<Release>> {
    let mut v = match kind {
        "php" => php_releases(&json("https://downloads.php.net/~windows/releases/releases.json")?),
        "apache" => {
            let page = text("https://www.apachelounge.com/download/")?;
            let re = Regex::new(r#"(?i)href="(/download/[^"]+/(httpd-([\d.]+)-[^"/]*win64[^"/]*)\.zip)""#)?;
            re.captures_iter(&page).map(|c| Release {
                name: c[2].into(), ..rel("apache", &c[3], format!("https://www.apachelounge.com{}", &c[1]), None, Archive::Zip)
            }).collect()
        }
        "nginx" => {
            let page = text("https://nginx.org/en/download.html")?;
            Regex::new(r"/download/nginx-([\d.]+)\.zip")?.captures_iter(&page)
                .map(|c| rel("nginx", &c[1], format!("https://nginx.org/download/nginx-{}.zip", &c[1]), None, Archive::Zip)).collect()
        }
        "mysql" => {
            // Oracle publishes no machine-readable list. Take the long-term series from endoflife.date and ask Oracle's CDN for the file,
            // a few patches back too, in case the list is ahead of the download.
            let j = json("https://endoflife.date/api/mysql.json")?;
            let hits: Vec<_> = j.as_array().into_iter().flatten().filter(|c| c["lts"].as_bool() == Some(true) && crate::packages::version_key(s(c, "cycle")) >= vec![8, 4])
                .filter_map(|c| Some((s(c, "cycle").to_string(), s(c, "latest").rsplit('.').next()?.parse::<u32>().ok()?)))
                .map(|(series, last)| std::thread::spawn(move || (last.saturating_sub(3)..=last).rev().find_map(|n| {
                    let v = format!("{series}.{n}");
                    let u = format!("https://cdn.mysql.com/Downloads/MySQL-{series}/mysql-{v}-winx64.zip");
                    head(&u).filter(|&len| len > 1 << 20).map(|_| rel("mysql", &v, u, None, Archive::Zip))
                }))).collect();
            hits.into_iter().filter_map(|h| h.join().ok().flatten()).collect()
        }
        "mariadb" => {
            let j = json("https://downloads.mariadb.org/rest-api/mariadb/")?;
            let mut out = vec![];
            for m in j["major_releases"].as_array().into_iter().flatten()
                .filter(|m| s(m, "release_status") == "Stable" && s(m, "release_support_type").starts_with("Long")).take(4) {
                let j = json(&format!("https://downloads.mariadb.org/rest-api/mariadb/{}/latest/", s(m, "release_id")))?;
                for (v, r) in j["releases"].as_object().into_iter().flatten() {
                    let want = format!("mariadb-{v}-winx64.zip");
                    if let Some(f) = r["files"].as_array().into_iter().flatten().find(|f| s(f, "file_name") == want) {
                        out.push(rel("mariadb", v, s(f, "file_download_url").replacen("http://", "https://", 1),
                            f["checksum"]["sha256sum"].as_str().map(String::from), Archive::Zip));
                    }
                }
            }
            out
        }
        "postgresql" => {
            let j = json("https://endoflife.date/api/postgresql.json")?;
            j.as_array().into_iter().flatten().take(5).filter_map(|c| {
                let v = s(c, "latest");
                let u = format!("https://get.enterprisedb.com/postgresql/postgresql-{v}-1-windows-x64-binaries.zip");
                head(&u).filter(|&n| n > 1 << 20).map(|_| rel("postgresql", v, u, None, Archive::Zip))
            }).collect()
        }
        "mongodb" => {
            let j = json("https://downloads.mongodb.org/current.json")?;
            j["versions"].as_array().into_iter().flatten().filter_map(|v| {
                let d = v["downloads"].as_array()?.iter().find(|d| s(d, "target") == "windows" && s(d, "edition") != "enterprise")?;
                Some(rel("mongodb", s(v, "version"), s(&d["archive"], "url").into(), d["archive"]["sha256"].as_str().map(String::from), Archive::Zip))
            }).collect()
        }
        "nodejs" => {
            let j = json("https://nodejs.org/dist/index.json")?;
            let (mut out, mut majors) = (vec![], vec![]);
            for r in j.as_array().into_iter().flatten().filter(|r| r["lts"].is_string()) {
                let v = s(r, "version");
                let major = v.split('.').next().unwrap_or("").to_string();
                if majors.contains(&major) { continue; }
                majors.push(major);
                let f = format!("node-{v}-win-x64.zip");
                let sums = text(&format!("https://nodejs.org/dist/{v}/SHASUMS256.txt"))?;
                let sha = sums.lines().find(|l| l.ends_with(&f)).and_then(|l| l.split_whitespace().next()).map(String::from);
                out.push(rel("nodejs", &v[1..], format!("https://nodejs.org/dist/{v}/{f}"), sha, Archive::Zip));
                if out.len() == 3 { break; }
            }
            out
        }
        "python" => {
            let j = json("https://api.nuget.org/v3-flatcontainer/python/index.json")?;
            let mut out: Vec<Release> = vec![];
            for v in j["versions"].as_array().into_iter().flatten().rev().filter_map(|v| v.as_str()).filter(|v| !v.contains('-')) {
                let minor = v.rsplit_once('.').map_or(v, |x| x.0);
                if out.iter().any(|r| r.version.starts_with(&format!("{minor}."))) { continue; }
                out.push(rel("python", v, format!("https://api.nuget.org/v3-flatcontainer/python/{v}/python.{v}.nupkg"), None, Archive::ZipSub("tools")));
                if out.len() == 4 { break; }
            }
            out
        }
        "composer" => {
            let j = json("https://getcomposer.org/versions")?;
            let r = &j["stable"][0];
            let v = s(r, "version");
            let sum = text(&format!("https://getcomposer.org/download/{v}/composer.phar.sha256sum"))?;
            vec![rel("composer", v, format!("https://getcomposer.org/download/{v}/composer.phar"),
                sum.split_whitespace().next().map(String::from), Archive::File("composer.phar"))]
        }
        "redis" => github("redis", "redis-windows/redis-windows", r"Windows-x64-msys2\.zip$", Archive::Zip)?,
        "mailpit" => github("mailpit", "axllent/mailpit", r"windows-amd64\.zip$", Archive::Zip)?,
        "meilisearch" => github("meilisearch", "meilisearch/meilisearch", r"^meilisearch-windows-amd64\.exe$", Archive::File("meilisearch.exe"))?,
        "git" => github("git", "git-for-windows/git", r"^MinGit-[\d.]+-64-bit\.zip$", Archive::Zip)?,
        "heidisql" => github("heidisql", "HeidiSQL/HeidiSQL", r"64_Portable\.zip$", Archive::Zip)?,
        "adminer" => github("adminer", "vrana/adminer", r"^adminer-[\d.]+\.php$", Archive::File("adminer.php"))?,
        "phpmyadmin" => {
            let j = json("https://www.phpmyadmin.net/home_page/version.json")?;
            let v = s(&j, "version");
            let url = format!("https://files.phpmyadmin.net/phpMyAdmin/{v}/phpMyAdmin-{v}-all-languages.zip");
            let sum = text(&format!("{url}.sha256"))?;
            vec![rel("phpmyadmin", v, url, sum.split_whitespace().next().map(String::from), Archive::Zip)]
        }
        "seaweedfs" => github("seaweedfs", "seaweedfs/seaweedfs", r"^windows_amd64\.zip$", Archive::Zip)?,
        // The build that also runs on processors without AVX2.
        "bun" => github("bun", "oven-sh/bun", r"^bun-windows-x64-baseline\.zip$", Archive::Zip)?,
        "deno" => github("deno", "denoland/deno", r"^deno-x86_64-pc-windows-msvc\.zip$", Archive::Zip)?,
        "wpcli" => github("wpcli", "wp-cli/wp-cli", r"^wp-cli-[\d.]+\.phar$", Archive::File("wp-cli.phar"))?,
        "symfony" => github("symfony", "symfony-cli/symfony-cli", r"^symfony-cli_windows_amd64\.zip$", Archive::Zip)?,
        "dbgate" => github("dbgate", "dbgate/dbgate", r"^dbgate-[\d.]+-win_x64\.zip$", Archive::Zip)?,
        "dbeaver" => github("dbeaver", "dbeaver/dbeaver", r"^dbeaver-ce-[\d.]+-windows-x86_64\.zip$", Archive::Zip)?,
        "compass" => github("compass", "mongodb-js/compass", r"^mongodb-compass-[\d.]+-win32-x64\.zip$", Archive::Zip)?,
        "redisdesktop" => github("redisdesktop", "qishibo/AnotherRedisDesktopManager", r"win-[\d.]+-x64\.zip$", Archive::Zip)?,
        "sqlitebrowser" => github("sqlitebrowser", "sqlitebrowser/sqlitebrowser", r"win64\.zip$", Archive::Zip)?,
        "cloudflared" => github("cloudflared", "cloudflare/cloudflared", r"^cloudflared-windows-amd64\.exe$", Archive::File("cloudflared.exe"))?,
        "ngrok" => vec![rel("ngrok", "3", "https://bin.equinox.io/c/bNyj1mQVY4c/ngrok-v3-stable-windows-amd64.zip".into(), None, Archive::Zip)],
        _ => bail!("{kind}: {}", crate::i18n::t("indirme kaynağı yok, zip olarak içe aktarın", "no download source, import it as a zip")),
    };
    v.sort_by_key(|r| std::cmp::Reverse(crate::packages::version_key(&r.version)));
    v.dedup_by(|a, b| a.name == b.name);
    if v.is_empty() {
        bail!("{kind}: {}", crate::i18n::t("sürüm listesi okunamadı", "could not read the version list"));
    }
    Ok(v)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_php_series_shows_up_by_itself() {
        let b = |v: &str| serde_json::json!({ "version": v, "nts-vs18-x64": { "zip": { "path": format!("php-{v}-nts-Win32-vs18-x64.zip"), "sha256": "ab" } } });
        let mut l = php_releases(&serde_json::json!({ "8.5": b("8.5.14"), "8.6": b("8.6.4"), "8.7": b("8.7.0") }));
        l.reverse();
        assert_eq!(l.iter().map(|r| r.version.as_str()).collect::<Vec<_>>(), ["8.7.0", "8.6.4", "8.5.14"]);
        assert_eq!(starter("php", &l).version, "8.6.4");
        let n: Vec<_> = ["1.31.11", "1.30.9"].iter().map(|v| Release { version: v.to_string(), ..l[0].clone() }).collect();
        assert_eq!((starter("nginx", &n).version.as_str(), starter("redis", &n).version.as_str()), ("1.30.9", "1.31.11"));
    }
}
