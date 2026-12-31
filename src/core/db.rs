//! Database chores: create, list, back up, import, change the root password.
use crate::{app::App, config::Config, i18n::t, laravel, packages::{self, Package}, win};
use anyhow::{Context, Result, bail};
use std::{fs::File, io::{BufRead, BufReader, Read, Write}, os::windows::process::CommandExt, path::{Path, PathBuf}, process::{Command, Stdio}};

pub const SQL_KINDS: &[&str] = &["mysql", "mariadb", "postgresql"];

pub fn valid_name(n: &str) -> bool {
    !n.is_empty() && n.len() <= 63 && n.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-') && !n.starts_with('-')
}

/// The SQL server that is running, or the enabled one.
pub fn current(app: &App) -> Result<&Package> {
    let up = SQL_KINDS.iter().find(|k| crate::services::running(&app.paths, k).is_some());
    let kind = up.or_else(|| SQL_KINDS.iter().find(|k| app.config.is_enabled(k)));
    kind.and_then(|k| packages::active(&app.packages, &app.config, k))
        .context(t("Etkin bir SQL sunucusu yok", "No SQL server is enabled"))
}

/// The server for PostgreSQL or for MySQL and MariaDB: the running one, or the enabled one. Both families can run side by side.
pub fn of_family(app: &App, pg: bool) -> Result<&Package> {
    let kinds = || SQL_KINDS.iter().filter(|k| (**k == "postgresql") == pg);
    kinds().find(|k| crate::services::running(&app.paths, k).is_some()).or_else(|| kinds().find(|k| app.config.is_enabled(k)))
        .and_then(|k| packages::active(&app.packages, &app.config, k))
        .with_context(|| format!("{} {}", if pg { "PostgreSQL" } else { "MySQL / MariaDB" }, t("etkin değil", "is not enabled")))
}

/// The server a project's DB_CONNECTION asks for; None for SQLite and unknown ones.
pub(crate) fn for_driver<'a>(app: &'a App, driver: &str) -> Option<&'a Package> { of_family(app, is_pg(driver)?).ok() }

/// Servers that run right now.
pub fn up(app: &App) -> Vec<&Package> { SQL_KINDS.iter().filter(|k| app.pid(k).is_some()).filter_map(|k| app.active(k)).collect() }

fn tool(pkg: &Package, names: &[&str]) -> Result<PathBuf> {
    let bin = win::ascii_path(&pkg.dir).join("bin");
    names.iter().map(|n| bin.join(format!("{n}.exe"))).find(|p| p.is_file())
        .with_context(|| format!("{} not found in {}", names[0], pkg.dir.display()))
}

fn client(cfg: &Config, pkg: &Package, names: &[&str]) -> Result<Command> {
    let pg = pkg.kind == "postgresql";
    let mut c = Command::new(tool(pkg, names)?);
    if pg {
        c.args(["-h", "127.0.0.1", "-U", "postgres", "-p", &cfg.ports.postgresql.to_string()]).env("PGPASSWORD", &cfg.db_password);
    } else {
        c.args(["--no-defaults", "-h127.0.0.1", "-uroot", &format!("-P{}", cfg.ports.mysql), "--default-character-set=utf8mb4"])
            .env("MYSQL_PWD", &cfg.db_password);
    }
    c.creation_flags(win::NO_WINDOW).stdin(Stdio::null());
    Ok(c)
}

fn finish(mut c: Command) -> Result<String> { answer(c.output()?) }

fn answer(o: std::process::Output) -> Result<String> {
    if !o.status.success() {
        bail!("{}", String::from_utf8_lossy(&o.stderr).trim());
    }
    Ok(String::from_utf8_lossy(&o.stdout).into_owned())
}

pub fn query(app: &App, sql: &str) -> Result<String> { query_on(app, current(app)?, sql) }

/// Runs SQL on one server; columns come back separated by tabs. It goes in through stdin: arguments show up in the process list and lose letters outside the system's code page.
pub fn query_on(app: &App, pkg: &Package, sql: &str) -> Result<String> {
    let mut c = if pkg.kind == "postgresql" {
        let mut c = client(&app.config, pkg, &["psql"])?;
        c.args(["-At", "-q", "-F", "\t", "-v", "ON_ERROR_STOP=1", "-d", "postgres", "-f", "-"]).env("PGCLIENTENCODING", "UTF8");
        c
    } else {
        let mut c = client(&app.config, pkg, &["mysql", "mariadb"])?;
        c.args(["-N", "-B", "--binary-mode"]);
        c
    };
    let mut child = c.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()?;
    // A client that could not connect is gone before it reads; its own message says why.
    let _ = child.stdin.take().context("stdin")?.write_all(format!("{};\n", sql.trim_end_matches(';')).as_bytes());
    answer(child.wait_with_output()?)
}

const SYSTEM: &[&str] = &["information_schema", "performance_schema", "mysql", "sys", "postgres"];

pub fn list(app: &App) -> Result<Vec<String>> { list_on(app, current(app)?) }

pub fn list_on(app: &App, pkg: &Package) -> Result<Vec<String>> {
    let pg = pkg.kind == "postgresql";
    let out = query_on(app, pkg, if pg { "SELECT datname FROM pg_database WHERE NOT datistemplate" } else { "SHOW DATABASES" })?;
    Ok(out.lines().filter_map(|l| fields(l, pg).into_iter().next()).filter(|l| !l.is_empty() && !SYSTEM.contains(&l.as_str())).collect())
}

pub fn create(app: &App, name: &str) -> Result<()> { create_on(app, current(app)?, name, None) }

