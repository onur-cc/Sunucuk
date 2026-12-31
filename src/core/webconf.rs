//! Generates the Apache and nginx configuration. Files named `auto.*` are rewritten on every reload;
//! a file with the same name minus `auto.` belongs to the user and replaces the generated one.
use crate::{app::App, packages::{self, Package}, paths::{fwd, write_if_changed}, services, sites::{Site, slug}, ssl};
use anyhow::{Context, Result};
use std::path::{Path, PathBuf};

const APACHE_MODULES: &[&str] = &[
    "access_compat", "alias", "auth_basic", "authn_core", "authn_file", "authz_core", "authz_host", "authz_user",
    "autoindex", "deflate", "dir", "env", "expires", "filter", "headers", "log_config", "mime", "negotiation",
    "proxy", "proxy_fcgi", "proxy_http", "reqtimeout", "rewrite", "setenvif", "socache_shmcb", "ssl",
];

pub fn site_id(s: &Site) -> String {
    slug(&s.name)
}

/// The PHP package a site runs on: its own choice, else the newest of the same series (8.4.2 for a removed 8.4.1), else the selected version.
pub fn site_php<'a>(app: &'a App, s: Option<&Site>) -> Option<&'a Package> {
    s.and_then(|s| s.php.as_ref()).and_then(|want| find_php(&app.packages, want))
        .or_else(|| packages::active(&app.packages, &app.config, "php"))
}

/// By full name, or the newest installed one of a series: "8.4", or the series of a full name that is gone.
pub fn find_php<'a>(pkgs: &'a [Package], want: &str) -> Option<&'a Package> {
    let all = || pkgs.iter().filter(|p| p.kind == "php");
    let series = |n: &str| packages::version_in(n).map(|v| v.split('.').take(2).collect::<Vec<_>>().join("."));
    all().find(|p| p.name == want).or_else(|| all().find(|p| p.version() == want))
        .or_else(|| { let s = series(want)?; all().filter(|p| series(&p.name).as_ref() == Some(&s)).max_by_key(|p| packages::version_key(&p.name)) })
}

/// Where a site's virtual host is: the generated file and the user's own one, which replaces it.
pub fn vhost_files(app: &App, s: &Site) -> (PathBuf, PathBuf) {
    let (dir, id) = (if app.config.web_server == "nginx" { app.paths.nginx_sites() } else { app.paths.apache_sites() }, site_id(s));
    (dir.join(format!("auto.{id}.conf")), dir.join(format!("{id}.conf")))
}

/// Turns the generated virtual host into the user's own file, which Sunucuk no longer writes.
pub fn own_vhost(app: &App, s: &Site) -> Result<PathBuf> {
    let (auto, own) = vhost_files(app, s);
    if own.is_file() { return Ok(own); }
    if !auto.is_file() { generate(app)?; }
    // Moved, not copied: the server reads every .conf in this folder and would see the site twice.
    std::fs::rename(&auto, &own).with_context(|| auto.display().to_string())?;
    Ok(own)
}

/// Back to the generated one; the user's file stays next to it under a name the server does not read.
pub fn drop_own_vhost(app: &App, s: &Site) -> Result<PathBuf> {
    let (_, own) = vhost_files(app, s);
    let kept = (1..).map(|i| own.with_extension(if i == 1 { "conf.bak".into() } else { format!("conf.bak{i}") })).find(|p| !p.exists()).context("no free name")?;
    std::fs::rename(&own, &kept).with_context(|| own.display().to_string())?;
    generate(app)?;
    Ok(kept)
}

fn listen(app: &App, port: u16) -> Vec<String> {
    if app.config.lan_access { vec![format!("0.0.0.0:{port}"), format!("[::]:{port}")] }
    else { vec![format!("127.0.0.1:{port}"), format!("[::1]:{port}")] }
}

fn sync_dir(dir: &Path, wanted: Vec<(String, String)>) -> Result<()> {
    std::fs::create_dir_all(dir)?;
    let mut keep = vec![];
    for (id, text) in wanted {
        let auto = format!("auto.{id}.conf");
        if !dir.join(format!("{id}.conf")).is_file() {
            write_if_changed(&dir.join(&auto), &text)?;
            keep.push(auto);
        }
    }
    for e in std::fs::read_dir(dir)?.flatten() {
        let n = e.file_name().to_string_lossy().into_owned();
        if n.starts_with("auto.") && n.ends_with(".conf") && !keep.contains(&n) {
            std::fs::remove_file(e.path())?;
        }
    }
    Ok(())
}

