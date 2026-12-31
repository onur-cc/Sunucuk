//! The services page.
use super::{Page, Ui, commands::fold, dash::console_line, kit::{self, Mark, Stat}, theme::*};
use eframe::egui::{self, Color32, RichText, ScrollArea, pos2, vec2};
use std::{path::PathBuf, sync::Arc, time::{Duration, Instant}};
use sunucuk::{app::{OPTIONAL, stopped_line}, env, i18n::t, laravel, packages, svclog::{self, Source, Stamp}, win};

const SIDE: f32 = 318.0;
const ROW: f32 = 37.0;

#[derive(Default)]
pub struct State {
    sel: Option<String>,
    query: String,
    filter: Filter,
    /// The table without what changes from one moment to the next, renewed once a second.
    lines: Option<(Instant, Vec<Line>)>,
    /// Service whose button was pressed last, while that job runs.
    acting: Option<String>,
    log: Log,
    /// Log file to empty once the user agrees.
    ask_clear: Option<(String, PathBuf)>,
    /// Service whose environment is open in a window.
    env: Option<String>,
}

#[derive(Clone, Copy, Default, PartialEq)]
enum Filter { #[default] All, Running, Stopped, Web, Db, Tools, Workers }

impl Filter {
    fn name(self) -> &'static str {
        match self {
            Filter::All => t("Tümü", "All"), Filter::Running => t("Çalışan", "Running"), Filter::Stopped => t("Duran", "Stopped"), Filter::Web => t("Web ve PHP", "Web and PHP"),
            Filter::Db => t("Veritabanları", "Databases"), Filter::Tools => t("Araçlar", "Tools"), Filter::Workers => t("İşçiler", "Workers"),
        }
    }
}

#[derive(Clone)]
struct Line { id: String, name: String, title: String, version: String, ports: Vec<u16>, group: Filter, error: Option<String>, config: Option<PathBuf>, command: String, env: Vec<(String, String)>,
    /// Part of "Start all".
    wanted: bool }

/// The switch of a service: it can be changed, or it is fixed for a reason.
enum Auto { Free(bool), Locked(bool, &'static str) }

#[derive(Default)]
struct Log {
    id: String,
    /// `None`: the service's own file that has something in it, else the activity.
    pick: Option<Pick>,
    many: bool,
    busy: bool,
    at: Option<Instant>,
    files: Vec<Source>,
    /// File on show; `None` is Sunucuk's activity.
    shown: Option<PathBuf>,
    stamp: Option<Stamp>,
    text: String,
    job: Option<(u64, Arc<egui::text::LayoutJob>)>,
}

#[derive(Clone, PartialEq)]
enum Pick { Activity, File(PathBuf) }

fn about_kind(id: &str) -> &'static str {
    match id.split(':').next().unwrap_or("") {
        "php" => t("PHP çalıştırma ortamı", "PHP runtime"),
        "nginx" | "apache" => t("Web sunucusu", "Web server"),
        "mysql" | "mariadb" | "postgresql" | "mongodb" => t("Veritabanı sunucusu", "Database server"),
        "redis" | "memcached" => t("Önbellek sunucusu", "Cache server"),
        "mailpit" => t("E-posta yakalayıcı", "Mail catcher"),
        "meilisearch" => t("Arama motoru", "Search engine"),
        "seaweedfs" => t("Dosya deposu (S3)", "File storage (S3)"),
        "lara" => t("Laravel işçisi", "Laravel worker"),
        _ => t("Procfile programı", "Procfile program"),
    }
}

fn number(v: f64, digits: usize) -> String { let s = format!("{v:.digits$}"); if sunucuk::i18n::is_turkish() { s.replace('.', ",") } else { s } }
fn percent(v: f32) -> String { format!("{}%", number(v as f64, usize::from(v > 0.0 && v < 9.95))) }
fn memory(b: u64) -> String { if b >= 1 << 30 { format!("{} GB", number(b as f64 / 1073741824.0, 1)) } else { format!("{:.0} MB", b as f64 / 1048576.0) } }
fn cut(s: &str, max: usize) -> String { if s.chars().count() <= max { s.into() } else { s.chars().take(max - 1).chain(['…']).collect() } }

/// Name above a box in the side panel, with a button at the right.
fn file_head(ui: &mut egui::Ui, icon: &str, name: &str, right: impl FnOnce(&mut egui::Ui)) {
    ui.horizontal(|ui| {
        ui.set_min_height(28.0);
        let (r, _) = ui.allocate_exact_size(vec2(20.0, 20.0), egui::Sense::hover());
        paint_icon(ui.painter(), r.center(), icon, 14.0, tones(ui).dim);
        ui.label(RichText::new(name).size(13.0).color(tones(ui).dim));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), right);
    });
}

