//! Laravel page: projects, quick commands, the artisan line and its history, project health, workers and the application log.
use super::{Msg, Page, Toast, Ui, kit::*, lara_side::*, theme::*};
use eframe::egui::{self, Align, FontId, Layout, Margin, Rect, RichText, ScrollArea, Sense, Stroke, StrokeKind, pos2, vec2};
use std::{sync::{Arc, Mutex, atomic::{AtomicU32, Ordering::Relaxed}}, time::{Duration, Instant}};
use sunucuk::{artisan::{End, Facts, Ready, Run, Store, duration_text, join_args, when_text}, env, i18n::t, laravel::{self, Change, Check, Fix}, packages, quickapp, services, sites::Site, updates, win};
use time::OffsetDateTime;

/// A command in progress.
pub struct Job {
    site: String,
    label: String,
    args: Vec<String>,
    at: u64,
    since: Instant,
    /// 0 until the process starts.
    pid: Arc<AtomicU32>,
    stopped: bool,
}

/// Part of the page to scroll to.
#[derive(Clone, Copy, PartialEq)]
pub enum Spot { Output, Health, Workers }

#[derive(Default)]
pub struct State {
    site: Option<String>,
    /// Site the results belong to.
    pub checks: Option<(String, Vec<Check>)>,
    pub checking: bool,
    /// What the last command printed.
    pub out: Vec<String>,
    pub running: Option<Job>,
    command: String,
    confirm: Option<Vec<String>>,
    /// Pending .env rewrite: `None` fixes everything, `Some` just that one.
    preview: Option<(Option<Fix>, Vec<Change>)>,
    store: Option<Store>,
    pub facts: Facts,
    /// When the facts were last asked for; `None` reads them again at once.
    pub asked: Option<Instant>,
    loading: bool,
    /// Open output: its title, and the text of an earlier run (`None` shows `out`).
    output: Option<(String, Option<String>)>,
    /// "Recent runs" shows all of them.
    all: bool,
    /// Asking whether to forget the project's runs.
    clear: bool,
    pub jump: Option<(Spot, u8)>,
    focus: bool,
}

impl State {
    pub fn select(&mut self, site: &str) { self.site = Some(site.into()); }
    pub fn go(&mut self, to: Spot) { self.jump = Some((to, 2)); }
}

const SIDE: f32 = 350.0;
/// Height of a line in the recent runs.
const ROW_H: f32 = 31.0;

