mod backup;
mod commands;
mod dash;
mod database;
mod git;
mod home;
mod kit;
mod laragon;
mod lara_side;
mod laravel;
mod logs;
mod menus;
mod pages;
mod php;
mod popup;
mod project;
mod report;
mod selfupdate;
mod settings;
pub mod setup;
#[cfg(debug_assertions)]
mod shots;
mod site_windows;
mod sites;
mod store;
mod theme;
mod tray;
mod updates;
mod watch;

use eframe::egui;
use std::{collections::HashMap, sync::{Arc, Mutex, atomic::{AtomicBool, Ordering}, mpsc::{Receiver, Sender, channel}}, time::{Duration, Instant}};
use sunucuk::{app::App, catalog::{self, Release}, cron, db, download::{self, Progress}, env, i18n::t, quickapp, services, shell::{self, Hotkey, Jump}, sites::Site, tunnel::Tunnel, win};

pub const TITLE: &str = "Sunucuk";
pub use selfupdate::{BIRTH, Birth};

#[derive(Clone, Copy, PartialEq, Debug)]
enum Page { Dash, Home, Sites, Laravel, Watch, Packages, Php, Database, Logs, Backup, Settings }

enum Msg {
    Log(String),
    /// A job ended; the flag says whether it held the engine.
    Done { engine: bool, error: Option<String>, ok: Option<String> },
    Status(Status),
    SitesChanged,
    Catalog(&'static str, Result<Vec<Release>, String>),
    Dbs(Result<Vec<String>, String>),
    Password(String),
    Tunnel(Result<Tunnel, String>),
    Trusted(bool),
    Versions(String, Result<Vec<quickapp::Version>, String>),
    Plan(u32, Result<Box<sunucuk::import::Plan>, String>),
    Checks(String, Vec<sunucuk::laravel::Check>),
    Line(String),
    Ran(Result<(), String>),
    /// Settings a background fix changed on disk.
    Config(Box<sunucuk::config::Config>),
    /// A command id from a menu, a popup or another instance.
    Run(String),
    TrayLeft(i32, i32),
    TrayRight,
    /// Kind → versions its project offers.
    Updates(std::collections::BTreeMap<String, Vec<String>>),
    /// Installed updates and their package names.
    Updated(Vec<(sunucuk::updates::Update, String)>),
    TrayDouble,
    /// What to do with the result of `Ui::later`.
    Then(Box<dyn FnOnce(&mut Ui) + Send>),
}

#[derive(Default, Clone)]
struct Status { pids: HashMap<String, u32>, conflicts: Vec<(String, u16, String)>, hosts_ok: bool,
    /// Laravel sites whose PHP does not suit them: site name, what is wrong, installed package that would do.
    php: Vec<(String, String, Option<String>)>,
    /// Programs that cannot start because Microsoft's runtime is missing.
    runtime: Option<String>,
    /// Laravel version of each project.
    laravel: HashMap<String, String>,
    /// Processor and memory of each running service with everything it started.
    usage: HashMap<String, win::Usage>,
    /// The whole computer.
    machine: win::Machine }

struct Toast { text: String, error: bool, until: Instant }

struct Ui {
    app: App,
    /// What background threads see; replaced whenever `app` changes.
    shared: Arc<Mutex<App>>,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    ctx: egui::Context,
    tray: Option<tray_icon::TrayIcon>,
    /// The palette's shortcut, or why it could not be registered.
    hotkey: Result<Option<Hotkey>, String>,
    popup: Option<popup::Popup>,
    popup_closed: Instant,
    /// Commands last run from the palette.
    recent: Vec<String>,
    /// The main window is closed to the tray.
    hidden: bool,
    first_frame: bool,
    /// The last engine job failed.
    trouble: bool,
    /// Services that stopped on their own and are not back yet.
    crashed: std::collections::BTreeSet<String>,
    last_job: Instant,
    /// When the settings file was last read or written here.
    config_time: Option<std::time::SystemTime>,
    updates: Vec<sunucuk::updates::Update>,
    updates_store: sunucuk::updates::Store,
    /// The user asked for an update check and it is running.
    checking: bool,
    /// Address to open once the running start job is done.
    open_after: Option<String>,
    shell_state: Option<(tray::Health, String)>,
    badge_tries: u8,
    jump: Option<(Vec<(String, String)>, Vec<Jump>)>,
    jump_job: Option<std::thread::JoinHandle<anyhow::Result<()>>>,
    page: Page,
    status: Status,
    busy: Option<String>,
    log: Vec<String>,
    toasts: Vec<Toast>,
    error: Option<String>,
    catalog: HashMap<&'static str, Option<Result<Vec<Release>, String>>>,
    download: Option<(String, Arc<Progress>)>,
    tunnel: Option<Tunnel>,
    tunnel_busy: bool,
    trusted: Option<bool>,
    quitting: bool,
    may_close: Arc<AtomicBool>,
    form: pages::Form,
    lara: laravel::State,
    dash: dash::State,
    /// State of the pages, each kept by its own file.
    home: home::State,
    php: php::State,
    database: database::State,
    logs: logs::State,
    set: settings::State,
    store: store::State,
    sites: sites::State,
    project: project::State,
    git: git::State,
    move_in: laragon::State,
    backup: backup::State,
    report: report::State,
    watcher: watch::State,
    own: selfupdate::State,
    /// Usage of each service in the last hour, one point every ten seconds.
    history: HashMap<String, std::collections::VecDeque<(Instant, win::Usage)>>,
    dbs_asked: bool,
    editors: Vec<(&'static str, std::path::PathBuf)>,
    logo: Option<egui::TextureHandle>,
    /// The full logo for the title bar: on dark, on light.
    title: [Option<egui::TextureHandle>; 2],
    #[cfg(debug_assertions)]
    shots: Option<shots::Shots>,
    #[cfg(debug_assertions)]
    clicks: Option<shots::Clicks>,
}

pub fn run(app: App, minimized: bool, command: Option<String>) -> anyhow::Result<()> {
    // Without a tray icon there would be no way back to the window.
    let hidden = (minimized || app.config.start_minimized) && app.config.menus.icon;
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_title(TITLE).with_inner_size([1400.0, 880.0]).with_min_inner_size([900.0, 600.0]).with_decorations(false).with_visible(!hidden)
            .with_icon(egui::IconData { rgba: crate::brand::ICON.2.to_vec(), width: crate::brand::ICON.0, height: crate::brand::ICON.1 }),
        ..Default::default()
    };
    #[cfg(debug_assertions)]
    let options = if std::env::var_os("SUNUCUK_OFFSCREEN").is_some() { eframe::NativeOptions { viewport: options.viewport.clone().with_position([-6000.0, 0.0]).with_active(false).with_taskbar(false), ..options } } else { options };
    eframe::run_native(TITLE, options, Box::new(move |cc| Ok(Box::new(Ui::new(app, cc, hidden, command)))))
        .map_err(|e| anyhow::anyhow!("{e}"))
}

fn config_time(app: &App) -> Option<std::time::SystemTime> { std::fs::metadata(app.paths.config()).and_then(|m| m.modified()).ok() }

impl Ui {
    fn new(app: App, cc: &eframe::CreationContext<'_>, hidden: bool, command: Option<String>) -> Self {
        theme::install(&cc.egui_ctx);
        sunucuk::import::sweep(&app.paths);
        std::thread::spawn({ let paths = app.paths.clone(); move || { sunucuk::laragon::sweep(&paths); sunucuk::backup::sweep(&paths) } });
        let (tx, rx) = channel();
        let shared = Arc::new(Mutex::new(app.clone()));
        let tray = tray::create(tx.clone(), cc.egui_ctx.clone());
        // Without a tray icon a hidden window could never be reached.
        let hidden = hidden && tray.is_some();
        let (ltx, lctx) = (tx.clone(), cc.egui_ctx.clone());
        shell::listen(&app.paths.root, move |c| { let _ = ltx.send(Msg::Run(c)); lctx.request_repaint_of(egui::ViewportId::ROOT); });
        if let Some(c) = command { let _ = tx.send(Msg::Run(c)); }
        let logo = theme::picture(&cc.egui_ctx, "logo", crate::brand::MASCOT);
        let mut ui = Self {
            form: pages::Form::new(&app), backup: Default::default(), report: report::State::new(&app), watcher: Default::default(), own: Default::default(), lara: Default::default(), dash: Default::default(), home: Default::default(), php: Default::default(), database: Default::default(), logs: Default::default(), set: Default::default(), store: Default::default(), sites: Default::default(), project: Default::default(), git: Default::default(), move_in: Default::default(), history: Default::default(), dbs_asked: false, editors: env::editors(), shared, tx, rx, ctx: cc.egui_ctx.clone(), page: Page::Dash, status: Status { hosts_ok: true, ..Default::default() }, busy: None,
            log: vec![], toasts: vec![], error: None, catalog: HashMap::new(), download: None, tunnel: None, tunnel_busy: false, trusted: None, quitting: false,
            may_close: Arc::new(AtomicBool::new(false)), app, tray, logo: Some(logo), title: [None, None],
            hotkey: Ok(None), popup: None, popup_closed: Instant::now(), recent: vec![], hidden, first_frame: true, trouble: false, crashed: Default::default(), last_job: Instant::now(), config_time: None, open_after: None,
            updates: vec![], updates_store: Default::default(), checking: false,
            shell_state: None, badge_tries: 0, jump: None, jump_job: None,
            #[cfg(debug_assertions)]
            shots: shots::Shots::from_env(),
            #[cfg(debug_assertions)]
            clicks: shots::Clicks::from_env(),
        };
        ui.apply_theme();
        ui.watch();
        if ui.app.config.start_services_on_launch { ui.start_all(); }
        // After a crash while watching; "Start all" does it by itself.
        else if sunucuk::watch::leftover(&ui.app.paths) { ui.job(Some(t("Temizleniyor…", "Cleaning up…")), None, |a, _| sunucuk::watch::sweep(&a)); }
        ui.set_hotkey();
        ui.updates_store = sunucuk::updates::Store::load(&ui.app.paths);
        ui.refresh_updates();
        ui.watch_updates();
        ui.start_own();
        if let Some(tray) = &ui.tray {
            let (tx, ctx) = (ui.tx.clone(), ui.ctx.clone());
            shell::on_notification_click(tray.window_handle(), Box::new(move || { let _ = tx.send(Msg::Run("note".into())); ctx.request_repaint_of(egui::ViewportId::ROOT); }));
        }
        ui
    }

