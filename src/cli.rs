//! `snc`: the same engine without a window, for scripts and terminals.
use anyhow::{Context, Result, bail};
use std::{path::{Path, PathBuf}, sync::Arc};
use sunucuk::{app::App, catalog, db, download, env, git, i18n::t, import, laragon, laravel, paths::Paths, php, phpext, project, quickapp, selfupdate, services, sites, ssl, updates, watch, webconf, xdebug};

const HELP: &str = "snc <command>

  start [service]        start everything, or one service
  stop [service]         stop everything, or one service
  reload                 rebuild site configs and restart the web server
  status                 services, versions and port conflicts
  version                version of Sunucuk
  sites                  list sites and addresses
  hosts                  update the hosts file (may ask for administrator rights)
  packages               installed packages
  available <kind>       versions that can be downloaded
  updates                newer versions of what is installed
  self-update [--yes]    a newer Sunucuk; without --yes it only looks
  install <kind> [ver]   download and install a package
  import <kind> <zip>    install a package from a .zip you already have
  use <kind> <name>      select an installed version
  versions <kind>        versions a new project can start from; new <kind> <name> --version=<v> takes one
  restore <path> [name]  project from a backup (folder, .zip, .tar.gz); without a name it only looks. --no-sql, --sql=<file>, --no-npm
  up [site] [--yes]      get a project running from its snc.toml: installs what is missing and starts it
  init [site] [--force]  write snc.toml: PHP, extensions, services and workers the project uses today
  xdebug [site]          whether step debugging is set up; changes nothing
  xdebug on|off [site]   on downloads Xdebug when missing and sets up php.ini and VS Code
  backup                 encrypted backups: places, schedule, what is included; changes nothing
  backup now [name...] | list | restore <name> [new name] | open <file.sncb> <new.zip>
  backup add <folder> | add s3 <address> <bucket> [region] [folder] | password | schedule off|day|week [13:00]
  laragon [folder]       what could be moved over from Laragon, which is only read
  laragon <folder> <project...>|--all   move them with their databases. --no-sql, --db=<name>, --php (its php.ini limits, where higher), --no-npm
  https <site> on|off    HTTPS of one site
  use php <ver> <site>   PHP version of one site, e.g. use php 8.4 blog; use php default blog goes back
  link <folder>          also use packages from another bin folder (read-only)
  set <key> <value>      change a setting in sunucuk.toml, e.g. set ports.http 8080
  new <app> <name> [url] create a project (see etc/quickapps.toml); Laravel also takes --sql and --no-npm.
                         --insecure: also an old version whose packages have known security holes
  db list | create <name> | backup | import <name> <file.sql> | password <new>
  php | composer | artisan | wp <args...>   run with the PHP version of the project you are in
  check [site]           look for problems in a Laravel project
  fix [site]             fix them (.env is backed up first)
  git [site]             changed files of a project, its branch, and what should not be committed
  publish [site]         send a project to GitHub, as a private repository: --name=<repository>, --public, --url=<other address>,
                         --message=<text>, --yes (no question; stops where secrets are found)
  watch                  whether a Laravel site is being watched; changes nothing
  watch <site>           print its requests, queries, errors, mails and jobs as they happen; Ctrl+C ends it
  workers                Laravel workers: queue, scheduler, Vite, Reverb; use the ids with start and stop
  ext <name> [ver]       install a PHP add-on for the selected PHP, or for another installed version:
                         xdebug, redis, imagick, mongodb, apcu, memcached, pcov, pdo_sqlsrv, sqlsrv
  ca trust | untrust     add or remove the local HTTPS certificate authority
  report                 what a problem report would hold; changes nothing and sends nothing. --show prints all of it
  report <file.txt>      write it without passwords, addresses and names; --with=<part>, --without=<part>, --names, --sql
  exec <command...>      run a command with the selected tools on PATH";

/// Google Drive is only named by a build that has it.
fn help() -> String { if sunucuk::drive::offered() { HELP.replace("backup add <folder> |", "backup add <folder> | add drive |") } else { HELP.into() } }

fn main() {
    sunucuk::win::keep_stdio_private();
    if let Err(e) = run() {
        eprintln!("{e:#}");
        std::process::exit(1);
    }
}

fn set(app: &mut App, key: &str, value: &str) -> Result<()> {
    let mut root: toml::Table = toml::from_str(&toml::to_string(&app.config)?)?;
    let parsed = toml::from_str::<toml::Table>(&format!("v = {value}")).ok().and_then(|mut t| t.remove("v")).unwrap_or_else(|| value.into());
    let mut t = &mut root;
    let parts: Vec<&str> = key.split('.').collect();
    for p in &parts[..parts.len() - 1] {
        t = t.entry(p.to_string()).or_insert_with(|| toml::Table::new().into()).as_table_mut().context("not a section")?;
    }
    t.insert(parts[parts.len() - 1].into(), parsed);
    app.config = toml::from_str(&toml::to_string(&root)?).context("invalid value")?;
    app.config.save(&app.paths)
}

fn exit_with(mut c: std::process::Command) -> Result<()> {
    std::process::exit(c.status()?.code().unwrap_or(1))
}

/// PHP for the project the terminal is in, else the selected one.
fn php_here(app: &App) -> Result<std::process::Command> {
    let here = std::env::current_dir()?;
    let site = laravel::site_at(app, &here);
    let pkg = webconf::site_php(app, site).context("PHP is not installed")?;
    php::ensure_ini(&app.paths, &app.config, pkg)?;
    let mut c = std::process::Command::new(php::exe(pkg));
    c.envs(env::vars_for(app, Some(pkg))).envs(watch::cli_env(app, site));
    Ok(c)
}

/// One argument is a whole command line. With several, those that had quotes get them back; the terminal took them off.
fn command_line(a: &[&str]) -> String {
    if let [one] = a { return one.to_string(); }
    a.iter().map(|w| if w.is_empty() || w.contains([' ', '\t', '"']) { format!("\"{}\"", w.replace('"', "\\\"")) } else { w.to_string() }).collect::<Vec<_>>().join(" ")
}