struct Quick { cmd: &'static str, name: &'static str, icon: &'static str, about: (&'static str, &'static str) }

const fn quick(cmd: &'static str, name: &'static str, icon: &'static str, tr: &'static str, en: &'static str) -> Quick { Quick { cmd, name, icon, about: (tr, en) } }

const QUICK: &[Quick] = &[
    quick("migrate", "Migrate", ico::DB, "Veritabanı migrasyonlarını çalıştır", "Run the database migrations"),
    quick("db:seed", "Seed", SPROUT, "Örnek verileri ekle", "Add sample data"),
    quick("optimize", "Optimize", ROCKET, "Uygulama önbelleklerini optimize et", "Cache config, routes and views"),
    quick("route:list", "Route:list", NODES, "Tüm rotaları listele", "List all routes"),
    quick("queue:work", "Queue:work", ico::LAYERS, "Kuyruk işleyicisini başlat", "Start the queue worker"),
    quick("queue:restart", "Queue:restart", ico::SYNC, "Kuyruk işleyicisini yeniden başlat", "Restart the queue worker"),
    quick("schedule:run", "Schedule:run", ico::CALENDAR, "Planlanmış görevleri çalıştır", "Run the tasks that are due"),
    quick("tinker", "Tinker", CUBE, "Etkileşimli Artisan konsolu", "Interactive artisan console"),
    quick("cache:clear", "Cache clear", ico::LAYERS, "Uygulama önbelleğini temizle", "Clear the application cache"),
    quick("config:clear", "Config clear", ico::GEAR, "Yapılandırma önbelleğini temizle", "Clear the config cache"),
    quick("migrate:status", "Migrate:status", ico::LIST, "Migrasyonların durumunu göster", "Show which migrations have run"),
    quick("migrate:fresh --seed", "Migrate:fresh", ico::TRASH, "Tabloları sil, baştan kur ve doldur", "Drop all tables, rebuild and seed"),
    quick("optimize:clear", "Optimize:clear", ico::REFRESH, "Tüm önbellekleri temizle", "Clear every cache"),
    quick("test", "Test", ico::CHECK, "Testleri çalıştır", "Run the tests"),
    quick("schedule:list", "Schedule:list", ico::CALENDAR, "Zamanlanmış görevleri listele", "List the scheduled tasks"),
    quick("queue:failed", "Queue:failed", ico::WARN, "Başarısız işleri listele", "List failed jobs"),
    quick("queue:retry all", "Queue:retry", ico::SYNC, "Başarısız işleri yeniden dene", "Retry all failed jobs"),
    quick("about", "About", ico::INFO, "Uygulama ve ortam bilgileri", "About the app and its environment"),
    quick("pint", "Pint", ico::EDIT, "Kod biçimini düzelt, dosyaları değiştirir", "Fix the code style; changes your files"),
];

fn fix_label(f: &Fix) -> &'static str {
    match f {
        Fix::Composer | Fix::NpmInstall => t("Kur", "Install"),
        Fix::CreateEnv | Fix::CreateDb(_) => t("Oluştur", "Create"),
        Fix::Key => t("Üret", "Generate"),
        Fix::UsePhp(_) => t("Uygun PHP'ye geç", "Switch PHP"),
        Fix::Extension(_) => t("Aç", "Enable"),
        Fix::SyncEnv => t("Farkları gör", "Review"),
        Fix::Migrate => t("Migrate", "Migrate"),
        Fix::StorageLink => t("Bağla", "Link"),
        Fix::ClearCache | Fix::RemoveHot => t("Temizle", "Clear"),
        Fix::NpmBuild => t("Derle", "Build"),
    }
}

/// The same in the list of recent runs, where a bare "Install" would say too little.
fn fix_name(f: &Fix) -> String {
    match f {
        Fix::Composer => "composer install".into(),
        Fix::NpmInstall => t("npm paketlerini kur", "Install npm packages").into(),
        Fix::NpmBuild => "npm run build".into(),
        Fix::CreateEnv => t(".env oluştur", "Create .env").into(),
        Fix::CreateDb(n) => format!("{} {n}", t("Veritabanı oluştur:", "Create database:")),
        Fix::Key => "artisan key:generate".into(),
        Fix::UsePhp(p) => format!("{} {}", t("PHP sürümü:", "PHP version:"), packages::version_in(p).unwrap_or(p.clone())),
        Fix::Extension(e) => format!("{} {e}", t("PHP eklentisi aç:", "Enable PHP extension:")),
        Fix::SyncEnv => t(".env eşitle", "Update .env").into(),
        Fix::Migrate => "artisan migrate".into(),
        Fix::StorageLink => "artisan storage:link".into(),
        Fix::ClearCache => "artisan optimize:clear".into(),
        Fix::RemoveHot => t("public/hot dosyasını sil", "Remove public/hot").into(),
    }
}

fn label_of(args: &[String]) -> String { if args[0] == "pint" { join_args(args) } else { format!("artisan {}", join_args(args)) } }

impl Ui {
    pub fn laravel(&mut self, ui: &mut egui::Ui) {
        header(ui, Mark::Logo("laravel"), "Laravel", t("Laravel araçları, Artisan komutları ve proje yönetimi", "Laravel tools, artisan commands and project management"), |_| ());
        let list: Vec<Site> = self.app.sites.iter().filter(|s| laravel::is_laravel(s)).cloned().collect();
        let Some(first) = list.first() else {
            card(ui, |ui| {
                ui.label(bold(t("Henüz Laravel projesi yok", "No Laravel projects yet")).size(16.0));
                dim(ui, t("Yeni bir proje oluşturun ya da var olan projenizi proje klasörüne koyun.", "Create a new project, or put an existing one in your projects folder."));
                ui.horizontal(|ui| {
                    if icon_button(ui, ico::ADD, t("Yeni Laravel projesi", "New Laravel project"), true, vec2(0.0, 34.0)).clicked() { self.new_laravel(); }
                    if icon_button(ui, ico::FOLDER, t("Proje klasörünü aç", "Open projects folder"), false, vec2(0.0, 34.0)).clicked() { win::shell_open(self.app.config.www(&self.app.paths)); }
                });
            });
            return;
        };
        let site = list.iter().find(|s| Some(&s.name) == self.lara.site.as_ref()).unwrap_or(first).clone();
        self.lara.site = Some(site.name.clone());
        if self.lara.store.is_none() { self.lara.store = Some(Store::load(&self.app.paths)); }
        self.lara_facts(&site);
        if self.lara.checks.as_ref().is_none_or(|c| c.0 != site.name) && !self.lara.checking && self.lara.running.is_none() { self.check_site(&site); }

        self.lara_cards(ui, &site);
        let w = ui.available_width();
        let main_w = if w - SIDE - GAP >= 520.0 { w - SIDE - GAP } else { w };
        let stacked = main_w < 700.0;
        let projects_h = if stacked { 74.0 + 59.0 * list.len().min(3) as f32 } else { 0.0 };
        let (quick_h, command_h) = (72.0 + 5.0 * 50.0, if self.lara.output.is_some() { 380.0 } else { 104.0 });
        let runs = self.lara.store.iter().flat_map(|s| &s.runs).filter(|r| r.site == site.name).count();
        let recent_h = if self.lara.all { (78.0 + ROW_H * runs as f32).clamp(170.0, 460.0) } else { 170.0 };
        let min_h = quick_h + command_h + recent_h + 2.0 * GAP + if stacked { projects_h + GAP } else { 0.0 };
        let (main, side) = split(ui, SIDE, min_h, 616.0);
        // Tall windows: larger tiles first, the rest goes to the recent runs.
        let quick_h = quick_h + (main.height() - min_h).clamp(0.0, 50.0);
        let at = |x: f32, y: f32, w: f32, h: f32| Rect::from_min_size(main.min + vec2(x, y), vec2(w, h));
        let mut y = 0.0;
        if stacked {
            panel_at(ui, at(0.0, y, main_w, projects_h), "laraprojects", |ui| self.lara_projects(ui, &list, &site));
            y += projects_h + GAP;
            panel_at(ui, at(0.0, y, main_w, quick_h), "laraquick", |ui| self.lara_quick(ui, &site));
        } else {
            let pw = (main_w * 0.32).clamp(230.0, 290.0);
            panel_at(ui, at(0.0, y, pw, quick_h), "laraprojects", |ui| self.lara_projects(ui, &list, &site));
            panel_at(ui, at(pw + GAP, y, main_w - pw - GAP, quick_h), "laraquick", |ui| self.lara_quick(ui, &site));
        }
        y += quick_h + GAP;
        let command = at(0.0, y, main_w, command_h);
        self.lara_spot(ui, Spot::Output, command);
        panel_at(ui, command, "laracommand", |ui| self.lara_command(ui, &site));
        y += command_h + GAP;
        panel_at(ui, at(0.0, y, main_w, main.height() - y), "lararecent", |ui| self.lara_recent(ui, &site));
        panel_at(ui, side, "laraside", |ui| self.lara_side(ui, &site));
        ui.advance_cursor_after_rect(main.union(side));

        ui.add_space(GAP - ui.spacing().item_spacing.y);
        if w >= 900.0 {
            ui.spacing_mut().item_spacing.x = GAP;
            ui.columns(2, |c| {
                for ui in c.iter_mut() { ui.spacing_mut().item_spacing.x = 8.0; }
                c[0].vertical(|ui| self.lara_health(ui, &site));
                c[1].vertical(|ui| self.lara_workers(ui, &site));
            });
            ui.spacing_mut().item_spacing.x = 8.0;
        } else {
            self.lara_health(ui, &site);
            ui.add_space(GAP - ui.spacing().item_spacing.y);
            self.lara_workers(ui, &site);
        }
        ui.add_space(GAP - ui.spacing().item_spacing.y);
        self.lara_log(ui);
        self.lara_dialogs(ui.ctx().clone(), &site);
    }

    /// Scrolls to `r` when that part was asked for.
    fn lara_spot(&mut self, ui: &egui::Ui, spot: Spot, r: Rect) {
        let Some((s, left)) = self.lara.jump.filter(|j| j.0 == spot) else { return };
        // Twice more: the page may only have grown to its new height after this frame.
        self.lara.jump = (left > 0).then(|| (s, left - 1));
        ui.scroll_to_rect(r, None);
        ui.ctx().request_repaint();
    }

