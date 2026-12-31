//! Windows of the sites page: new project (also from a backup), site settings, trusting the certificate, own virtual host.
use super::{Msg, Ui, pages::row, sites::{logo, mark}, theme::*};
use eframe::egui::{self, Align, Align2, FontFamily, FontId, Layout, RichText, ScrollArea, Sense, Stroke, vec2};
use std::path::PathBuf;
use sunucuk::{db, i18n::t, import::{self, Dump, Plan}, packages, quickapp, sites, ssl, webconf};

/// What the "from a backup" side of the new project window holds.
#[derive(Default)]
pub struct Backup {
    path: Option<PathBuf>,
    /// Goes up with every choice, so an answer about an earlier one is dropped.
    turn: u32,
    plan: Option<Result<Box<Plan>, String>>,
    /// Dump picked outside the backup.
    own: Option<Dump>,
    /// Which dump to import; None leaves the data out.
    dump: Option<usize>,
    node: bool,
}

impl Ui {
    pub fn site_windows(&mut self, ctx: &egui::Context) {
        if self.form.new_open { self.new_window(ctx); }
        if self.form.editing.is_some() { self.settings_window(ctx); }
        if self.form.ask_trust { self.trust_window(ctx); }
        if self.sites.vhost.is_some() { self.vhost_window(ctx); }
        self.laragon_window(ctx);
    }

    pub fn window<R>(ctx: &egui::Context, id: &str, width: f32, add: impl FnOnce(&mut egui::Ui) -> R) -> egui::ModalResponse<R> {
        egui::Modal::new(egui::Id::unique(id)).frame(egui::Frame::popup(&ctx.global_style()).inner_margin(18).corner_radius(12)).show(ctx, |ui| { ui.set_width(width); add(ui) })
    }