/// Tells a running web server about a new site.
fn serve(app: &mut App) -> Result<()> { if app.pid("nginx").is_some() || app.pid("apache").is_some() { app.reload(&|l| println!("{l}"))?; } Ok(()) }

fn laragon_list(app: &App, l: &laragon::Laragon) {
    use laragon::Link;
    let mb = |b: u64| format!("{:.1} MB", b as f64 / 1048576.0);
    println!("{}", l.root.display());
    for p in &l.projects {
        let db = match &p.link { Link::None => "-".into(), Link::Sqlite => "SQLite".into(), Link::At(i) => format!("{}{} ({})", l.databases[*i].name, if p.guess { ", same name" } else { "" }, mb(l.databases[*i].size)), Link::Missing(n) => format!("{n} (not in Laragon)"), Link::Elsewhere(n) => format!("{n} (another server)") };
        println!("  {:<24} {:<10} {:<8} {:<16} {:>10}  db: {db}  -> {}{}", p.name, if p.unknown { "folder" } else { p.plan.framework }, p.plan.version.as_deref().unwrap_or(""), p.plan.need.label(), mb(p.size), p.target, p.part().map(|s| format!("  (only {s})")).unwrap_or_default());
    }
    if !l.others.is_empty() { println!("  empty: {}", l.others.join(", ")); }
    for (i, s) in l.servers.iter().enumerate() {
        println!("{} {} ({}){}{}", s.title(), s.data.display(), mb(s.size), if s.running { "  running" } else { "" }, if s.dir.is_none() { "  its server is not installed" } else { "" });
        for d in l.databases.iter().filter(|d| d.server == i) { println!("  {:<32} {:>10}  {}", d.name, mb(d.size), d.projects.join(", ")); }
    }
    let all: Vec<usize> = (0..l.projects.len()).collect();
    if let Some(p) = &l.php { for c in l.php_changes(app, &all) { println!("PHP {} {}: {} (here {})", p.version, c.key, c.theirs, c.ours); } }
    let pick = laragon::Pick { projects: l.projects.iter().enumerate().map(|(i, p)| (i, p.target.clone(), true)).collect(), databases: (0..l.databases.len()).collect(), ..Default::default() };
    let (keeps, peak) = l.room(&pick);
    println!("everything: {} here, {} needed while it is copied", mb(keeps), mb(peak));
}

fn laravel_site(app: &App, name: Option<&&str>) -> Result<sites::Site> {
    let s = match name {
        Some(n) => app.sites.iter().find(|s| s.name == **n),
        None => laravel::site_at(app, &std::env::current_dir()?),
    }.context("no such site; give its folder name or run this inside the project")?;
    if !laravel::is_laravel(s) { bail!("{}: not a Laravel project", s.name); }
    Ok(s.clone())
}

fn any_site(app: &App, name: Option<&&str>) -> Result<sites::Site> {
    match name {
        Some(n) => app.sites.iter().find(|s| s.name == **n || s.host == **n),
        None => laravel::site_at(app, &std::env::current_dir()?),
    }.cloned().with_context(|| format!("{} {}", t("Proje bulunamadı. Adını yazın ya da projenin klasöründe çalıştırın. Projeler burada durur:", "No such project. Give its name or run this inside the project. Projects live in"), app.config.www(&app.paths).display()))
}

/// Anything but a clear yes is a no, also when nobody can answer.
fn confirm(question: &str) -> Result<bool> {
    print!("{question} ");
    std::io::Write::flush(&mut std::io::stdout())?;
    let mut s = String::new();
    std::io::stdin().read_line(&mut s)?;
    Ok(["e", "evet", "y", "yes"].contains(&s.trim().to_lowercase().as_str()))
}

fn line(question: &str) -> Result<String> {
    eprint!("{question} ");
    let mut s = String::new();
    std::io::stdin().read_line(&mut s)?;
    Ok(s.trim_end_matches(['\r', '\n']).to_string())
}