/// Does nothing where the database is already there.
pub fn create_on(app: &App, pkg: &Package, name: &str, collation: Option<&str>) -> Result<()> {
    if !valid_name(name) {
        bail!("{}", t("Veritabanı adında yalnızca harf, rakam, - ve _ olabilir", "Database names may contain letters, digits, - and _ only"));
    }
    if list_on(app, pkg)?.iter().any(|d| same_name(pkg, d, name)) {
        return Ok(());
    }
    make(app, pkg, name, collation)
}

fn make(app: &App, pkg: &Package, name: &str, collation: Option<&str>) -> Result<()> {
    let n = quote_name(pkg, name);
    query_on(app, pkg, &match collation {
        _ if pkg.kind == "postgresql" => format!("CREATE DATABASE {n}"),
        Some(c) if valid_name(c) => format!("CREATE DATABASE {n} CHARACTER SET {} COLLATE {c}", c.split('_').next().unwrap_or("utf8mb4")),
        _ => format!("CREATE DATABASE {n} CHARACTER SET utf8mb4"),
    }).map(|_| ())
}

/// MySQL and MariaDB keep names in lower case on Windows.
pub fn same_name(pkg: &Package, a: &str, b: &str) -> bool { if pkg.kind == "postgresql" { a == b } else { a.to_lowercase() == b.to_lowercase() } }

fn quote_name(pkg: &Package, n: &str) -> String {
    if pkg.kind == "postgresql" { format!("\"{}\"", n.replace('"', "\"\"")) } else { format!("`{}`", n.replace('`', "``")) }
}

fn quote_text(s: &str) -> String { format!("'{}'", s.replace('\\', "\\\\").replace('\'', "''")) }

/// For `-d`: a bare name with "=" in it would be read as connection settings.
fn pg_name(n: &str) -> String { format!("dbname='{}'", n.replace('\\', "\\\\").replace('\'', "\\'")) }

/// Columns of one line; the MySQL client writes tabs and line ends inside values as \t and \n.
fn fields(line: &str, pg: bool) -> Vec<String> {
    line.trim_end_matches('\r').split('\t').map(|f| {
        if pg || !f.contains('\\') { return f.into(); }
        let (mut out, mut it) = (String::new(), f.chars());
        while let Some(c) = it.next() {
            out.push(if c != '\\' { c } else { match it.next() { Some('t') => '\t', Some('n') => '\n', Some('0') => '\0', Some(c) => c, None => '\\' } });
        }
        out
    }).collect()
}

/// First line of a dump: the tools leave out the default for tables that are made later, a Turkish sort order for instance.
/// It names no database, so it works in the one the dump goes into.
pub(crate) fn collation_line(charset: &str, collation: &str) -> String {
    if valid_name(charset) && valid_name(collation) { format!("ALTER DATABASE CHARACTER SET {charset} COLLATE {collation};\n") } else { String::new() }
}

pub(crate) fn collation_query(db: &str) -> String { format!("SELECT default_character_set_name, default_collation_name FROM information_schema.schemata WHERE schema_name = {}", quote_text(db)) }

pub(crate) fn dump_to(app: &App, pkg: &Package, db: &str, file: &Path) -> Result<()> {
    // Both tools take the name in the system's code page and then look for another one.
    if !db.is_ascii() { bail!("{}", t("Adında Türkçe karakter olan veritabanını sunucunun yedek aracı okuyamıyor.", "The server's backup tool cannot read a database whose name has non-English letters.")); }
    let mut c = if pkg.kind == "postgresql" {
        let mut c = client(&app.config, pkg, &["pg_dump"])?;
        c.args(["-d", &pg_name(db)]);
        c
    } else {
        let mut c = client(&app.config, pkg, &["mysqldump", "mariadb-dump"])?;
        c.args(["--single-transaction", "--events", "--triggers"]);
        // It cannot look for routines in a database whose name has quotes.
        if !db.contains(['\'', '"', '\\']) { c.arg("--routines"); }
        else if query_on(app, pkg, &format!("SELECT COUNT(*) FROM information_schema.routines WHERE routine_schema = {}", quote_text(db)))?.trim() != "0" {
            bail!("{}", t("Adında tırnak olan bir veritabanının yordamları yedeklenemiyor.", "Stored routines of a database with quotes in its name cannot be backed up."));
        }
        c.args(["--", db]);
        c
    };
    let mut out = File::create(file)?;
    if pkg.kind != "postgresql" && let Some((a, b)) = query_on(app, pkg, &collation_query(db))?.trim().split_once('\t') { out.write_all(collation_line(a, b).as_bytes())?; }
    c.stdout(out).stderr(Stdio::piped());
    finish(c).map(|_| ())
}

/// Dumps every database of every running server to its own .sql file, in a new dated folder per server.
pub fn backup(app: &App) -> Result<Vec<PathBuf>> {
    let up = up(app);
    if up.is_empty() { bail!("{}", t("Önce veritabanı sunucusunu başlatın.", "Start the database server first.")); }
    let mut all = vec![];
    for p in &up { all.push((*p, list_on(app, p)?)); }
    // A server without databases is no reason to stop, unless there is nothing else.
    if all.iter().any(|a| !a.1.is_empty()) { all.retain(|a| !a.1.is_empty()); }
    all.into_iter().map(|(p, dbs)| backup_on(app, p, &dbs)).collect()
}

