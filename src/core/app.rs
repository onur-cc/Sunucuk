//! Ties configuration, packages, sites and services together.
use crate::{config::Config, cron, env, hosts, i18n::{self, t}, laravel, packages::{self, Package}, paths::{Paths, fwd, write_if_changed}, php, procfile,
    quickapp, services::{self, Spec, Stop}, sites::{self, Site}, watch, webconf, win};
use anyhow::{Context, Result, bail};
use std::{collections::BTreeSet, fs, os::windows::process::CommandExt, path::{Path, PathBuf}, process::Command};

/// Services a user can switch on and off, in start order. The web server and PHP are always included.
pub const OPTIONAL: &[&str] = &["mysql", "mariadb", "postgresql", "mongodb", "redis", "memcached", "mailpit", "meilisearch", "seaweedfs"];

/// The key of the local S3 store. It only answers on this computer, like the databases with their empty password.
pub const S3_KEY: &str = "sunucuk";
pub const S3_SECRET: &str = "sunucuk-secret";

/// Packages the web server shows as a page of localhost.
const WEB_TOOLS: &[&str] = &["adminer", "phpmyadmin"];

/// Text for a PHP string in single quotes.
fn php_text(s: &str) -> String { s.replace('\\', "\\\\").replace('\'', "\\'") }

#[derive(Clone)]
pub struct App {
    pub paths: Paths,
    pub config: Config,
    pub packages: Vec<Package>,
    pub sites: Vec<Site>,
    /// PHP package → place in the FastCGI port range.
    php_ports: std::collections::BTreeMap<String, u16>,
}

impl App {
    pub fn open(paths: Paths) -> Result<Self> {
        i18n::set_language("auto");
        paths.ensure().with_context(|| format!("{}\n{}", t("Sunucuk kendi klasörüne yazamıyor. Onu yazabildiğiniz bir klasöre taşıyın, örneğin C:\\sunucuk.", "Sunucuk cannot write to its own folder. Move it to a folder you can write to, such as C:\\sunucuk."), paths.root.display()))?;
        let config = Config::load(&paths)?;
        i18n::set_language(&config.language);
        for (p, text) in [(paths.procfile(), procfile::TEMPLATE), (paths.crontab(), cron::TEMPLATE), (paths.quickapps(), quickapp::DEFAULTS)] {
            if !p.exists() { fs::write(&p, text).with_context(|| p.display().to_string())?; }
        }
        let mut a = Self { paths, config, packages: vec![], sites: vec![], php_ports: Default::default() };
        a.refresh();
        Ok(a)
    }

    pub fn refresh(&mut self) {
        self.packages = packages::scan(&self.paths, &self.config);
        self.php_ports = php::assign_ports(&self.paths, &self.packages);
        self.sites = sites::scan(&self.paths, &self.config);
    }

    pub fn php_port(&self, name: &str) -> u16 { self.config.ports.php_base + self.php_ports.get(name).copied().unwrap_or(0) }

    pub fn active(&self, kind: &str) -> Option<&Package> {
        packages::active(&self.packages, &self.config, kind)
    }

    /// Writes down the version in use before another one is installed, which would otherwise take over just by being newer.
    pub fn pin(&mut self, kind: &str) {
        if !self.config.versions.contains_key(kind) && let Some(n) = self.active(kind).map(|p| p.name.clone()) { self.config.versions.insert(kind.into(), n); }
    }

    fn need(&self, kind: &str) -> Result<&Package> {
        self.active(kind).with_context(|| format!("{}: {}", packages::kind(kind).map_or(kind, |k| k.title),
            t("kurulu değil, Paketler'den kurun", "not installed, get it from Packages")))
    }

    /// PHP versions in use: the default one plus whatever sites picked.
    fn php_in_use(&self) -> Vec<&Package> {
        let mut v: Vec<&Package> = vec![];
        for p in std::iter::once(webconf::site_php(self, None)).chain(self.sites.iter().filter(|s| s.enabled).map(|s| webconf::site_php(self, Some(s)))).flatten() {
            if !v.contains(&p) { v.push(p); }
        }
        v
    }