fn backup(app: &mut App, args: &[&str], say: laravel::Log) -> Result<()> {
    use sunucuk::{backup::{self as b, Live, Memory, Secrets, Settings, Source, Target}, cloud::{Login, Meter, Place}, drive, seal};
    let p = app.paths.clone();
    let opt = |k: &str| args.iter().find_map(|a| a.strip_prefix(k));
    let words: Vec<&str> = args.iter().copied().filter(|a| !a.starts_with("--")).collect();
    let mut s = Settings::load(&p)?;
    let when = |at: i64| time::OffsetDateTime::from_unix_timestamp(at).ok().map(|t| t.to_offset(time::UtcOffset::local_offset_at(t).unwrap_or(time::UtcOffset::UTC)))
        .map(|t| format!("{:04}-{:02}-{:02} {:02}:{:02}", t.year(), u8::from(t.month()), t.day(), t.hour(), t.minute())).unwrap_or_default();
    let mb = |n: u64| format!("{:.1} MB", n as f64 / 1048576.0);
    let place = |s: &Settings, n: &str| s.targets.iter().find(|t| t.id == n || t.name.eq_ignore_ascii_case(n)).cloned().with_context(|| format!("{n}: no such place; see: snc backup"));
    match words[..] {
        [] => {
            println!("password: {}", if Secrets::load(&p)?.password.is_empty() { "not set; snc backup password" } else { "set" });
            println!("schedule: {}{}, {} copies kept, computer folder: {}", s.every, if s.every == "off" { String::new() } else { format!(" {}", s.at) }, s.keep, s.pc);
            for t in &s.targets { println!("place: {}  {}", t.name, match &t.place { Place::Folder { path } => path.display().to_string(), Place::S3 { endpoint, bucket, .. } => format!("{endpoint} {bucket}"), Place::Drive { account } => account.clone() }); }
            if s.targets.is_empty() { println!("place: none; snc backup add <folder>"); }
            for i in b::items(app) { println!("  {} {}{}", if s.skip.contains(&i.id) { "-" } else { "+" }, i.name, i.db.filter(|_| i.site).map(|d| format!("  with {} {}", d.0, d.1)).unwrap_or_default()); }
            if let Some(r) = Memory::load(&p).runs.first() { println!("last: {}  {} saved, {} unchanged, {}", when(r.at), r.saved, r.same, mb(r.bytes)); for x in &r.problems { println!("  ! {}", x.replace('\n', " ")); } }
        }
        ["now", ref names @ ..] => {
            let all = b::items(app);
            if let Some(bad) = names.iter().find(|n| !all.iter().any(|i| i.name == **n)) { bail!("{bad}: no such project or database"); }
            let only: Vec<String> = all.iter().filter(|i| names.contains(&i.name.as_str())).map(|i| i.id.clone()).collect();
            let r = b::run(app, (!names.is_empty()).then_some(&only), &Live::default(), say)?;
            println!("{} saved, {} unchanged, {} in {} s", r.saved, r.same, mb(r.bytes), r.seconds);
            for x in &r.problems { println!("! {x}"); }
            if !r.problems.is_empty() { std::process::exit(1); }
        }
        ["add", "s3", address, bucket, ref more @ ..] => {
            let t = Target { id: seal::token()?, name: bucket.into(), place: Place::S3 { endpoint: address.into(), region: more.first().copied().unwrap_or("us-east-1").into(), bucket: bucket.into(), prefix: more.get(1).copied().unwrap_or("sunucuk").into() } };
            let login = Login { key: line("Access key:")?, secret: line("Secret key:")? };
            println!("{} added{}", t.name, if b::set_target(app, &t, Some(login))? { "" } else { "; this key may not remove old backups there" });
        }
        ["add", "drive"] if drive::offered() => {
            let door = drive::SignIn::new(drive::app().context("Google Drive")?)?;
            println!("Go on in the browser. If it did not open, use this address there:\n{}", door.url);
            door.open();
            let (login, account) = door.wait(&Meter::default())?;
            let name = (1..).map(|i| if i == 1 { "Google Drive".to_string() } else { format!("Google Drive {i}") }).find(|n| !s.targets.iter().any(|x| x.name == *n)).unwrap_or_default();
            let t = Target { id: seal::token()?, name, place: Place::Drive { account } };
            b::set_target(app, &t, Some(login))?;
            println!("{} added", t.name);
        }
        ["add", folder] => {
            let path = std::path::absolute(folder)?;
            let t = Target { id: seal::token()?, name: path.file_name().map_or(folder.into(), |n| n.to_string_lossy().into_owned()), place: Place::Folder { path } };
            b::set_target(app, &t, None)?;
            println!("{} added", t.name);
        }
        ["password"] => {
            let had = !Secrets::load(&p).unwrap_or_default().password.is_empty();
            if had && !confirm("There is a password already. Backups made so far keep the old one. Set a new one? [y/N]")? { bail!("nothing was changed"); }
            let new = if args.contains(&"--own") { line("Password:")? } else { seal::new_password()? };
            b::set_password(&p, &new)?;
            if !args.contains(&"--own") { println!("{new}"); }
            println!("Keep it somewhere outside this computer. Without it nobody can open the backups, not even Sunucuk.");
        }
        ["schedule", every, ref at @ ..] => {
            if !["off", "day", "week"].contains(&every) { bail!("the schedule is off, day or week"); }
            (s.every, s.since) = (every.into(), sunucuk::db::now());
            if let Some(a) = at.first() { s.at = a.to_string(); }
            if every != "off" && b::next(&s, time::OffsetDateTime::now_utc()).is_none() { bail!("write the time like 13:00"); }
            s.save(&p)?;
            println!("{} {}; runs while Sunucuk is open", s.every, s.at);
        }
        ["list", ref from @ ..] => {
            let some = match from.first() { Some(n) => vec![place(&s, n)?], None => s.targets.clone() };
            for t in some { println!("{}", t.name); for x in b::list(&p, &t.id)? { println!("  {}  {:<9} {:<28} {:>10}  {}", when(x.at), if x.site { "project" } else { "database" }, x.name, mb(x.size), x.pc); } }
        }
        ["restore", what, ref to @ ..] => {
            let file = PathBuf::from(what);
            let (from, free) = if file.extension().is_some_and(|e| e == "sncb") {
                if to.is_empty() { bail!("give a name for it: snc backup restore <file> <name>"); }
                (Source::File(file), String::new())
            } else {
                let t = match opt("--from=") { Some(n) => place(&s, n)?, None => s.targets.first().cloned().context("no place for backups yet")? };
                let x = b::list(&p, &t.id)?.into_iter().find(|x| x.name == what && opt("--at=").is_none_or(|a| x.key.contains(a)) && opt("--pc=").is_none_or(|n| x.pc == n)).with_context(|| format!("{what}: no backup of it in {}", t.name))?;
                println!("{} · {} · {} · {}", x.name, when(x.at), mb(x.size), t.name);
                let free = b::free_name(app, &x);
                (Source::Place { target: t.id, key: x.key }, free)
            };
            let name = to.first().map_or(free, |n| n.to_string());
            let npm = !args.contains(&"--no-npm") && import::has_node(app);
            let mut pw: Option<String> = None;
            let got = loop {
                match b::restore(app, &from, &name, pw.as_deref(), npm, &Live::default(), say) {
                    Err(e) if e.is::<seal::WrongPassword>() && pw.is_none() => pw = Some(line("Backup password:")?),
                    r => break r?,
                }
            };
            serve(app)?;
            println!("{got}  {}", app.sites.iter().find(|s| s.name == got).map(|s| s.url(&app.config)).unwrap_or_default());
        }
        ["open", file, zip] => {
            let (f, z, live) = (Source::File(file.into()), PathBuf::from(zip), Live::default());
            let a = match b::unlock(&p, &f, &z, None, &live) { Err(e) if e.is::<seal::WrongPassword>() => b::unlock(&p, &f, &z, Some(&line("Backup password:")?), &live)?, r => r? };
            println!("{}: {} · {} files; not encrypted any more", z.display(), a.name, a.files);
        }
        _ => bail!("snc backup [now [name...] | list | restore <name> [new name] | open <file.sncb> <new.zip> | add <folder> | add s3 <address> <bucket> [region] [folder] | password [--own] | schedule off|day|week [13:00]]"),
    }
    Ok(())
}

