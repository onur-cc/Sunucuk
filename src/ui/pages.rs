use super::{Page, Ui, theme::*};
use eframe::egui::{self, Color32, Margin, RichText, ScrollArea};
use std::{collections::BTreeMap, path::PathBuf, sync::atomic::Ordering::Relaxed, time::{Duration, Instant}};
use sunucuk::{app::App, config::{Config, SiteConfig}, env, i18n::t, packages, quickapp::{self, QuickApp}, services::port_conflict, ssl, webconf};

pub struct Form {
    pub creating: bool,
    pub dbs: Option<Result<Vec<String>, String>>,
    pub settings: Config,
    pub apps: Vec<QuickApp>,
    pub app_index: usize,
    pub new_name: String,
    pub git_url: String,
    pub use_sql: bool,
    pub npm: bool,
    pub filter: String,
    pub editing: Option<(String, SiteConfig, String)>,
    pub php: Option<String>,
    pub php_values: BTreeMap<&'static str, String>,
    pub php_loaded: Option<String>,
    pub db_name: String,
    pub db_password: String,
    pub log_file: Option<PathBuf>,
    pub remove: Option<packages::Package>,
    pub autostart: bool,
    pub in_path: bool,
    pub capturing: bool,
    pub menu_tab: super::menus::Tab,
    pub menu_filter: String,
    /// Program whose versions are open on the packages page.
    pub manage: Option<&'static str>,
    /// Window for a new project.
    pub new_open: bool,
    pub from_backup: bool,
    /// Releases per template title; None while they load.
    pub versions: std::collections::HashMap<String, Option<Result<Vec<quickapp::Version>, String>>>,
    pub version: usize,
    /// Template and version Composer refused for its known security holes, and whether to take it all the same.
    pub refused: Option<(String, String)>,
    pub asked: Option<(String, String)>,
    pub insecure: bool,
    pub backup: super::sites::Backup,
    /// HTTPS was switched on and Windows does not trust the certificate yet.
    pub ask_trust: bool,
}

impl Form {
    pub fn new(app: &App) -> Self {
        Self {
            creating: false, dbs: None, settings: app.config.clone(), apps: quickapp::load(&app.paths.quickapps()).unwrap_or_default(), app_index: 0,
            new_name: String::new(), git_url: String::new(), use_sql: false, npm: true, filter: String::new(), editing: None, php: None, php_values: BTreeMap::new(), php_loaded: None,
            db_name: String::new(), db_password: String::new(), log_file: None, remove: None,
            autostart: env::autostart_enabled(), in_path: env::in_user_path(&app.paths), capturing: false, menu_tab: Default::default(), menu_filter: String::new(), manage: None, new_open: false, from_backup: false, versions: Default::default(), version: 0, refused: None, asked: None, insecure: false, backup: Default::default(), ask_trust: false,
        }
    }
}

pub fn row<R>(ui: &mut egui::Ui, left: impl FnOnce(&mut egui::Ui), right: impl FnOnce(&mut egui::Ui) -> R) {
    ui.horizontal(|ui| {
        left(ui);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), right);
    });
}

impl Ui {
    pub fn draw(&mut self, ui: &mut egui::Ui) {
        self.resize_edges(&ui.ctx().clone());
        let nav = tones(ui).nav;
        egui::Panel::top("title").exact_size(62.0).resizable(false).frame(egui::Frame::new().fill(nav)).show(ui, |ui| self.title_bar(ui));
        egui::Panel::left("nav").exact_size(206.0).resizable(false).show_separator_line(false).frame(egui::Frame::new().fill(nav).inner_margin(Margin::same(12))).show(ui, |ui| self.nav(ui));
        egui::CentralPanel::default().frame(egui::Frame::new().fill(ui.visuals().panel_fill).inner_margin(Margin::same(20))).show(ui, |ui| {
            if self.quitting {
                ui.centered_and_justified(|ui| ui.label(if self.own.leaving { t("Sunucuk kapatılıyor, servisler çalışmaya devam ediyor…", "Closing Sunucuk; services keep running…") } else { t("Servisler düzgünce kapatılıyor…", "Shutting services down cleanly…") }));
                return;
            }
            self.download_bar(ui);

            ScrollArea::vertical().id_salt(self.page as u8).auto_shrink(false).show(ui, |ui| match self.page {
                Page::Dash => self.dashboard(ui),
                Page::Home => self.home(ui),
                Page::Sites => self.sites(ui),
                Page::Laravel => self.laravel(ui),
                Page::Watch => self.watcher(ui),
                Page::Packages => self.packages(ui),
                Page::Php => self.php(ui),
                Page::Database => self.database(ui),
                Page::Logs => self.logs(ui),
                Page::Backup => self.backup_page(ui),
                Page::Settings => self.settings(ui),
            });
        });
        self.overlays(ui.ctx().clone());
    }