    /// Switches HTTPS of one site and saves; APP_URL of a Laravel project follows. The web server still has to be reloaded.
    pub fn set_ssl(&mut self, name: &str, on: bool) -> Result<bool> {
        let old = self.sites.iter().find(|s| s.name == name).cloned().with_context(|| format!("{name}: no such site"))?;
        let c = self.config.sites.entry(name.into()).or_default();
        c.ssl = (on != self.config.ssl).then_some(on);
        if *c == Default::default() { self.config.sites.remove(name); }
        self.config.save(&self.paths)?;
        self.refresh();
        let new = self.sites.iter().find(|s| s.name == name).cloned().with_context(|| format!("{name}: no such site"))?;
        laravel::move_app_url(&new, &old.url(&self.config), &new.url(&self.config))
    }

    pub fn any_ssl(&self) -> bool { self.config.ssl || self.sites.iter().any(|s| s.enabled && s.ssl) }

    /// Everything "Start all" runs, in order.
    pub fn wanted(&self) -> Vec<String> {
        let mut v: Vec<String> = OPTIONAL.iter().filter(|k| self.config.is_enabled(k)).map(|k| k.to_string()).collect();
        v.extend(self.php_in_use().iter().map(|p| format!("php:{}", p.name)));
        v.push(self.config.web_server.clone());
        v.extend(procfile::load(&self.paths.procfile()).iter().map(|e| format!("proc:{}", e.name)));
        for s in self.sites.iter().filter(|s| s.enabled && laravel::is_laravel(s)) {
            let on = self.config.sites.get(&s.name).map(|c| c.workers.clone()).unwrap_or_default();
            v.extend(laravel::workers_for(s).iter().filter(|w| on.iter().any(|o| o == w.id)).map(|w| laravel::worker_id(s, w.id)));
        }
        v
    }

    /// Everything that could be running, including services that were since switched off.
    pub fn known(&self) -> Vec<String> {
        let mut v = self.wanted();
        v.extend(["nginx", "apache"].iter().chain(OPTIONAL).map(|s| s.to_string()));
        v.extend(self.packages.iter().filter(|p| p.kind == "php").map(|p| format!("php:{}", p.name)));
        v.extend(self.worker_ids());
        let mut seen = BTreeSet::new();
        v.retain(|id| seen.insert(id.clone()));
        v
    }

    /// Every worker of every Laravel site, on or off.
    pub fn worker_ids(&self) -> Vec<String> {
        self.sites.iter().filter(|s| laravel::is_laravel(s)).flat_map(|s| laravel::WORKERS.iter().map(|w| laravel::worker_id(s, w.id))).collect()
    }

    fn data_dir(&self, pkg: &Package) -> PathBuf {
        let v = pkg.version();
        let parts: Vec<&str> = v.split('.').collect();
        // Data survives patch upgrades; a new major (or minor, for MySQL and MongoDB) gets its own folder.
        let keep = if matches!(pkg.kind, "postgresql" | "seaweedfs") { 1 } else { 2 };
        win::ascii_path(&self.paths.data()).join(format!("{}-{}", pkg.kind, parts[..parts.len().min(keep)].join(".")))
    }

    /// The settings file a service reads. Those without one get everything on their command line.
    pub fn config_file(&self, id: &str) -> Option<PathBuf> {
        let etc = self.paths.etc();
        if let Some(name) = id.strip_prefix("php:") { return self.packages.iter().find(|k| k.kind == "php" && k.name == name).map(|k| php::ini_path(&self.paths, k)); }
        match id {
            "apache" => Some(etc.join("apache2").join("httpd.conf")),
            "nginx" => Some(etc.join("nginx").join("nginx.conf")),
            "mysql" | "mariadb" => self.active(id).map(|k| etc.join("mysql").join(format!("{}.ini", k.name))),
            "postgresql" => self.active(id).map(|k| self.data_dir(k).join("postgresql.conf")),
            "seaweedfs" => Some(etc.join("seaweedfs").join("s3.json")),
            _ => id.starts_with("proc:").then(|| self.paths.procfile()),
        }
    }