    fn apply_theme(&self) {
        self.ctx.set_theme(match self.app.config.theme.as_str() {
            "light" => egui::ThemePreference::Light,
            "system" => egui::ThemePreference::System,
            _ => egui::ThemePreference::Dark,
        });
        self.apply_look();
    }

    /// Registers the palette's shortcut from the settings, giving back the previous one first.
    fn set_hotkey(&mut self) {
        self.hotkey = Ok(None);
        let keys = self.app.config.hotkey.clone();
        if keys.is_empty() { return; }
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        self.hotkey = Hotkey::register(&keys, move || { let _ = tx.send(Msg::Run("palette".into())); ctx.request_repaint_of(egui::ViewportId::ROOT); })
            .map(Some).map_err(|e| format!("{}: {e:#}", shell::hotkey_label(&keys)));
    }

    /// Polls service state and site folders, and runs the crontab.
    fn watch(&self) {
        let (shared, tx, ctx) = (self.shared.clone(), self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let mut stable: Option<Vec<Site>> = None;
            let mut last: Vec<Site> = vec![];
            let mut minute = None;
            let mut meter = win::Meter::default();
            let mut versions = sunucuk::laravel::Versions::default();
            loop {
                let mut app = shared.lock().unwrap().clone();
                app.refresh();
                let pids: HashMap<_, _> = app.known().into_iter()
                    .filter_map(|id| app.pid(&id).map(|p| (id, p))).collect();
                let php = versions.php_problems(&app);
                let s = Status { conflicts: app.conflicts(), hosts_ok: app.hosts_ok(), php, runtime: sunucuk::vcrt::problem(&app), laravel: versions.known(&app), usage: meter.read(&pids), machine: meter.machine(), pids };
                if tx.send(Msg::Status(s)).is_err() { return; }
                // Act once a change has settled for two rounds, not in the middle of a copy.
                if app.sites == last && stable.as_ref() != Some(&last) {
                    if stable.is_some() { let _ = tx.send(Msg::SitesChanged); }
                    stable = Some(last.clone());
                }
                last = app.sites.clone();
                if let Ok(now) = time::OffsetDateTime::now_local() && minute != Some(now.minute()) {
                    minute = Some(now.minute());
                    for j in cron::load(&app.paths.crontab()).into_iter().filter(|j| j.due(now)) {
                        let (tx, app) = (tx.clone(), app.clone());
                        std::thread::spawn(move || {
                            let _ = tx.send(Msg::Log(format!("cron> {}", j.command)));
                            let mut c = env::shell(&app, &j.command);
                            c.current_dir(&app.paths.root);
                            let out = tx.clone();
                            if let Err(e) = quickapp::stream(c, &move |l| { let _ = out.send(Msg::Log(l)); }) { let _ = tx.send(Msg::Log(format!("cron: {e:#}"))); }
                        });
                    }
                }
                ctx.request_repaint_of(egui::ViewportId::ROOT);
                std::thread::sleep(Duration::from_millis(1500));
            }
        });
    }