    pub fn open_page(&mut self, p: Page) {
        self.page = p;
        if std::mem::take(&mut self.form.capturing) { self.set_hotkey(); }
        match p {
            Page::Settings => {
                self.form.settings = self.app.config.clone();
                self.form.autostart = env::autostart_enabled();
                self.form.in_path = env::in_user_path(&self.app.paths);
                self.trusted = Some(ssl::is_trusted(&self.app.paths));
            }
            Page::Database => { self.form.dbs = None; self.load_dbs(); }
            Page::Php => self.form.php_loaded = None,
            Page::Laravel => self.lara.checks = None,
            Page::Backup => self.read_backup(),
            Page::Sites => self.form.apps = quickapp::load(&self.app.paths.quickapps()).unwrap_or_default(),
            _ => {}
        }
    }

    fn download_bar(&mut self, ui: &mut egui::Ui) {
        let Some((name, p)) = &self.download else { return };
        let (done, total) = (p.done.load(Relaxed), p.total.load(Relaxed));
        let mb = |b: u64| b as f64 / 1048576.0;
        banner(ui, EMBER, |ui| row(ui, |ui| { ui.spinner(); ui.label(format!("{}: {name}", t("Kuruluyor", "Installing"))); }, |ui| {
            if ui.button(t("İptal", "Cancel")).clicked() { p.cancel.store(true, Relaxed); }
            let f = if total > 0 { done as f32 / total as f32 } else { 0.0 };
            ui.add(egui::ProgressBar::new(f).desired_width(230.0).fill(EMBER).text(format!("{:.0} / {:.0} MB", mb(done), mb(total))));
        }));
        ui.ctx().request_repaint_after(Duration::from_millis(200));
        ui.add_space(6.0);
    }

    pub fn edit_site(&mut self, name: &str) {
        let c = self.app.config.sites.get(name).cloned().unwrap_or_default();
        let aliases = c.aliases.join(", ");
        self.form.editing = Some((name.into(), c, aliases));
    }

    pub fn welcome(&mut self, ui: &mut egui::Ui) {
        card(ui, |ui| {
            ui.label(bold(t("Hoş geldiniz", "Welcome")).size(18.0));
            dim(ui, t("Başlamak için Apache, PHP, MySQL, Mailpit, Composer ve Adminer'i resmî kaynaklarından indirin (yaklaşık 350 MB) ya da bilgisayarınızdaki paketleri kullanın.",
                "To begin, download Apache, PHP, MySQL, Mailpit, Composer and Adminer from their official sources (about 350 MB), or use packages already on this computer."));
            ui.horizontal(|ui| {
                if ui.add_enabled(self.download.is_none(), primary(t("Başlangıç paketini kur", "Install starter bundle"))).clicked() { self.install_starter(); }
                if ui.button(t("Var olan bin klasörünü bağla…", "Link an existing bin folder…")).clicked() { self.link_folder(); }
            });
            dim(ui, t("Laragon kullanıyorsanız C:\\laragon\\bin klasörünü bağlayabilirsiniz. Bağlanan klasörlere hiçbir şey yazılmaz.",
                "Coming from Laragon? Link C:\\laragon\\bin. Nothing is ever written to linked folders."));
        });
    }