    pub fn spec(&self, id: &str) -> Result<Spec> {
        let c = &self.config;
        let p = &self.paths;
        let bind = "127.0.0.1";
        let mk = |pkg: &Package, args: Vec<String>, ports: Vec<u16>, stop: Vec<Stop>| Spec {
            id: id.into(), title: format!("{} {}", packages::kind(pkg.kind).map_or(pkg.kind, |k| k.title), pkg.version()),
            // Some look for their other files, or start themselves again, from their own path.
            exe: win::ascii_path(&pkg.exe), args: args.into_iter().map(Into::into).collect(), raw_args: None, cwd: win::ascii_path(&pkg.dir), env: vec![], ports, stop,
        };
        let web_ports = || if self.any_ssl() { vec![c.ports.http, c.ports.https] } else { vec![c.ports.http] };
        if let Some(name) = id.strip_prefix("php:") {
            let pkg = self.packages.iter().find(|k| k.kind == "php" && k.name == name).with_context(|| format!("{name}: not installed"))?;
            let port = self.php_port(name);
            let ini = watch::pool_ini(self, pkg).map_or_else(|| php::ini_arg(p, pkg), |d| win::ascii_path(&d));
            let mut s = mk(pkg, vec!["-b".into(), format!("{bind}:{port}"), "-c".into(), ini.to_string_lossy().into()], vec![port], vec![]);
            // Its own PHP comes first on PATH, so programs a site starts ("php artisan…") get the same version.
            s.env = env::vars_for(self, Some(pkg));
            s.env.push(("PHP_FCGI_CHILDREN".into(), c.php_workers.clamp(1, 64).to_string().into()));
            s.env.push(("PHP_FCGI_MAX_REQUESTS".into(), "0".into()));
            return Ok(s);
        }
        if let Some(name) = id.strip_prefix("proc:") {
            let e = procfile::load(&p.procfile()).into_iter().find(|e| e.name == name).with_context(|| format!("{name}: not in Procfile"))?;
            return Ok(Spec {
                id: id.into(), title: e.name, exe: env::comspec(), args: vec![], raw_args: Some(format!("/D /S /C \"{}\"", e.command)),
                cwd: p.root.clone(), env: env::vars(self), ports: vec![], stop: vec![],
            });
        }
        if id.starts_with("lara:") { return laravel::worker_spec(self, id); }
        let pkg = self.need(id)?;
        let data = self.data_dir(pkg);
        let str = |p: PathBuf| p.to_string_lossy().into_owned();
        Ok(match id {
            "apache" => mk(pkg, vec!["-f".into(), fwd(&p.etc().join("apache2/httpd.conf")), "-d".into(), fwd(&pkg.dir)], web_ports(), vec![Stop::Event(&["ap{pid}_shutdown"])]),
            "nginx" => {
                let base = vec!["-p".to_string(), fwd(&win::ascii_path(&p.tmp().join("nginx"))) + "/", "-c".into(), fwd(&win::ascii_path(&p.etc().join("nginx/nginx.conf")))];
                let quit = base.iter().cloned().chain(["-s".into(), "quit".into()]).map(Into::into).collect();
                mk(pkg, base, web_ports(), vec![Stop::Run(win::ascii_path(&pkg.exe), quit, vec![])])
            }
            "mysql" | "mariadb" => {
                let a = vec![format!("--defaults-file={}", str(win::ascii_path(&p.etc()).join("mysql").join(format!("{}.ini", pkg.name))))];
                let admin = ["mysqladmin.exe", "mariadb-admin.exe"].iter().map(|e| pkg.dir.join("bin").join(e)).find(|e| e.is_file());
                let mut ways = vec![Stop::Event(&["mysqld{pid}_shutdown", "MySQLShutdown{pid}"])];
                ways.extend(admin.map(|e| Stop::Run(e, ["--no-defaults", "-h127.0.0.1", "-uroot", &format!("-P{}", c.ports.mysql), "shutdown"].iter().map(Into::into).collect(),
                    vec![("MYSQL_PWD".into(), c.db_password.clone().into())])));
                mk(pkg, a, vec![c.ports.mysql], ways)
            }
            "postgresql" => {
                let ctl = win::ascii_path(&pkg.dir).join("bin").join("pg_ctl.exe");
                let quit = ["stop", "-m", "fast", "-w", "-D"].iter().map(|s| s.to_string()).chain([str(data.clone())]).map(Into::into).collect();
                mk(pkg, vec!["-D".into(), str(data), "-p".into(), c.ports.postgresql.to_string(), "-h".into(), bind.into()], vec![c.ports.postgresql], vec![Stop::Run(ctl, quit, vec![])])
            }
            "mongodb" => mk(pkg, vec!["--dbpath".into(), str(data), "--port".into(), c.ports.mongodb.to_string(), "--bind_ip".into(), bind.into()],
                vec![c.ports.mongodb], vec![Stop::Event(&["Global\\Mongo_{pid}"])]),
            "redis" => {
                let cli = pkg.dir.join("redis-cli.exe");
                let quit = ["-h", bind, "-p", &c.ports.redis.to_string(), "shutdown"].iter().map(Into::into).collect();
                let mut s = mk(pkg, ["--port", &c.ports.redis.to_string(), "--bind", bind, "--dir", ".", "--dbfilename", "dump.rdb"].iter().map(|s| s.to_string()).collect(),
                    vec![c.ports.redis], vec![Stop::Run(cli, quit, vec![])]);
                s.cwd = data;
                s
            }
            "memcached" => mk(pkg, vec!["-l".into(), bind.into(), "-p".into(), c.ports.memcached.to_string()], vec![c.ports.memcached], vec![]),
            "meilisearch" => {
                let dir = |d: &str| str(data.join(d));
                let mut s = mk(pkg, vec!["--http-addr".into(), format!("{bind}:{}", c.ports.meilisearch), "--env".into(), "development".into(), "--no-analytics".into(),
                    "--db-path".into(), dir("data.ms"), "--dump-dir".into(), dir("dumps"), "--snapshot-dir".into(), dir("snapshots")], vec![c.ports.meilisearch], vec![]);
                s.cwd = data;
                s
            }
            "seaweedfs" => {
                let s3 = c.ports.s3;
                let up = |n: u16| s3.checked_add(n).unwrap_or(s3 - 10 + n);
                let mut a = vec!["-logtostderr".into(), "server".into(), format!("-dir={}", str(data)), format!("-ip={bind}"), format!("-ip.bind={bind}"), "-filer".into(), "-s3".into(),
                    // It would send usage figures to its makers otherwise.
                    "-master.telemetry=false".into(), "-master.volumeSizeLimitMB=1024".into(), "-volume.max=0".into(),
                    format!("-s3.config={}", str(win::ascii_path(&p.etc()).join("seaweedfs").join("s3.json")))];
                for (name, port) in [("s3", s3), ("master", up(1)), ("volume", up(2)), ("filer", up(3))] {
                    a.extend([format!("-{name}.port={port}"), format!("-{name}.port.grpc={}", if port > 55000 { port - 10000 } else { port + 10000 })]);
                }
                mk(pkg, a, vec![s3, up(3)], vec![])
            }
            "mailpit" => mk(pkg, vec!["--smtp".into(), format!("{bind}:{}", c.ports.mail_smtp), "--listen".into(), format!("{bind}:{}", c.ports.mail_ui),
                "--database".into(), str(p.data().join("mailpit.db"))], vec![c.ports.mail_smtp, c.ports.mail_ui], vec![]),
            _ => bail!("unknown service: {id}"),
        })
    }