/// Folders of phpMyAdmin that no browser asks for.
const PMA_INNER: &str = "(libraries|setup|sql|templates|vendor|examples)";

struct Block<'a> { names: Vec<String>, root: String, php: Option<u16>, proxy: Option<&'a str>, adminer: Option<String>, pma: Option<String>, id: String, ssl: bool }

fn blocks(app: &App) -> Vec<Block<'_>> {
    let port = |s| site_php(app, s).map(|p| app.php_port(&p.name));
    let adminer = app.paths.etc().join("adminer");
    let mut v = vec![Block {
        names: vec!["localhost".into()], root: fwd(&app.config.www(&app.paths)), php: port(None), proxy: None,
        adminer: adminer.join("index.php").is_file().then(|| fwd(&adminer)),
        pma: app.active("phpmyadmin").filter(|p| p.dir.join("config.inc.php").is_file()).map(|p| fwd(&p.dir)), id: "00-default".into(),
        // Has to answer there as soon as one site does, or that site would be shown for every unknown name.
        ssl: app.any_ssl(),
    }];
    v.extend(app.sites.iter().filter(|s| s.enabled).map(|s| Block {
        names: s.names(), root: fwd(&s.root), php: port(Some(s)), proxy: s.proxy.as_deref(), adminer: None, pma: None, id: site_id(s), ssl: s.ssl,
    }));
    v
}

fn apache_vhost(app: &App, b: &Block) -> Result<String> {
    let access = if app.config.lan_access { "Require all granted" } else { "Require local" };
    let mut body = format!("    ServerName {}\n", b.names[0]);
    if b.names.len() > 1 {
        body += &format!("    ServerAlias {}\n", b.names[1..].join(" "));
    }
    body += &format!("    DocumentRoot \"{}\"\n", b.root);
    body += &format!("    <Directory \"{}\">\n        Options Indexes FollowSymLinks\n        AllowOverride All\n        {access}\n    </Directory>\n", b.root);
    if let Some(a) = &b.adminer {
        body += &format!("    Alias /adminer \"{a}\"\n    <Directory \"{a}\">\n        Require local\n    </Directory>\n");
    }
    // Signs in by itself, so a request that a tunnel passed on must not reach it either.
    if let Some(a) = &b.pma {
        body += &format!("    Alias /phpmyadmin \"{a}\"\n    <Directory \"{a}\">\n        <RequireAll>\n            Require local\n            Require expr \"-z %{{HTTP:X-Forwarded-For}}\"\n        </RequireAll>\n    </Directory>\n    \
            <LocationMatch \"(?i)^/phpmyadmin/{PMA_INNER}/\">\n        Require all denied\n    </LocationMatch>\n");
    }
    if let Some(p) = b.proxy {
        let p = p.trim_end_matches('/');
        body += &format!("    ProxyPreserveHost On\n    ProxyPass / {p}/ upgrade=websocket\n    ProxyPassReverse / {p}/\n");
    } else if let Some(port) = b.php {
        body += &format!("    <FilesMatch \"\\.php$\">\n        SetHandler \"proxy:fcgi://127.0.0.1:{port}/\"\n    </FilesMatch>\n");
    }
    let mut out = format!("<VirtualHost *:{}>\n{body}</VirtualHost>\n", app.config.ports.http);
    if b.ssl {
        let c = ssl::site_cert(&app.paths, &b.id, &b.names)?;
        out += &format!(
            "<VirtualHost *:{}>\n{body}    SSLEngine on\n    SSLCertificateFile \"{}\"\n    SSLCertificateKeyFile \"{}\"\n</VirtualHost>\n",
            app.config.ports.https, fwd(&c.cert), fwd(&c.key));
    }
    Ok(out)
}