impl Ui {
    pub fn home(&mut self, ui: &mut egui::Ui) {
        if self.busy.is_none() { self.home.acting = None; }
        if self.home.lines.as_ref().is_none_or(|l| l.0.elapsed() > Duration::from_secs(1)) { self.home.lines = Some((Instant::now(), self.service_lines())); }
        let lines = self.home.lines.as_ref().map(|l| l.1.clone()).unwrap_or_default();
        self.home_title(ui);
        let web = &self.app.config.web_server;
        if self.app.active(web).is_none() || self.app.active("php").is_none() { self.welcome(ui); }
        self.notices(ui);

        let sel = lines.iter().find(|l| Some(&l.id) == self.home.sel.as_ref()).or(lines.first()).cloned();
        self.home.sel = sel.as_ref().map(|l| l.id.clone());
        let w = ui.available_width();
        let stacked = w - SIDE - kit::GAP < 640.0;
        let stats = if stacked && w < 700.0 { 2.0 * 84.0 + kit::GAP } else { 84.0 } + kit::GAP;
        let table = 114.0 + ROW * lines.len().max(3) as f32;
        let min = if stacked { stats + table + kit::GAP + 210.0 } else { 600.0 };
        let (main, side) = kit::split(ui, if stacked { w } else { SIDE }, min, 690.0);
        ui.scope_builder(egui::UiBuilder::new().id_salt("homestats").max_rect(main), |ui| self.home_stats(ui, &lines));
        let rest = egui::Rect::from_min_max(main.min + vec2(0.0, stats), main.max);
        let at = rest.top() + table.min(rest.height() - kit::GAP - 170.0);
        panel_at(ui, egui::Rect::from_min_max(rest.min, pos2(rest.right(), at)), "homelist", |ui| self.home_list(ui, &lines));
        panel_at(ui, egui::Rect::from_min_max(pos2(rest.left(), at + kit::GAP), rest.max), "homelog", |ui| self.home_log(ui, sel.as_ref()));
        panel_at(ui, side, "homeside", |ui| match &sel { Some(l) => self.home_side(ui, l), None => { dim(ui, t("Bir servis seçin.", "Pick a service.")); } });
        self.home_windows(&ui.ctx().clone(), &lines);
    }

    /// Every installed server, plus the workers and Procfile programs that are switched on or running.
    fn service_lines(&self) -> Vec<Line> {
        let wanted = self.app.wanted();
        let of = |kind: &str| self.app.packages.iter().filter(|p| p.kind == kind).map(|p| p.name.clone()).collect::<Vec<_>>();
        let mut ids: Vec<(String, Filter)> = of("php").into_iter().map(|n| (format!("php:{n}"), Filter::Web)).collect();
        ids.extend(["nginx", "apache"].iter().filter(|k| self.app.active(k).is_some()).map(|k| (k.to_string(), Filter::Web)));
        ids.extend(OPTIONAL.iter().filter(|k| self.app.active(k).is_some()).map(|k| (k.to_string(), if about_kind(k) == about_kind("mysql") { Filter::Db } else { Filter::Tools })));
        let more: std::collections::BTreeSet<&String> = wanted.iter().chain(self.status.pids.keys()).chain(&self.home.sel).filter(|i| i.starts_with("lara:")).collect();
        ids.extend(more.into_iter().chain(wanted.iter().filter(|i| i.starts_with("proc:"))).map(|i| (i.clone(), Filter::Workers)));
        let minor = |v: &str| v.split('.').take(2).collect::<Vec<_>>().join(".");
        let phps: Vec<String> = self.app.packages.iter().filter(|p| p.kind == "php").map(|p| minor(&p.version())).collect();
        ids.into_iter().map(|(id, group)| {
            let version = match id.strip_prefix("php:") { Some(n) => packages::version_in(n), None => self.app.active(&id).map(|p| p.version()) }.unwrap_or_default();
            let (spec, error) = match self.app.spec(&id) { Ok(s) => (Some(s), None), Err(e) => (None, Some(format!("{e:#}"))) };
            let title = spec.as_ref().map_or_else(|| self.service_name(&id), |s| s.title.clone());
            let name = if id.starts_with("php:") { let m = minor(&version); format!("PHP {}", if phps.iter().filter(|p| **p == m).count() > 1 { &version } else { &m }) }
                else { packages::kind(&id).map_or(title.clone(), |k| k.title.into()) };
            let quote = |s: &str| if s.contains(' ') { format!("\"{s}\"") } else { s.to_string() };
            let command = spec.iter().flat_map(|s| std::iter::once(quote(&s.exe.to_string_lossy())).chain(s.args.iter().map(|a| quote(&a.to_string_lossy()))).chain(s.raw_args.clone())).collect::<Vec<_>>().join(" ");
            let env = spec.iter().flat_map(|s| s.env.iter().map(|(k, v)| (k.clone(), v.to_string_lossy().into_owned()))).collect();
            Line { wanted: wanted.contains(&id), config: self.app.config_file(&id), ports: spec.map(|s| s.ports).unwrap_or_default(), name, title, version, group, error, command, env, id }
        }).collect()
    }

    fn worker_of(&self, id: &str) -> Option<(String, &'static str)> {
        self.app.sites.iter().flat_map(|s| laravel::WORKERS.iter().map(move |w| (s, w))).find(|(s, w)| laravel::worker_id(s, w.id) == id).map(|(s, w)| (s.name.clone(), w.id))
    }

    fn auto(&self, l: &Line) -> Auto {
        let c = &self.app.config;
        if l.id == c.web_server { Auto::Locked(true, t("Web sunucusu her zaman “Tümünü başlat” ile açılır.", "The web server always starts with “Start all”.")) }
        else if l.id == "nginx" || l.id == "apache" { Auto::Free(false) }
        else if l.id.starts_with("php:") {
            if l.wanted { Auto::Locked(true, t("Sitelerinizin kullandığı PHP her zaman “Tümünü başlat” ile açılır.", "PHP that your sites use always starts with “Start all”.")) }
            else { Auto::Locked(false, t("Hiçbir site bu sürümü kullanmıyor. Bir siteye atanınca kendiliğinden açılır.", "No site uses this version. It starts by itself once one does.")) }
        }
        else if l.id.starts_with("proc:") { Auto::Locked(true, t("Procfile'daki her satır “Tümünü başlat” ile açılır.", "Every line of the Procfile starts with “Start all”.")) }
        else if l.id.starts_with("lara:") { Auto::Free(self.worker_of(&l.id).is_some_and(|(s, w)| c.sites.get(&s).is_some_and(|c| c.workers.iter().any(|x| x == w)))) }
        else { Auto::Free(c.is_enabled(&l.id)) }
    }