    /// Writes configs and creates first-run data for one service.
    fn prepare(&self, id: &str) -> Result<()> {
        if let Some(name) = id.strip_prefix("php:") {
            let pkg = self.packages.iter().find(|k| k.kind == "php" && k.name == name).context("PHP not found")?;
            php::ensure_ini(&self.paths, &self.config, pkg)?;
            watch::write_ini(self, pkg)?;
            return Ok(());
        }
        if id == "apache" || id == "nginx" {
            self.write_web_files()?;
            return webconf::generate(self);
        }
        if id.starts_with("lara:") { return Ok(()); }
        if !["mysql", "mariadb", "postgresql", "mongodb", "redis", "meilisearch", "seaweedfs"].contains(&id) { return Ok(()); }
        let pkg = self.need(id)?;
        let data = self.data_dir(pkg);
        if !["redis", "meilisearch", "seaweedfs"].contains(&id) && !data.to_string_lossy().is_ascii() {
            bail!("{}: {}", self.paths.root.display(), t(
                "veritabanları klasör yolunda Türkçe karakter desteklemiyor. Sunucuk'u D:\\Sunucuk gibi bir klasöre taşıyın.",
                "databases do not support non-English letters in the folder path. Move Sunucuk to a folder such as D:\\Sunucuk."));
        }
        match id {
            "mysql" | "mariadb" => {
                let ini = self.paths.etc().join("mysql").join(format!("{}.ini", pkg.name));
                let marks = "# Sunucuk rewrites the lines above this one. Add your own settings below.";
                let own = fs::read_to_string(&ini).ok().and_then(|s| s.split_once(marks).map(|x| x.1.to_string())).unwrap_or_else(|| "\n".into());
                write_if_changed(&ini, &format!(
                    "[mysqld]\nbasedir=\"{}\"\ndatadir=\"{}\"\nport={}\nbind-address=127.0.0.1\nloose-mysqlx=0\ncharacter-set-server=utf8mb4\nmax_allowed_packet=256M\nlog-error=\"{}\"\n{marks}{own}",
                    fwd(&win::ascii_path(&pkg.dir)), fwd(&data), self.config.ports.mysql, fwd(&win::ascii_path(&self.paths.logs()).join(format!("{id}_error.log")))))?;
                if !data.join("mysql").is_dir() {
                    let mut c;
                    if id == "mysql" {
                        c = Command::new(win::ascii_path(&pkg.exe));
                        c.args(["--no-defaults", "--initialize-insecure", "--console"]).arg(format!("--basedir={}", win::ascii_path(&pkg.dir).display())).arg(format!("--datadir={}", data.display()));
                    } else {
                        let exe = ["mariadb-install-db.exe", "mysql_install_db.exe"].iter().map(|e| win::ascii_path(&pkg.dir).join("bin").join(e)).find(|e| e.is_file()).context("mariadb-install-db.exe not found")?;
                        c = Command::new(exe);
                        c.arg(format!("--datadir={}", data.display()));
                    }
                    init(c, &data)?;
                }
            }
            "postgresql" => if !data.join("PG_VERSION").is_file() {
                let mut c = Command::new(win::ascii_path(&pkg.dir).join("bin").join("initdb.exe"));
                c.args(["-U", "postgres", "-A", "trust", "-E", "UTF8", "--locale=C", "-D"]).arg(&data);
                init(c, &data)?;
            },
            "seaweedfs" => {
                fs::create_dir_all(&data)?;
                let f = self.paths.etc().join("seaweedfs").join("s3.json");
                if !f.is_file() {
                    fs::create_dir_all(f.parent().context("no folder")?)?;
                    fs::write(&f, format!("{{\n  \"identities\": [\n    {{\n      \"name\": \"sunucuk\",\n      \"credentials\": [{{ \"accessKey\": \"{S3_KEY}\", \"secretKey\": \"{S3_SECRET}\" }}],\n      \"actions\": [\"Admin\", \"Read\", \"Write\", \"List\", \"Tagging\"]\n    }}\n  ]\n}}\n"))?;
                }
            }
            _ => fs::create_dir_all(&data)?,
        }
        Ok(())
    }

