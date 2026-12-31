//! Everything Sunucuk can do, as short text ids. The tray menu, the Jump List, the quick panel, the command palette and
//! other instances (`sunucuk.exe --do <id>`) all go through `run`.
use super::{Page, Ui, dash, theme::*};
use sunucuk::{app::OPTIONAL, db, env, i18n::t, laravel, packages, sites::Site, win};

#[derive(Clone, PartialEq)]
pub struct Entry { pub id: String, pub icon: &'static str, pub title: String, pub hint: String }

fn entry(id: impl Into<String>, icon: &'static str, title: impl Into<String>, hint: impl Into<String>) -> Entry {
    Entry { id: id.into(), icon, title: title.into(), hint: hint.into() }
}

const PAGE_IDS: [(Page, &str); 11] = [(Page::Dash, "dashboard"), (Page::Home, "services"), (Page::Sites, "sites"), (Page::Laravel, "laravel"), (Page::Watch, "watch"), (Page::Packages, "packages"), (Page::Php, "php"),
    (Page::Database, "database"), (Page::Logs, "logs"), (Page::Backup, "backup"), (Page::Settings, "settings")];

/// Lists that fill themselves; only menus use them.
pub fn list_title(id: &str) -> Option<(&'static str, &'static str)> {
    Some(match id {
        "@services" => (ico::LAYERS, t("Servisler", "Services")),
        "@projects" => (ico::FOLDER, t("Projeler", "Projects")),
        "@php" => (ico::PLUG, t("PHP sürümü", "PHP version")),
        _ => return None,
    })
}

/// Lower case without Turkish marks, so "sunucuyu ac" finds "Sunucuyu aç".
pub fn fold(s: &str) -> String {
    s.chars().flat_map(char::to_lowercase).filter(|c| *c != '\u{307}').map(|c| match c { 'ı' => 'i', 'ş' => 's', 'ğ' => 'g', 'ü' => 'u', 'ö' => 'o', 'ç' => 'c', c => c }).collect()
}

/// Smaller is better; `None` when a word of the query is missing.
fn score(e: &Entry, words: &[&str]) -> Option<u32> {
    let (title, hint) = (fold(&e.title), fold(&e.hint));
    words.iter().enumerate().map(|(i, w)| {
        if i == 0 && title.starts_with(w) { Some(0) }
        else if title.split(|c: char| !c.is_alphanumeric()).any(|x| x.starts_with(w)) { Some(1) }
        else if title.contains(w) { Some(3) }
        else if hint.contains(w) { Some(5) }
        else { None }
    }).sum()
}

/// "3306", ":3306" and "port 3306" ask who holds a port.
fn asked_port(q: &str) -> Option<u16> {
    q.trim().trim_start_matches("port").trim().trim_start_matches(':').parse().ok().filter(|p| *p > 0)
}

impl Ui {
    /// Web server, PHP pools and installed optional services, in display order.
    pub fn service_ids(&self) -> Vec<String> {
        let web = &self.app.config.web_server;
        let mut ids: Vec<String> = self.app.wanted().into_iter().filter(|i| i == web || i.starts_with("php:")).collect();
        ids.extend(OPTIONAL.iter().filter(|k| self.app.active(k).is_some()).map(|k| k.to_string()));
        ids
    }

    /// "php:php-8.3…" → "PHP 8.3.33"
    pub fn service_name(&self, id: &str) -> String {
        self.app.spec(id).map(|s| s.title).unwrap_or_else(|_| id.split(':').next().and_then(packages::kind).map_or(id.to_string(), |k| k.title.to_string()))
    }