pub fn backup_on(app: &App, pkg: &Package, dbs: &[String]) -> Result<PathBuf> {
    if dbs.is_empty() {
        bail!("{}", t("Yedeklenecek veritabanı yok", "There are no databases to back up"));
    }
    let dir = loop {
        let now = time::OffsetDateTime::now_local().unwrap_or_else(|_| time::OffsetDateTime::now_utc());
        let stamp = now.format(time::macros::format_description!("[year]-[month]-[day]_[hour]-[minute]-[second]"))?;
        let dir = app.paths.backup().join(format!("{}_{stamp}", pkg.kind));
        if !dir.exists() { break dir; }
        std::thread::sleep(std::time::Duration::from_millis(200));
    };
    std::fs::create_dir_all(&dir)?;
    let mut errors = vec![];
    for db in dbs {
        // Half a dump must not look like a backup.
        let part = dir.join("dump.part");
        if let Err(e) = dump_to(app, pkg, db, &part).and_then(|_| Ok(std::fs::rename(&part, dir.join(dump_name(db)))?)) {
            let _ = std::fs::remove_file(&part);
            errors.push(format!("{db}: {e:#}"));
        }
    }
    if !errors.is_empty() {
        let _ = std::fs::remove_dir(&dir);
        bail!("{}", errors.join("\n"));
    }
    Ok(dir)
}

/// Goes to the server the dump was written for.
pub fn import(app: &App, db: &str, file: &Path) -> Result<()> {
    let mut head = vec![];
    File::open(file)?.take(8000).read_to_end(&mut head)?;
    let pkg = match written_for(&String::from_utf8_lossy(&head)) { Some(pg) => of_family(app, pg)?, None => current(app)? };
    import_from(app, pkg, db, open_dump(pkg, file)?)
}

/// A dump line that would leave the chosen database, or that only works with the old server's users.
fn foreign(line: &[u8], pg: bool) -> bool {
    let s = String::from_utf8_lossy(&line[..line.len().min(400)]).trim_start().to_uppercase();
    if pg {
        s.starts_with("\\CONNECT ") || s.starts_with("CREATE DATABASE ") || s.starts_with("DROP DATABASE ") || s.starts_with("ALTER DATABASE ") || (s.starts_with("ALTER ") && s.contains(" OWNER TO "))
            || s.starts_with("GRANT ") || s.starts_with("REVOKE ") || s.starts_with("ALTER DEFAULT PRIVILEGES")
    } else {
        // MariaDB's "sandbox" line is an unknown command for MySQL.
        s.starts_with("USE ") || s.starts_with("CREATE DATABASE ") || s.starts_with("DROP DATABASE ") || (s.starts_with("/*!") && (s.contains(" DROP DATABASE ") || s.contains("CREATE DATABASE "))) || (s.starts_with("/*") && s.contains("999999\\-"))
    }
}

/// What to do with an "ALTER DATABASE" line of a dump: it may name the old database, and its collation may be unknown here.
fn alter_line(line: &[u8], known: &dyn Fn(&str) -> bool) -> Option<Option<String>> {
    static RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"(?i)^\s*ALTER DATABASE\s+(?:`(?:[^`]|``)*`\s+)?(CHARACTER SET\s+\w+\s+COLLATE\s+(\w+))\s*;\s*$").unwrap());
    let s = std::str::from_utf8(line).ok()?;
    let c = RE.captures(s)?;
    Some(known(&c[2]).then(|| format!("ALTER DATABASE {};\n", &c[1])))
}

/// Feeds a dump into one database, whatever database it names itself.
pub fn import_from(app: &App, pkg: &Package, db: &str, dump: Box<dyn BufRead + Send>) -> Result<()> {
    create_on(app, pkg, db, None)?;
    import_into(app, pkg, db, dump)
}

fn import_into(app: &App, pkg: &Package, db: &str, mut dump: Box<dyn BufRead + Send>) -> Result<()> {
    let pg = pkg.kind == "postgresql";
    let mut c = if pg {
        let mut c = client(&app.config, pkg, &["psql"])?;
        c.args(["-q", "-v", "ON_ERROR_STOP=1", "-d", &pg_name(db)]);
        c
    } else {
        let mut c = client(&app.config, pkg, &["mysql", "mariadb"])?;
        // Also keeps the client from running shell commands a dump may carry.
        // Its own limit of 16 MB per statement is lower than the server's.
        c.args(["--binary-mode", "--max-allowed-packet=1G", &format!("--database={db}")]);
        c
    };
    // Each server has collations the other does not know.
    let (from, to): (&[u8], &[u8]) = if pkg.kind == "mariadb" { (b"utf8mb4_0900_ai_ci", b"utf8mb4_unicode_ci") } else { (b"utf8mb4_uca1400_ai_ci", b"utf8mb4_0900_ai_ci") };
    let have: std::collections::HashSet<String> = collations(app, pkg)?.into_iter().map(|c| c.0.to_lowercase()).collect();
    let mut child = c.stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::piped()).spawn()?;
    let (mut to_client, mut err) = (std::io::BufWriter::new(child.stdin.take().context("stdin")?), child.stderr.take().context("stderr")?);
    let mut said = String::new();
    let fed = std::thread::scope(|s| {
        let feed = s.spawn(move || -> std::io::Result<()> {
            let (mut line, mut fresh) = (vec![], true);
            loop {
                line.clear();
                if dump.read_until(b'\n', &mut line)? == 0 { break; }
                let blank = line.iter().all(|b| b.is_ascii_whitespace());
                // Only where a statement starts: the same words inside a text column are data.
                if fresh && !blank && foreign(&line, pg) { continue; }
                let starts = fresh;
                if !blank { fresh = line.trim_ascii_end().ends_with(b";") || line.starts_with(b"--") || line.trim_ascii_end().ends_with(b"\\."); }
                if !pg && line.len() < 2000 && let Some(i) = line.windows(from.len()).position(|w| w == from) { line.splice(i..i + from.len(), to.iter().copied()); }
                if !pg && starts && line.len() < 2000 && let Some(new) = alter_line(&line, &|c| have.contains(&c.to_lowercase())) {
                    let Some(new) = new else { continue };
                    line = new.into_bytes();
                }
                to_client.write_all(&line)?;
            }
            to_client.flush()
        });
        let _ = err.read_to_string(&mut said);
        feed.join().unwrap_or(Ok(()))
    });
    if !child.wait()?.success() { bail!("{}", said.trim()); }
    fed.with_context(|| t("Döküm okunamadı", "The dump could not be read"))
}