    fn auto_switch(&mut self, ui: &mut egui::Ui, l: &Line) {
        let web = l.id == "nginx" || l.id == "apache";
        let twin = match l.id.as_str() { "mysql" => "mariadb", "mariadb" => "mysql", _ => "" };
        let name = format!("{}: {}", l.name, t("Otomatik başlat", "Start with all"));
        match self.auto(l) {
            Auto::Locked(on, why) => {
                let mut hit = false;
                ui.scope(|ui| {
                    ui.spacing_mut().item_spacing.x = 5.0;
                    hit = switch(ui, on, &name);
                    let (r, _) = ui.allocate_exact_size(vec2(10.0, 22.0), egui::Sense::hover());
                    paint_icon(ui.painter(), r.center(), ico::LOCK, 10.0, tones(ui).dim);
                }).response.on_hover_text(why);
                // Whoever tries it anyway is told why it stays.
                if hit { self.toast(why); }
            }
            Auto::Free(on) => {
                let mut hit = false;
                let hint = if web { t("Açınca web sunucusu olarak bu kullanılır, öbürü kapanır.", "Makes this the web server instead of the other one.") }
                    else if !twin.is_empty() && self.app.active(twin).is_some() { t("“Tümünü başlat” ile açılır. MySQL ve MariaDB aynı portu kullandığından yalnız biri açık olabilir.", "Starts with “Start all”. MySQL and MariaDB share a port, so only one can be on.") }
                    else { t("“Tümünü başlat” ile açılır.", "Starts with “Start all”.") };
                ui.scope(|ui| { ui.add_enabled_ui(!web || self.busy.is_none(), |ui| hit = switch(ui, on, &name)); }).response.on_hover_text(hint);
                if !hit { return; }
                if web { return self.use_web(&l.id, false); }
                if let Some((site, w)) = self.worker_of(&l.id) {
                    let c = self.app.config.sites.entry(site).or_default();
                    c.workers.retain(|x| x != w);
                    if !on { c.workers.push(w.into()); }
                } else {
                    self.app.config.set_enabled(&l.id, !on);
                    if !on && !twin.is_empty() { self.app.config.set_enabled(twin, false); }
                }
                self.save();
                self.home.lines = None;
            }
        }
    }

    /// Makes this the web server. It takes over right away when `start` is set or the other one was running.
    fn use_web(&mut self, web: &str, start: bool) {
        if self.busy.is_some() { return; }
        let old = self.app.clone();
        let start = start || self.status.pids.contains_key(&old.config.web_server);
        self.app.config.web_server = web.into();
        self.save();
        self.home.lines = None;
        self.home.acting = Some(web.into());
        if !start { return; }
        let (new, before) = (web.to_string(), old.config.web_server.clone());
        self.job(Some(t("Başlatılıyor…", "Starting…")), None, move |a, log| {
            if old.stop(&before) { log(stopped_line(&before)); }
            a.start(&new)?;
            log(a.started_line(&new));
            Ok(())
        });
    }

    fn start_one(&mut self, l: &Line) {
        let clash = [("mysql", "mariadb"), ("mariadb", "mysql")].into_iter().find(|c| c.0 == l.id && self.status.pids.contains_key(c.1));
        if let Some((_, other)) = clash {
            self.error = Some(format!("{}: {}", self.service_name(other), t("çalışıyor. İkisi aynı portu kullanır, önce onu durdurun.", "is running. Both use the same port, so stop it first.")));
        } else if (l.id == "nginx" || l.id == "apache") && l.id != self.app.config.web_server { self.use_web(&l.id, true); }
        else { self.home.acting = Some(l.id.clone()); self.service(l.id.clone(), true); }
    }

    fn stop_one(&mut self, l: &Line) { self.home.acting = Some(l.id.clone()); self.service(l.id.clone(), false); }

    fn restart_one(&mut self, l: &Line) {
        self.home.acting = Some(l.id.clone());
        let id = l.id.clone();
        self.job(Some(t("Yeniden başlatılıyor…", "Restarting…")), None, move |a, log| {
            if a.stop(&id) { log(stopped_line(&id)); }
            a.start(&id)?;
            log(a.started_line(&id));
            Ok(())
        });
    }

    /// Word, colour and explanation of a service's state.
    fn state_of(&self, ui: &egui::Ui, l: &Line) -> (String, Color32, String) {
        if let Some(b) = self.busy.as_ref().filter(|_| self.home.acting.as_ref() == Some(&l.id)) { return (b.clone(), AMBER, String::new()); }
        if let Some(pid) = self.status.pids.get(&l.id) { return (t("Çalışıyor", "Running").into(), GREEN, format!("PID {pid}")); }
        if let Some(e) = &l.error { return (t("Eksik", "Incomplete").into(), AMBER, e.clone()); }
        if self.crashed.contains(&l.id) { return (t("Kendi durdu", "Stopped by itself").into(), RED, t("Kimse durdurmadan kapandı. Nedeni kayıtlarında yazabilir.", "It stopped on its own. Its log may say why.").into()); }
        if let Some(c) = self.status.conflicts.iter().find(|c| c.0 == l.id) { return (t("Port dolu", "Port in use").into(), AMBER, format!("{}: {}", c.1, c.2)); }
        (t("Durmuş", "Stopped").into(), tones(ui).dim, String::new())
    }

    // ---- Parts of the page ------------------------------------------------------------------