fn git_look(app: &App, name: Option<&&str>) -> Result<(sites::Site, git::Git, git::Look)> {
    let s = any_site(app, name)?;
    let g = git::Git::new(app, &s.dir).context("Git is not installed; try: snc install git")?;
    let look = g.look(s.framework, &[])?;
    if let git::Look::Ask(odd) = &look { bail!("the Git settings of this project can run programs or lead to other addresses; nothing was run.\n  {}\nIf you trust the project, open it in Sunucuk's Git window.", odd.join("\n  ")); }
    Ok((s, g, look))
}

fn print_risks(l: &[git::Risk]) { for r in l { println!("  !! {}  ({})", r.path, r.why.text()); } }

fn git_status(app: &App, name: Option<&&str>) -> Result<()> {
    let (s, _, look) = git_look(app, name)?;
    match look {
        git::Look::New(p) => { println!("{}: no commit yet, {} files; send it with: snc publish {}", s.name, p.files.len(), s.name); print_risks(&p.risks); }
        git::Look::Repo(r) => {
            println!("{}: {} · {}{}", s.name, r.status.branch.as_deref().unwrap_or("(no branch)"), r.remote.as_deref().unwrap_or("no remote"), if r.status.upstream.is_some() { format!(" · {} to push, {} to pull", r.status.ahead, r.status.behind) } else { String::new() });
            for c in &r.status.changes { println!("  {:<9} {}", format!("{:?}", c.kind).to_lowercase(), c.path); }
            print_risks(&r.risks);
        }
        git::Look::Ask(_) => {}
    }
    Ok(())
}

fn publish(app: &App, args: &[&str]) -> Result<()> {
    let opt = |k: &str| args.iter().find_map(|a| a.strip_prefix(k));
    if let Some(bad) = args.iter().find(|a| a.starts_with("--") && !["--yes", "--public"].contains(a) && !["--name=", "--url=", "--message="].iter().any(|k| a.starts_with(k))) { bail!("{bad}: unknown option"); }
    let (sure, public) = (args.contains(&"--yes"), args.contains(&"--public"));
    let (s, g, look) = git_look(app, args.iter().find(|a| !a.starts_with("--")))?;
    let log = |l: String| println!("{l}");
    let known = |r: Result<()>, again: &dyn Fn() -> Result<()>| match r {
        // Older commits hold secrets: only a person can say that this is fine, and never for a public repository.
        Err(e) if !sure && matches!(e.downcast_ref(), Some(git::Refused::History { public: false, .. })) => { println!("{e}"); if confirm("Send it anyway? [y/N]")? { again() } else { bail!("nothing was sent") } }
        r => r,
    };
    let seen = match &look {
        git::Look::Repo(r) if r.remote.is_some() => {
            if public || opt("--name=").is_some() || opt("--url=").is_some() { bail!("this repository already has an address: {}", r.remote.as_deref().unwrap_or_default()); }
            if !r.status.changes.is_empty() { println!("{} changed files are not committed and stay here", r.status.changes.len()); }
            if !sure && !confirm(&format!("Push {} to {}? [y/N]", r.status.branch.as_deref().unwrap_or("?"), r.remote.as_deref().unwrap_or_default()))? { bail!("nothing was sent"); }
            return known(g.push(false, &log), &|| g.push(true, &log));
        }
        git::Look::Repo(r) => { if !r.status.changes.is_empty() { println!("{} changed files are not committed and stay here", r.status.changes.len()); } vec![] }
        git::Look::New(p) => {
            println!("{} files; left out: {}", p.files.len() - p.risks.iter().map(|r| r.files).sum::<usize>(), p.ignore.iter().filter(|l| !l.starts_with('!')).cloned().collect::<Vec<_>>().join(" "));
            if p.name.is_none() || p.mail.is_none() { bail!("Git does not know who you are yet. Run these once, or use Sunucuk's Git window:\n  git config --global user.name \"Your Name\"\n  git config --global user.email you@example.com"); }
            print_risks(&p.risks);
            if !p.risks.is_empty() { println!("  the files marked !! stay on this computer and go into .gitignore"); }
            p.risks.iter().map(|r| r.path.clone()).collect()
        }
        git::Look::Ask(_) => return Ok(()),
    };
    let (name, url) = (opt("--name=").map_or_else(|| git::repo_name(&s.name), String::from), opt("--url="));
    let to = url.map_or_else(|| format!("a {} repository \"{name}\" on GitHub", if public { "PUBLIC" } else { "private" }), String::from);
    if !sure && !confirm(&format!("Send {} to {to}? Git may open a window to sign in. [y/N]", s.name))? { bail!("nothing was sent"); }
    let go = |known| g.publish(s.framework, &git::Order {
        to: match url { Some(u) => git::Target::Url(u.into()), None => git::Target::GitHub { name: name.clone(), public } },
        message: opt("--message=").unwrap_or(sunucuk::i18n::t("İlk kayıt", "First commit")).into(), author: None, accepted: Default::default(), seen: seen.iter().cloned().collect(), known, replace: false,
    }, &log).map(|page| println!("{page}"));
    known(go(false), &|| go(true))
}

fn report(app: &App, args: &[&str]) -> Result<()> {
    use sunucuk::{redact::Keep, report as r};
    if let Some(bad) = args.iter().find(|a| a.starts_with("--") && !["--show", "--names", "--sql"].contains(a) && !a.starts_with("--with=") && !a.starts_with("--without=")) { bail!("{bad}: unknown option"); }
    let list = |k: &str| args.iter().filter_map(|a| a.strip_prefix(k)).flat_map(|v| v.split(',')).collect::<Vec<_>>();
    let mut parts = r::collect(app, &[], None).parts(Keep { names: args.contains(&"--names"), sql: args.contains(&"--sql") }, "").parts;
    r::choose(&mut parts, &list("--with="), &list("--without="))?;
    let file = args.iter().find(|a| !a.starts_with("--")).map(PathBuf::from);
    if let Some(f) = &file {
        if f.exists() { bail!("{}: {}", f.display(), t("bu dosya zaten var", "this file already exists")); }
        r::save(f, &r::compose(&parts))?;
        println!("{}\n{}", f.display(), t("Paylaşmadan önce okuyun. Sunucuk onu hiçbir yere göndermez.", "Read it before you share it. Sunucuk sends it nowhere."));
    } else if args.contains(&"--show") { print!("{}", r::compose(&parts)); } else {
        for p in &parts { println!("{} {:<24} {:>4}  {}", if p.on { "+" } else { "-" }, p.id, p.lines(), p.title); }
        println!("\n{}", t("snc report --show hepsini gösterir, snc report <dosya.txt> kaydeder. Hiçbir şey gönderilmez.", "snc report --show prints all of it, snc report <file.txt> saves it. Nothing is sent."));
    }
    Ok(())
}