// ---- For the database page ------------------------------------------------------------------

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Db {
    pub name: String,
    pub charset: String,
    pub collation: String,
    pub size: u64,
    /// Unix time of the last write, where the server still knows it.
    pub changed: Option<i64>,
    /// PostgreSQL can close a database to connections.
    pub open: bool,
}

pub fn now() -> i64 { time::OffsetDateTime::now_utc().unix_timestamp() }

pub fn databases(app: &App, pkg: &Package) -> Result<Vec<Db>> {
    let pg = pkg.kind == "postgresql";
    let out = query_on(app, pkg, &if pg {
        // The column with an ICU or built-in locale has had three names.
        "SELECT datname, pg_encoding_to_char(encoding), COALESCE(to_jsonb(d)->>'datlocale', to_jsonb(d)->>'daticulocale', datcollate), pg_database_size(oid), 'NULL', datallowconn::int FROM pg_database d WHERE NOT datistemplate".to_string()
    } else {
        // MySQL 8 answers sizes and times from a day-old cache otherwise. `update_time` starts empty with the server.
        format!("{}SELECT s.schema_name, s.default_character_set_name, s.default_collation_name, CAST(COALESCE(SUM(t.data_length + t.index_length), 0) AS UNSIGNED), TIMESTAMPDIFF(SECOND, MAX(t.update_time), NOW()), 1 \
            FROM information_schema.schemata s LEFT JOIN information_schema.tables t ON t.table_schema = s.schema_name GROUP BY 1, 2, 3",
            if pkg.kind == "mysql" && packages::version_key(&pkg.name).first() >= Some(&8) { "SET SESSION information_schema_stats_expiry = 0; " } else { "" })
    })?;
    let now = now();
    Ok(out.lines().map(|l| fields(l, pg)).filter(|f| f.len() == 6 && !SYSTEM.contains(&f[0].as_str())).map(|f| Db {
        size: f[3].parse().unwrap_or(0), changed: f[4].parse::<i64>().ok().map(|s| now - s.max(0)), open: f[5] == "1", name: f[0].clone(), charset: f[1].clone(), collation: f[2].clone(),
    }).collect())
}

/// (collation, character set) of a MySQL or MariaDB server.
pub fn collations(app: &App, pkg: &Package) -> Result<Vec<(String, String)>> {
    if pkg.kind == "postgresql" { return Ok(vec![]); }
    let out = query_on(app, pkg, "SELECT collation_name, character_set_name FROM information_schema.collation_character_set_applicability ORDER BY 1")?;
    Ok(out.lines().filter_map(|l| l.split_once('\t')).map(|(a, b)| (a.trim().to_string(), b.trim().to_string())).filter(|(a, b)| valid_name(a) && valid_name(b)).collect())
}

/// Default for tables made from now on; without a collation the character set's own one is used.
pub fn set_collation(app: &App, pkg: &Package, db: &str, charset: &str, collation: Option<&str>) -> Result<()> {
    if pkg.kind == "postgresql" || !valid_name(charset) || !collation.is_none_or(valid_name) { bail!("{charset}: not a character set of this server"); }
    query_on(app, pkg, &format!("ALTER DATABASE {} CHARACTER SET {charset}{}", quote_name(pkg, db), collation.map(|c| format!(" COLLATE {c}")).unwrap_or_default())).map(|_| ())
}

pub fn drop_on(app: &App, pkg: &Package, name: &str) -> Result<()> {
    if !list_on(app, pkg)?.iter().any(|d| d == name) { bail!("{} {name}", t("Veritabanı yok:", "No such database:")); }
    // Open connections would keep PostgreSQL from dropping it.
    let force = if pkg.kind == "postgresql" && packages::version_key(&pkg.name).first() >= Some(&13) { " WITH (FORCE)" } else { "" };
    query_on(app, pkg, &format!("DROP DATABASE {}{force}", quote_name(pkg, name))).map(|_| ())
}

/// Which family wrote a dump, as far as its first lines say.
fn written_for(head: &str) -> Option<bool> {
    if head.contains("PostgreSQL database") || head.contains("pg_catalog") { Some(true) }
    else if ["-- MySQL dump", "-- MariaDB dump", "-- phpMyAdmin SQL", "ENGINE=InnoDB"].iter().any(|m| head.contains(m)) { Some(false) } else { None }
}