    fn home_title(&mut self, ui: &mut egui::Ui) {
        let up = self.status.pids.len();
        let idle = self.busy.is_none();
        let wide = ui.available_width() > 820.0;
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 46.0), egui::Sense::hover());
        paint_icon(ui.painter(), pos2(r.left() + 18.0, r.center().y), ico::LAYERS, 28.0, kit::readable(ui, EMBER));
        let mut right = ui.new_child(egui::UiBuilder::new().id_salt("homebuttons").max_rect(r).layout(egui::Layout::right_to_left(egui::Align::Center)));
        let ui2 = &mut right;
        let more = icon_button(ui2, ico::MORE, "", false, vec2(0.0, 34.0)).on_hover_text(t("Daha fazla", "More"));
        egui::Popup::menu(&more).width(210.0).show(|ui| self.home_menu(ui));
        ui2.add_enabled_ui(idle, |ui| {
            ui.add_enabled_ui(up > 0, |ui| {
                if icon_button(ui, ico::REFRESH, if wide { t("Yenile", "Reload") } else { "" }, false, vec2(0.0, 34.0)).on_hover_text(t("Site ayarlarını yeniden yazar, web sunucusunu ve PHP'yi yeniden başlatır", "Rewrites the site configs and restarts the web server and PHP")).clicked() { self.reload(); }
                if icon_button(ui, ico::STOP, if wide { t("Tümünü durdur", "Stop all") } else { "" }, false, vec2(0.0, 34.0)).on_hover_text(t("Tümünü durdur", "Stop all")).clicked() { self.stop_all(); }
            });
            if icon_button(ui, ico::PLAY, t("Tümünü başlat", "Start all"), up == 0, vec2(0.0, 34.0)).clicked() { self.start_all(); }
        });
        if !idle { ui2.spinner(); }
        let texts = egui::Rect::from_min_max(pos2(r.left() + 46.0, r.top()), pos2(ui2.min_rect().left() - 10.0, r.bottom()));
        let mut left = ui.new_child(egui::UiBuilder::new().id_salt("hometitle").max_rect(texts).layout(egui::Layout::top_down(egui::Align::Min)));
        left.spacing_mut().item_spacing.y = 0.0;
        left.add(egui::Label::new(bold(t("Servis Yönetimi", "Services")).size(20.0)).truncate());
        left.add(egui::Label::new(RichText::new(t("Geliştirme ortamındaki servisleri yönetin, başlatın, durdurun ve yapılandırın.", "Manage, start, stop and configure the services of your environment.")).size(13.5).color(tones(ui).dim)).truncate());
    }

    fn home_menu(&mut self, ui: &mut egui::Ui) {
        ui.set_width(210.0);
        if ui.button(t("Tarayıcıda aç", "Open in browser")).clicked() { win::shell_open(self.local_home()); }
        if ui.button(t("Proje klasörü", "Projects folder")).clicked() { win::shell_open(self.app.config.www(&self.app.paths)); }
        if ui.button("Terminal").clicked() { let r = env::open_terminal(&self.app, &self.app.config.www(&self.app.paths), ""); self.check(r); }
        if ui.button(t("Veritabanı aracı", "Database tool")).clicked() { self.open_db_tool(); }
        if self.status.pids.contains_key("mailpit") && ui.button(t("Gelen e-postalar", "Mail inbox")).clicked() { self.run("mail"); }
        ui.separator();
        dim(ui, t("Web sunucusu", "Web server"));
        for k in ["nginx", "apache"] {
            let on = self.app.config.web_server == k;
            let have = self.app.active(k).is_some();
            if ui.add_enabled(on || (have && self.busy.is_none()), egui::Button::selectable(on, packages::kind(k).map_or(k, |k| k.title))).on_disabled_hover_text(if have { "" } else { t("Kurulu değil", "Not installed") }).clicked() && !on { self.use_web(k, false); }
        }
        ui.separator();
        if ui.button(t("Procfile'ı düzenle", "Edit the Procfile")).clicked() { win::shell_open(self.app.paths.procfile()); }
        if ui.button(t("Servis ekle…", "Add a service…")).clicked() { self.open_page(Page::Packages); }
    }

    fn home_stats(&mut self, ui: &mut egui::Ui, lines: &[Line]) {
        let up = lines.iter().filter(|l| self.status.pids.contains_key(&l.id)).count();
        let (cpu, mem) = self.status.usage.values().fold((0.0, 0), |s, u| (s.0 + u.cpu, s.1 + u.mem));
        let total = self.status.machine.mem_total;
        let hit = kit::stats(ui, &[
            Stat { icon: ico::PLAY, color: GREEN, name: t("Çalışan servisler", "Running services"), value: up.to_string(), note: None, meter: None },
            Stat { icon: ico::STOP, color: RED, name: t("Duran servisler", "Stopped services"), value: (lines.len() - up).to_string(), note: None, meter: None },
            Stat { icon: ico::CPU, color: AMBER, name: t("Servislerin CPU'su", "CPU of services"), value: percent(cpu), note: None, meter: Some(cpu / 100.0) },
            Stat { icon: ico::RAM, color: VIOLET, name: t("Servislerin belleği", "Memory of services"), value: if total > 0 { format!("{} / {}", memory(mem), memory(total)) } else { "–".into() }, note: None, meter: Some(mem as f32 / total.max(1) as f32) },
        ]);
        let top = |f: &dyn Fn(&win::Usage) -> f64| self.status.usage.iter().max_by(|a, b| f(a.1).total_cmp(&f(b.1))).map(|u| u.0.clone());
        match hit {
            Some(0) => self.home.filter = if self.home.filter == Filter::Running { Filter::All } else { Filter::Running },
            Some(1) => self.home.filter = if self.home.filter == Filter::Stopped { Filter::All } else { Filter::Stopped },
            // The one that needs the most; the side panel shows its figures.
            Some(2) => if let Some(id) = top(&|u| u.cpu as f64) { self.home.sel = Some(id); },
            Some(_) => if let Some(id) = top(&|u| u.mem as f64) { self.home.sel = Some(id); },
            None => {}
        }
    }

    fn home_list(&mut self, ui: &mut egui::Ui, lines: &[Line]) {
        ui.spacing_mut().item_spacing.y = 4.0;
        let wide = ui.available_width() > 560.0;
        kit::head(ui, Mark::Icon(ico::LAYERS, ui.visuals().text_color()), &format!("{} ({})", t("Servisler", "Services"), lines.len()), |ui| {
            egui::ComboBox::from_id_salt("homefilter").width(118.0).selected_text(self.home.filter.name()).show_ui(ui, |ui| {
                for f in [Filter::All, Filter::Running, Filter::Stopped, Filter::Web, Filter::Db, Filter::Tools, Filter::Workers] {
                    if matches!(f, Filter::All | Filter::Running | Filter::Stopped) || f == self.home.filter || lines.iter().any(|l| l.group == f) { ui.selectable_value(&mut self.home.filter, f, f.name()); }
                }
            });
            kit::search(ui, &mut self.home.query, t("Servis ara…", "Search services…"), if wide { 230.0 } else { 170.0 });
        });
        let w = ui.available_width();
        // Words on both buttons, on one, or on none.
        let (long, short) = (w >= 750.0, w >= 660.0);
        let act = if long { 228.0 } else if short { 124.0 } else { 66.0 };
        let table = kit::Table::new(ui, &[-1.0, 104.0, 92.0, 70.0, 98.0, act]);
        table.header(ui, &[t("Servis", "Service"), t("Durum", "State"), "Port", t("Sürüm", "Version"), t("Otomatik başlat", "Start with all"), t("İşlemler", "Actions")]);
        let q = fold(self.home.query.trim());
        let show: Vec<&Line> = lines.iter().filter(|l| match self.home.filter { Filter::All => true, Filter::Running => self.status.pids.contains_key(&l.id), Filter::Stopped => !self.status.pids.contains_key(&l.id), g => l.group == g })
            .filter(|l| q.is_empty() || fold(&l.title).contains(&q) || fold(&l.name).contains(&q) || l.ports.iter().any(|p| p.to_string().contains(&q))).collect();
        ScrollArea::vertical().id_salt("homerows").auto_shrink(false).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            if show.is_empty() {
                ui.add_space(10.0);
                dim(ui, if lines.is_empty() { t("Kurulu servis yok. Paketler sayfasından ekleyin.", "No services installed. Add them from Packages.") } else { t("Aramaya uyan servis yok.", "No service matches.") });
            }
            for l in show {
                let up = self.status.pids.contains_key(&l.id);
                let row = table.row(ui, &l.title, ROW, self.home.sel.as_ref() == Some(&l.id));
                row.cell(ui, 0, |ui| { badge(ui, &l.id); ui.add_space(4.0); ui.add(egui::Label::new(bold(&l.name)).truncate().selectable(false)); });
                let (mut word, c, mut why) = self.state_of(ui, l);
                // "Yeniden başlatılıyor…" is too long for the column.
                if c == AMBER && self.busy.as_ref() == Some(&word) { why = std::mem::replace(&mut word, t("Bekleyin…", "Working…").into()); }
                let state = row.cell(ui, 1, |ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    let (d, _) = ui.allocate_exact_size(vec2(9.0, 18.0), egui::Sense::hover());
                    ui.painter().circle_filled(d.center(), 4.0, c);
                    ui.add(egui::Label::new(word).truncate().selectable(false))
                });
                if !why.is_empty() { state.on_hover_text(why); }
                let ports = l.ports.iter().map(|p| p.to_string()).collect::<Vec<_>>().join(", ");
                row.cell(ui, 2, |ui| ui.add(egui::Label::new(if ports.is_empty() { "–" } else { &ports }).truncate().selectable(false)));
                row.cell(ui, 3, |ui| ui.add(egui::Label::new(if l.version.is_empty() { "–".into() } else { format!("v{}", l.version) }).truncate().selectable(false)));
                row.cell(ui, 4, |ui| self.auto_switch(ui, l));
                row.cell(ui, 5, |ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    if let Some(f) = ui.style_mut().text_styles.get_mut(&egui::TextStyle::Button) { f.size = 13.0; }
                    let idle = self.busy.is_none();
                    let (g, name) = if up { (ico::STOP, t("Durdur", "Stop")) } else { (ico::PLAY, t("Başlat", "Start")) };
                    ui.add_enabled_ui(idle && (up || l.error.is_none()), |ui| if icon_button(ui, g, if short { name } else { "" }, false, vec2(if short { 88.0 } else { 0.0 }, 0.0)).on_hover_text(name).clicked() { if up { self.stop_one(l) } else { self.start_one(l) } });
                    let name = t("Yeniden başlat", "Restart");
                    ui.add_enabled_ui(idle && up, |ui| if icon_button(ui, ico::REFRESH, if long { name } else { "" }, false, vec2(if long { 132.0 } else { 0.0 }, 0.0)).on_hover_text(name).clicked() { self.restart_one(l) });
                });
                if row.resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() { self.home.sel = Some(l.id.clone()); }
            }
        });
    }

    /// Asks for the end of the selected log once a second, off the UI thread.
    fn load_log(&mut self, id: &str) {
        let log = &mut self.home.log;
        if log.id != id { *log = Log { id: id.into(), many: log.many, busy: log.busy, ..Default::default() }; }
        if log.busy || log.at.is_some_and(|a| a.elapsed() < Duration::from_secs(1)) { return; }
        (log.busy, log.at) = (true, Some(Instant::now()));
        let (id, pick, many, known) = (log.id.clone(), log.pick.clone(), log.many, log.stamp.filter(|_| log.shown.is_some()));
        let before = log.shown.clone();
        self.later(move |app| {
            let files = svclog::sources(&app, &id);
            let file = match &pick { Some(Pick::Activity) => None, Some(Pick::File(p)) => files.iter().find(|f| f.path == *p), None => files.iter().find(|f| f.own && f.len > 0) }.map(|f| f.path.clone());
            let known = known.filter(|_| file == before);
            let text = file.as_ref().map(|p| svclog::tail(p, if many { 500 } else { 100 }, 512 << 10, known));
            (id, pick, many, files, file, text)
        }, |ui, (id, pick, many, files, file, text)| {
            let log = &mut ui.home.log;
            log.busy = false;
            // The user went on to something else in the meantime.
            if (&log.id, &log.pick, log.many) != (&id, &pick, many) { log.at = None; return; }
            (log.files, log.shown) = (files, file);
            match text {
                Some(Ok(Some((stamp, text)))) => (log.stamp, log.text) = (Some(stamp), text),
                Some(Ok(None)) => {}
                Some(Err(e)) => (log.stamp, log.text) = (None, format!("× {e:#}")),
                None => (log.stamp, log.text) = (None, String::new()),
            }
        });
    }

    fn home_log(&mut self, ui: &mut egui::Ui, sel: Option<&Line>) {
        ui.spacing_mut().item_spacing.y = 4.0;
        let Some(l) = sel else { dim(ui, t("Kayıt yok.", "Nothing here yet.")); return };
        self.load_log(&l.id);
        let activity = t("Sunucuk etkinliği", "Sunucuk activity");
        let mut changed = false;
        kit::head(ui, Mark::Icon(ico::DOC, ui.visuals().text_color()), &format!("{} ({})", t("Kayıtlar", "Logs"), cut(&l.name, 16)), |ui| {
            let log = &mut self.home.log;
            let some = log.shown.is_some() || self.log.iter().any(|x| svclog::about(x, &l.id, &l.title));
            let mut clear = false;
            ui.add_enabled_ui(some, |ui| clear = icon_button(ui, ico::TRASH, t("Temizle", "Clear"), false, vec2(0.0, 0.0)).clicked());
            let open = icon_button(ui, ico::OPEN, "", false, vec2(0.0, 0.0)).on_hover_text(if log.shown.is_some() { t("Dosyayı aç", "Open the file") } else { t("Kayıtlar sayfasında aç", "Open on the Logs page") }).clicked();
            egui::ComboBox::from_id_salt("homelast").width(108.0).selected_text(if log.many { t("Son 500 satır", "Last 500 lines") } else { t("Son 100 satır", "Last 100 lines") }).show_ui(ui, |ui| {
                changed |= ui.selectable_value(&mut log.many, false, t("Son 100 satır", "Last 100 lines")).changed();
                changed |= ui.selectable_value(&mut log.many, true, t("Son 500 satır", "Last 500 lines")).changed();
            });
            let name = log.shown.as_ref().and_then(|p| log.files.iter().find(|f| f.path == *p)).map_or(activity, |f| f.name);
            egui::ComboBox::from_id_salt("homesource").width(140.0).selected_text(cut(name, 20)).show_ui(ui, |ui| {
                let mut to = None;
                if ui.selectable_label(log.shown.is_none(), activity).clicked() { to = Some(Pick::Activity); }
                for f in &log.files { if ui.selectable_label(log.shown.as_ref() == Some(&f.path), f.name).on_hover_text(f.path.display().to_string()).clicked() { to = Some(Pick::File(f.path.clone())); } }
                if to.is_some() { log.pick = to; changed = true; }
            });
            match (clear, open, log.shown.clone()) {
                (true, _, Some(p)) => self.home.ask_clear = Some((l.id.clone(), p)),
                (true, _, None) => self.log.retain(|x| !svclog::about(x, &l.id, &l.title)),
                (_, true, Some(p)) => win::shell_open(p),
                (_, true, None) => self.open_log(None),
                _ => {}
            }
        });
        let log = &mut self.home.log;
        if changed { (log.stamp, log.at) = (None, None); }
        // Only text that changed is coloured again.
        let mine: Vec<&String> = if log.shown.is_some() { vec![] } else { self.log.iter().filter(|x| svclog::about(x, &l.id, &l.title)).collect() };
        let mine = &mine[mine.len().saturating_sub(if log.many { 500 } else { 100 })..];
        let (ink, soft) = (ui.visuals().text_color(), tones(ui).dim);
        let key = { use std::hash::{Hash, Hasher}; let mut h = std::hash::DefaultHasher::new(); (&log.text, mine, &log.shown, ink.to_array()).hash(&mut h); h.finish() };
        if log.job.as_ref().is_none_or(|j| j.0 != key) {
            let mut job = egui::text::LayoutJob::default();
            for x in log.text.lines().chain(mine.iter().flat_map(|x| x.lines())) { console_line(&mut job, x, ink, soft); }
            log.job = Some((key, Arc::new(job)));
        }
        ScrollArea::both().id_salt(("homelogtext", &l.id)).auto_shrink(false).stick_to_bottom(true).show(ui, |ui| match &log.job {
            Some((_, job)) if !job.is_empty() => { ui.add(egui::Label::new(egui::WidgetText::LayoutJob(job.clone())).extend().selectable(true)); }
            _ => { dim(ui, if log.shown.is_some() { t("Bu dosya boş.", "This file is empty.") } else { t("Servis başlayıp durdukça olanlar burada görünür.", "Starts and stops of the service show up here.") }); }
        });
    }

    fn home_side(&mut self, ui: &mut egui::Ui, l: &Line) {
        let up = self.status.pids.contains_key(&l.id);
        let (idle, kind) = (self.busy.is_none(), l.id.split(':').next().unwrap_or("").to_string());
        let (word, c, why) = self.state_of(ui, l);
        ScrollArea::vertical().id_salt("homesidescroll").auto_shrink(false).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 5.0;
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(46.0, 46.0), egui::Sense::hover());
                logo(ui, r.center(), 38.0, &l.id);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let s = kit::state(ui, &word, c);
                    if !why.is_empty() { s.on_hover_text(why); }
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 1.0;
                        ui.add_space(3.0);
                        ui.add(egui::Label::new(bold(&l.name).size(18.0)).truncate());
                        ui.add(egui::Label::new(RichText::new(about_kind(&l.id)).color(tones(ui).dim)).truncate());
                    });
                });
            });
            if let Some(e) = &l.error { ui.label(RichText::new(e).color(kit::readable(ui, AMBER))); }

            kit::section(ui, t("Genel Bilgiler", "General"));
            ui.scope(|ui| {
                ui.spacing_mut().item_spacing.y = 1.0;
                let names: Vec<String> = self.app.packages.iter().filter(|p| p.kind == l.id).map(|p| p.name.clone()).collect();
                kit::fact(ui, ico::GEAR, t("Sürüm", "Version"), |ui| {
                    if names.len() > 1 { self.version_combo(ui, &l.id, &names); }
                    else if l.version.is_empty() { ui.label("–"); }
                    else { ui.label(format!("v{}", l.version)); }
                });
                let ports = l.ports.iter().map(|p| p.to_string()).collect::<Vec<_>>().join(", ");
                kit::fact_text(ui, ico::LAYERS, "Port", if ports.is_empty() { "–" } else { &ports });
                kit::fact(ui, ico::POWER, t("Otomatik başlat", "Start with all"), |ui| self.auto_switch(ui, l));
                if let Some(name) = l.id.strip_prefix("php:") {
                    kit::fact(ui, ico::STAR, t("Varsayılan PHP", "Default PHP"), |ui| {
                        if self.app.active("php").is_some_and(|p| p.name == name) { ui.label(t("Evet", "Yes")); }
                        else if ui.add_enabled(idle, egui::Button::new(t("Varsayılan yap", "Make default"))).clicked() { self.run(&l.id); self.home.lines = None; }
                    });
                }
            });

            kit::section(ui, t("Yapılandırma", "Configuration"));
            let mut note = "";
            if let Some(f) = &l.config {
                let there = f.is_file();
                file_head(ui, ico::GEAR, t("Yapılandırma dosyası", "Configuration file"), |ui| {
                    ui.add_enabled_ui(there, |ui| if ui.button(t("Aç", "Open")).on_disabled_hover_text(t("İlk başlatmada oluşur", "Created on the first start")).clicked() { win::shell_open(f); });
                });
                kit::copy_field(ui, ico::FOLDER, &f.display().to_string());
                note = match kind.as_str() {
                    "nginx" | "apache" => t("Sunucuk bu dosyayı yeniden yazar. Kendi ayarlarınızı yanındaki custom.conf dosyasına koyun.", "Sunucuk rewrites this file. Put your own settings in custom.conf next to it."),
                    "seaweedfs" => t("Bağlantı anahtarları bu dosyada: anahtar sunucuk, gizli anahtar sunucuk-secret.", "The keys are in this file: access key sunucuk, secret key sunucuk-secret."),
                    "mysql" | "mariadb" => t("Kendi ayarlarınızı dosyadaki işaret satırının altına yazın.", "Put your own settings below the marker line in the file."),
                    _ => "",
                };
            } else if !l.command.is_empty() {
                file_head(ui, ico::PROMPT, t("Başlatma komutu", "Start command"), |_| ());
                kit::copy_field(ui, ico::PROMPT, &l.command);
                note = t("Ayar dosyası yok; ayarlarını bu komuttan alır.", "It has no settings file; its settings are in this command.");
            }
            if !note.is_empty() { ui.add(egui::Label::new(RichText::new(note).size(12.0).color(tones(ui).dim)).wrap()); }
            ui.scope(|ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                let ink = ui.visuals().text_color();
                if kit::link(ui, Mark::Icon(ico::DOC, ink), t("Kayıtlara (log) göz at", "Browse the logs"), false).clicked() { self.form.log_file = self.home.log.shown.clone(); self.open_page(Page::Logs); }
                if !l.env.is_empty() {
                    let r = kit::link(ui, Mark::Icon(ico::CODE, ink), t("Ortam değişkenleri", "Environment"), false);
                    ui.painter().text(pos2(r.rect.right() - 26.0, r.rect.center().y), egui::Align2::RIGHT_CENTER, format!("{} {}", l.env.len(), t("değişken", "variables")), egui::FontId::proportional(12.0), tones(ui).dim);
                    if r.clicked() { self.home.env = Some(l.id.clone()); }
                }
                match kind.as_str() {
                    "nginx" | "apache" if up => if kit::link(ui, Mark::Icon(ico::GLOBE, ink), t("Tarayıcıda aç", "Open in browser"), true).clicked() { win::shell_open(self.local_home()); },
                    "seaweedfs" if up => if kit::link(ui, Mark::Icon(ico::FOLDER, ink), t("Dosyalara göz at", "Browse the files"), true).clicked() { win::shell_open(format!("http://127.0.0.1:{}/buckets/", self.app.config.ports.s3.saturating_add(3))); },
                    "mailpit" if up => if kit::link(ui, Mark::Icon(ico::MAIL, ink), t("Gelen e-postalar", "Mail inbox"), true).clicked() { self.run("mail"); },
                    "mysql" | "mariadb" | "postgresql" if up => if kit::link(ui, Mark::Icon(ico::DB, ink), t("Veritabanı aracı", "Database tool"), true).clicked() { self.open_db_tool(); },
                    "lara" => if kit::link(ui, Mark::Logo("laravel"), t("Laravel sayfasında aç", "Open on the Laravel page"), false).clicked() && let Some((s, _)) = self.worker_of(&l.id) { self.lara.select(&s); self.open_page(Page::Laravel); },
                    _ => {}
                }
            });

            kit::section(ui, t("Hızlı işlemler", "Quick actions"));
            let full = ui.available_width();
            let half = vec2((full - ui.spacing().item_spacing.x) / 2.0, 34.0);
            let (start, stop, restart) = (t("Başlat", "Start"), t("Durdur", "Stop"), t("Yeniden başlat", "Restart"));
            let can = idle && l.error.is_none();
            ui.add_enabled_ui(if up { idle } else { can }, |ui| if icon_button(ui, if up { ico::STOP } else { ico::PLAY }, if up { stop } else { start }, true, vec2(full, 36.0)).clicked() { if up { self.stop_one(l) } else { self.start_one(l) } });
            ui.horizontal(|ui| {
                ui.add_enabled_ui(up && can, |ui| if icon_button(ui, ico::REFRESH, restart, false, half).clicked() { self.restart_one(l) });
                // The other half of the big button above, off for as long as it makes no sense.
                ui.add_enabled_ui(false, |ui| icon_button(ui, if up { ico::PLAY } else { ico::STOP }, if up { start } else { stop }, false, half));
            });

            kit::section(ui, t("Kaynak kullanımı", "Resource use"));
            ui.spacing_mut().item_spacing.y = 0.0;
            let line = |cpu: f32, mem: String| format!("CPU {} · {mem}", percent(cpu));
            let (cpu, mem) = self.status.usage.values().fold((0.0, 0), |s, u| (s.0 + u.cpu, s.1 + u.mem));
            let m = self.status.machine;
            let own = self.status.usage.get(&l.id).filter(|_| up).map_or("–".into(), |u| line(u.cpu, memory(u.mem)));
            kit::fact_text(ui, ico::CPU, t("Bu servis", "This service"), &own);
            kit::fact_text(ui, ico::LAYERS, t("Tüm servisler", "All services"), &line(cpu, memory(mem)));
            kit::fact_text(ui, ico::LAPTOP, t("Bilgisayar", "Computer"), &if m.mem_total > 0 { line(m.cpu, memory(m.mem_used)) } else { "–".into() });
        });
    }

    fn version_combo(&mut self, ui: &mut egui::Ui, kind: &str, names: &[String]) {
        let mut sel = self.app.active(kind).map(|p| p.name.clone()).unwrap_or_default();
        let before = sel.clone();
        ui.add_enabled_ui(self.busy.is_none(), |ui| egui::ComboBox::from_id_salt(("ver", kind)).selected_text(packages::version_in(&sel).unwrap_or(sel.clone())).show_ui(ui, |ui| {
            for n in names { ui.selectable_value(&mut sel, n.clone(), n); }
        }));
        if sel != before && self.busy.is_none() {
            let mut c = self.app.config.clone();
            c.versions.insert(kind.into(), sel);
            self.apply_config(c);
            self.home.lines = None;
        }
    }

    fn home_windows(&mut self, ctx: &egui::Context, lines: &[Line]) {
        if let Some((id, path)) = self.home.ask_clear.clone() {
            let m = egui::Modal::new(egui::Id::unique("clearlog")).show(ctx, |ui| {
                ui.set_width(440.0);
                ui.label(bold(t("Kayıt temizlensin mi?", "Clear this log?")).size(18.0));
                dim(ui, t("Dosyanın içindeki her şey silinir ve geri alınamaz. Servis çalışmaya ve yazmaya devam eder.", "Everything in the file is deleted and cannot be brought back. The service keeps running and writing."));
                ui.add(egui::Label::new(RichText::new(path.display().to_string()).monospace()).wrap());
                if id.starts_with("php:") && path.ends_with("php_errors.log") { ui.label(RichText::new(t("Bu dosyayı bütün PHP sürümleri ortak kullanır.", "All PHP versions share this file.")).color(kit::readable(ui, AMBER))); }
                ui.horizontal(|ui| (ui.add(egui::Button::new(bold(t("Temizle", "Clear")).color(Color32::WHITE)).fill(Color32::from_rgb(180, 52, 52))).clicked(), ui.button(t("Vazgeç", "Cancel")).clicked())).inner
            });
            let (yes, no) = m.inner;
            if yes {
                let r = svclog::clear(&self.app, &id, &path);
                // Keep showing this file, although it is empty now.
                if self.check(r).is_some() { let log = &mut self.home.log; (log.pick, log.stamp, log.at) = (Some(Pick::File(path)), None, None); self.toast(t("Kayıt temizlendi", "Log cleared")); }
            }
            if yes || no || m.should_close() { self.home.ask_clear = None; }
        }
        if let Some(l) = self.home.env.as_ref().and_then(|id| lines.iter().find(|l| l.id == *id)) {
            let m = egui::Modal::new(egui::Id::unique("svcenv")).show(ctx, |ui| {
                ui.set_width((ctx.content_rect().width() - 120.0).min(640.0));
                ui.label(bold(format!("{} ({})", t("Ortam değişkenleri", "Environment"), l.name)).size(18.0));
                dim(ui, t("Sunucuk bu programı başlatırken Windows'unkilere bunları ekler.", "Sunucuk adds these to Windows' own when it starts this program."));
                ScrollArea::vertical().max_height(360.0).auto_shrink([false, true]).show(ui, |ui| for (k, v) in l.env.iter().filter(|e| e.0 != "PATH").chain(l.env.iter().filter(|e| e.0 == "PATH")) {
                    ui.horizontal(|ui| {
                        ui.label(bold(k));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| if icon_button(ui, ico::COPY, "", false, vec2(0.0, 0.0)).on_hover_text(t("Değeri kopyala", "Copy the value")).clicked() { ui.ctx().copy_text(v.clone()); });
                    });
                    // One folder a line.
                    let v = if k == "PATH" { v.replace(';', "\n") } else { v.clone() };
                    ui.add(egui::Label::new(RichText::new(v).monospace().size(12.0)).wrap().selectable(true));
                    kit::hairline(ui);
                });
                ui.button(t("Kapat", "Close")).clicked()
            });
            if m.inner || m.should_close() { self.home.env = None; }
        }
    }
}