    fn write_web_files(&self) -> Result<()> {
        let www = self.config.www(&self.paths);
        fs::create_dir_all(&www)?;
        if !["index.php", "index.html", "index.htm"].iter().any(|f| www.join(f).exists()) {
            fs::write(www.join("index.php"), include_str!("../assets/index.php"))?;
        }
        if let Some(a) = self.active("adminer") {
            let text = include_str!("../assets/adminer.php").replace("{{ADMINER}}", &fwd(&a.exe)).replace("{{PORT}}", &self.config.ports.mysql.to_string());
            write_if_changed(&self.paths.etc().join("adminer").join("index.php"), &text)?;
        }
        if let Some(a) = self.active("phpmyadmin").filter(|a| !a.external) {
            let dir = self.paths.etc().join("phpmyadmin");
            let (file, tmp) = (dir.join("config.php"), self.paths.tmp().join("phpmyadmin"));
            fs::create_dir_all(&tmp)?;
            // Kept between starts, or everyone would be signed out each time.
            let old = fs::read_to_string(&file).ok().and_then(|s| Some(s.split_once("['blowfish_secret'] = '")?.1.split_once('\'')?.0.to_string())).filter(|s| s.len() == 32);
            let secret = match old { Some(s) => s, None => quickapp::random_token(32)? };
            write_if_changed(&file, &include_str!("../assets/phpmyadmin.php").replace("{{SECRET}}", &secret).replace("{{PORT}}", &self.config.ports.mysql.to_string())
                .replace("{{TMP}}", &php_text(&fwd(&tmp))).replace("{{PASSWORD}}", &php_text(&self.config.db_password)))?;
            write_if_changed(&a.dir.join("config.inc.php"), &format!("<?php\n// Written by Sunucuk. Your own settings go in custom.php in the folder named below.\ninclude '{}';\n", php_text(&fwd(&file))))?;
        }
        Ok(())
    }