    pub fn link_folder(&mut self) {
        if let Some(d) = rfd::FileDialog::new().pick_folder() {
            if self.app.config.external_bins.contains(&d) { return; }
            let before = self.app.packages.len();
            self.app.config.external_bins.push(d.clone());
            self.app.refresh();
            if self.app.packages.len() == before {
                self.app.config.external_bins.retain(|x| x != &d);
                self.app.refresh();
                self.error = Some(t("Bu klasörde tanınan bir paket yok. İçinde php, apache, mysql gibi klasörler olan bin klasörünü seçin.",
                    "No known package in this folder. Pick the bin folder that contains php, apache, mysql and so on.").into());
            } else { self.save(); }
        }
    }

    pub fn notices(&mut self, ui: &mut egui::Ui) {
        // The sites page shows the first inside the lines, and the shortcut has nothing to do with sites.
        let sites = self.page == Page::Sites;
        if !sites { self.php_notices(ui); }
        if !sites && let Err(e) = self.hotkey.as_ref().map(|_| ()).map_err(Clone::clone) {
            banner(ui, AMBER, |ui| { ui.label(e); if ui.button(t("Kısayolu değiştir", "Change shortcut")).clicked() { self.open_settings(super::settings::Section::Keys); } });
        }
        for s in &self.app.sites {
            let Some(want) = s.php.as_ref().filter(|w| !self.app.packages.iter().any(|p| p.kind == "php" && p.name == **w)) else { continue };
            let now = webconf::site_php(&self.app, Some(s)).map(|p| p.version()).unwrap_or_default();
            banner(ui, AMBER, |ui| ui.label(format!("{}: PHP {} {} {now}", s.host, packages::version_in(want).unwrap_or(want.clone()), t("kurulu değil, şimdilik kullanılan:", "is not installed, using for now:"))));
        }
        self.runtime_notice(ui);
        for (id, port, who) in self.status.conflicts.clone() {
            if self.busy.is_some() { break; }
            banner(ui, AMBER, |ui| row(ui, |ui| { ui.label(format!("{} {port} {} {who} ({id})", t("Port", "Port"), t("dolu, kullanan:", "is in use by"))); }, |ui| {
                let web = id == "apache" || id == "nginx";
                let (http, https) = [(8080, 8443), (8081, 8444), (8090, 8453)].into_iter().find(|p| port_conflict(p.0).or(port_conflict(p.1)).is_none()).unwrap_or((8080, 8443));
                if web && ui.button(if sunucuk::i18n::is_turkish() { format!("{http} / {https} kullan") } else { format!("Use {http} / {https}") }).clicked() {
                    let mut c = self.app.config.clone();
                    (c.ports.http, c.ports.https) = (http, https);
                    self.apply_config(c);
                }
                if !web && ui.button(t("Portu değiştir", "Change port")).clicked() { self.open_settings(super::settings::Section::Advanced); }
            }));
        }
        if !self.status.hosts_ok && self.busy.is_none() {
            banner(ui, AMBER, |ui| row(ui, |ui| { ui.label(t("Site adresleri hosts dosyasında güncel değil.", "Site addresses are not up to date in the hosts file.")); }, |ui| {
                if ui.button(t("Güncelle (yönetici izni ister)", "Update (needs administrator)")).clicked() { self.apply_hosts(); }
            }));
        }
        if let Some(why) = &self.backup.trouble {
            let mut go = false;
            banner(ui, RED, |ui| row(ui, |ui| { ui.add(egui::Label::new(format!("{} {}", t("Son yedekleme sorunlu:", "The last backup had problems:"), why.lines().next().unwrap_or(""))).truncate()).on_hover_text(why); }, |ui| go = ui.button(t("Göster", "Show")).clicked()));
            if go { self.open_page(Page::Backup); }
        }
        if self.app.config.lan_access {
            banner(ui, AMBER, |ui| ui.label(t("Ağ erişimi açık: aynı ağdaki cihazlar sitelerinizi görebilir.", "Network access is on: devices on your network can open your sites.")));
        }
    }

