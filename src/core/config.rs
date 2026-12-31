use crate::paths::{Paths, write_if_changed};
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, path::PathBuf};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Config {
    pub language: String,
    pub theme: String,
    /// Size of the whole interface in percent.
    pub zoom: u16,
    /// "apache" or "nginx"
    pub web_server: String,
    /// "mysql", "mariadb", "postgresql" or "mongodb"; the ones started with "Start all"
    pub enabled: Vec<String>,
    /// Hostname template; `{name}` is the project folder.
    pub hostname: String,
    pub document_root: Option<PathBuf>,
    pub auto_vhosts: bool,
    pub manage_hosts: bool,
    pub ssl: bool,
    /// Off: servers listen on 127.0.0.1/::1 only. On: other devices on the network can connect.
    pub lan_access: bool,
    pub start_services_on_launch: bool,
    pub start_minimized: bool,
    /// Ask the projects' sites for new versions when Sunucuk starts and twice a day.
    pub check_updates: bool,
    pub stop_on_exit: bool,
    pub minimize_to_tray: bool,
    /// Global shortcut of the command palette, e.g. "ctrl+alt+space"; empty turns it off.
    pub hotkey: String,
    /// The dashboard no longer offers to move projects over from Laragon.
    pub laragon_hidden: bool,
    pub menus: Menus,
    pub notify: Notify,
    /// Milliseconds from which the watcher calls a query slow.
    pub slow_query: u16,
    /// Program the Database page opens; empty takes the first one installed.
    pub db_tool: String,
    pub ports: Ports,
    pub php_workers: u16,
    pub db_password: String,
    /// Extra `bin`-style folders scanned read-only, e.g. an existing Laragon's `bin`.
    pub external_bins: Vec<PathBuf>,
    /// Selected version (package folder name) per kind.
    pub versions: BTreeMap<String, String>,
    pub php_extensions: Vec<String>,
    pub sites: BTreeMap<String, SiteConfig>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct SiteConfig {
    pub php: Option<String>,
    pub root: Option<String>,
    pub proxy: Option<String>,
    pub aliases: Vec<String>,
    pub disabled: bool,
    /// Own choice for HTTPS; otherwise the general setting counts.
    pub ssl: Option<bool>,
    /// Laravel helpers started with "Start all": queue, schedule, vite, reverb.
    pub workers: Vec<String>,
}

/// Which events show a Windows notification.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Notify {
    pub updates: bool,
    /// A service stopped on its own.
    pub crash: bool,
}

impl Default for Notify {
    fn default() -> Self { Self { updates: true, crash: true } }
}

/// Command ids in the order the user wants them. "-" is a line; "@services", "@projects" and "@php" are lists that fill themselves.
/// A "!" in front keeps the entry's place but does not show it.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Menus {
    /// Right-click on the tray icon.
    pub tray: Vec<String>,
    /// Right-click on the taskbar button.
    pub taskbar: Vec<String>,
    /// Buttons of the panel that opens with a left click on the tray icon.
    pub panel: Vec<String>,
    /// The icon next to the clock.
    pub icon: bool,
    pub panel_on: bool,
    /// Running services and active projects at the top of the right-click menu.
    pub summary: bool,
    /// What a left click on the icon does: "panel", "window" or "menu".
    pub click: String,
    /// "grid" or "list". Missing in files from before the panel's start and stop buttons could be moved.
    #[serde(default)]
    pub layout: String,
    /// "small", "medium" or "large"
    pub size: String,
    /// Lists below the panel's buttons.
    pub services: bool,
    pub projects: bool,
}

/// Quick panel widths in points.
pub const PANEL_SIZES: [(&str, u16); 3] = [("small", 340), ("medium", 420), ("large", 500)];

impl Menus {
    pub fn shown(list: &[String]) -> impl Iterator<Item = &str> { list.iter().map(String::as_str).filter(|i| !i.starts_with('!')) }

    pub fn width(&self) -> u16 { PANEL_SIZES.iter().find(|s| s.0 == self.size).map_or(420, |s| s.1) }