    fn new_window(&mut self, ctx: &egui::Context) {
        if self.form.apps.is_empty() { self.form.apps = quickapp::load(&self.app.paths.quickapps()).unwrap_or_default(); }
        let mut close = false;
        let m = Self::window(ctx, "newsite", 560.0, |ui| {
            row(ui, |ui| { ui.label(bold(t("Yeni proje", "New project")).size(18.0)); }, |ui| close |= icon_button(ui, ico::CLOSE, "", false, vec2(0.0, 0.0)).on_hover_text(t("Kapat", "Close")).clicked());
            ui.add_space(6.0);
            if self.form.creating {
                ui.horizontal(|ui| { ui.spinner(); ui.label(bold(format!("{} {}", self.form.new_name, t("oluşturuluyor…", "is being created…")))); });
                dim(ui, t("Birkaç dakika sürebilir. Pencereyi kapatırsanız arkada devam eder.", "This can take a few minutes. It goes on in the background if you close this window."));
                ui.add_space(4.0);
                for l in self.log.iter().rev().take(8).rev() { ui.add(egui::Label::new(RichText::new(l).monospace().small().color(tones(ui).dim)).truncate()); }
                return;
            }
            let half = vec2((ui.available_width() - 8.0) / 2.0, 34.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                for (b, name) in [(false, t("Sıfırdan", "From scratch")), (true, t("Yedekten", "From a backup"))] {
                    let on = self.form.from_backup == b;
                    let text = if on { bold(name) } else { RichText::new(name) };
                    if ui.add_sized(half, egui::Button::new(text).fill(if on { EMBER.gamma_multiply(0.18) } else { egui::Color32::TRANSPARENT }).stroke(Stroke::new(1.0, if on { EMBER } else { tones(ui).line }))).clicked() { self.form.from_backup = b; }
                }
            });
            ui.add_space(8.0);
            if self.form.from_backup { self.backup_form(ui); return; }
            let f = &mut self.form;
            f.app_index = f.app_index.min(f.apps.len().saturating_sub(1));
            let w = (ui.available_width() - 16.0) / 3.0;
            ScrollArea::vertical().max_height(264.0).show(ui, |ui| for (n, line) in f.apps.chunks(3).enumerate() {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    for (i, a) in line.iter().enumerate() {
                        let i = n * 3 + i;
                        let (r, resp) = ui.allocate_exact_size(vec2(w, 44.0), Sense::click());
                        let on = f.app_index == i;
                        resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, on, &a.title));
                        let (fill, edge) = if on { (EMBER.gamma_multiply(0.16), EMBER) } else { (tones(ui).card, if resp.hovered() || resp.has_focus() { EMBER.gamma_multiply(0.6) } else { tones(ui).line }) };
                        ui.painter().rect(r, 9.0, fill, Stroke::new(1.0, edge), egui::StrokeKind::Inside);
                        let mut u = ui.new_child(egui::UiBuilder::new().id_salt(("app", i)).max_rect(r.shrink2(vec2(10.0, 4.0))).layout(Layout::left_to_right(Align::Center)));
                        mark(&mut u, match a.kind.as_str() { "laravel" => Some("laravel"), "git" => Some("git"), "command" if a.command.contains("npm ") || a.command.contains("npx ") => Some("nodejs"), "command" | "zip" | "blank" => Some("php"), _ => None });
                        let (tr, _) = u.allocate_exact_size(vec2(u.available_width(), 30.0), Sense::hover());
                        u.painter().with_clip_rect(tr).text(tr.left_center() + vec2(2.0, 0.0), Align2::LEFT_CENTER, a.title.trim_start_matches("Laravel + "), FontId::new(13.5, if on { FontFamily::Name("bold".into()) } else { FontFamily::Proportional }), u.visuals().text_color());
                        if resp.on_hover_text(&a.title).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() { f.app_index = i; f.version = 0; }
                    }
                });
            });
            ui.add_space(8.0);
            let Some(q) = f.apps.get(f.app_index).cloned() else { dim(ui, t("etc/quickapps.toml okunamadı", "etc/quickapps.toml could not be read")); return };
            if q.kind == "git" {
                dim(ui, t("Git adresi", "Git URL"));
                ui.add(egui::TextEdit::singleline(&mut f.git_url).hint_text("https://github.com/…").desired_width(f32::INFINITY).margin(vec2(10.0, 8.0)));
            }
            let (picked, wait) = self.version_box(ui, &q);
            let f = &mut self.form;
            dim(ui, t("Proje adı", "Project name"));
            let field = ui.add(egui::TextEdit::singleline(&mut f.new_name).hint_text(t("proje-adi", "project-name")).desired_width(f32::INFINITY).margin(vec2(10.0, 8.0)));
            let valid = quickapp::valid_name(&f.new_name);
            let taken = self.app.config.www(&self.app.paths).join(&f.new_name).exists();
            if f.new_name.is_empty() { dim(ui, t("Küçük harf, rakam ve tire kullanın.", "Use lowercase letters, digits and hyphens.")); }
            else if !valid { ui.colored_label(RED, t("Yalnızca a-z, 0-9 ve - olabilir.", "Only a-z, 0-9 and - are allowed.")); }
            else if taken { ui.colored_label(RED, t("Bu adda bir klasör zaten var.", "A folder with this name already exists.")); }
            else { dim(ui, format!("{} {}", t("Adresi:", "Address:"), sites::url(&self.app.config.hostname.replace("{name}", &sites::slug(&f.new_name)), &self.app.config).trim_end_matches('/'))); }
            if q.kind == "laravel" {
                ui.add_space(6.0);
                let server = db::current(&self.app).ok().map(|p| packages::kind(p.kind).map_or(p.kind, |k| k.title));
                ui.horizontal(|ui| {
                    ui.label(t("Veritabanı", "Database"));
                    ui.selectable_value(&mut f.use_sql, false, "SQLite");
                    if let Some(s) = server { ui.selectable_value(&mut f.use_sql, true, s); } else { f.use_sql = false; }
                });
                ui.checkbox(&mut f.npm, t("npm paketlerini kur ve ön yüzü derle", "Install npm packages and build the front end"));
            }
            if picked.as_ref().is_some_and(|v| f.refused.as_ref().is_some_and(|r| r.0 == q.title && r.1 == v.id)) {
                ui.add_space(6.0);
                ui.colored_label(AMBER, quickapp::refused());
                ui.checkbox(&mut f.insecure, t("Yine de kur; yalnızca bu bilgisayarda kullanacağım", "Install it all the same; I will only use it on this computer"));
            } else { f.insecure = false; }
            ui.add_space(10.0);
            let ok = valid && !taken && !wait && self.download.is_none() && (q.kind != "git" || !f.git_url.trim().is_empty());
            let enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if ui.add_enabled_ui(ok, |ui| ui.add_sized(vec2(ui.available_width(), 36.0), primary(t("Oluştur", "Create"))).clicked()).inner || (enter && ok) { self.create_project(q, picked); }
        });
        if close || m.should_close() {
            self.form.new_open = false;
            if !self.form.creating { self.clear_backup(); }
        }
    }

    /// Version to start from, the newest unless another is picked. Also tells whether the list is still loading.
    fn version_box(&mut self, ui: &mut egui::Ui, q: &quickapp::QuickApp) -> (Option<quickapp::Version>, bool) {
        if ["git", "blank"].contains(&q.kind.as_str()) { return (None, false); }
        if !self.form.versions.contains_key(&q.title) {
            self.form.versions.insert(q.title.clone(), None);
            let (tx, ctx, q) = (self.tx.clone(), self.ctx.clone(), q.clone());
            std::thread::spawn(move || { let r = quickapp::versions(&q).map_err(|e| format!("{e:#}")); let _ = tx.send(Msg::Versions(q.title, r)); ctx.request_repaint_of(egui::ViewportId::ROOT); });
        }
        let known = self.form.versions.get(&q.title).cloned().flatten();
        if known.as_ref().is_some_and(|r| r.as_ref().is_ok_and(|l| l.is_empty())) { return (None, false); }
        dim(ui, t("Sürüm", "Version"));
        match known {
            None => { ui.horizontal(|ui| { ui.set_height(30.0); ui.spinner(); dim(ui, t("Sürümler alınıyor…", "Fetching versions…")); }); (None, true) }
            Some(Err(e)) => {
                let mut again = false;
                ui.horizontal(|ui| { ui.set_height(30.0); ui.label(t("Liste alınamadı, en güncel sürüm denenecek.", "The list is not available; the newest version will be tried.")).on_hover_text(e); again = ui.button(t("Yeniden dene", "Try again")).clicked(); });
                if again { self.form.versions.remove(&q.title); }
                (None, false)
            }
            Some(Ok(l)) => {
                self.form.version = self.form.version.min(l.len() - 1);
                let name = |i: usize| if i == 0 { format!("{} ({})", l[0].label, t("en güncel", "newest")) } else { l[i].label.clone() };
                ui.horizontal(|ui| {
                    egui::ComboBox::from_id_salt("appversion").width(260.0).selected_text(name(self.form.version)).show_ui(ui, |ui| for i in 0..l.len() { ui.selectable_value(&mut self.form.version, i, name(i)); });
                    let v = &l[self.form.version];
                    if !q.command.starts_with("np") { self.php_note(ui, &v.need()); }
                });
                (l.get(self.form.version).cloned(), false)
            }
        }
    }

    /// Which PHP a project will get.
    fn php_note(&self, ui: &mut egui::Ui, need: &sunucuk::need::Need) {
        match need.installed(&self.app) {
            Some(p) => { dim(ui, format!("PHP {} {}", p.version(), t("ile çalışacak", "will run it"))); }
            None => { ui.colored_label(AMBER, format!("{} {}", need.label(), t("de indirilecek", "will be downloaded too"))); }
        }
    }

    // ---- From a backup ---------------------------------------------------------------------

    pub fn clear_backup(&mut self) {
        if let Some(Ok(p)) = &self.form.backup.plan { p.discard(); }
        self.form.backup = Backup { turn: self.form.backup.turn + 1, ..Default::default() };
    }

    pub fn look_into(&mut self, path: PathBuf) {
        self.clear_backup();
        let turn = self.form.backup.turn;
        self.form.backup.path = Some(path.clone());
        let (app, tx, ctx) = (self.app.clone(), self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || { let _ = tx.send(Msg::Plan(turn, import::inspect(&app, &path).map(Box::new).map_err(|e| format!("{e:#}")))); ctx.request_repaint_of(egui::ViewportId::ROOT); });
    }

    pub fn got_plan(&mut self, turn: u32, r: Result<Box<Plan>, String>) {
        if turn != self.form.backup.turn { if let Ok(p) = r { p.discard(); } return; }
        if let Ok(p) = &r {
            let www = self.app.config.www(&self.app.paths);
            let base = if quickapp::valid_name(&p.name) { p.name.clone() } else { "proje".into() };
            self.form.new_name = (1..).map(|i| if i == 1 { base.clone() } else { format!("{base}-{i}") }).find(|n| !www.join(n).exists()).unwrap_or(base);
            self.form.npm = p.npm && !p.built;
            self.form.backup.node = import::has_node(&self.app);
            self.form.backup.dump = (!p.dumps.is_empty()).then_some(0);
        }
        self.form.backup.plan = Some(r);
    }

    fn backup_form(&mut self, ui: &mut egui::Ui) {
        let half = vec2((ui.available_width() - 8.0) / 2.0, 40.0);
        let mut pick = None;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            if icon_button(ui, ico::FOLDER, t("Klasör seç…", "Choose folder…"), false, half).clicked() { pick = rfd::FileDialog::new().pick_folder(); }
            if icon_button(ui, ico::BOX, t("Zip / arşiv seç…", "Choose archive…"), false, half).clicked() { pick = rfd::FileDialog::new().add_filter(t("Arşiv", "Archive"), &["zip", "tar", "gz", "tgz", "7z", "rar"]).pick_file(); }
        });
        if pick.is_none() { pick = ui.input(|i| i.raw.dropped_files.first().map(|f| f.path().to_path_buf()).filter(|p| !p.as_os_str().is_empty())); }
        if let Some(p) = pick { self.look_into(p); }
        let Some(path) = self.form.backup.path.clone() else {
            dim(ui, t("Eski projenizin klasörünü ya da arşivini seçin, isterseniz pencereye sürükleyin. Türünü, sürümünü, uygun PHP'yi ve veritabanı dökümünü kendisi bulur. Yedeğinize dokunulmaz.",
                "Choose the folder or archive of your old project, or drop it here. Its kind, version, a suitable PHP and the database dump are found for you. The backup itself is not changed."));
            ui.add_space(4.0);
            if icon_button(ui, ico::DOWNLOAD, t("Laragon'dan taşı…", "Move from Laragon…"), false, vec2(ui.available_width(), 36.0)).on_hover_text(t("Projeleri veritabanlarıyla birlikte topluca alır", "Brings all projects with their databases")).clicked() { self.form.new_open = false; self.open_laragon(None); }
            return;
        };
        ui.add(egui::Label::new(RichText::new(path.display().to_string()).monospace().size(12.0).color(tones(ui).dim)).truncate());
        let plan = match &self.form.backup.plan {
            None => { ui.horizontal(|ui| { ui.spinner(); ui.label(t("İnceleniyor…", "Looking inside…")); }); return; }
            Some(Err(e)) => { ui.colored_label(RED, e); return; }
            Some(Ok(p)) => p.clone(),
        };
        card(ui, |ui| {
            row(ui, |ui| { mark(ui, logo(plan.framework)); ui.label(bold(format!("{} {}", plan.framework, plan.version.as_deref().unwrap_or(""))).size(15.0)); }, |ui| self.php_note(ui, &plan.need));
            let mut facts = vec![format!("{} {}", t("İstediği:", "Needs:"), plan.need.label())];
            if plan.framework == "Laravel" {
                facts.push(if plan.vendor { t("vendor yedekte var", "vendor is included") } else { t("Composer paketleri kurulacak", "Composer packages will be installed") }.into());
                facts.push(if plan.env { t(".env uyarlanacak", ".env will be adapted") } else { t(".env oluşturulacak", ".env will be created") }.into());
            }
            dim(ui, facts.join(" · "));
        });
        ui.add_space(4.0);
        dim(ui, t("Veritabanı", "Database"));
        let mut all = plan.dumps.clone();
        all.extend(self.form.backup.own.clone());
        let show = |d: &Dump| format!("{} ({})", d.file.rsplit(['/', '\\']).next().unwrap_or(&d.file), if d.size > 1 << 20 { format!("{:.1} MB", d.size as f64 / 1048576.0) } else { format!("{} KB", d.size.div_ceil(1024)) });
        ui.horizontal(|ui| {
            let none = t("Aktarma", "Leave out");
            egui::ComboBox::from_id_salt("dump").width(320.0).selected_text(self.form.backup.dump.and_then(|i| all.get(i)).map_or(none.into(), show)).show_ui(ui, |ui| {
                ui.selectable_value(&mut self.form.backup.dump, None, none);
                for (i, d) in all.iter().enumerate() { ui.selectable_value(&mut self.form.backup.dump, Some(i), show(d)).on_hover_text(&d.file); }
            });
            if ui.button(t(".sql seç…", "Choose .sql…")).clicked() && let Some(f) = rfd::FileDialog::new().add_filter("sql", &["sql", "gz"]).pick_file() {
                let r = import::dump_file(&f);
                if let Some(d) = self.check(r) { self.form.backup.own = Some(d); self.form.backup.dump = Some(plan.dumps.len()); }
            }
        });
        let dump = self.form.backup.dump.and_then(|i| all.get(i)).cloned();
        let trouble = dump.as_ref().and_then(|d| import::dump_problem(&self.app, d));
        if let Some(why) = &trouble {
            let kind = if dump.as_ref().is_some_and(|d| d.pg) { "postgresql" } else if self.app.active("mysql").is_some() { "mysql" } else { "mariadb" };
            ui.horizontal(|ui| {
                ui.colored_label(AMBER, why);
                if self.app.active(kind).is_some() && !self.status.pids.contains_key(kind) && ui.add_enabled(self.busy.is_none(), egui::Button::new(t("Başlat", "Start"))).clicked() { self.service(kind.into(), true); }
            });
        }
        ui.add_space(4.0);
        dim(ui, t("Proje adı", "Project name"));
        ui.add(egui::TextEdit::singleline(&mut self.form.new_name).desired_width(f32::INFINITY).margin(vec2(10.0, 8.0)));
        let valid = quickapp::valid_name(&self.form.new_name);
        let taken = valid && self.app.config.www(&self.app.paths).join(&self.form.new_name).exists();
        if !valid { ui.colored_label(RED, t("Yalnızca a-z, 0-9 ve - olabilir.", "Only a-z, 0-9 and - are allowed.")); }
        else if taken { ui.colored_label(RED, t("Bu adda bir klasör zaten var.", "A folder with this name already exists.")); }
        else { dim(ui, format!("{} {}", t("Adresi:", "Address:"), sites::url(&self.app.config.hostname.replace("{name}", &sites::slug(&self.form.new_name)), &self.app.config).trim_end_matches('/'))); }
        if plan.framework == "Laravel" && plan.npm { ui.checkbox(&mut self.form.npm, t("npm paketlerini kur ve ön yüzü derle", "Install npm packages and build the front end")); }
        if plan.framework == "Laravel" && plan.npm && !plan.built && (!self.form.npm || !self.form.backup.node) { ui.colored_label(AMBER, import::no_front_end()); }
        ui.add_space(8.0);
        let ok = valid && !taken && trouble.is_none() && self.download.is_none();
        if ui.add_enabled_ui(ok, |ui| ui.add_sized(vec2(ui.available_width(), 36.0), primary(t("İçe aktar", "Import"))).clicked()).inner {
            self.form.creating = true;
            let (name, npm) = (self.form.new_name.clone(), self.form.npm);
            let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
            self.job(None, Some(t("Proje içe aktarıldı", "Project imported")), move |mut a, _| {
                let m = std::sync::Mutex::new(tx);
                import::run(&mut a, &plan, &name, dump.as_ref(), npm, &|l| { let _ = m.lock().unwrap().send(Msg::Log(l)); ctx.request_repaint(); })
            });
        }
    }

    fn create_project(&mut self, q: quickapp::QuickApp, version: Option<quickapp::Version>) {
        self.form.creating = true;
        let (name, opt) = (self.form.new_name.clone(), quickapp::Options { git_url: self.form.git_url.trim().into(), use_sql: self.form.use_sql, npm: self.form.npm, insecure: self.form.insecure, version });
        self.form.asked = opt.version.as_ref().map(|v| (q.title.clone(), v.id.clone()));
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        self.job(None, Some(t("Proje oluşturuldu", "Project created")), move |a, _| {
            let m = std::sync::Mutex::new(tx);
            quickapp::create(&a, &q, &name, &opt, &|l| { let _ = m.lock().unwrap().send(Msg::Log(l)); ctx.request_repaint(); })
        });
    }

    fn settings_window(&mut self, ctx: &egui::Context) {
        let Some((name, mut c, mut aliases)) = self.form.editing.clone() else { return };
        let Some(s) = self.app.sites.iter().find(|s| s.name == name).cloned() else { self.form.editing = None; return };
        let (mut close, mut save) = (false, false);
        let m = Self::window(ctx, "siteset", 500.0, |ui| {
            row(ui, |ui| { mark(ui, logo(s.framework)); ui.label(bold(&s.name).size(18.0)); dim(ui, &s.host); }, |ui| close |= icon_button(ui, ico::CLOSE, "", false, vec2(0.0, 0.0)).on_hover_text(t("Kapat", "Close")).clicked());
            ui.add_space(8.0);
            let field = |ui: &mut egui::Ui, name: &str, note: &str, hint: &str, v: &mut String| {
                ui.label(name);
                ui.add(egui::TextEdit::singleline(v).hint_text(hint).desired_width(f32::INFINITY).margin(vec2(10.0, 7.0)));
                ui.label(RichText::new(note).size(12.5).color(tones(ui).dim));
                ui.add_space(6.0);
            };
            field(ui, t("Ek adresler", "Extra addresses"), t("Aynı siteyi açan başka adlar. Virgülle ayırın.", "Other names for the same site, separated by commas."), "api.site.test, admin.site.test", &mut aliases);
            let mut root = c.root.clone().unwrap_or_default();
            let auto = s.root.strip_prefix(&s.dir).ok().map(|p| p.display().to_string()).filter(|p| !p.is_empty()).unwrap_or("/".into());
            field(ui, t("Yayın klasörü", "Document root"), t("Boş bırakırsanız kendiliğinden bulunur.", "Found automatically if left empty."), &auto, &mut root);
            c.root = Some(root).filter(|r| !r.is_empty());
            let mut proxy = c.proxy.clone().unwrap_or_default();
            field(ui, t("Uygulamaya yönlendir", "Proxy to an app"), t("Node.js, Python gibi kendi portunda çalışan uygulamalar için.", "For apps with a port of their own, such as Node.js or Python."), "http://127.0.0.1:3000", &mut proxy);
            c.proxy = Some(proxy).filter(|r| !r.is_empty());
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                save = ui.add_enabled(self.busy.is_none(), primary(t("Kaydet", "Save")).min_size(vec2(110.0, 34.0))).clicked();
                close |= ui.add(egui::Button::new(t("Vazgeç", "Cancel")).min_size(vec2(90.0, 34.0))).clicked();
            });
        });
        if close || m.should_close() { self.form.editing = None; return; }
        self.form.editing = Some((name.clone(), c.clone(), aliases.clone()));
        if !save { return; }
        let names: Vec<String> = aliases.split([',', ' ']).map(|a| a.trim().to_lowercase()).filter(|a| !a.is_empty()).collect();
        if let Some(bad) = names.iter().find(|a| !sunucuk::hosts::valid_hostname(a)) { self.error = Some(format!("{}: {bad}", t("Geçersiz adres", "Invalid address"))); return; }
        let trim = |v: Option<String>| v.map(|r| r.trim().to_string()).filter(|r| !r.is_empty());
        let (root, proxy) = (trim(c.root), trim(c.proxy));
        if proxy.as_deref().is_some_and(|p| !sites::valid_proxy(p)) { self.error = Some(t("Yönlendirme adresi http:// ile başlamalı", "The proxy address must start with http://").into()); return; }
        if root.as_deref().is_some_and(|r| !s.dir.join(r).is_dir()) { self.error = Some(format!("{}: {}", t("Bu klasör projede yok", "The project has no such folder"), root.unwrap_or_default())); return; }
        self.form.editing = None;
        // Only what this window shows, so PHP or HTTPS changed meanwhile stays.
        self.change_site(&name, |c| (c.aliases, c.root, c.proxy) = (names, root, proxy));
        self.toast(t("Kaydedildi", "Saved"));
    }

    fn trust_window(&mut self, ctx: &egui::Context) {
        let (mut yes, mut no) = (false, false);
        let m = Self::window(ctx, "trust", 460.0, |ui| {
            ui.horizontal(|ui| { let (r, _) = ui.allocate_exact_size(vec2(24.0, 24.0), Sense::hover()); paint_icon(ui.painter(), r.center(), ico::LOCK, 18.0, EMBER); ui.label(bold(t("Son bir adım", "One last step")).size(18.0)); });
            ui.label(t("HTTPS açıldı ama tarayıcı henüz bu bilgisayarın sertifikasını tanımıyor, \"bağlantınız gizli değil\" uyarısı verir. Bir kez güvenmeniz yeter, sonraki siteler için de geçerli olur.",
                "HTTPS is on, but the browser does not know this computer's certificate yet and will warn you. Trusting it once is enough for all your sites."));
            dim(ui, t("Windows onay soracak. Anahtar yalnızca bu bilgisayarda kalır. Ayarlar'dan geri alabilirsiniz.", "Windows will ask you to confirm. The key stays on this computer. You can undo this in Settings."));
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                yes = ui.add(primary(t("Sertifikaya güven", "Trust the certificate")).min_size(vec2(160.0, 34.0))).clicked();
                no = ui.add(egui::Button::new(t("Şimdi değil", "Not now")).min_size(vec2(100.0, 34.0))).clicked();
            });
        });
        if yes {
            let tx = self.tx.clone();
            self.job(None, None, move |a, _| { let r = ssl::trust_ca(&a.paths); let _ = tx.send(Msg::Trusted(ssl::is_trusted(&a.paths))); r });
        }
        if yes || no || m.should_close() { self.form.ask_trust = false; }
    }

    /// Before the first edit of a virtual host: what is generated would be overwritten, so the site gets a file of its own.
    fn vhost_window(&mut self, ctx: &egui::Context) {
        let Some(s) = self.sites.vhost.as_ref().and_then(|n| self.app.sites.iter().find(|s| s.name == *n)).cloned() else { self.sites.vhost = None; return };
        let (auto, own) = webconf::vhost_files(&self.app, &s);
        let name = |p: &std::path::Path| p.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let (mut edit, mut look, mut no) = (false, false, false);
        let m = Self::window(ctx, "vhost", 500.0, |ui| {
            ui.label(bold(t("Sanal hostu düzenle", "Edit the virtual host")).size(18.0));
            ui.label(format!("{} {}", name(&auto), t("dosyasını Sunucuk yazar ve her yenilemede baştan oluşturur. Değişiklikleriniz kalsın diye bu site için size ait bir dosya açılır:", "is written by Sunucuk and rewritten on every reload. To keep your changes, this site gets a file of its own:")));
            ui.monospace(name(&own));
            dim(ui, t("Bundan sonra bu sitenin PHP, HTTPS, adres ve açma/kapama ayarları dosyaya yansımaz, onları orada siz değiştirirsiniz. Kaydettikten sonra \"…\" menüsünden web sunucusunu yenileyin. Aynı menüden Sunucuk'un dosyasına dönebilirsiniz.",
                "From then on this site's PHP, HTTPS, address and on/off settings no longer reach the file; you change them there. After saving, reload the web server from the \"…\" menu. The same menu brings Sunucuk's file back."));
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let ok = s.enabled && self.busy.is_none();
                edit = ui.add_enabled(ok, primary(t("Dosyamı oluştur ve aç", "Create my file and open it")).min_size(vec2(180.0, 34.0))).on_disabled_hover_text(t("Önce siteyi açın.", "Turn the site on first.")).clicked();
                look = ui.add_enabled(auto.is_file(), egui::Button::new(t("Yalnızca bak", "Just look")).min_size(vec2(110.0, 34.0))).on_disabled_hover_text(t("Dosya, servisler ilk kez başlayınca oluşur.", "The file appears once the services have started.")).clicked();
                no = ui.add(egui::Button::new(t("Vazgeç", "Cancel")).min_size(vec2(90.0, 34.0))).clicked();
            });
        });
        if look { self.edit_file(&auto); }
        if edit { self.later(move |app| webconf::own_vhost(&app, &s), |ui, r| { ui.sites.forget(); if let Some(f) = ui.check(r) { ui.edit_file(&f); } }); }
        if edit || look || no || m.should_close() { self.sites.vhost = None; }
    }
}