/// A .sql or .sql.gz file, refused where it is for another kind of server.
fn open_dump(pkg: &Package, file: &Path) -> Result<Box<dyn BufRead + Send>> {
    let open = || -> Result<Box<dyn BufRead + Send>> {
        let f = BufReader::new(File::open(file).with_context(|| file.display().to_string())?);
        Ok(if file.extension().is_some_and(|e| e.eq_ignore_ascii_case("gz")) { Box::new(BufReader::new(flate2::read::MultiGzDecoder::new(f))) } else { Box::new(f) })
    };
    let mut head = vec![];
    open()?.take(8000).read_to_end(&mut head).with_context(|| t("Döküm okunamadı", "The dump could not be read"))?;
    if head.starts_with(b"PGDMP") { bail!("{}", t("Bu, pg_dump'ın özel biçimi. Düz .sql olarak yeniden alın.", "This is pg_dump's custom format. Dump it again as plain .sql.")); }
    if let Some(pg) = written_for(&String::from_utf8_lossy(&head)) && pg != (pkg.kind == "postgresql") {
        bail!("{} {}.", t("Bu döküm için gereken sunucu:", "This dump needs"), if pg { "PostgreSQL" } else { "MySQL / MariaDB" });
    }
    open()
}

/// Puts a dump into a database. A new one is created; one that is there is backed up first and, with `empty`, made anew.
/// When the dump fails, the old content comes back. Returns the folder of the backup it took.
pub fn restore(app: &App, pkg: &Package, db: &str, file: &Path, empty: bool) -> Result<Option<PathBuf>> {
    let dump = open_dump(pkg, file)?;
    let Some(old) = databases(app, pkg)?.into_iter().find(|d| same_name(pkg, &d.name, db)) else {
        create_on(app, pkg, db, None)?;
        return match import_into(app, pkg, db, dump) {
            Ok(()) => Ok(None),
            Err(e) => { let made = list_on(app, pkg)?.into_iter().find(|d| same_name(pkg, d, db)); if let Some(d) = made { drop_on(app, pkg, &d)?; } Err(e) }
        };
    };
    let safe = backup_on(app, pkg, std::slice::from_ref(&old.name))?;
    let anew = || { drop_on(app, pkg, &old.name)?; make(app, pkg, &old.name, Some(&old.collation)) };
    let done = if empty { anew().and_then(|_| import_into(app, pkg, &old.name, dump)) } else { import_into(app, pkg, &old.name, dump) };
    if let Err(e) = done {
        let back = anew().and_then(|_| import_into(app, pkg, &old.name, open_dump(pkg, &safe.join(dump_name(&old.name)))?));
        let note = match back {
            Ok(()) => t("Veritabanı eski hâline döndürüldü.", "The database is back as it was.").to_string(),
            Err(b) => format!("{} {b:#}", t("Eski hâline de döndürülemedi, yedeği duruyor:", "It could not be put back either, its backup is kept:")),
        };
        bail!("{e:#}\n\n{note}\n{}", safe.display());
    }
    Ok(Some(safe))
}

/// File name of a dump; what Windows does not allow in names is written as %XX.
fn dump_name(db: &str) -> String {
    let device = ["con", "prn", "aux", "nul"].contains(&db.to_lowercase().as_str()) || (db.len() == 4 && ["com", "lpt"].iter().any(|d| db.to_lowercase().starts_with(d)));
    let mut s = String::new();
    for (i, c) in db.chars().enumerate() {
        if (c as u32) < 32 || "<>:\"/\\|?*%".contains(c) || (device && i == 0) { s += &format!("%{:02X}", c as u32); } else { s.push(c); }
    }
    s + ".sql"
}

fn dumped_db(file: &str) -> Option<String> {
    let (s, mut out) = (file.strip_suffix(".sql")?, String::new());
    let mut rest = s;
    while let Some(i) = rest.find('%') {
        out += &rest[..i];
        match rest.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok()) {
            Some(b) => { out.push(b as char); rest = &rest[i + 3..]; }
            None => { out.push('%'); rest = &rest[i + 1..]; }
        }
    }
    Some(out + rest)
}

#[derive(Clone, Debug)]
pub struct Backup { pub dir: PathBuf, pub kind: &'static str, pub when: i64, /// Database, file, size.
    pub files: Vec<(String, PathBuf, u64)> }

/// Server and local time of a backup folder, "mysql_2026-12-24_10-30-00".
fn backup_folder(name: &str) -> Option<(&'static str, time::PrimitiveDateTime)> {
    let (kind, stamp) = name.split_once('_')?;
    let kind = *SQL_KINDS.iter().find(|k| **k == kind)?;
    let n: Vec<u16> = stamp.split(['-', '_']).map(|p| p.parse().ok()).collect::<Option<_>>()?;
    let [y, mo, d, h, mi, s] = n[..] else { return None };
    let day = time::Date::from_calendar_date(y as i32, time::Month::try_from(u8::try_from(mo).ok()?).ok()?, u8::try_from(d).ok()?).ok()?;
    Some((kind, day.with_hms(u8::try_from(h).ok()?, u8::try_from(mi).ok()?, u8::try_from(s).ok()?).ok()?))
}

/// The backups `backup` made, newest first.
pub fn backups(app: &App) -> Vec<Backup> {
    let mut v: Vec<Backup> = std::fs::read_dir(app.paths.backup()).into_iter().flatten().flatten().filter_map(|e| {
        let (kind, at) = backup_folder(&e.file_name().to_string_lossy())?;
        let offset = time::UtcOffset::local_offset_at(at.assume_utc()).unwrap_or(time::UtcOffset::UTC);
        let mut files: Vec<_> = std::fs::read_dir(e.path()).ok()?.flatten()
            .filter_map(|f| Some((dumped_db(&f.file_name().to_string_lossy())?, f.path(), f.metadata().ok()?.len()))).collect();
        files.sort();
        (!files.is_empty()).then_some(Backup { dir: e.path(), kind, when: at.assume_offset(offset).unix_timestamp(), files })
    }).collect();
    v.sort_by_key(|b| -b.when);
    v
}