    /// Call after any change to `app.config`.
    fn save(&mut self) {
        if let Err(e) = self.app.config.save(&self.app.paths) { self.error = Some(format!("{e:#}")); }
        self.config_time = config_time(&self.app);
        self.publish();
    }

    /// Takes over settings that `snc`, an editor or a finished job wrote, so the next save here does not undo them.
    fn sync_config(&mut self) {
        let now = config_time(&self.app);
        if self.busy.is_some() || now.is_none() || now == self.config_time { return; }
        self.config_time = now;
        // Half-written or broken files are left alone; the next change is looked at again.
        let Ok(new) = sunucuk::config::Config::load(&self.app.paths) else { return };
        if new == self.app.config { return; }
        let old = std::mem::replace(&mut self.app.config, new);
        if self.form.settings == old { self.form.settings = self.app.config.clone(); }
        sunucuk::i18n::set_language(&self.app.config.language);
        self.apply_theme();
        if old.hotkey != self.app.config.hotkey { self.set_hotkey(); }
        self.publish();
        if !self.status.pids.is_empty() && !old.same_servers(&self.app.config) { self.reload(); }
    }

    fn publish(&mut self) {
        self.app.refresh();
        self.refresh_updates();
        *self.shared.lock().unwrap() = self.app.clone();
    }