    /// After an install: its commands work in terminals that are already open, and a page of the web server is there once that has read its settings again.
    pub fn installed(&mut self, kind: &str, log: &dyn Fn(String)) -> Result<()> {
        self.refresh();
        env::write_shims(self)?;
        if WEB_TOOLS.contains(&kind) && self.pid(&self.config.web_server).is_some() { self.reload(log)?; }
        Ok(())
    }

    pub fn pid(&self, id: &str) -> Option<u32> { services::running(&self.paths, id) }

    pub fn start(&self, id: &str) -> Result<()> {
        if self.pid(id).is_some() { return Ok(()); }
        self.prepare(id)?;
        services::start(&self.paths, &self.spec(id)?).map(|_| ())
    }

    pub fn stop(&self, id: &str) -> bool {
        let stopped = self.stop_process(id);
        if stopped { laravel::after_stop(self, id); }
        stopped
    }

    fn stop_process(&self, id: &str) -> bool {
        match self.spec(id) {
            Ok(s) => services::stop(&self.paths, &s),
            // The package or Procfile line is gone, but its process may still be ours.
            Err(_) => services::stop(&self.paths, &Spec { id: id.into(), title: id.into(), exe: PathBuf::new(), args: vec![], raw_args: None,
                cwd: self.paths.root.clone(), env: vec![], ports: vec![], stop: vec![] }),
        }
    }