/// Reads a line without showing it, where there is a console.
fn secret(question: &str) -> Result<String> {
    use windows_sys::Win32::System::Console::*;
    let (h, mut mode) = (unsafe { GetStdHandle(STD_INPUT_HANDLE) }, 0);
    let console = unsafe { GetConsoleMode(h, &mut mode) } != 0;
    if console { unsafe { SetConsoleMode(h, mode & !ENABLE_ECHO_INPUT) }; }
    let r = line(question);
    if console { unsafe { SetConsoleMode(h, mode) }; eprintln!(); }
    r
}

/// For whoever publishes Sunucuk; not in the help. See scripts/release.ps1.
fn release(args: &[&str]) -> Result<()> {
    let opt = |k: &str| args.iter().find_map(|a| a.strip_prefix(k)).with_context(|| format!("missing {k}"));
    let notes = |k: &str| -> Result<String> { let f = opt(k)?; Ok(std::fs::read_to_string(f).with_context(|| f.to_string())?.trim_start_matches('\u{feff}').trim().to_string()) };
    match args {
        ["key", file] => {
            let password = secret("New password for the private key:")?;
            if password != secret("Again:")? { bail!("the two are different"); }
            println!("{}", selfupdate::new_key(Path::new(file), &password)?);
            eprintln!("This is the public key; it goes into scripts\\release.psd1. Keep {file} and its password safe and away from the project.\nWithout them installed copies can never be updated again.");
        }
        ["sign", ..] => {
            let m = selfupdate::describe(Path::new(opt("--zip=")?), opt("--version=")?, opt("--minimum=").unwrap_or(""), opt("--url=")?, selfupdate::Notes { tr: notes("--notes-tr=")?, en: notes("--notes-en=")? })?;
            let key = selfupdate::open_key(Path::new(opt("--key=")?), &secret("Password of the private key:")?)?;
            if let Ok(p) = opt("--public=") && !p.split(',').any(|p| p.trim() == selfupdate::public_text(&key)) { bail!("this private key does not belong to the public key {p}"); }
            std::fs::write(opt("--out=")?, selfupdate::sign(&m, &key)?)?;
            println!("{} {} {} bytes sha256 {}", opt("--out=")?, m.version, m.size, m.sha256);
        }
        _ => bail!("snc release key <file> | snc release sign --key= --public= --zip= --version= --minimum= --url= --notes-tr= --notes-en= --out="),
    }
    Ok(())
}

/// Set by Ctrl+C or when the terminal closes.
static ENDED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn watch_site(app: &App, name: Option<&&str>) -> Result<()> {
    use std::{io::Write, sync::atomic::Ordering::SeqCst};
    let Some(name) = name else {
        match watch::current(&app.paths) { Some(l) => println!("{}: watched by process {}", l.site, l.pid), None => println!("nothing is being watched; snc watch <site>") }
        if watch::leftover(&app.paths) { println!("a watcher ended without cleaning up; \"snc reload\" or the next start removes what is left"); }
        return Ok(());
    };
    unsafe extern "system" fn ended(_: u32) -> windows_sys::core::BOOL {
        ENDED.store(true, SeqCst);
        // Closing the terminal kills us as soon as this returns; main ends the process long before.
        std::thread::sleep(std::time::Duration::from_secs(20));
        1
    }
    // The first call undoes "ignore Ctrl+C", which programs that start us can hand down.
    unsafe { use windows_sys::Win32::System::Console::SetConsoleCtrlHandler as set; set(None, 0); set(Some(ended), 1); }
    let site = laravel_site(app, Some(name))?;
    let w = watch::Watcher::start(app, &site.name, || ())?;
    println!("{}  {}", site.url(&app.config), t("izleniyor, Ctrl+C bitirir", "watching, Ctrl+C ends it"));
    let slow = f64::from(app.config.slow_query);
    // Per entry: how many events are done, and how often each query was printed. The line at the end tells how often a query ran.
    let mut shown: std::collections::HashMap<u64, (usize, std::collections::HashMap<u64, usize>)> = Default::default();
    let mut rev = 0;
    while !ENDED.load(SeqCst) {
        std::thread::sleep(std::time::Duration::from_millis(100));
        if w.rev() == rev { continue; }
        let list: Vec<_> = { let d = w.data(); rev = d.rev; d.entries.iter().cloned().collect() };
        shown.retain(|id, _| list.iter().any(|e| e.id == *id));
        let mut out = std::io::BufWriter::new(std::io::stdout().lock());
        for e in list {
            if ENDED.load(SeqCst) { break; }
            let (n, times) = shown.entry(e.id).or_default();
            if *n == usize::MAX { continue; }
            for x in &e.events[*n..] {
                let same = match &x.what { watch::What::Query { same, .. } => Some(*same), watch::What::Log { text, .. } => { use std::hash::{Hash, Hasher}; let mut h = std::hash::DefaultHasher::new(); text.hash(&mut h); Some(h.finish()) } _ => None };
                if let Some(k) = same { let t = times.entry(k).or_default(); *t += 1; if *t > watch::REPEATED { continue; } }
                let _ = writeln!(out, "{}", watch::event_line(x, &site.dir, slow));
            }
            *n = e.events.len();
            if e.done { let _ = writeln!(out, "{}", watch::line(&e, slow)); *n = usize::MAX; }
        }
    }
    w.stop(app)
}