    /// What a command id means right now; `None` once its project or package is gone.
    pub fn entry(&self, id: &str) -> Option<Entry> {
        let site = |n: &str| self.app.sites.iter().find(|s| s.name == n);
        let simple = |icon, title: &str| Some(entry(id, icon, title, ""));
        match id {
            "open" => return simple(ico::HOME, t("Sunucuk'u aç", "Open Sunucuk")),
            "panel" => return simple(ico::LAYERS, t("Hızlı panel", "Quick panel")),
            "palette" => return Some(entry(id, ico::SEARCH, t("Komut paleti", "Command palette"), if matches!(self.hotkey, Ok(Some(_))) { sunucuk::shell::hotkey_label(&self.app.config.hotkey) } else { String::new() })),
            "start" => return simple(ico::PLAY, t("Tümünü başlat", "Start all")),
            "stop" => return simple(ico::STOP, t("Tümünü durdur", "Stop all")),
            "reload" => return simple(ico::REFRESH, t("Yenile", "Reload")),
            "web" => return simple(ico::GLOBE, t("Tarayıcıda aç", "Open in browser")),
            "root" => return simple(ico::FOLDER, t("Proje klasörü", "Projects folder")),
            "terminal" => return simple(ico::PROMPT, "Terminal"),
            "laragon" => return Some(entry(id, ico::DOWNLOAD, t("Laragon'dan taşı", "Move from Laragon"), t("Projeleri ve veritabanlarını kopyala", "Copy projects and databases"))),
            "backup" => return Some(entry(id, ico::UPLOAD, t("Şimdi yedekle", "Back up now"), t("Projeler ve veritabanları", "Projects and databases"))),
            "report" => return Some(entry(id, ico::BUG, t("Sorun bildir", "Report a problem"), t("Kayıtları parolasız tek dosyada topla", "Collect the logs in one file, without passwords"))),
            "db" => return simple(ico::DB, t("Veritabanı", "Database")),
            "mail" => return simple(ico::MAIL, t("E-postalar", "Mail")),
            "editor" => return Some(entry(id, ico::CODE, self.editors.first()?.0, t("Proje klasörünü editörde aç", "Open the projects folder in the editor"))),
            "composer" => { self.app.active("composer")?; return Some(entry(id, ico::BOX, "Composer", t("Proje klasöründe terminal", "Terminal in the projects folder"))); }
            "quit" => return simple(ico::POWER, t("Çıkış", "Quit")),
            _ => {}
        }
        let (kind, arg) = id.split_once(':')?;
        Some(match kind {
            "page" => {
                let p = PAGE_IDS.iter().find(|p| p.1 == arg)?.0;
                let (_, icon, title) = dash::pages().into_iter().find(|x| x.0 == p)?;
                entry(id, icon, title, t("Sayfa", "Page"))
            }
            "svc" => {
                if arg.contains(':') { self.app.spec(arg).ok()?; } else { self.app.active(arg)?; }
                let up = self.status.pids.contains_key(arg);
                entry(id, if up { ico::STOP } else { ico::PLAY }, format!("{}: {}", if up { t("Durdur", "Stop") } else { t("Başlat", "Start") }, self.service_name(arg)), if up { t("Çalışıyor", "Running") } else { t("Kapalı", "Stopped") })
            }
            "php" => {
                let p = self.app.packages.iter().find(|p| p.kind == "php" && p.name == arg)?;
                entry(id, ico::PLUG, format!("{} {}", t("Varsayılan PHP:", "Default PHP:"), p.version()), if self.app.active("php") == Some(p) { t("Etkin", "Active") } else { t("PHP değiştir", "Switch PHP") })
            }
            "site" => { let s = site(arg)?; entry(id, ico::GLOBE, &s.host, format!("{} · {}", t("Siteyi aç", "Open site"), s.framework)) }
            "folder" => entry(id, ico::FOLDER, format!("{} · {}", site(arg)?.host, t("klasörü aç", "open folder")), ""),
            "term" => entry(id, ico::PROMPT, format!("{} · terminal", site(arg)?.host), ""),
            "edit" => entry(id, ico::CODE, format!("{} · {}", site(arg)?.host, self.editors.first()?.0), t("Editörde aç", "Open in editor")),
            "git" => entry(id, ico::UPLOAD, format!("{} · Git", site(arg)?.host), t("GitHub'a gönder, kaydet, al", "Send to GitHub, commit, pull")),
            "lara" => entry(id, ico::CODE, format!("{} · {}", site(arg).filter(|s| laravel::is_laravel(s))?.host, t("Laravel araçları", "Laravel tools")), ""),
            "watch" => entry(id, ico::EYE, format!("{} · {}", site(arg).filter(|s| laravel::is_laravel(s))?.host, t("İzleyici", "Watcher")), t("İstekleri, sorguları ve hataları canlı gör", "See requests, queries and errors live")),
            "up" => entry(id, ico::BOX, format!("{} · {}", site(arg)?.host, t("proje dosyası", "project file")), t("snc.toml: eksikleri kur ve başlat", "snc.toml: install what is missing and start")),
            "xdebug" => entry(id, ico::BUG, format!("{} · Xdebug", site(arg).filter(|s| sunucuk::project::runs_php(s))?.host), t("Adım adım hata ayıkla", "Step debugging")),
            "sitephp" => {
                let (s, v) = arg.split_once('|')?;
                let p = self.app.packages.iter().find(|p| p.kind == "php" && p.name == v)?;
                entry(id, ico::PLUG, format!("{} · PHP {}", site(s)?.host, p.version()), t("Projenin PHP sürümünü değiştir", "Change the project's PHP version"))
            }
            _ => return None,
        })
    }