    pub fn started_line(&self, id: &str) -> String {
        let s = self.spec(id).ok();
        let ports = s.iter().flat_map(|s| &s.ports).map(|p| format!(":{p}")).collect::<Vec<_>>().join(", ");
        format!("[{}] ✓ {} {} {ports}", short(id), s.as_ref().map_or(id, |s| s.title.as_str()), t("hazır", "ready")).trim_end().into()
    }

    /// Starts everything; one failure does not keep the rest from starting.
    pub fn start_all(&mut self, log: &dyn Fn(String)) -> Result<()> {
        self.refresh();
        watch::sweep(self)?;
        env::write_shims(self)?;
        let mut errors = vec![];
        for id in self.wanted() {
            match self.start(&id) {
                Ok(()) => log(self.started_line(&id)),
                Err(e) => { log(format!("× {e:#}")); errors.push(format!("{e:#}")); }
            }
        }
        if errors.is_empty() { Ok(()) } else { bail!("{}", errors.join("\n\n")) }
    }

    pub fn stop_all(&self, log: &dyn Fn(String)) {
        for id in self.known().iter().rev() {
            if self.stop(id) { log(stopped_line(id)); }
        }
    }

    /// Rebuilds site configs and restarts only the web server and the PHP pools that changed.
    pub fn reload(&mut self, log: &dyn Fn(String)) -> Result<()> {
        self.refresh();
        watch::sweep(self)?;
        env::write_shims(self)?;
        let web = self.config.web_server.clone();
        let was_up = ["apache", "nginx"].iter().filter(|w| self.stop(w)).count() > 0;
        if !was_up {
            return self.prepare(&web);
        }
        let keep = self.wanted();
        for id in self.known().iter().filter(|i| i.starts_with("php:")) {
            self.stop(id);
            if keep.contains(id) { self.start(id)?; }
        }
        self.start(&web)?;
        log(format!("↻ {web}"));
        Ok(())
    }

    pub fn hosts_wanted(&self) -> BTreeSet<String> {
        if self.config.manage_hosts { sites::host_names(&self.sites) } else { BTreeSet::new() }
    }
    pub fn hosts_ok(&self) -> bool { !self.config.manage_hosts || hosts::is_current(&self.hosts_wanted()) }
    pub fn apply_hosts(&self) -> Result<()> { hosts::apply(&self.hosts_wanted(), &self.paths.tmp()) }

    /// Port → program, for every port "Start all" needs that something else holds.
    pub fn conflicts(&self) -> Vec<(String, u16, String)> {
        self.wanted().iter().filter(|id| self.pid(id).is_none()).filter_map(|id| self.spec(id).ok())
            .flat_map(|s| s.ports.iter().filter_map(|&p| services::port_conflict(p).map(|o| (s.id.clone(), p, o))).collect::<Vec<_>>()).collect()
    }
}

/// "php:php-8.5…" → "php"; the log groups lines by this word.
fn short(id: &str) -> &str {
    match id.split(':').next().unwrap_or(id) { "lara" => "laravel", s => s }
}

pub fn stopped_line(id: &str) -> String {
    format!("[{}] {} {}", short(id), id.split_once(':').map_or("", |x| x.1), t("durduruldu", "stopped")).replace("  ", " ")
}

fn init(mut c: Command, data: &Path) -> Result<()> {
    // Only an empty folder is initialised, so a failed run can never overwrite someone's data.
    if fs::read_dir(data).is_ok_and(|mut d| d.next().is_some()) {
        bail!("{}: {}", data.display(), t("klasör boş değil ama geçerli veri de içermiyor", "the folder is not empty but holds no valid data"));
    }
    fs::create_dir_all(data)?;
    let o = c.creation_flags(win::NO_WINDOW).output()?;
    if !o.status.success() {
        let _ = fs::remove_dir_all(data);
        bail!("{}\n{}{}", t("Veri klasörü oluşturulamadı", "Could not create the data folder"), String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
    }
    Ok(())
}