    /// Left click with the panel switched off taken into account.
    pub fn left_click(&self) -> &'static str {
        match self.click.as_str() { "menu" => "menu", "window" => "window", _ if self.panel_on => "panel", _ => "window" }
    }

    /// "Start all" and "Stop all" used to be fixed parts of the panel; older files do not list them.
    fn upgrade(&mut self) {
        if !self.layout.is_empty() { return; }
        self.layout = "grid".into();
        for id in ["stop", "start"] { if !self.panel.iter().any(|p| p == id) { self.panel.insert(0, id.into()); } }
    }
}

impl Default for Menus {
    fn default() -> Self {
        let v = |s: &str| s.split(' ').map(String::from).collect();
        Self {
            tray: v("start stop reload - @projects page:logs root - page:settings - quit"),
            taskbar: v("@projects palette start stop - web terminal"),
            panel: v("start web terminal editor composer page:laravel db"),
            icon: true, panel_on: true, summary: false, click: "panel".into(), layout: "grid".into(), size: "medium".into(), services: true, projects: true,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Ports {
    pub http: u16,
    pub https: u16,
    pub mysql: u16,
    pub postgresql: u16,
    pub mongodb: u16,
    pub redis: u16,
    pub memcached: u16,
    pub mail_smtp: u16,
    pub mail_ui: u16,
    pub meilisearch: u16,
    /// SeaweedFS also takes the three after it, and the same four 10000 higher.
    pub s3: u16,
    pub php_base: u16,
}

impl Default for Ports {
    fn default() -> Self {
        Self {
            http: 80, https: 443, mysql: 3306, postgresql: 5432, mongodb: 27017, redis: 6379, memcached: 11211,
            mail_smtp: 1025, mail_ui: 8025, meilisearch: 7700, s3: 8333, php_base: 9100,
        }
    }
}

impl Default for Config {
    fn default() -> Self {
        Self {
            language: "auto".into(),
            theme: "dark".into(),
            zoom: 100,
            web_server: "apache".into(),
            enabled: vec!["mysql".into(), "mailpit".into()],
            hostname: "{name}.test".into(),
            document_root: None,
            auto_vhosts: true,
            manage_hosts: true,
            ssl: false,
            lan_access: false,
            start_services_on_launch: false,
            start_minimized: false,
            check_updates: true,
            stop_on_exit: true,
            minimize_to_tray: true,
            hotkey: "ctrl+alt+space".into(),
            laragon_hidden: false,
            menus: Menus::default(),
            notify: Notify::default(),
            slow_query: 100,
            db_tool: String::new(),
            ports: Ports::default(),
            php_workers: 4,
            db_password: String::new(),
            external_bins: vec![],
            versions: BTreeMap::new(),
            php_extensions: crate::php::DEFAULT_EXTENSIONS.iter().map(|s| s.to_string()).collect(),
            sites: BTreeMap::new(),
        }
    }
}

impl Config {
    pub fn load(paths: &Paths) -> Result<Self> {
        let p = paths.config();
        match std::fs::read_to_string(&p) {
            Ok(s) => Self::parse(&s).with_context(|| format!("{} is not valid", p.display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e).with_context(|| format!("cannot read {}", p.display())),
        }
    }

    fn parse(s: &str) -> Result<Self, toml::de::Error> {
        let mut c: Self = toml::from_str(s)?;
        c.menus.upgrade();
        Ok(c)
    }

    pub fn save(&self, paths: &Paths) -> Result<()> {
        write_if_changed(&paths.config(), &toml::to_string_pretty(self)?)?;
        Ok(())
    }

    pub fn www(&self, paths: &Paths) -> PathBuf {
        self.document_root.clone().unwrap_or_else(|| paths.www())
    }

    /// What the settings page edits from here, everything other pages look after from `now`.
    pub fn over(&self, now: &Self) -> Self {
        let n = now.clone();
        Self { laragon_hidden: n.laragon_hidden, slow_query: n.slow_query, web_server: n.web_server, enabled: n.enabled, db_password: n.db_password, external_bins: n.external_bins, versions: n.versions, php_extensions: n.php_extensions, sites: n.sites, ..self.clone() }
    }

    /// Same servers, only the interface differs: nothing has to restart.
    pub fn same_servers(&self, other: &Self) -> bool {
        let plain = |c: &Self| Self {
            language: String::new(), theme: String::new(), zoom: 0, slow_query: 0, db_tool: String::new(), laragon_hidden: false, hotkey: String::new(), menus: Menus::default(), notify: Notify::default(),
            start_services_on_launch: false, start_minimized: false, check_updates: false, stop_on_exit: false, minimize_to_tray: false, ..c.clone()
        };
        plain(self) == plain(other)
    }

    pub fn is_enabled(&self, kind: &str) -> bool {
        self.enabled.iter().any(|k| k == kind)
    }

    pub fn set_enabled(&mut self, kind: &str, on: bool) {
        self.enabled.retain(|k| k != kind);
        if on {
            self.enabled.push(kind.into());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_survives_a_round_trip_and_partial_files() {
        let mut c = Config::default();
        c.sites.insert("shop".into(), SiteConfig { php: Some("php-8.3".into()), ..Default::default() });
        let back: Config = toml::from_str(&toml::to_string_pretty(&c).unwrap()).unwrap();
        assert_eq!(c, back);
        let partial: Config = toml::from_str("[ports]\nhttp = 8080\n").unwrap();
        assert_eq!((partial.ports.http, partial.ports.https), (8080, 443));
    }

    /// What Sunucuk wrote before the panel could be arranged.
    #[test]
    fn an_old_file_loads_and_keeps_its_buttons() {
        let old = r#"
            language = "tr"
            hotkey = ""
            minimize_to_tray = false
            [menus]
            tray = ["open", "-", "quit"]
            taskbar = []
            panel = ["web", "db"]
            [ports]
            http = 8080
            [sites.shop]
            php = "php-8.3"
        "#;
        let c = Config::parse(old).unwrap();
        assert_eq!(c.menus.panel, ["start", "stop", "web", "db"]);
        assert_eq!(c.menus.tray, ["open", "-", "quit"]);
        assert!(c.menus.icon && c.menus.panel_on && c.menus.services && c.notify.crash && !c.minimize_to_tray);
        assert_eq!((c.menus.layout.as_str(), c.menus.width(), c.zoom, c.ports.http), ("grid", 420, 100, 8080));
        // Written again it is a new file: a button removed now stays away.
        let mut n = c.clone();
        n.menus.panel.remove(0);
        assert_eq!(Config::parse(&toml::to_string_pretty(&n).unwrap()).unwrap(), n);
        assert_eq!(Config::parse("").unwrap(), Config::default());
    }

    #[test]
    fn hidden_entries_and_left_click() {
        let mut m = Menus { tray: vec!["start".into(), "!stop".into(), "-".into()], ..Default::default() };
        assert_eq!(Menus::shown(&m.tray).collect::<Vec<_>>(), ["start", "-"]);
        assert_eq!(m.left_click(), "panel");
        m.panel_on = false;
        assert_eq!(m.left_click(), "window");
        m.click = "menu".into();
        assert_eq!(m.left_click(), "menu");
    }

    #[test]
    fn defaults_leave_other_pages_alone() {
        let mut now = Config { db_password: "x".into(), web_server: "nginx".into(), theme: "light".into(), laragon_hidden: true, ..Default::default() };
        now.sites.insert("shop".into(), SiteConfig::default());
        now.versions.insert("php".into(), "php-8.3".into());
        let c = Config::default().over(&now);
        assert_eq!((c.theme.as_str(), &c.sites, &c.versions, c.db_password.as_str(), c.web_server.as_str()), ("dark", &now.sites, &now.versions, "x", "nginx"));
        assert!(c.laragon_hidden && c.same_servers(&now) && Config::default().same_servers(&Config { laragon_hidden: true, ..Default::default() }));
    }
}