    /// Runs work off the UI thread. Engine jobs (start/stop/reload) never overlap.
    fn job(&mut self, engine: Option<&str>, ok: Option<&str>, work: impl FnOnce(App, &dyn Fn(String)) -> anyhow::Result<()> + Send + 'static) {
        if let Some(label) = engine {
            if self.busy.is_some() { return; }
            self.busy = Some(label.into());
        }
        let (tx, ctx, app, engine, ok) = (self.tx.clone(), self.ctx.clone(), self.app.clone(), engine.is_some(), ok.map(String::from));
        std::thread::spawn(move || {
            let (ltx, lctx) = (tx.clone(), ctx.clone());
            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| work(app, &move |l| { let _ = ltx.send(Msg::Log(l)); lctx.request_repaint_of(egui::ViewportId::ROOT); })));
            let error = match r { Ok(Ok(())) => None, Ok(Err(e)) => Some(download::say(&e)), Err(_) => Some(t("Beklenmeyen hata", "Unexpected error").into()) };
            let _ = tx.send(Msg::Done { engine, ok: ok.filter(|_| error.is_none()), error });
            ctx.request_repaint_of(egui::ViewportId::ROOT);
        });
    }

    fn start_all(&mut self) {
        if self.app.packages.is_empty() { self.error = Some(t("Henüz kurulu paket yok. Genel bakış sayfasından başlangıç paketini kurun ya da var olan bir bin klasörünü bağlayın.", "No packages are installed yet. Install the starter bundle or link an existing bin folder on the Dashboard.").into()); return; }
        self.job(Some(t("Başlatılıyor…", "Starting…")), None, |mut a, log| a.start_all(log));
    }
    fn stop_all(&mut self) { self.job(Some(t("Durduruluyor…", "Stopping…")), None, |a, log| { a.stop_all(log); Ok(()) }); }
    fn reload(&mut self) { self.job(Some(t("Yenileniyor…", "Reloading…")), None, |mut a, log| a.reload(log)); }
    fn apply_hosts(&mut self) {
        self.job(Some(t("hosts güncelleniyor…", "Updating hosts…")), Some(t("hosts dosyası güncellendi", "Hosts file updated")), |a, _| a.apply_hosts());
    }
    fn service(&mut self, id: String, on: bool) {
        let label = if on { t("Başlatılıyor…", "Starting…") } else { t("Durduruluyor…", "Stopping…") };
        self.job(Some(label), None, move |a, log| if on { a.start(&id)?; log(a.started_line(&id)); Ok(()) } else { a.stop(&id); log(sunucuk::app::stopped_line(&id)); Ok(()) });
    }

    /// Applies new settings; services that were running come back up with them.
    fn apply_config(&mut self, new: sunucuk::config::Config) {
        let old = self.app.clone();
        self.app.config = new;
        sunucuk::i18n::set_language(&self.app.config.language);
        self.apply_theme();
        self.save();
        if old.config.hotkey != self.app.config.hotkey { self.set_hotkey(); }
        // A change made elsewhere, e.g. in the quick panel, must not look like an unsaved one.
        if self.form.settings == old.config { self.form.settings = self.app.config.clone(); }
        if !self.status.pids.is_empty() && !old.config.same_servers(&self.app.config) {
            self.job(Some(t("Yeniden başlatılıyor…", "Restarting…")), None, move |mut a, log| { old.stop_all(log); a.start_all(log) });
        }
        self.toast(t("Kaydedildi", "Saved"));
    }

    fn fetch_catalog(&mut self, kind: &'static str) {
        self.catalog.insert(kind, None);
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let _ = tx.send(Msg::Catalog(kind, catalog::fetch(kind).map_err(|e| download::say(&e))));
            ctx.request_repaint_of(egui::ViewportId::ROOT);
        });
    }

    fn install(&mut self, list: Vec<Release>) {
        if self.download.is_some() { return; }
        for r in &list { self.app.pin(r.kind); }
        self.save();
        let prog = Arc::new(Progress::default());
        self.download = Some((list.iter().map(|r| r.name.clone()).collect::<Vec<_>>().join(", "), prog.clone()));
        self.job(None, Some(t("Kurulum tamam", "Installed")), move |mut a, log| {
            for r in &list {
                log(format!("↓ {}", r.url));
                download::install(&a.paths, r, &prog)?;
                log(format!("✓ {}", r.name));
                a.installed(r.kind, log)?;
            }
            Ok(())
        });
    }

    /// A working stack in one click for people starting from nothing.
    fn install_starter(&mut self) {
        if self.download.is_some() { return; }
        let prog = Arc::new(Progress::default());
        self.download = Some((t("Başlangıç paketi", "Starter bundle").into(), prog.clone()));
        self.job(None, Some(t("Başlangıç paketi kuruldu", "Starter bundle installed")), move |a, log| {
            let mut errors = vec![];
            for k in ["apache", "php", "mysql", "mailpit", "composer", "adminer"] {
                if prog.cancel.load(Ordering::Relaxed) { break; }
                if a.active(k).is_some() { continue; }
                let r = catalog::fetch(k).and_then(|l| {
                    let r = catalog::starter(k, &l);
                    log(format!("↓ {}", r.url));
                    download::install(&a.paths, r, &prog)
                });
                match r { Ok(_) => log(format!("✓ {k}")), Err(e) if download::offline(&e) => return Err(e), Err(e) => errors.push(format!("{k}: {e:#}")) }
            }
            anyhow::ensure!(errors.is_empty(), "{}", errors.join("\n"));
            Ok(())
        });
    }

    fn share(&mut self, site: Site) {
        self.tunnel = None;
        self.tunnel_busy = true;
        let (app, tx, ctx) = (self.app.clone(), self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let _ = tx.send(Msg::Tunnel(sunucuk::tunnel::open(&app, &site).map_err(|e| format!("{e:#}"))));
            ctx.request_repaint_of(egui::ViewportId::ROOT);
        });
    }

    /// Runs `work` off the UI thread and hands its result to `then` on it.
    fn later<T: Send + 'static>(&self, work: impl FnOnce(App) -> T + Send + 'static, then: impl FnOnce(&mut Ui, T) + Send + 'static) {
        let (tx, ctx, app) = (self.tx.clone(), self.ctx.clone(), self.app.clone());
        std::thread::spawn(move || {
            let r = work(app);
            let _ = tx.send(Msg::Then(Box::new(move |ui| then(ui, r))));
            ctx.request_repaint_of(egui::ViewportId::ROOT);
        });
    }

    fn note_usage(&mut self, s: &Status) {
        let now = Instant::now();
        for (id, u) in &s.usage {
            let h = self.history.entry(id.clone()).or_default();
            if h.back().is_none_or(|l| now - l.0 > Duration::from_secs(10)) { h.push_back((now, *u)); }
            while h.front().is_some_and(|l| now - l.0 > Duration::from_secs(3600)) { h.pop_front(); }
        }
    }

    fn load_dbs(&mut self) {
        let (app, tx, ctx) = (self.app.clone(), self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let _ = tx.send(Msg::Dbs(db::list(&app).map_err(|e| format!("{e:#}"))));
            ctx.request_repaint_of(egui::ViewportId::ROOT);
        });
    }

    fn toast(&mut self, s: impl Into<String>) {
        self.toasts.push(Toast { text: s.into(), error: false, until: Instant::now() + Duration::from_secs(4) });
    }

    fn check<T>(&mut self, r: anyhow::Result<T>) -> Option<T> {
        match r { Ok(v) => Some(v), Err(e) => { self.error = Some(format!("{e:#}")); None } }
    }

    fn quit(&mut self) {
        if self.quitting { return; }
        self.quitting = true;
        if !self.form.creating { self.clear_backup(); }
        self.tunnel = None;
        let (app, close, ctx, busy, moving) = (self.app.clone(), self.may_close.clone(), self.ctx.clone(), self.busy.is_some(), self.stop_laragon());
        let backing = self.stop_backup();
        let watching = self.watcher.live.take();
        std::thread::spawn(move || {
            // Its engine and its copy of the data go with it.
            if let Some(m) = moving { let until = Instant::now() + Duration::from_secs(30); while Arc::strong_count(&m) > 2 && Instant::now() < until { std::thread::sleep(Duration::from_millis(200)); } }
            if let Some(b) = backing { let until = Instant::now() + Duration::from_secs(30); while Arc::strong_count(&b) > 2 && Instant::now() < until { std::thread::sleep(Duration::from_millis(200)); } }
            if app.config.stop_on_exit {
                // A start that is still under way would otherwise outlive us.
                if busy { std::thread::sleep(Duration::from_secs(3)); }
                app.stop_all(&|_| ());
            }
            if let Some(w) = watching { let _ = w.stop(&app); }
            close.store(true, Ordering::SeqCst);
            ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::Close);
        });
    }

    fn show(&mut self) {
        self.hidden = false;
        self.ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::Visible(true));
        shell::focus(TITLE);
        self.badge_tries = 4;
    }

    fn handle(&mut self, m: Msg) {
        match m {
            Msg::Log(l) => {
                let now = time::OffsetDateTime::now_local().unwrap_or_else(|_| time::OffsetDateTime::now_utc());
                self.log.push(format!("{:02}:{:02}:{:02}  {l}", now.hour(), now.minute(), now.second()));
                sunucuk::report::remember(self.log.last().unwrap());
                let extra = self.log.len().saturating_sub(3000);
                self.log.drain(..extra);
            }
            Msg::Done { engine, error, ok } => {
                if engine {
                    self.busy = None;
                    self.trouble = error.is_some();
                    if error.is_none() { self.crashed.clear(); }
                    self.last_job = Instant::now();
                    if let Some(u) = self.open_after.take() && error.is_none() { win::shell_open(u); }
                } else {
                    self.download = None;
                    let asked = self.form.asked.take();
                    if error.as_ref().is_some_and(|e| e.contains(quickapp::refused())) { self.form.refused = asked; }
                    if std::mem::take(&mut self.form.creating) && error.is_none() { self.form.new_open = false; self.form.new_name.clear(); self.clear_backup(); }
                }
                if let Some(e) = error {
                    self.handle(Msg::Log(format!("× {e}")));
                    self.toasts.push(Toast { text: e.lines().next().unwrap_or("").into(), error: true, until: Instant::now() + Duration::from_secs(8) });
                    self.error = Some(e);
                }
                if let Some(o) = ok { self.toast(o); }
                self.sync_config();
                self.publish();
                if matches!(self.page, Page::Database | Page::Dash) && db::current(&self.app).is_ok_and(|p| self.app.pid(p.kind).is_some()) { self.load_dbs(); }
            }
            Msg::Status(s) => {
                self.sync_config();
                // The wait keeps a poll that began before a stop job ended from looking like a crash.
                if self.busy.is_none() && !self.quitting && self.last_job.elapsed() > Duration::from_secs(4) {
                    let lost: Vec<String> = self.status.pids.keys().filter(|i| !s.pids.contains_key(*i) && services::crashed(&self.app.paths, i)).cloned().collect();
                    for id in lost {
                        self.handle(Msg::Log(format!("[{}] × {} {}", id.split(':').next().unwrap_or("").replace("lara", "laravel"), self.service_name(&id), t("kendiliğinden durdu", "stopped on its own"))));
                        if self.app.config.notify.crash { let text = format!("{} {}", self.service_name(&id), t("kendiliğinden durdu", "stopped on its own")); self.tell(TITLE, &text, "page:services"); }
                        self.crashed.insert(id);
                    }
                }
                self.crashed.retain(|i| services::crashed(&self.app.paths, i));
                self.note_usage(&s);
                self.status = s;
                self.refresh_badge();
                self.backup_tick();
                self.own_tick();
            }
            Msg::SitesChanged => {
                self.publish();
                if self.app.config.auto_vhosts && self.status.pids.contains_key(&self.app.config.web_server) { self.reload(); }
            }
            Msg::Catalog(k, r) => { self.catalog.insert(k, Some(r)); }
            Msg::Dbs(r) => self.form.dbs = Some(r),
            Msg::Password(p) => { self.app.config.db_password = p; self.save(); }
            Msg::Tunnel(r) => {
                self.tunnel_busy = false;
                match r { Ok(t) => self.tunnel = Some(t), Err(e) => self.error = Some(e) }
            }
            Msg::Checks(site, c) => { self.lara.checking = false; self.lara.checks = Some((site, c)); }
            Msg::Line(l) => {
                self.lara.out.push(l);
                let extra = self.lara.out.len().saturating_sub(2000);
                self.lara.out.drain(..extra);
            }
            Msg::Ran(r) => self.lara_ran(r),
            Msg::Config(c) => {
                self.app.config = *c;
                self.publish();
                if self.status.pids.contains_key(&self.app.config.web_server) { self.reload(); }
            }
            Msg::Trusted(b) => self.trusted = Some(b),
            Msg::Versions(q, r) => { self.form.versions.insert(q, Some(r)); }
            Msg::Plan(n, r) => self.got_plan(n, r),
            Msg::Then(f) => f(self),
            Msg::Run(id) => self.run(&id),
            Msg::TrayLeft(x, y) => self.tray_left(x, y),
            Msg::Updates(l) => self.got_updates(l),
            Msg::Updated(l) => self.updated(l),
            Msg::TrayRight => { self.popup = None; self.tray_menu(); }
            Msg::TrayDouble => { self.popup = None; self.popup_closed = Instant::now(); self.show(); }
        }
    }
}