fn apache(app: &App, pkg: &Package) -> Result<()> {
    let (p, c) = (&app.paths, &app.config);
    let mut s = String::from("# Generated by Sunucuk. Put your own settings in etc/apache2/custom.conf\n");
    s += &format!("ServerRoot \"{}\"\nPidFile \"{}\"\nServerName localhost\n", fwd(&pkg.dir), fwd(&p.run().join("httpd.pid")));
    for l in listen(app, c.ports.http) { s += &format!("Listen {l}\n"); }
    if app.any_ssl() { for l in listen(app, c.ports.https) { s += &format!("Listen {l} https\n"); } }
    for m in APACHE_MODULES {
        if pkg.dir.join("modules").join(format!("mod_{m}.so")).is_file() {
            s += &format!("LoadModule {m}_module modules/mod_{m}.so\n");
        }
    }
    s += &format!(
        "TypesConfig \"{}\"\nAcceptFilter http none\nAcceptFilter https none\nEnableSendfile Off\nEnableMMAP Off\n\
         ThreadsPerChild 150\nServerTokens Prod\nTimeout 600\nProxyTimeout 600\nDirectoryIndex index.php index.html index.htm\n\
         ProxyFCGIBackendType GENERIC\nErrorLog \"{}\"\nLogLevel warn\n\
         LogFormat \"%h %t %v \\\"%r\\\" %>s %b %D\" sunucuk\nCustomLog \"{}\" sunucuk\n\
         <Directory />\n    AllowOverride None\n    Require all denied\n</Directory>\n<Files \".ht*\">\n    Require all denied\n</Files>\n",
        fwd(&pkg.dir.join("conf").join("mime.types")), fwd(&p.logs().join("apache_error.log")), fwd(&p.logs().join("apache_access.log")));
    // On Windows mod_proxy_fcgi passes "/C:/site/index.php"; PHP needs the path without the leading slash.
    s += "ProxyFCGISetEnvIf \"reqenv('SCRIPT_FILENAME') =~ m#^/([A-Za-z]:.*)$#\" SCRIPT_FILENAME \"$1\"\n";
    // CGI/1.1 has no Authorization variable; frameworks expect it for bearer tokens.
    s += "SetEnvIf Authorization \"(.+)\" HTTP_AUTHORIZATION=$1\n";
    if app.any_ssl() {
        s += &format!("SSLSessionCache \"shmcb:{}(512000)\"\nSSLProtocol all -SSLv3 -TLSv1 -TLSv1.1\n", fwd(&p.tmp().join("ssl_scache")));
    }
    let etc = p.etc().join("apache2");
    s += &format!("IncludeOptional \"{}\"\nIncludeOptional \"{}/*.conf\"\n", fwd(&etc.join("custom.conf")), fwd(&p.apache_sites()));
    // The default host must be first: Apache serves it for unknown names.
    let mut v = vec![];
    for b in blocks(app) {
        let text = apache_vhost(app, &b)?;
        v.push((b.id, text));
    }
    sync_dir(&p.apache_sites(), v)?;
    write_if_changed(&etc.join("httpd.conf"), &s)?;
    Ok(())
}