    fn lara_facts(&mut self, site: &Site) {
        if self.lara.facts.site != site.name { self.lara.asked = None; self.lara.facts = Facts::blank(&site.name, std::mem::take(&mut self.lara.facts.ready)); }
        if self.lara.loading || self.lara.asked.is_some_and(|a| a.elapsed() < Duration::from_secs(2)) { return; }
        (self.lara.asked, self.lara.loading) = (Some(Instant::now()), true);
        let (site, old) = (site.clone(), self.lara.facts.clone());
        self.later(move |app| std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| Facts::read(&app, &site, old))).ok(), |ui, f| {
            ui.lara.loading = false;
            if let Some(f) = f && f.site == ui.lara.facts.site { ui.lara.facts = f; }
        });
    }

    fn save_store(&mut self) {
        let r = self.lara.store.as_ref().map_or(Ok(()), |s| s.save(&self.app.paths));
        self.check(r);
    }

    pub fn lara_ready(&self, site: &str) -> Option<(&'static str, egui::Color32, &'static str)> {
        if self.status.php.iter().any(|p| p.0 == site) { return Some((t("PHP uymuyor", "Wrong PHP"), AMBER, t("Seçili PHP bu Laravel sürümüyle çalışmaz", "The chosen PHP does not run this Laravel version"))); }
        self.lara.facts.ready.iter().find(|r| r.0 == site).map(|r| ready_text(r.1))
    }

    fn new_laravel(&mut self) {
        self.form.apps = quickapp::load(&self.app.paths.quickapps()).unwrap_or_default();
        if let Some(i) = self.form.apps.iter().position(|a| a.title == "Laravel") { self.form.app_index = i; self.form.version = 0; }
        self.form.new_open = true;
    }

    // ---- Tools: Artisan, Queue, Scheduler, Horizon --------------------------------------------

    fn worker_state(&self, site: &Site, worker: &str) -> (&'static str, egui::Color32) {
        let id = laravel::worker_id(site, worker);
        if self.status.pids.contains_key(&id) { (t("Çalışıyor", "Running"), GREEN) } else if self.crashed.contains(&id) { (t("Durdu", "Crashed"), RED) } else { (t("Kapalı", "Off"), GREY) }
    }

    fn lara_cards(&mut self, ui: &mut egui::Ui, site: &Site) {
        let ready = self.lara.facts.ready.iter().find(|r| r.0 == site.name).map(|r| r.1);
        let artisan = if self.lara.running.is_some() { (t("Çalışıyor", "Running"), GREEN) } else { match ready { Some(Ready::NoPhp | Ready::NoVendor) => (t("Hazır değil", "Not ready"), AMBER), Some(_) => (t("Hazır", "Ready"), GREEN), None => ("…", GREY) } };
        let horizon = self.lara.facts.horizon.clone();
        let list = [
            (PROMPT, EMBER, "Artisan", t("Laravel komutları", "Laravel commands"), artisan, ready.map_or("", |r| ready_text(r).2).to_string()),
            (ico::LAYERS, GREEN, "Queue", t("Kuyruk işleyicisi", "Queue worker"), self.worker_state(site, "queue"), t("İşçileri göster", "Show the workers").into()),
            (ico::CALENDAR, VIOLET, "Scheduler", t("Zamanlanmış görevler", "Scheduled tasks"), self.worker_state(site, "schedule"), t("İşçileri göster", "Show the workers").into()),
            (BARS, BLUE, "Horizon", t("Kuyruk izleme paneli", "Queue dashboard"), if horizon.is_some() { (t("Kurulu", "Installed"), GREEN) } else { (t("Kurulu değil", "Not installed"), GREY) },
                horizon.as_ref().map_or(t("Projede laravel/horizon paketi yok", "This project does not have the laravel/horizon package").into(), |v| format!("Horizon {v} · {}", t("Paneli açar. Horizon'un kendi işçisi Windows'ta çalışmaz (pcntl gerekir).", "Opens the dashboard. Horizon's own worker does not run on Windows (it needs pcntl).")))),
        ];
        let w = ui.available_width();
        let per = if w < 900.0 { 2 } else { 4 };
        let (h, cw) = (72.0, (w - GAP * (per - 1) as f32) / per as f32);
        let lines = 4 / per;
        let (all, _) = ui.allocate_exact_size(vec2(w, h * lines as f32 + GAP * (lines - 1) as f32), Sense::hover());
        // The label sits beside the second line, or above it where one of the cards has no room.
        let x0 = 76.0;
        let fits = list.iter().all(|l| ui.painter().layout_no_wrap(l.3.into(), FontId::proportional(12.5), l.1).size().x + pill_width(ui, l.4.0) + x0 + 17.0 < cw);
        for (i, (glyph, c, name, about, (word, wc), hint)) in list.into_iter().enumerate() {
            let r = Rect::from_min_size(all.min + vec2((i % per) as f32 * (cw + GAP), (i / per) as f32 * (h + GAP)), vec2(cw, h));
            let acts = i < 3 || horizon.is_some();
            let resp = ui.interact(r, ui.scope_id().with(("tool", i)), if acts { Sense::click() } else { Sense::hover() });
            resp.widget_info(|| egui::WidgetInfo::labeled(if acts { egui::Role::Button } else { egui::Role::Label }, true, format!("{name}: {word}")));
            let k = if ui.visuals().dark_mode { 0.12 } else { 0.07 };
            let hot = acts && (resp.hovered() || resp.has_focus());
            ui.painter().rect(r, 11.0, tones(ui).card.lerp_to_gamma(c, k), Stroke::new(1.0, c.gamma_multiply(if hot { 0.95 } else { 0.5 })), StrokeKind::Inside);
            let ib = Rect::from_center_size(pos2(r.left() + 38.0, r.center().y), vec2(48.0, 44.0));
            ui.painter().rect_filled(ib, 9.0, c.gamma_multiply(0.16));
            art(ui.painter(), ib.center(), glyph, 23.0, readable(ui, c));
            pill(ui, pos2(r.right() - 11.0, if fits { r.center().y + 8.0 } else { r.top() + 24.0 }), word, wc);
            let x = r.left() + x0;
            ui.painter().text(pos2(x, r.top() + 24.0), egui::Align2::LEFT_CENTER, name, bold_font(14.5), ui.visuals().text_color());
            cut(ui, pos2(x, r.top() + 45.0), r.right() - 11.0 - if fits { pill_width(ui, word) + 6.0 } else { 0.0 } - x, about, FontId::proportional(12.5), tones(ui).dim);
            let resp = if hint.is_empty() { resp } else { resp.on_hover_text(hint) };
            if acts && resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                match i { 0 => self.lara.focus = true, 3 => self.open_horizon(site), _ => self.lara.go(Spot::Workers) }
            }
        }
        ui.add_space(GAP - ui.spacing().item_spacing.y);
    }

    // ---- Projects and quick actions -------------------------------------------------------------

    fn lara_projects(&mut self, ui: &mut egui::Ui, list: &[Site], sel: &Site) {
        head(ui, Mark::Icon(ico::FOLDER, ui.visuals().text_color()), if list.len() == 1 { t("Laravel Projesi", "Laravel Project") } else { t("Laravel Projeleri", "Laravel Projects") }, |ui| {
            if icon_button(ui, ico::ADD, "", false, vec2(0.0, 0.0)).on_hover_text(t("Yeni Laravel projesi", "New Laravel project")).clicked() { self.new_laravel(); }
            if icon_button(ui, ico::OPEN, "", false, vec2(0.0, 0.0)).on_hover_text(format!("{} {}", sel.host, t("sitesini tarayıcıda aç", "- open in the browser"))).clicked() { win::shell_open(sel.url(&self.app.config)); }
        });
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 5.0;
            for s in list {
                let on = s.name == sel.name;
                let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 54.0), Sense::click());
                resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, &s.host));
                if on { ui.painter().rect(r, 8.0, EMBER.gamma_multiply(0.20), Stroke::new(1.0, EMBER.gamma_multiply(0.9)), StrokeKind::Inside); }
                else if resp.hovered() || resp.has_focus() { ui.painter().rect_filled(r, 8.0, ui.visuals().widgets.inactive.bg_fill); }
                paint_icon(ui.painter(), pos2(r.left() + 20.0, r.center().y), ico::FOLDER, 18.0, EMBER);
                let mut right = r.right() - 8.0;
                if let Some((word, c, _)) = self.lara_ready(&s.name) {
                    let word = if c == GREEN { word } else { t("Eksik", "Not ready") };
                    pill(ui, pos2(right, r.top() + 17.0), word, c);
                    right -= pill_width(ui, word) + 6.0;
                }
                let x = r.left() + 40.0;
                cut(ui, pos2(x, r.center().y - 10.0), right - x, &s.host, bold_font(14.0), ui.visuals().text_color());
                let v = self.status.laravel.get(&s.name).map(|v| format!("{v} • ")).unwrap_or_default();
                cut(ui, pos2(x, r.center().y + 10.0), r.right() - 8.0 - x, &format!("Laravel {v}./{}", s.name), FontId::proportional(12.0), tones(ui).dim);
                if resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(s.dir.display().to_string()).clicked() && !on {
                    self.lara.site = Some(s.name.clone());
                    if self.lara.running.is_none() { self.lara.output = None; }
                }
            }
        });
    }

    fn lara_quick(&mut self, ui: &mut egui::Ui, site: &Site) {
        let store = self.lara.store.clone().unwrap_or_default();
        let mut flip = false;
        head(ui, Mark::Icon(ico::BOLT, EMBER), t("Hızlı İşlemler", "Quick Actions"), |ui| {
            let name = t("Sık kullanılanlar", "Favourites");
            flip = switch(ui, store.only, name);
            ui.label(name).on_hover_text(t("Kapalıyken tüm komutlar görünür. Bir kutunun yıldızıyla listeyi değiştirin.", "Off shows every command. Change the list with the star on a tile."));
        });
        // Own favourites have no entry in QUICK.
        let own = |f: &String| QUICK.iter().all(|q| q.cmd != f);
        let mut tiles: Vec<(String, String, &str, &str)> = QUICK.iter().filter(|q| (!store.only || store.is_favourite(q.cmd)) && (q.cmd != "pint" || self.lara.facts.pint))
            .map(|q| (q.cmd.into(), q.name.into(), q.icon, t(q.about.0, q.about.1))).collect();
        tiles.extend(store.favourites.iter().filter(|f| own(f)).map(|f| (f.clone(), f.clone(), PROMPT, t("Kendi eklediğiniz komut", "A command you added"))));
        let up = self.status.pids.contains_key(&laravel::worker_id(site, "queue"));
        let pending = self.lara.checks.as_ref().is_some_and(|c| c.0 == site.name && c.1.iter().any(|c| c.fix == Some(Fix::Migrate)));
        let free = self.lara.running.is_none();
        let (mut run, mut star) = (None, None);
        let h = ((ui.available_height() - 4.0 * 6.0) / 5.0).clamp(44.0, 58.0);
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            if tiles.is_empty() { dim(ui, t("Sık kullanılan komut yok. Anahtarı kapatıp istediklerinizi yıldızlayın.", "No favourites. Turn the switch off and star the ones you want.")); }
            let per = if ui.available_width() < 380.0 { 1 } else { 2 };
            let w = (ui.available_width() - 10.0 * (per - 1) as f32) / per as f32;
            ui.spacing_mut().item_spacing = vec2(10.0, 6.0);
            for line in tiles.chunks(per) {
                ui.horizontal(|ui| for (cmd, name, icon, about) in line {
                    let worker = cmd == "queue:work";
                    let on = if worker { self.busy.is_none() } else { free || cmd == "tinker" };
                    let about = if worker && up { t("Çalışıyor, durdurmak için tıklayın", "Running, click to stop") } else { about };
                    let lit = (cmd == "migrate" && pending) || (worker && up) || self.lara.running.as_ref().is_some_and(|j| join_args(&j.args) == *cmd);
                    let (r, resp) = ui.allocate_exact_size(vec2(w, h), Sense::click());
                    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, on, format!("{name}: {about}")));
                    let hot = resp.contains_pointer() || resp.has_focus();
                    let (fill, edge) = if lit { (EMBER.gamma_multiply(0.18), EMBER.gamma_multiply(0.9)) } else { (ui.visuals().widgets.inactive.bg_fill.gamma_multiply(0.6), if hot && on { EMBER.gamma_multiply(0.7) } else { tones(ui).line }) };
                    ui.painter().rect(r, 8.0, fill, Stroke::new(1.0, edge), StrokeKind::Inside);
                    let a = if on { 1.0 } else { 0.45 };
                    art(ui.painter(), pos2(r.left() + 23.0, r.center().y), icon, 20.0, readable(ui, EMBER).gamma_multiply(a));
                    let sr = Rect::from_center_size(pos2(r.right() - 16.0, r.top() + 15.0), vec2(24.0, 24.0));
                    let x = r.left() + 45.0;
                    cut(ui, pos2(x, r.center().y - 9.5), if hot { sr.left() } else { r.right() - 8.0 } - x, name, bold_font(14.0), ui.visuals().text_color().gamma_multiply(a));
                    cut(ui, pos2(x, r.center().y + 9.5), r.right() - 5.0 - x, about, FontId::proportional(12.0), tones(ui).dim.gamma_multiply(a));
                    let fav = store.is_favourite(cmd);
                    let sresp = ui.interact(sr, resp.id.with("star"), Sense::click());
                    sresp.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, fav, format!("{}: {name}", t("Sık kullanılan", "Favourite"))));
                    if hot || sresp.has_focus() || (fav && !store.only) { paint_icon(ui.painter(), sr.center(), if fav { ico::STAR_ON } else { ico::STAR }, 12.0, if fav || sresp.hovered() { readable(ui, EMBER) } else { tones(ui).dim }); }
                    if sresp.on_hover_text(if fav { t("Sık kullanılanlardan çıkar", "Remove from favourites") } else { t("Sık kullanılanlara ekle", "Add to favourites") }).clicked() { star = Some(cmd.clone()); }
                    let resp = resp.on_hover_text(if cmd == "pint" { "vendor/bin/pint".into() } else if worker { "php artisan queue:listen".into() } else { format!("php artisan {cmd}") });
                    if on && resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() { run = Some(cmd.clone()); }
                });
            }
        });
        if flip || star.is_some() {
            if let Some(s) = &mut self.lara.store { if flip { s.only = !s.only; } if let Some(c) = star { s.toggle(&c); } }
            self.save_store();
        }
        match run.as_deref() {
            Some("queue:work") => self.service(laravel::worker_id(site, "queue"), !up),
            // The command tells workers started elsewhere; our listener ignores that signal, so it is started again.
            Some("queue:restart") => { if up && self.busy.is_none() { self.restart_worker(laravel::worker_id(site, "queue")); } self.run_artisan(site, vec!["queue:restart".into()]); }
            Some(c) => self.ask_artisan(site, laravel::split_args(c)),
            None => {}
        }
    }

    pub fn restart_worker(&mut self, id: String) {
        self.job(Some(t("Yeniden başlatılıyor…", "Restarting…")), None, move |a, log| { a.stop(&id); a.start(&id)?; log(a.started_line(&id)); Ok(()) });
    }

    // ---- Commands -------------------------------------------------------------------------------

    /// Runs what the user chose: consoles in a terminal, commands that delete data after a question.
    fn ask_artisan(&mut self, site: &Site, args: Vec<String>) {
        let Some(first) = args.first() else { return };
        if (first == "tinker" && args.len() == 1) || first == "db" { let r = env::open_terminal(&self.app, &site.dir, &format!("php artisan {first}")); self.check(r); }
        else if laravel::is_destructive(&args) { self.lara.confirm = Some(args); }
        else { self.run_artisan(site, args); }
    }

    pub fn run_artisan(&mut self, site: &Site, args: Vec<String>) {
        let (app, s, a) = (self.app.clone(), site.clone(), args.clone());
        self.lara_job(site, label_of(&args), args, move |log, pid| {
            let command = || {
                if a[0] != "pint" { return laravel::artisan(&app, &s, &a.iter().map(String::as_str).collect::<Vec<_>>()); }
                let mut c = laravel::php_command(&app, &s)?;
                c.arg("vendor/bin/pint").args(&a[1..]).arg("--no-ansi");
                Ok(c)
            };
            (command().and_then(|c| quickapp::stream_with(c, log, &|p| pid.store(p, Relaxed))), None)
        });
    }

    fn run_fix(&mut self, site: &Site, f: Option<Fix>) {
        let label = f.as_ref().map_or(t("Hepsini düzelt", "Fix all").into(), fix_name);
        let mut app = self.app.clone();
        let s = site.clone();
        self.lara_job(site, label, vec![], move |log, _| {
            let before = app.config.clone();
            let r = match &f { Some(f) => laravel::fix(&mut app, &s, f, log), None => laravel::fix_all(&mut app, &s.name, log) };
            (r, (app.config != before).then_some(app.config))
        });
    }

    fn lara_job(&mut self, site: &Site, label: String, args: Vec<String>, work: impl FnOnce(laravel::Log, &AtomicU32) -> (anyhow::Result<()>, Option<sunucuk::config::Config>) + Send + 'static) {
        if self.lara.running.is_some() { return; }
        let pid = Arc::new(AtomicU32::new(0));
        self.lara.output = Some((label.clone(), None));
        self.lara.go(Spot::Output);
        self.lara.running = Some(Job { site: site.name.clone(), label, args, at: updates::now(), since: Instant::now(), pid: pid.clone(), stopped: false });
        self.lara.out.clear();
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let (out, c2) = (Mutex::new(tx.clone()), ctx.clone());
            let log = move |l: String| { let _ = out.lock().unwrap().send(Msg::Line(l)); c2.request_repaint(); };
            let (r, config) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| work(&log, &pid)))
                .unwrap_or_else(|_| (Err(anyhow::anyhow!(t("Beklenmeyen hata", "Unexpected error"))), None));
            if let Some(c) = config { let _ = tx.send(Msg::Config(Box::new(c))); }
            let _ = tx.send(Msg::Ran(r.map_err(|e| format!("{e:#}"))));
            ctx.request_repaint();
        });
    }

    /// The command in progress ended: keep it in the list of runs.
    pub fn lara_ran(&mut self, r: Result<(), String>) {
        let Some(j) = self.lara.running.take() else { return };
        (self.lara.checks, self.lara.asked) = (None, None);
        let end = if j.stopped { End::Stopped } else if r.is_ok() { End::Done } else { End::Failed };
        if j.stopped { self.lara.out.push(t("× Durduruldu", "× Stopped").into()); } else if let Err(e) = r { self.lara.out.push(format!("× {e}")); }
        match end {
            End::Done => self.toast(format!("{}: {}", j.label, t("tamamlandı", "done"))),
            End::Failed => self.toasts.push(Toast { text: format!("{}: {}", j.label, t("başarısız", "failed")), error: true, until: Instant::now() + Duration::from_secs(6) }),
            End::Stopped => {}
        }
        let run = Run { site: j.site, label: j.label, args: j.args, at: j.at, ms: j.since.elapsed().as_millis() as u64, end, output: self.lara.out.join("\n") };
        self.lara.store.get_or_insert_with(|| Store::load(&self.app.paths)).add(run);
        self.save_store();
    }

    fn lara_command(&mut self, ui: &mut egui::Ui, site: &Site) {
        let args = laravel::split_args(&self.lara.command);
        let line = join_args(&args);
        let store = self.lara.store.clone().unwrap_or_default();
        ui.horizontal(|ui| {
            ui.set_min_height(30.0);
            let (r, _) = ui.allocate_exact_size(vec2(23.0, 20.0), Sense::hover());
            art(ui.painter(), r.center(), PROMPT, 17.0, ui.visuals().text_color());
            ui.label(bold(t("Artisan Komutu", "Artisan Command")).size(16.0));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let fav = store.is_favourite(&line);
                ui.add_enabled_ui(!args.is_empty(), |ui| {
                    let b = icon_button(ui, if fav { ico::STAR_ON } else { ico::STAR }, "", false, vec2(0.0, 0.0)).on_disabled_hover_text(t("Önce bir komut yazın", "Type a command first"));
                    if b.on_hover_text(if fav { t("Sık kullanılanlardan çıkar", "Remove from favourites") } else { t("Sık kullanılanlara ekle", "Add to favourites") }).clicked() {
                        if let Some(s) = &mut self.lara.store { s.toggle(&line); }
                        self.save_store();
                    }
                });
                let b = ui.add(egui::Button::new(t("Geçmiş", "History")).right_text(RichText::new(ico::DOWN).font(icon_font(10.0))).min_size(vec2(88.0, 30.0)));
                egui::Popup::menu(&b).width(300.0).show(|ui| {
                    ui.set_width(300.0);
                    ui.spacing_mut().item_spacing.y = 1.0;
                    let list = store.history(&site.name, 12);
                    if list.is_empty() { dim(ui, t("Bu projede henüz komut çalıştırılmadı.", "No commands have been run in this project yet.")); }
                    for c in list { if menu_item(ui, ico::HISTORY, &c) { self.lara.command = c; self.lara.focus = true; } }
                });
            });
        });
        ui.add_space(2.0);
        let free = self.lara.running.is_none();
        let mut go = false;
        ui.horizontal(|ui| {
            let bw = 98.0;
            let e = ui.add_sized(vec2(ui.available_width() - bw - 8.0, 34.0), egui::TextEdit::singleline(&mut self.lara.command).id(egui::Id::unique("laracommand")).font(egui::TextStyle::Monospace)
                .hint_text(t("Örn: artisan migrate --force", "E.g. artisan migrate --force")).align(egui::Align2::LEFT_CENTER).margin(Margin { left: 32, right: 8, top: 7, bottom: 7 }));
            ui.painter().text(pos2(e.rect.left() + 17.0, e.rect.center().y), egui::Align2::CENTER_CENTER, ">", FontId::monospace(14.0), tones(ui).dim);
            if std::mem::take(&mut self.lara.focus) { e.request_focus(); e.scroll_to_me(None); }
            go = e.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            match &mut self.lara.running {
                None => if icon_button(ui, ico::PLAY, t("Çalıştır", "Run"), true, vec2(bw, 34.0)).clicked() { go = true; self.lara.focus = args.is_empty(); },
                Some(j) => {
                    let p = j.pid.load(Relaxed);
                    ui.add_enabled_ui(p != 0 && !j.stopped, |ui| if icon_button(ui, ico::STOP, t("Durdur", "Stop"), false, vec2(bw, 34.0)).clicked() { j.stopped = true; win::kill_tree(p); });
                }
            }
        });
        if go && free && !args.is_empty() { self.ask_artisan(site, args); }
        self.lara_output(ui);
    }

    fn lara_output(&mut self, ui: &mut egui::Ui) {
        let Some((title, text)) = self.lara.output.clone() else { return };
        let running = text.is_none() && self.lara.running.is_some();
        let text = text.unwrap_or_else(|| self.lara.out.join("\n"));
        ui.add_space(2.0);
        ui.horizontal(|ui| {
            ui.set_height(26.0);
            if running { ui.add(egui::Spinner::new().size(16.0)); }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if icon_button(ui, ico::CLOSE, "", false, vec2(0.0, 26.0)).on_hover_text(t("Çıktıyı kapat", "Close the output")).clicked() { self.lara.output = None; }
                if icon_button(ui, ico::COPY, "", false, vec2(0.0, 26.0)).on_hover_text(t("Çıktıyı kopyala", "Copy the output")).clicked() { ui.ctx().copy_text(text.clone()); }
                if let Some(j) = self.lara.running.as_ref().filter(|_| running) { ui.label(RichText::new(duration_text(j.since.elapsed().as_millis() as u64)).color(tones(ui).dim)); ui.ctx().request_repaint_after(Duration::from_millis(100)); }
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| ui.add(egui::Label::new(RichText::new(&title).monospace()).truncate()));
            });
        });
        egui::Frame::new().fill(ui.visuals().extreme_bg_color).stroke(Stroke::new(1.0, tones(ui).line)).corner_radius(8).inner_margin(Margin::same(10)).show(ui, |ui| {
            ScrollArea::both().id_salt("laraout").auto_shrink(false).stick_to_bottom(true).show(ui, |ui| {
                if text.is_empty() { dim(ui, if running { t("Çıktı bekleniyor…", "Waiting for output…") } else { t("Çıktı yok.", "No output.") }); }
                else { ui.add(egui::Label::new(RichText::new(&text).monospace().size(12.0)).extend().selectable(true)); }
            });
        });
    }

    // ---- Recent runs ----------------------------------------------------------------------------

    fn lara_recent(&mut self, ui: &mut egui::Ui, site: &Site) {
        let runs: Vec<Run> = self.lara.store.iter().flat_map(|s| s.runs.iter().rev()).filter(|r| r.site == site.name).cloned().collect();
        let all = self.lara.all;
        let fits = ((ui.available_height() - 51.0) / ROW_H) as usize;
        head(ui, Mark::Icon(ico::HISTORY, ui.visuals().text_color()), t("Son İşlemler", "Recent Runs"), |ui| {
            if !runs.is_empty() && ui.add(egui::Button::new(if all { t("Daha az göster", "Show less") } else { t("Tümünü gör", "Show all") }).right_text(RichText::new(if all { ico::UP } else { ico::DOWN }).font(icon_font(10.0))).frame(false)).clicked() { self.lara.all = !all; }
            if all && ui.add(egui::Button::new(t("Listeyi temizle", "Clear the list")).frame(false)).clicked() { self.lara.clear = true; }
        });
        if runs.is_empty() { dim(ui, t("Çalıştırdığınız komutlar, süreleri ve sonuçlarıyla burada listelenir.", "The commands you run are listed here with their time and result.")); return; }
        let now = OffsetDateTime::now_local().unwrap_or_else(|_| OffsetDateTime::now_utc());
        let shown = if all { runs.len() } else { fits.max(1) };
        ScrollArea::vertical().id_salt(all).auto_shrink(false).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let wide = ui.available_width() > 600.0;
            let table = Table::new(ui, &[24.0, -1.0, if wide { 150.0 } else { 118.0 }, 86.0, if wide { 130.0 } else { 100.0 }, 30.0]);
            for (i, r) in runs.iter().take(shown).enumerate() {
                let line = table.row(ui, &r.label, ROW_H, false);
                let (glyph, c, word) = match r.end { End::Done => (ico::CHECK, GREEN, t("Başarılı", "Succeeded")), End::Failed => (ico::CLOSE, RED, t("Başarısız", "Failed")), End::Stopped => (ico::STOP, AMBER, t("Durduruldu", "Stopped")) };
                line.cell(ui, 0, |ui| {
                    let (b, _) = ui.allocate_exact_size(vec2(22.0, 22.0), Sense::hover());
                    ui.painter().circle(b.center(), 9.0, c.gamma_multiply(0.14), Stroke::new(1.2, c));
                    paint_icon(ui.painter(), b.center(), glyph, 9.0, readable(ui, c));
                });
                line.cell(ui, 1, |ui| ui.add(egui::Label::new(&r.label).truncate().selectable(false)));
                line.cell(ui, 2, |ui| ui.add(egui::Label::new(RichText::new(when_text(r.at, now)).size(13.0).color(tones(ui).dim)).selectable(false)));
                line.cell(ui, 3, |ui| {
                    let (b, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
                    paint_icon(ui.painter(), b.center(), STOPWATCH, 14.0, ui.visuals().text_color());
                    ui.add(egui::Label::new(RichText::new(duration_text(r.ms)).size(13.0)).selectable(false));
                });
                line.cell(ui, 4, |ui| state(ui, word, c));
                line.cell_right(ui, 5, |ui| {
                    let b = ui.add(egui::Button::new(RichText::new(ico::MORE).font(icon_font(14.0))).frame(false)).on_hover_text(t("Diğer işlemler", "More actions"));
                    egui::Popup::menu(&b).id(egui::Id::unique(("laramenu", r.at, i))).width(220.0).show(|ui| {
                        ui.set_width(220.0);
                        ui.spacing_mut().item_spacing.y = 1.0;
                        ui.add_enabled_ui(!r.args.is_empty() && self.lara.running.is_none(), |ui| if menu_item(ui, ico::REFRESH, t("Yeniden çalıştır", "Run again")) { self.ask_artisan(site, r.args.clone()); });
                        ui.add_enabled_ui(!r.args.is_empty(), |ui| if menu_item(ui, ico::EDIT, t("Komut satırına al", "Put in the command line")) { self.lara.command = join_args(&r.args); self.lara.focus = true; });
                        if menu_item(ui, ico::COPY, t("Komutu kopyala", "Copy the command")) { ui.ctx().copy_text(if r.args.is_empty() || r.args[0] == "pint" { r.label.clone() } else { format!("php {}", r.label) }); }
                        if menu_item(ui, ico::DOC, t("Çıktıyı göster", "Show the output")) { self.show_output(r); }
                    });
                });
                if line.resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() { self.show_output(r); }
            }
        });
    }

    fn show_output(&mut self, r: &Run) {
        self.lara.output = Some((r.label.clone(), Some(r.output.clone())));
        self.lara.go(Spot::Output);
    }

    // ---- Health, workers, log -------------------------------------------------------------------

    pub fn check_site(&mut self, site: &Site) {
        self.lara.checking = true;
        let (app, site, tx, ctx) = (self.app.clone(), site.clone(), self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| laravel::check(&app, &site))).unwrap_or_default();
            let _ = tx.send(Msg::Checks(site.name, r));
            ctx.request_repaint();
        });
    }

    fn lara_health(&mut self, ui: &mut egui::Ui, site: &Site) {
        let checks = self.lara.checks.as_ref().filter(|c| c.0 == site.name).map(|c| c.1.clone());
        let free = self.lara.running.is_none() && !self.lara.checking;
        let checking = self.lara.checking;
        let mut chosen = None;
        let top = ui.cursor().min;
        card(ui, |ui| {
            let bad = checks.iter().flatten().filter(|c| !c.ok).count();
            head(ui, Mark::Icon(ico::SHIELD, ui.visuals().text_color()), t("Proje Sağlığı", "Project Health"), |ui| {
                if ui.add_enabled_ui(free, |ui| icon_button(ui, ico::REFRESH, "", false, vec2(0.0, 0.0))).inner.on_hover_text(t("Yeniden kontrol et", "Check again")).clicked() { self.check_site(site); }
                let fixable = checks.iter().flatten().filter(|c| c.fix.is_some()).count();
                if fixable > 1 && ui.add_enabled(free, primary(t("Hepsini düzelt", "Fix all"))).clicked() { chosen = Some(None); }
                if checking { ui.spinner(); }
                else if checks.is_some() { if bad == 0 { state(ui, t("Her şey yolunda", "All good"), GREEN); } else { state(ui, &format!("{bad} {}", t("konu", "to look at")), AMBER); } }
            });
            for c in checks.iter().flatten().filter(|c| !c.ok) {
                ui.horizontal(|ui| {
                    ui.set_min_height(28.0);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if let Some(f) = &c.fix && ui.add_enabled(free, egui::Button::new(fix_label(f))).clicked() { chosen = Some(Some(f.clone())); }
                        ui.with_layout(Layout::left_to_right(Align::Center), |ui| { dot(ui, AMBER); ui.add(egui::Label::new(&c.text).truncate()); });
                    });
                });
            }
            let good: Vec<&str> = checks.iter().flatten().filter(|c| c.ok).map(|c| c.text.as_str()).collect();
            if !good.is_empty() { dim(ui, format!("✓ {}", good.join("  ·  "))); }
            if checks.is_none() { dim(ui, t("Kontrol ediliyor…", "Checking…")); }
        });
        self.lara_spot(ui, Spot::Health, Rect::from_min_max(top, pos2(ui.max_rect().right(), ui.cursor().top())));
        let Some(f) = chosen else { return };
        // Anything that rewrites .env shows the exact lines first.
        let text = self.lara.facts.env.clone().unwrap_or_default();
        let changes = if text.is_empty() { vec![] } else { laravel::env_changes(&self.app, site, &text, false) };
        if matches!(f, None | Some(Fix::SyncEnv)) && !changes.is_empty() { self.lara.preview = Some((f, changes)); } else { self.run_fix(site, f); }
    }

    fn lara_workers(&mut self, ui: &mut egui::Ui, site: &Site) {
        let top = ui.cursor().min;
        card(ui, |ui| {
            head(ui, Mark::Icon(ico::LAYERS, ui.visuals().text_color()), t("Arka Plan İşçileri", "Background Workers"), |_| ());
            for w in self.lara.facts.workers.clone() {
                let id = laravel::worker_id(site, w.id);
                let up = self.status.pids.contains_key(&id);
                ui.horizontal(|ui| {
                    ui.set_min_height(34.0);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let label = if up { t("Durdur", "Stop") } else { t("Başlat", "Start") };
                        if ui.add_enabled_ui(self.busy.is_none(), |ui| icon_button(ui, if up { ico::STOP } else { ico::PLAY }, label, false, vec2(92.0, 0.0))).inner.clicked() { self.service(id.clone(), !up); }
                        if icon_button(ui, ico::DOC, "", false, vec2(0.0, 0.0)).on_hover_text(t("Kaydını aç", "Open its log")).clicked() { self.form.log_file = Some(services::log_path(&self.app.paths, &id)); self.open_page(Page::Logs); }
                        let mut on = self.app.config.sites.get(&site.name).is_some_and(|c| c.workers.iter().any(|x| x == w.id));
                        if ui.checkbox(&mut on, t("Toplu başlat", "Start with all")).on_hover_text(t("\"Tümünü başlat\" bunu da başlatır", "\"Start all\" starts this one too")).changed() {
                            let c = self.app.config.sites.entry(site.name.clone()).or_default();
                            c.workers.retain(|x| x != w.id);
                            if on { c.workers.push(w.id.into()); }
                            self.save();
                        }
                        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                            dot(ui, if up { GREEN } else if self.crashed.contains(&id) { RED } else { GREY });
                            ui.label(t(w.title.0, w.title.1));
                            if ui.available_width() > 40.0 { ui.add(egui::Label::new(RichText::new(w.command).size(12.5).color(tones(ui).dim)).truncate()); }
                        });
                    });
                });
            }
        });
        self.lara_spot(ui, Spot::Workers, Rect::from_min_max(top, pos2(ui.max_rect().right(), ui.cursor().top())));
    }

    fn lara_log(&mut self, ui: &mut egui::Ui) {
        let entries = self.lara.facts.log.clone();
        let file = self.lara.facts.log_file.clone();
        card(ui, |ui| {
            let name = file.as_ref().and_then(|f| f.file_name()).map_or("laravel.log".into(), |n| n.to_string_lossy().into_owned());
            head(ui, Mark::Icon(ico::DOC, ui.visuals().text_color()), &format!("{} · {name}", t("Uygulama Kaydı", "Application Log")), |ui| {
                if let Some(f) = &file && icon_button(ui, ico::OPEN, t("Dosyayı aç", "Open file"), false, vec2(0.0, 0.0)).clicked() { win::shell_open(f); }
                if !entries.is_empty() { dim(ui, t("en yeni üstte", "newest first")); }
            });
            if entries.is_empty() { dim(ui, t("Kayıt yok.", "Nothing here yet.")); }
            let fit = ((ui.available_width() - 40.0) / 6.8).max(40.0) as usize;
            for (i, e) in entries.iter().enumerate() {
                let color = match e.level.as_str() { "EMERGENCY" | "ALERT" | "CRITICAL" | "ERROR" => readable(ui, RED), "WARNING" => readable(ui, AMBER), _ => tones(ui).dim };
                let line: String = format!("{}  {:<8} {}", &e.time[5..], e.level, e.message).chars().take(fit).collect();
                egui::CollapsingHeader::new(RichText::new(line).monospace().size(12.0).color(color)).id_salt(("laralog", &e.time, entries.len() - i)).show(ui, |ui| {
                    if ui.button(t("Kopyala", "Copy")).clicked() { ui.ctx().copy_text(e.detail.clone()); }
                    ScrollArea::both().id_salt(("larad", i)).max_height(240.0).show(ui, |ui| ui.add(egui::Label::new(RichText::new(&e.detail).monospace().size(12.0)).extend().selectable(true)));
                });
            }
        });
    }

    fn lara_dialogs(&mut self, ctx: egui::Context, site: &Site) {
        if let Some(a) = self.lara.confirm.clone() {
            let get = |k: &str| self.lara.facts.get(k).unwrap_or_default();
            let m = egui::Modal::new(egui::Id::unique("laraconfirm")).show(&ctx, |ui| {
                ui.set_width(460.0_f32.min(ctx.content_rect().width() - 60.0));
                ui.label(bold(t("Bu komut veri siler", "This command deletes data")).size(18.0));
                ui.monospace(format!("php artisan {}", join_args(&a)));
                ui.label(format!("{}: {} · {} · {}", t("Veritabanı", "Database"), get("DB_CONNECTION"), get("DB_HOST"), get("DB_DATABASE")));
                if !laravel::is_local(&get("DB_HOST")) { ui.colored_label(RED, t("Dikkat: bu veritabanı bu bilgisayarda değil.", "Careful: this database is not on this computer.")); }
                ui.horizontal(|ui| (ui.add(egui::Button::new(bold(t("Yine de çalıştır", "Run anyway")).color(egui::Color32::WHITE)).fill(egui::Color32::from_rgb(180, 52, 52))).clicked(), ui.button(t("Vazgeç", "Cancel")).clicked())).inner
            });
            let (yes, no) = m.inner;
            if yes || no || m.should_close() { self.lara.confirm = None; }
            if yes { self.run_artisan(site, a); }
        }
        if self.lara.clear {
            let m = egui::Modal::new(egui::Id::unique("laraclear")).show(&ctx, |ui| {
                ui.set_width(400.0);
                ui.label(bold(t("Son işlemler temizlensin mi?", "Clear the recent runs?")).size(18.0));
                dim(ui, format!("{}: {}", site.host, t("komut geçmişi ve çıktıları silinir. Projenize dokunulmaz.", "the command history and its output are deleted. Your project is not touched.")));
                ui.horizontal(|ui| (ui.add(primary(t("Temizle", "Clear"))).clicked(), ui.button(t("Vazgeç", "Cancel")).clicked())).inner
            });
            let (yes, no) = m.inner;
            if yes || no || m.should_close() { self.lara.clear = false; }
            if yes {
                if let Some(s) = &mut self.lara.store { s.runs.retain(|r| r.site != site.name); }
                self.lara.all = false;
                self.save_store();
            }
        }
        if let Some((f, changes)) = self.lara.preview.clone() {
            let m = egui::Modal::new(egui::Id::unique("laraenv")).show(&ctx, |ui| {
                ui.set_width(560.0);
                ui.label(bold(t(".env dosyasında değişecekler", "Changes to .env")).size(18.0));
                ScrollArea::vertical().max_height(300.0).show(ui, |ui| egui::Grid::new("envdiff").num_columns(3).spacing([14.0, 6.0]).striped(true).show(ui, |ui| for c in &changes {
                    ui.monospace(&c.key);
                    ui.label(RichText::new(laravel::hide(&c.key, &c.old)).monospace().color(tones(ui).dim).strikethrough());
                    ui.monospace(match laravel::hide(&c.key, &c.new) { s if s.is_empty() => t("(boş)", "(empty)").into(), s => s });
                    ui.end_row();
                }));
                dim(ui, t("Eski dosya backup/env klasöründe saklanır.", "The previous file is kept in backup/env."));
                if f.is_none() { dim(ui, t("Ardından eksik paketler kurulur, veritabanı ve migration'lar hazırlanır.", "Then missing packages are installed and the database and migrations are prepared.")); }
                ui.horizontal(|ui| (ui.add(primary(t("Uygula", "Apply"))).clicked(), ui.button(t("Vazgeç", "Cancel")).clicked())).inner
            });
            let (yes, no) = m.inner;
            if yes || no || m.should_close() { self.lara.preview = None; }
            if yes { self.run_fix(site, f); }
        }
    }
}