fn self_update(app: &App, yes: bool) -> Result<()> {
    use selfupdate::Offer;
    let feed = selfupdate::feed().context(t("Bu Sunucuk kendini güncelleyecek şekilde derlenmemiş", "This build of Sunucuk has no update address"))?;
    println!("Sunucuk {}", selfupdate::CURRENT);
    let m = match selfupdate::offer(selfupdate::fetch(feed)?.1, selfupdate::CURRENT) {
        Offer::None => { println!("{}", t("Daha yeni bir sürüm yok", "There is no newer version")); return Ok(()); }
        Offer::ByHand(m) => { println!("{} {}", m.version, t("çıktı, ama bu sürümden kendiliğinden geçilemiyor. Yeni kurulum dosyasını aynı klasöre kurun.", "is out, but this version cannot step to it. Install the new one into the same folder.")); return Ok(()); }
        Offer::Ready(m) => m,
    };
    println!("{} {} ({:.1} MB)\n\n{}\n", m.version, t("çıktı", "is out"), m.size as f64 / 1048576.0, m.notes());
    if !yes { println!("snc self-update --yes"); return Ok(()); }
    let dir = selfupdate::program_dir()?;
    let l = selfupdate::prepare(&dir, &m, &Default::default())?;
    if let Err(e) = selfupdate::swap(&dir, &l, &m.version) { selfupdate::clear(l); return Err(e); }
    if sunucuk::setup::is_running(&app.paths.root) {
        // The window waits for its own work and then restarts itself, watched over like any other update.
        drop(l);
        sunucuk::shell::send(&app.paths.root, "own-restart")?;
        println!("{}", t("Kuruldu. Açık olan Sunucuk, işi bitince yeni sürümle yeniden açılır.", "Installed. The open Sunucuk reopens with the new version when it is done with its work."));
    } else {
        selfupdate::clear(l);
        sunucuk::setup::note_version(&dir, &m.version);
        println!("{}", t("Kuruldu", "Installed"));
    }
    Ok(())
}