/// Bytes in the data folders of a server, of every version.
pub fn space(app: &App, kind: &str) -> u64 {
    fn walk(d: &Path) -> u64 { std::fs::read_dir(d).into_iter().flatten().flatten().map(|e| match e.metadata() { Ok(m) if m.is_dir() => walk(&e.path()), Ok(m) => m.len(), Err(_) => 0 }).sum() }
    data_dirs(app, kind).iter().map(|d| walk(d)).sum()
}

pub fn data_dirs(app: &App, kind: &str) -> Vec<PathBuf> {
    std::fs::read_dir(app.paths.data()).into_iter().flatten().flatten().filter(|e| e.file_name().to_string_lossy().split_once('-').is_some_and(|(k, _)| k == kind)).map(|e| e.path()).collect()
}

/// A statement as the server sums it up: with "?" for its values.
#[derive(Clone, Debug, PartialEq)]
pub struct Statement { pub text: String, pub count: u64, pub errors: u64, pub avg_ms: f64, pub seen: i64 }

/// What ran in a database lately, newest first; None where the server does not keep track.
pub fn statements(app: &App, pkg: &Package, db: &str) -> Result<Option<Vec<Statement>>> {
    if pkg.kind == "postgresql" || query_on(app, pkg, "SELECT @@performance_schema")?.trim() != "1" { return Ok(None); }
    let out = query_on(app, pkg, &format!("SELECT digest_text, count_star, sum_errors, avg_timer_wait / 1000000000, TIMESTAMPDIFF(SECOND, last_seen, NOW()) \
        FROM performance_schema.events_statements_summary_by_digest WHERE schema_name = {} AND digest_text IS NOT NULL ORDER BY last_seen DESC LIMIT 400", quote_text(db)))?;
    let now = now();
    Ok(Some(out.lines().map(|l| fields(l, false)).filter(|f| f.len() == 5 && of_interest(&f[0])).take(60).map(|f| Statement {
        count: f[1].parse().unwrap_or(0), errors: f[2].parse().unwrap_or(0), avg_ms: f[3].parse().unwrap_or(0.0), seen: now - f[4].parse::<i64>().unwrap_or(0).max(0), text: f[0].clone(),
    }).collect()))
}

/// Leaves out what clients and our own backups say around the real work.
fn of_interest(s: &str) -> bool {
    let s = s.to_uppercase();
    let first = s.split([' ', '(']).find(|w| !w.is_empty()).unwrap_or("");
    ["SELECT", "INSERT", "UPDATE", "DELETE", "REPLACE", "WITH", "CALL", "CREATE", "ALTER", "DROP", "TRUNCATE", "RENAME", "LOAD"].contains(&first) && !s.contains("INFORMATION_SCHEMA")
        && !["SELECT @@", "SELECT SQL_NO_CACHE * FROM", "SELECT SCHEMA (", "SELECT DATABASE (", "SELECT LAST_INSERT_ID", "SELECT CONNECTION_ID"].iter().any(|p| s.starts_with(p))
}

/// A database a project says it uses.
#[derive(Clone, Debug, PartialEq)]
pub struct Link { pub site: String, pub db: String, pub pg: bool, pub port: u16 }

pub fn links(app: &App) -> Vec<Link> {
    app.sites.iter().filter_map(|s| {
        let read = |f: &str| std::fs::read_to_string(s.dir.join(f)).ok();
        let (db, pg, port) = read(".env").and_then(|t| env_link(&t)).or_else(|| read("wp-config.php").and_then(|t| wp_link(&t)))?;
        Some(Link { site: s.name.clone(), db, pg, port })
    }).collect()
}

pub(crate) fn env_link(text: &str) -> Option<(String, bool, u16)> {
    let get = |k: &str| laravel::env_get(text, k).filter(|v| !v.is_empty());
    if let Some(u) = get("DB_URL").or_else(|| get("DATABASE_URL")) {
        let (scheme, rest) = u.split_once("://")?;
        let pg = is_pg(scheme)?;
        let (at, path) = rest.split_once('/')?;
        let (host, port) = split_port(at.rsplit('@').next()?, pg);
        let db = path.split(['?', '#']).next()?;
        return (laravel::is_local(&host) && !db.is_empty()).then(|| (db.into(), pg, port));
    }
    let pg = is_pg(&get("DB_CONNECTION")?)?;
    let port = get("DB_PORT").and_then(|p| p.parse().ok()).unwrap_or(split_port("", pg).1);
    (laravel::is_local(&get("DB_HOST").unwrap_or("127.0.0.1".into()))).then_some((get("DB_DATABASE")?, pg, port))
}

fn is_pg(driver: &str) -> Option<bool> {
    match driver { "pgsql" | "postgres" | "postgresql" => Some(true), "mysql" | "mariadb" | "mysqli" => Some(false), _ => None }
}

fn split_port(host: &str, pg: bool) -> (String, u16) {
    let own = if pg { 5432 } else { 3306 };
    match host.rsplit_once(':') { Some((h, p)) if !h.contains(':') => (h.into(), p.parse().unwrap_or(own)), _ => (host.into(), own) }
}