    /// All commands, for the palette and the menu editor.
    pub fn entries(&self) -> Vec<Entry> {
        let mut ids: Vec<String> = ["start", "stop", "reload", "open", "web", "root", "terminal", "editor", "composer", "db", "mail"].map(String::from).to_vec();
        ids.extend(self.service_ids().iter().map(|i| format!("svc:{i}")));
        ids.extend(self.app.sites.iter().map(|s| format!("site:{}", s.name)));
        let php: Vec<&str> = self.app.packages.iter().filter(|p| p.kind == "php").map(|p| p.name.as_str()).collect();
        if php.len() > 1 { ids.extend(php.iter().map(|p| format!("php:{p}"))); }
        ids.extend(PAGE_IDS.iter().map(|p| format!("page:{}", p.1)));
        for s in &self.app.sites { ids.extend(["folder", "term", "edit", "git", "lara", "watch", "up", "xdebug"].map(|k| format!("{k}:{}", s.name))); }
        if php.len() > 1 { for s in &self.app.sites { ids.extend(php.iter().map(|p| format!("sitephp:{}|{p}", s.name))); } }
        ids.extend(self.app.worker_ids().iter().filter(|w| self.app.spec(w).is_ok()).map(|w| format!("svc:{w}")));
        ids.extend(["backup", "laragon", "report", "palette", "panel", "quit"].map(String::from));
        ids.iter().filter_map(|i| self.entry(i)).collect()
    }

    pub fn find(&self, q: &str, max: usize) -> Vec<Entry> {
        let q = fold(q);
        let words: Vec<&str> = q.split_whitespace().collect();
        if words.is_empty() { return vec![]; }
        let mut out = vec![];
        if let Some(p) = asked_port(&q) { out.push(self.port_entry(p, "")); }
        else if words[0] == "port" {
            for id in self.service_ids() {
                let Ok(s) = self.app.spec(&id) else { continue };
                out.extend(s.ports.iter().map(|&p| self.port_entry(p, &s.title)).filter(|e| words[1..].iter().all(|w| fold(&e.title).contains(w))));
            }
        }
        let mut hits: Vec<(u32, Entry)> = self.entries().into_iter().filter_map(|e| score(&e, &words).map(|s| (s, e))).collect();
        hits.sort_by_key(|h| h.0);
        out.extend(hits.into_iter().map(|h| h.1));
        out.truncate(max);
        out
    }

    fn port_entry(&self, port: u16, title: &str) -> Entry {
        let owner = win::port_owner(port).map(|pid| format!("{} (PID {pid})", win::process_name(pid)));
        let who = owner.unwrap_or_else(|| t("boş", "free").into());
        entry(format!("port:{port}"), ico::PLUG, format!("Port {port}: {who}"), if title.is_empty() { t("Enter ile kopyala", "Enter copies it").to_string() } else { title.to_string() })
    }