    // ---- Dialogs --------------------------------------------------------------------------

    fn overlays(&mut self, ctx: egui::Context) {
        let now = Instant::now();
        self.toasts.retain(|t| t.until > now);
        if !self.toasts.is_empty() {
            egui::Area::new(egui::Id::unique("toasts")).anchor(egui::Align2::RIGHT_BOTTOM, [-18.0, -18.0]).order(egui::Order::Foreground).show(&ctx, |ui| for t in &self.toasts {
                egui::Frame::new().fill(if t.error { RED } else { GREEN }).corner_radius(8).inner_margin(Margin::symmetric(14, 9)).show(ui, |ui| {
                    ui.set_max_width(380.0);
                    ui.label(RichText::new(&t.text).color(Color32::from_rgb(12, 16, 22)));
                });
            });
            ctx.request_repaint_after(Duration::from_millis(500));
        }
        if let Some(e) = self.error.clone() {
            let mut tell = false;
            let m = egui::Modal::new(egui::Id::unique("error")).show(&ctx, |ui| {
                ui.set_width(520.0);
                ui.label(bold(t("Bir sorun var", "Something went wrong")).size(18.0));
                ScrollArea::vertical().max_height(300.0).show(ui, |ui| ui.add(egui::Label::new(&e).wrap().selectable(true)));
                ui.horizontal(|ui| {
                    let close = ui.add(primary(t("Tamam", "OK"))).clicked();
                    if ui.button(t("Kopyala", "Copy")).clicked() { ui.ctx().copy_text(e.clone()); }
                    if e.contains(sunucuk::vcrt::PAGE) && ui.button(t("Microsoft'un sayfasını aç", "Open Microsoft's page")).clicked() { sunucuk::win::shell_open(sunucuk::vcrt::PAGE); }
                    tell = ui.button(t("Sorun bildir…", "Report a problem…")).clicked();
                    close
                }).inner
            });
            if m.inner || tell || m.should_close() { self.error = None; }
            if tell { self.open_report(Some(e)); }
        }
        self.manage_window(&ctx);
        self.site_windows(&ctx);
        self.project_windows(&ctx);
        self.git_window(&ctx);
        self.backup_windows(&ctx);
        self.report_windows(&ctx);
        self.own_window(&ctx);
        self.database_windows(&ctx);
        if let Some(p) = self.form.remove.clone() {
            let m = egui::Modal::new(egui::Id::unique("remove")).show(&ctx, |ui| {
                ui.set_width(440.0);
                ui.label(bold(format!("{} {}", p.name, t("kaldırılsın mı?", "- remove it?"))).size(18.0));
                dim(ui, t("Program dosyaları silinir. Veritabanlarınız ve projeleriniz yerinde kalır.", "The program files are deleted. Your databases and projects stay."));
                ui.monospace(p.dir.display().to_string());
                ui.horizontal(|ui| (ui.add(egui::Button::new(bold(t("Kaldır", "Remove")).color(Color32::WHITE)).fill(Color32::from_rgb(180, 52, 52))).clicked(), ui.button(t("Vazgeç", "Cancel")).clicked())).inner
            });
            let (yes, no) = m.inner;
            if yes {
                let in_use = self.status.pids.keys().any(|id| id == p.kind || *id == format!("php:{}", p.name));
                if in_use { self.error = Some(t("Önce servisi durdurun.", "Stop the service first.").into()); }
                else if !p.external && p.dir.starts_with(self.app.paths.bin()) && p.dir != self.app.paths.bin() {
                    let dir = p.dir.clone();
                    self.later(move |_| std::fs::remove_dir_all(dir).map_err(anyhow::Error::from), |ui, r| {
                        if ui.check(r).is_some() { ui.toast(t("Kaldırıldı", "Removed")); }
                        ui.publish();
                    });
                }
            }
            if yes || no || m.should_close() { self.form.remove = None; }
        }
    }
}