fn nginx_server(app: &App, pkg: &Package, b: &Block, default: bool) -> Result<String> {
    let c = &app.config;
    let mut s = String::from("server {\n");
    let d = if default { " default_server" } else { "" };
    for l in listen(app, c.ports.http) { s += &format!("    listen {l}{d};\n"); }
    if b.ssl {
        for l in listen(app, c.ports.https) { s += &format!("    listen {l} ssl{d};\n"); }
        let cert = ssl::site_cert(&app.paths, &b.id, &b.names)?;
        s += &format!("    ssl_certificate \"{}\";\n    ssl_certificate_key \"{}\";\n", fwd(&cert.cert), fwd(&cert.key));
    }
    s += &format!("    server_name {};\n    root \"{}\";\n    index index.php index.html index.htm;\n", b.names.join(" "), b.root);
    let fcgi = |port: u16| format!(
        "fastcgi_pass 127.0.0.1:{port};\n        fastcgi_index index.php;\n        include \"{}\";\n        \
         fastcgi_param SCRIPT_FILENAME $request_filename;\n        fastcgi_read_timeout 600;\n",
        fwd(&pkg.dir.join("conf").join("fastcgi_params")));
    if let Some(p) = b.proxy {
        s += &format!(
            "    location / {{\n        proxy_pass {};\n        proxy_http_version 1.1;\n        proxy_set_header Host $http_host;\n        \
             proxy_set_header X-Forwarded-For $remote_addr;\n        proxy_set_header X-Forwarded-Proto $scheme;\n        \
             proxy_set_header Upgrade $http_upgrade;\n        proxy_set_header Connection $sunucuk_connection;\n    }}\n",
            p.trim_end_matches('/'));
    } else {
        if let (Some(a), Some(port)) = (&b.adminer, b.php) {
            s += &format!("    location = /adminer {{ return 301 /adminer/; }}\n    location /adminer/ {{\n        allow 127.0.0.1;\n        allow ::1;\n        deny all;\n        \
                 alias \"{a}/\";\n        {}        fastcgi_param SCRIPT_FILENAME \"{a}/index.php\";\n    }}\n",
                fcgi(port).replace("        fastcgi_param SCRIPT_FILENAME $request_filename;\n", ""));
        }
        if let (Some(a), Some(port)) = (&b.pma, b.php) {
            s += &format!("    location = /phpmyadmin {{ return 301 /phpmyadmin/; }}\n    location ^~ /phpmyadmin/ {{\n        allow 127.0.0.1;\n        allow ::1;\n        deny all;\n        \
                 if ($http_x_forwarded_for) {{ return 403; }}\n        alias \"{a}/\";\n        index index.php;\n        \
                 location ~* ^/phpmyadmin/{PMA_INNER}/ {{ deny all; }}\n        location ~* ^/phpmyadmin/(.+\\.php)$ {{\n        alias \"{a}/$1\";\n        {}        }}\n    }}\n", fcgi(port));
        }
        s += "    location / {\n        try_files $uri $uri/ /index.php?$query_string;\n        autoindex on;\n    }\n";
        if let Some(port) = b.php {
            s += &format!("    location ~ \\.php$ {{\n        try_files $uri =404;\n        {}    }}\n", fcgi(port));
        }
        s += "    location ~ /\\.(?!well-known) { deny all; }\n";
    }
    s += "}\n";
    Ok(s)
}

fn nginx(app: &App, pkg: &Package) -> Result<()> {
    let p = &app.paths;
    for d in ["logs", "temp"] {
        std::fs::create_dir_all(p.tmp().join("nginx").join(d))?;
    }
    let etc = p.etc().join("nginx");
    let custom = etc.join("custom.conf");
    let s = format!(
        "# Generated by Sunucuk. Put your own http-level settings in etc/nginx/custom.conf\nworker_processes 1;\npid \"{pid}\";\nerror_log \"{logs}/nginx_error.log\" warn;\n\
         events {{ worker_connections 4096; }}\nhttp {{\n    include \"{mime}\";\n    default_type application/octet-stream;\n    \
         log_format sunucuk '$remote_addr - $remote_user [$time_local] \"$request\" $status $body_bytes_sent \"$http_referer\" \"$http_user_agent\" $host $request_time';\n    \
         access_log \"{logs}/nginx_access.log\" sunucuk;\n    sendfile off;\n    server_tokens off;\n    client_max_body_size 512m;\n    keepalive_timeout 65;\n    \
         server_names_hash_bucket_size 128;\n    gzip on;\n    map $http_upgrade $sunucuk_connection {{ default upgrade; '' close; }}\n{inc}    include \"{sites}/*.conf\";\n}}\n",
        pid = fwd(&p.run().join("nginx.pid")), logs = fwd(&p.logs()), mime = fwd(&pkg.dir.join("conf").join("mime.types")),
        inc = if custom.is_file() { format!("    include \"{}\";\n", fwd(&custom)) } else { String::new() }, sites = fwd(&p.nginx_sites()));
    let mut v = vec![];
    for (i, b) in blocks(app).iter().enumerate() {
        v.push((b.id.clone(), nginx_server(app, pkg, b, i == 0)?));
    }
    sync_dir(&p.nginx_sites(), v)?;
    write_if_changed(&etc.join("nginx.conf"), &s)?;
    Ok(())
}

pub fn generate(app: &App) -> Result<()> {
    let kind = app.config.web_server.as_str();
    let pkg = packages::active(&app.packages, &app.config, kind).with_context(|| format!("{kind}: {}",
        crate::i18n::t("kurulu değil", "not installed")))?;
    // Runs before every start of the web server, when nobody holds these files open.
    for f in ["access", "error"] { services::rotate(&app.paths.logs().join(format!("{kind}_{f}.log"))); }
    services::rotate(&app.paths.logs().join("php_errors.log"));
    if kind == "nginx" { nginx(app, pkg) } else { apache(app, pkg) }
}