pub(crate) fn wp_link(text: &str) -> Option<(String, bool, u16)> {
    let get = |k: &str| regex::Regex::new(&format!(r#"(?m)^\s*define\(\s*['"]{k}['"]\s*,\s*['"]([^'"]+)['"]"#)).ok()?.captures(text).map(|c| c[1].to_string());
    let (host, port) = split_port(&get("DB_HOST").unwrap_or("localhost".into()), false);
    laravel::is_local(&host).then_some((get("DB_NAME")?, false, port))
}

/// Servers that keep their old password because they are off, though they already have data.
pub fn password_missed(app: &App) -> Vec<&'static str> {
    ["mysql", "mariadb"].into_iter().filter(|k| app.active(k).is_some() && app.pid(k).is_none() && data_dirs(app, k).iter().any(|d| d.join("mysql").is_dir())).collect()
}

/// Sunucuk keeps one password for all servers, so every running one gets it.
pub fn set_password_all(app: &mut App, new: &str) -> Result<()> {
    if new.contains(['\'', '\\', '\n', '\r', '\0']) { bail!("{}", t("Parola ' ve \\ içeremez", "The password cannot contain ' or \\")); }
    let up: Vec<Package> = SQL_KINDS.iter().filter(|k| app.pid(k).is_some()).filter_map(|k| app.active(k).cloned()).collect();
    if up.is_empty() { bail!("{}", t("Önce veritabanı sunucusunu başlatın.", "Start the database server first.")); }
    let sql = |p: &Package, pw: &str| if p.kind == "postgresql" { format!("ALTER USER postgres PASSWORD '{pw}'") } else { format!("ALTER USER 'root'@'localhost' IDENTIFIED BY '{pw}'; FLUSH PRIVILEGES") };
    let old = app.clone();
    app.config.db_password = new.into();
    for (i, p) in up.iter().enumerate() {
        if let Err(e) = query_on(&old, p, &sql(p, new)) {
            for q in &up[..i] { let _ = query_on(app, q, &sql(q, &old.config.db_password)); }
            app.config.db_password = old.config.db_password.clone();
            return Err(e).with_context(|| packages::kind(p.kind).map_or(p.kind, |k| k.title));
        }
    }
    app.config.save(&app.paths)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_sort_order_comes_along_without_the_old_name() {
        let to = |s: &str| alter_line(s.as_bytes(), &|c| c != "utf8mb4_yok_ci");
        let line = collation_line("utf8mb4", "utf8mb4_turkish_ci");
        assert_eq!(to(&line), Some(Some(line.clone())));
        assert_eq!(to("ALTER DATABASE `eski-``ad` CHARACTER SET utf8mb4 COLLATE utf8mb4_turkish_ci ;\r\n"), Some(Some(line)));
        assert_eq!(to("ALTER DATABASE `x` CHARACTER SET utf8mb4 COLLATE utf8mb4_yok_ci ;\n"), Some(None));
        assert_eq!(to("INSERT INTO a VALUES ('ALTER DATABASE CHARACTER SET a COLLATE b;');\n"), None);
        assert_eq!(collation_line("utf8mb4", "x; DROP"), "");
    }

    #[test]
    fn dumps_stay_in_the_chosen_database() {
        for l in ["USE `shop`;", "use shop;", "CREATE DATABASE /*!32312 IF NOT EXISTS*/ `shop`;", "/*!40000 DROP DATABASE IF EXISTS `shop`*/;", "/*!999999\\- enable the sandbox mode */ "] { assert!(foreign(l.as_bytes(), false), "{l}"); }
        for l in ["CREATE TABLE `use` (", "INSERT INTO a VALUES ('USE `x`;');", "/*!40101 SET NAMES utf8mb4 */;", "DROP TABLE IF EXISTS `a`;"] { assert!(!foreign(l.as_bytes(), false), "{l}"); }
        assert!(foreign(b"\\connect shop", true) && foreign(b"ALTER TABLE public.a OWNER TO bob;", true) && !foreign(b"ALTER TABLE ONLY public.a", true));
    }

    #[test]
    fn names_are_quoted_for_each_server() {
        let p = |kind| Package { kind, name: String::new(), dir: PathBuf::new(), exe: PathBuf::new(), external: false };
        assert_eq!((quote_name(&p("mysql"), "a`b"), quote_name(&p("postgresql"), "a\"b")), ("`a``b`".into(), "\"a\"\"b\"".into()));
        assert_eq!(quote_text("it's \\"), "'it''s \\\\'");
        assert_eq!(pg_name("it's = 1"), "dbname='it\\'s = 1'");
        assert!(same_name(&p("mysql"), "Shop", "shop") && !same_name(&p("postgresql"), "Shop", "shop"));
        assert_eq!(fields("a\\tb\tc\\\\n", false), ["a\tb", "c\\n"]);
    }

    #[test]
    fn dump_files_carry_any_name() {
        for n in ["shop", "my-shop", "it's", "a\"b/c", "100%", "con", "çiçek"] {
            let f = dump_name(n);
            assert!(!f.contains(['"', '/', '\\', ':']) && f != "con.sql", "{f}");
            assert_eq!(dumped_db(&f).as_deref(), Some(n));
        }
        assert_eq!(dump_name("shop"), "shop.sql");
        assert_eq!(dumped_db("notes.txt"), None);
        let (k, at) = backup_folder("postgresql_2026-12-24_09-05-59").unwrap();
        assert_eq!((k, at.to_string().as_str()), ("postgresql", "2026-12-24 9:05:59.0"));
        for bad in ["env", "mysql", "mysql_2026-13-24_09-05-59", "nginx_2026-12-24_09-05-59", "mysql_eski"] { assert!(backup_folder(bad).is_none(), "{bad}"); }
    }

    #[test]
    fn projects_tell_their_database() {
        let e = |t: &str| env_link(t).map(|(d, pg, p)| format!("{d} {pg} {p}"));
        assert_eq!(e("DB_CONNECTION=mysql\nDB_HOST=127.0.0.1\nDB_PORT=3307\nDB_DATABASE=blog\n").as_deref(), Some("blog false 3307"));
        assert_eq!(e("DB_CONNECTION=pgsql\nDB_DATABASE=shop").as_deref(), Some("shop true 5432"));
        assert_eq!(e("DATABASE_URL=\"postgresql://app:p@ss@127.0.0.1:6132/app?serverVersion=16\"").as_deref(), Some("app true 6132"));
        assert_eq!(e("DB_CONNECTION=sqlite\nDB_DATABASE=a"), None);
        assert_eq!(e("DB_CONNECTION=mysql\nDB_HOST=db.example.com\nDB_DATABASE=live"), None);
        let wp = "define( 'DB_NAME', 'wp_blog' );\ndefine( 'DB_HOST', 'localhost:3307' );\n// define('DB_NAME', 'old');";
        assert_eq!(wp_link(wp), Some(("wp_blog".into(), false, 3307)));
    }

    #[test]
    fn only_real_work_counts_as_a_statement() {
        for s in ["SELECT * FROM `users` ORDER BY `id` DESC", "INSERT INTO `logs` VALUES (...)", "( SELECT ? ) UNION ( SELECT ? )"] { assert!(of_interest(s), "{s}"); }
        for s in ["SHOW CREATE TABLE `a`", "SET NAMES `utf8mb4`", "SELECT @@`version`", "SELECT SQL_NO_CACHE * FROM `users`", "SELECT DATABASE ( )", "SELECT COLUMN_NAME FROM `information_schema` . `COLUMN_STATISTICS`"] { assert!(!of_interest(s), "{s}"); }
        assert_eq!((written_for("-- MySQL dump 10.13"), written_for("-- PostgreSQL database dump"), written_for("SELECT 1;")), (Some(false), Some(true), None));
    }

    /// With SUNUCUK_HOME set to a test home whose servers run; only touches databases it makes.
    #[test]
    #[ignore = "needs running servers"]
    fn backs_up_and_restores_on_real_servers() {
        let app = App::open(crate::paths::Paths::discover().unwrap()).unwrap();
        let mut tried = 0;
        for pkg in SQL_KINDS.iter().filter(|k| app.pid(k).is_some()).filter_map(|k| app.active(k)) {
            tried += 1;
            let table = |db: &str, id: &str| if pkg.kind == "postgresql" { format!("\\connect {}\n{id}", quote_name(pkg, db)) } else { format!("USE {};\n{id}", quote_name(pkg, db)) };
            let rows = |db: &str| query_on(&app, pkg, &table(db, "SELECT name FROM notes ORDER BY 1")).unwrap().replace('\r', "");
            for name in ["snc-test-dash", "snc_test'quote", "snc_test\"two`"] {
                if list_on(&app, pkg).unwrap().iter().any(|d| d == name) { drop_on(&app, pkg, name).unwrap(); }
                if valid_name(name) { create_on(&app, pkg, name, None).unwrap(); } else { assert!(create_on(&app, pkg, name, None).is_err()); make(&app, pkg, name, None).unwrap(); }
                query_on(&app, pkg, &table(name, "CREATE TABLE notes (name varchar(50)); INSERT INTO notes VALUES ('ığüşöç'), ('USE x;')")).unwrap();
                let first = rows(name);
                assert!(first.contains("ığüşöç") && first.lines().count() == 2, "{first}");
                assert!(databases(&app, pkg).unwrap().iter().any(|d| d.name == name && d.open));
                let file = backup_on(&app, pkg, &[name.into()]).unwrap().join(dump_name(name));
                assert!(backups(&app).iter().any(|b| b.files.iter().any(|f| f.0 == name && f.1 == file)));

                query_on(&app, pkg, &table(name, "INSERT INTO notes VALUES ('later'); CREATE TABLE extra (a int)")).unwrap();
                let safe = restore(&app, pkg, name, &file, true).unwrap().expect("a backup of what was there");
                assert_eq!(rows(name), first);
                assert!(std::fs::read_to_string(safe.join(dump_name(name))).unwrap().contains("later"));
                assert!(query_on(&app, pkg, &table(name, "SELECT * FROM extra")).is_err(), "made anew");

                let bad = app.paths.tmp().join("snc_test_bad.sql");
                std::fs::write(&bad, "CREATE TABLE half (a int);\nTHIS IS NOT SQL;\n").unwrap();
                assert!(restore(&app, pkg, name, &bad, true).is_err());
                assert_eq!(rows(name), first, "back as it was");
                assert!(restore(&app, pkg, "snc_test_new", &bad, true).is_err());
                assert!(!list_on(&app, pkg).unwrap().contains(&"snc_test_new".to_string()));
                assert_eq!(restore(&app, pkg, "snc_test_new", &file, true).unwrap(), None);
                assert_eq!(rows("snc_test_new"), first);
                std::fs::remove_file(bad).unwrap();
                for d in [name, "snc_test_new"] { drop_on(&app, pkg, d).unwrap(); }
                assert!(drop_on(&app, pkg, name).is_err());
            }
            make(&app, pkg, "snc_çş", None).unwrap();
            assert!(backup_on(&app, pkg, &["snc_çş".into()]).is_err());
            drop_on(&app, pkg, "snc_çş").unwrap();
        }
        assert!(tried > 0, "no server runs");
    }
}