fn run() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let a: Vec<&str> = args.iter().map(String::as_str).collect();
    if a.first() == Some(&"--apply-hosts") {
        return sunucuk::hosts::apply_from_list(Path::new(a.get(1).context("missing list")?));
    }
    if a.is_empty() || ["help", "-h", "--help"].contains(&a[0]) {
        println!("{}", help());
        return Ok(());
    }
    if ["version", "-V", "--version"].contains(&a[0]) { println!("snc {}", selfupdate::CURRENT); return Ok(()); }
    if a[0] == "--selftest" { std::process::exit(if a.get(1) == Some(&selfupdate::CURRENT) { 0 } else { 3 }); }
    if a[0] == "release" { return release(&a[1..]); }
    let mut app = App::open(Paths::discover()?)?;
    sunucuk::report::watch_crashes(&app.paths);
    let say = |s: String| println!("{s}");
    match a[..] {
        ["start"] => app.start_all(&say)?,
        ["start", id] => { app.start(id)?; println!("running  {id}"); }
        ["stop"] => app.stop_all(&say),
        ["stop", id] => { app.stop(id); }
        ["reload"] => app.reload(&say)?,
        ["status"] => {
            // Also what was started by hand without being part of "start".
            let wanted = app.wanted();
            for id in app.known().into_iter().filter(|id| wanted.contains(id) || app.pid(id).is_some()) {
                match (app.pid(&id), app.spec(&id)) {
                    (Some(pid), Ok(s)) => println!("running  {id:<28} {} pid {pid} ports {:?}", s.title, s.ports),
                    (_, Ok(s)) => println!("stopped  {id:<28} {}", s.title),
                    (_, Err(e)) => println!("missing  {id:<28} {e:#}"),
                }
            }
            for (id, p, who) in app.conflicts() { println!("conflict {id:<28} port {p} is used by {who}"); }
        }
        ["sites"] => for s in &app.sites { println!("{:<36} {:<12} {}", s.url(&app.config), s.framework, s.root.display()); },
        ["hosts"] => app.apply_hosts()?,
        ["packages"] => for p in &app.packages {
            let on = app.active(p.kind) == Some(p);
            println!("{} {:<11} {}{}", if on { "*" } else { " " }, p.kind, p.name, if p.external { "  (linked)" } else { "" });
        },
        ["available", k] => for r in catalog::fetch(k)? { println!("{:<14} sha256:{}  {}", r.version, if r.sha256.is_some() { "yes" } else { "no " }, r.url); },
        ["install", k, ref rest @ ..] => {
            let list = catalog::fetch(k)?;
            let r = match rest.first() {
                Some(v) => list.iter().find(|r| r.version == *v || r.version.starts_with(&format!("{v}."))).with_context(|| format!("{v}: no such version"))?,
                None => &list[0],
            };
            println!("{}", r.url);
            app.pin(k);
            app.config.save(&app.paths)?;
            println!("{}", download::install(&app.paths, r, &Arc::default())?.display());
            app.installed(k, &say)?;
        }
        ["import", k, zip] => { app.pin(k); app.config.save(&app.paths)?; println!("{}", download::import_zip(&app.paths, k, Path::new(zip))?.display()); app.installed(k, &say)? }
        ["updates"] => {
            let list = updates::find(&app.packages, &updates::fetch(updates::kinds(&app.packages)));
            for u in &list { println!("{:<11} {:<12} {} {}", if u.new_series { "new series" } else { "update" }, u.title(), u.from, format!("-> {}", u.to)); }
            if list.is_empty() { println!("everything is up to date"); }
        }
        ["self-update"] => self_update(&app, false)?,
        ["self-update", "--yes"] => self_update(&app, true)?,
        ["use", "php", name, site] => {
            let s = app.sites.iter().find(|s| s.name == site || s.host == site).with_context(|| format!("{site}: no such site"))?.name.clone();
            let php = if name == "default" { None } else { Some(webconf::find_php(&app.packages, name).with_context(|| format!("php {name}: not installed"))?.name.clone()) };
            println!("{s}: {}", php.as_deref().unwrap_or("default"));
            app.config.sites.entry(s).or_default().php = php;
            app.config.save(&app.paths)?;
            app.reload(&|l| println!("{l}"))?;
        }
        ["https", site, on @ ("on" | "off")] => {
            let s = app.sites.iter().find(|s| s.name == site || s.host == site).cloned().with_context(|| format!("{site}: no such site"))?;
            app.set_ssl(&s.name, on == "on")?;
            app.reload(&|l| println!("{l}"))?;
            if let Some(n) = app.sites.iter().find(|n| n.name == s.name) { println!("{}", n.url(&app.config)); }
        }
        ["use", k, name] => {
            if !app.packages.iter().any(|p| p.kind == k && p.name == name) { bail!("{k} {name}: not installed"); }
            app.config.versions.insert(k.into(), name.into());
            app.config.save(&app.paths)?;
        }
        ["link", dir] => {
            let d = std::path::absolute(PathBuf::from(dir))?;
            if !d.is_dir() { bail!("{}: not a folder", d.display()); }
            if !app.config.external_bins.contains(&d) {
                let before = app.packages.len();
                app.config.external_bins.push(d.clone());
                app.refresh();
                if app.packages.len() == before { bail!("{}: no known package in this folder. Give the bin folder that contains php, apache, mysql and so on", d.display()); }
            }
            app.config.save(&app.paths)?;
        }
        ["set", key, value] => set(&mut app, key, value)?,
        ["new", kind, name, ref rest @ ..] => {
            let list = quickapp::load(&app.paths.quickapps())?;
            let q = list.iter().find(|q| q.title.eq_ignore_ascii_case(kind)).with_context(|| format!("{kind}: not in quickapps.toml"))?;
            let version = match rest.iter().find_map(|r| r.strip_prefix("--version=")) {
                Some(v) => Some(quickapp::versions(q)?.into_iter().find(|x| x.id == v || x.label == v || x.label.starts_with(&format!("{v}."))).with_context(|| format!("{v}: see snc versions \"{}\"", q.title))?),
                None => None,
            };
            let opt = quickapp::Options { git_url: rest.iter().find(|r| !r.starts_with("--")).unwrap_or(&"").to_string(), use_sql: rest.contains(&"--sql"), npm: !rest.contains(&"--no-npm"), version, insecure: rest.contains(&"--insecure") };
            quickapp::create(&app, q, name, &opt, &|l| println!("{l}"))?;
            app.refresh();
            serve(&mut app)?;
            if let Some(s) = app.sites.iter().find(|s| s.name == name) { println!("{}", s.url(&app.config)); }
        }
        ["versions", kind] => {
            let list = quickapp::load(&app.paths.quickapps())?;
            let q = list.iter().find(|q| q.title.eq_ignore_ascii_case(kind)).with_context(|| format!("{kind}: not in quickapps.toml"))?;
            for v in quickapp::versions(q)? { println!("{:<28} {:<14} {}", v.label, v.id, v.need().label()); }
        }
        ["restore", path, ref rest @ ..] => {
            let plan = import::inspect(&app, Path::new(path))?;
            println!("{} {} · {} · {}{}", plan.framework, plan.version.as_deref().unwrap_or(""), plan.need.label(), if plan.vendor { "vendor" } else { "no vendor" }, plan.dumps.iter().map(|d| format!("\n  {} ({} KB, {})", d.file, d.size / 1024, if d.pg { "PostgreSQL" } else { "MySQL" })).collect::<String>());
            if let Some(name) = rest.first().filter(|n| !n.starts_with("--")) {
                let own = rest.iter().find_map(|r| r.strip_prefix("--sql=")).map(|f| import::dump_file(Path::new(f))).transpose()?;
                let dump = own.as_ref().or(plan.dumps.first()).filter(|_| !rest.contains(&"--no-sql"));
                let r = import::run(&mut app, &plan, name, dump, plan.npm && !plan.built && !rest.contains(&"--no-npm"), &|l| println!("{l}"));
                plan.discard();
                r?;
                serve(&mut app)?;
                if let Some(s) = app.sites.iter().find(|s| s.name == *name) { println!("{}", s.url(&app.config)); }
            } else { plan.discard(); }
        }
        ["laragon", ref rest @ ..] => {
            let folder = match rest.first() { Some(f) => PathBuf::from(f), None => laragon::find().into_iter().next().context("no Laragon found; give its folder")? };
            laragon::sweep(&app.paths);
            let l = laragon::inspect(&app, &folder)?;
            if rest.len() < 2 { laragon_list(&app, &l); return Ok(()); }
            let on = |f: &str| rest.contains(&f);
            let mut pick = laragon::Pick { npm: !on("--no-npm") && import::has_node(&app), ..Default::default() };
            for a in rest[1..].iter().filter(|a| !a.starts_with("--")) {
                if !l.projects.iter().any(|p| p.name.eq_ignore_ascii_case(a)) { bail!("{a}: no such project in {}", l.root.display()); }
            }
            pick.projects = l.projects.iter().enumerate().filter(|(_, p)| on("--all") || rest[1..].iter().any(|a| p.name.eq_ignore_ascii_case(a))).map(|(i, p)| (i, p.target.clone(), !on("--no-sql"))).collect();
            for (i, d) in l.databases.iter().enumerate() { if rest.iter().any(|r| r.strip_prefix("--db=").is_some_and(|n| n.eq_ignore_ascii_case(&d.name))) || (on("--all") && !on("--no-sql") && d.projects.is_empty()) { pick.databases.push(i); } }
            if let Some(n) = rest.iter().filter_map(|r| r.strip_prefix("--db=")).find(|n| !l.databases.iter().any(|d| d.name.eq_ignore_ascii_case(n))) { bail!("{n}: no such database in {}", l.root.display()); }
            if pick.projects.is_empty() && pick.databases.is_empty() { bail!("nothing chosen"); }
            if on("--php") { let used: Vec<usize> = pick.projects.iter().map(|p| p.0).collect(); pick.php = l.php_changes(&app, &used).iter().filter(|c| c.higher).map(|c| c.key).collect(); }
            let done = laragon::run(&mut app, &l, &pick, &Default::default(), &say)?;
            println!();
            for o in &done {
                let url = o.site.as_ref().and_then(|n| app.sites.iter().find(|s| s.name == *n)).map(|s| s.url(&app.config)).unwrap_or_default();
                println!("{} {:<20} {url}  {}", match o.state { laragon::State::Ok => "ok ", laragon::State::Partly => "!  ", laragon::State::Failed => "x  " }, o.name, o.note.replace('\n', "\n                         "));
            }
            if done.iter().any(|o| o.state == laragon::State::Failed) { std::process::exit(1); }
        }
        ["db", "list"] => {
            let up = db::up(&app);
            if up.is_empty() { db::list(&app)?; }
            for p in &up { for d in db::list_on(&app, p)? { println!("{d}{}", if up.len() > 1 { format!("\t{}", p.kind) } else { String::new() }); } }
        }
        ["db", "create", n] => db::create(&app, n)?,
        ["db", "backup"] => for d in db::backup(&app)? { println!("{}", d.display()); },
        ["db", "import", n, f] => db::import(&app, n, Path::new(f))?,
        ["db", "password", p] => db::set_password_all(&mut app, p)?,
        ["ca", "trust"] => ssl::trust_ca(&app.paths)?,
        ["ca", "untrust"] => ssl::untrust_ca()?,
        ["php", ..] => { let mut c = php_here(&app)?; c.args(&args[1..]); exit_with(c)? }
        ["composer", ..] => {
            let phar = app.active("composer").context("Composer is not installed")?;
            let mut c = php_here(&app)?;
            c.arg(&phar.exe).args(&args[1..]);
            exit_with(c)?
        }
        ["wp", ..] => {
            let phar = app.active("wpcli").context("WP-CLI is not installed")?;
            let mut c = php_here(&app)?;
            c.arg(&phar.exe).args(&args[1..]);
            exit_with(c)?
        }
        ["artisan", ..] => {
            let site = laravel_site(&app, None)?;
            let mut c = laravel::php_command(&app, &site)?;
            c.arg("artisan").args(&args[1..]);
            exit_with(c)?
        }
        ["check", ref r @ ..] => {
            let list = laravel::check(&app, &laravel_site(&app, r.first())?);
            for c in &list { println!("{} {}", if c.ok { "ok " } else { "!! " }, c.text); }
            if list.iter().any(|c| !c.ok) { std::process::exit(1); }
        }
        ["fix", ref r @ ..] => {
            let name = laravel_site(&app, r.first())?.name;
            laravel::fix_all(&mut app, &name, &say)?;
        }
        ["up", ref rest @ ..] => {
            let site = any_site(&app, rest.iter().find(|r| !r.starts_with("--")))?;
            let (p, mut notes) = project::wanted(&app, &site)?;
            if !site.dir.join(project::FILE).is_file() { notes.push(t("snc.toml yok; projenin koduna bakıldı. \"snc init\" dosyayı yazar.", "There is no snc.toml; going by the project's code. \"snc init\" writes one.").into()); }
            let plan = project::plan(&app, &site, &p);
            for n in notes.iter().chain(&plan.notes) { println!("! {n}"); }
            for s in &plan.steps { println!("  {}", s.text()); }
            if plan.steps.iter().any(project::Step::downloads) && !rest.contains(&"--yes") && !confirm(t("İndirip kurayım mı? [e/H]", "Download and install? [y/N]"))? { bail!("{}", t("Hiçbir şey değiştirilmedi", "Nothing was changed")); }
            project::up(&mut app, &site.name, &p, &Arc::default(), &say)?;
            if let Some(s) = app.sites.iter().find(|s| s.name == site.name) { println!("{}", s.url(&app.config)); }
        }
        ["init", ref rest @ ..] => {
            let site = any_site(&app, rest.iter().find(|r| !r.starts_with("--")))?;
            let f = project::write(&app, &site, rest.contains(&"--force"))?;
            println!("{}\n\n{}", f.display(), std::fs::read_to_string(&f)?);
        }
        ["xdebug", ref rest @ ..] => {
            let word = rest.first().copied().filter(|w| ["on", "off"].contains(w));
            let site = any_site(&app, rest.get(word.is_some() as usize))?;
            if word.is_none() {
                let s = xdebug::state(&app, &site)?;
                let yes = |b: bool| if b { "yes" } else { "no" };
                println!("{}: PHP {}, Xdebug installed: {}, on: {}, port {}, launch.json: {}", site.name, s.php, yes(s.installed), yes(s.on), s.port, yes(s.launch));
                if !s.on { println!("snc xdebug on {}", site.name); }
            } else if word == Some("off") { xdebug::set_on(&app, &site, false)?; } else { xdebug::setup(&app, &site, &Default::default(), &say)?; println!("{}", xdebug::debug_url(&site.url(&app.config))); }
        }
        ["backup", ref r @ ..] => backup(&mut app, r, &say)?,
        ["git", ref r @ ..] => git_status(&app, r.first())?,
        ["publish", ref r @ ..] => publish(&app, r)?,
        ["watch", ref r @ ..] => watch_site(&app, r.first())?,
        ["workers"] => for s in app.sites.iter().filter(|s| laravel::is_laravel(s)) {
            for w in laravel::workers_for(s) {
                let id = laravel::worker_id(s, w.id);
                println!("{} {id:<32} {}", if app.pid(&id).is_some() { "running" } else { "stopped" }, w.command);
            }
        },
        ["ext", name, ref php @ ..] => {
            if !phpext::ADDONS.iter().any(|a| a.0 == name) { bail!("{name}: unknown add-on"); }
            let pkg = match php.first() { Some(v) => webconf::find_php(&app.packages, v), None => app.active("php") }.context("PHP is not installed")?;
            println!("{} {name} {}", pkg.name, phpext::install(&app.paths, &app.config, pkg, name, &Arc::default())?);
        }
        ["report", ref r @ ..] => report(&app, r)?,
        ["exec", ..] => {
            let st = env::shell(&app, &command_line(&a[1..])).status()?;
            std::process::exit(st.code().unwrap_or(1));
        }
        ["log", id] => println!("{}", services::tail(&services::log_path(&app.paths, id), 40)),
        ["url", host] => println!("{}", sites::url(host, &app.config)),
        _ => bail!("unknown command\n\n{}", help()),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exec_keeps_quoted_words_together() {
        assert_eq!(command_line(&["mysql", "-e", "SELECT 1 FROM t", ""]), "mysql -e \"SELECT 1 FROM t\" \"\"");
        assert_eq!(command_line(&["node", "-e", "a(\"b\")"]), "node -e \"a(\\\"b\\\")\"");
        assert_eq!(command_line(&["npm run build && echo ok"]), "npm run build && echo ok");
    }
}