    /// Ids come from menus, the settings file and other instances, so anything unknown is ignored.
    pub fn run(&mut self, id: &str) {
        match id {
            "open" => return self.show(),
            // Whoever switched the panel off still gets somewhere from an old shortcut.
            "panel" => return if self.app.config.menus.panel_on { self.open_popup(super::popup::Kind::Panel, None) } else { self.show() },
            "note" => { let target = std::mem::take(&mut self.set.note); if target != "note" { self.run(&target); } return; }
            "palette" => return self.open_popup(super::popup::Kind::Palette, None),
            "start" => return self.start_all(),
            "stop" => return self.stop_all(),
            "reload" => return self.reload(),
            "web" => { let u = self.local_home(); return self.open_live(u); }
            "root" => return win::shell_open(self.app.config.www(&self.app.paths)),
            "terminal" => { let r = env::open_terminal(&self.app, &self.app.config.www(&self.app.paths), ""); self.check(r); return; }
            "editor" => { if let Some(e) = self.editors.first().cloned() { let r = env::open_editor(&e.1, &self.app.config.www(&self.app.paths)); self.check(r); } return; }
            "composer" => { let r = env::open_terminal(&self.app, &self.app.config.www(&self.app.paths), "composer"); self.check(r); return; }
            "backup" => { self.open_page(Page::Backup); self.start_backup(None, false); return self.show(); }
            "laragon" => { self.open_laragon(None); return self.show(); }
            "report" => { self.open_report(None); return self.show(); }
            "db" => return self.open_db_tool(),
            "mail" => {
                if self.app.active("mailpit").is_none() { self.error = Some(t("Mailpit kurulu değil. Paketler sayfasından ekleyin.", "Mailpit is not installed. Add it from Packages.").into()); return; }
                let url = format!("http://127.0.0.1:{}/", self.app.config.ports.mail_ui);
                if self.status.pids.contains_key("mailpit") { win::shell_open(url); } else if self.busy.is_none() { self.open_after = Some(url); self.service("mailpit".into(), true); }
                return;
            }
            "quit" => return self.quit(),
            // From the installer, `snc self-update` and the notification about a new version.
            "leave" => return self.leave_asked(),
            "own-restart" => return self.restart_own(),
            "own-update" => { self.open_own(); return self.show(); }
            _ => {}
        }
        let Some((kind, arg)) = id.split_once(':') else { return };
        let site: Option<Site> = self.app.sites.iter().find(|s| s.name == arg).cloned();
        match (kind, site) {
            ("page", _) => if let Some(p) = PAGE_IDS.iter().find(|p| p.1 == arg) { self.open_page(p.0); self.show(); },
            ("svc", _) => if self.entry(id).is_some() { let up = self.status.pids.contains_key(arg); self.service(arg.into(), !up); },
            ("php", _) => if self.busy.is_none() && self.app.packages.iter().any(|p| p.kind == "php" && p.name == arg) {
                let mut c = self.app.config.clone();
                c.versions.insert("php".into(), arg.into());
                self.apply_config(c);
            },
            ("sitephp", _) => if self.busy.is_none() && self.entry(id).is_some() && let Some((s, v)) = arg.split_once('|') {
                self.app.config.sites.entry(s.into()).or_default().php = Some(v.into());
                self.save();
                if self.status.pids.contains_key(&self.app.config.web_server) { self.reload(); }
            },
            ("port", _) => if let Some(p) = asked_port(arg) { let text = self.port_entry(p, "").title; self.ctx.copy_text(text); },
            ("site", Some(s)) => { let u = s.url(&self.app.config); self.open_live(u); }
            ("folder", Some(s)) => win::shell_open(&s.dir),
            ("term", Some(s)) => { let r = env::open_terminal(&self.app, &s.dir, ""); self.check(r); }
            ("edit", Some(s)) => if let Some(e) = self.editors.first().cloned() { let r = env::open_editor(&e.1, &s.dir); self.check(r); },
            ("up", Some(s)) => { self.show(); self.open_project_file(&s.name); }
            ("xdebug", Some(s)) => { self.show(); self.open_xdebug(&s.name); }
            ("git", Some(s)) => { self.open_git(&s.name); self.show(); }
            ("lara", Some(s)) => { self.lara.select(&s.name); self.open_page(Page::Laravel); self.show(); }
            ("watch", Some(s)) => { self.watcher.select(&s.name); self.open_page(Page::Watch); self.show(); }
            _ => {}
        }
    }

    /// Opens a local address, starting the services first when the web server is off.
    fn open_live(&mut self, url: String) {
        if self.app.pid(&self.app.config.web_server).is_some() { win::shell_open(url); }
        else if self.busy.is_none() { self.open_after = Some(url); self.start_all(); }
    }

    /// The database count belongs to whichever database runs.
    pub fn sql_up(&self) -> bool { db::SQL_KINDS.iter().any(|k| self.status.pids.contains_key(*k)) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_ignores_case_and_turkish_marks_and_ranks_starts_first() {
        assert_eq!(fold("İŞÇİ Kuyruğu ILIK"), "isci kuyrugu ilik");
        let e = |t: &str| entry("x", "", t, "Siteyi aç");
        let s = |t: &str, q: &str| score(&e(t), &fold(q).split_whitespace().collect::<Vec<_>>());
        assert!(s("Redis", "red") < s("Başlat: Redis", "red"));
        assert!(s("Başlat: Redis", "redis baslat").is_some());
        assert!(s("blog.test", "ac").is_some() && s("blog.test", "redis").is_none());
    }

    #[test]
    fn port_questions() {
        for q in ["3306", ":3306", "port 3306", "port:3306"] { assert_eq!(asked_port(q), Some(3306), "{q}"); }
        for q in ["port", "0", "99999", "blog", "php 8"] { assert_eq!(asked_port(q), None, "{q}"); }
    }
}