impl eframe::App for Ui {
    #[cfg(debug_assertions)]
    fn raw_input_hook(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) { self.clicks(ctx, raw); }

    /// Runs even while the window is hidden, so the tray menu keeps working.
    fn logic(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        let mut news = self.shell_state.is_none();
        while let Ok(m) = self.rx.try_recv() { self.handle(m); news = true; }
        if news { self.refresh_shell(); }
        // An error is shown in the main window, so bring it up if a menu or popup caused one.
        if self.hidden && (self.error.is_some() || !self.in_tray()) { self.show(); }
        if ctx.input(|i| i.viewport().close_requested()) && !self.may_close.load(Ordering::SeqCst) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            if self.app.config.minimize_to_tray && self.in_tray() && !self.quitting {
                self.hidden = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
            } else {
                self.quit();
            }
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        #[cfg(debug_assertions)]
        self.shots(ui.ctx());
        #[cfg(debug_assertions)]
        let from = Instant::now();
        // eframe shows the window with its first frame, even when it was asked to start hidden.
        if self.first_frame { self.own_shown(); }
        if std::mem::take(&mut self.first_frame) && self.hidden { ui.ctx().send_viewport_cmd(egui::ViewportCommand::Visible(false)); }
        if !self.hidden { self.draw(ui); }
        self.popup_window();
        #[cfg(debug_assertions)]
        if self.clicks.is_some() {
            ui.ctx().request_repaint_after(Duration::from_millis(30));
            if from.elapsed().as_millis() > 25 { eprintln!("  slow frame: {:?} {:?}", self.page, from.elapsed()); }
        }
    }
}
