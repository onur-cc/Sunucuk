//! The Laravel page's side panel, and small drawings only that page uses.
use super::{Ui, kit::*, laravel::Spot, theme::*};
use eframe::egui::{self, Align, Align2, Color32, FontId, Layout, Rect, RichText, ScrollArea, Sense, Shape, Stroke, StrokeKind, pos2, vec2};
use sunucuk::{artisan::Ready, env, i18n::t, laravel, packages::version_key, sites::Site, win};

/// Icons the Windows font does not have.
pub const SPROUT: &str = "sprout";
pub const ROCKET: &str = "rocket";
pub const NODES: &str = "nodes";
pub const PROMPT: &str = "prompt";
pub const CUBE: &str = "cube";
pub const BARS: &str = "bars";
const OPEN_BOOK: &str = "\u{E736}";
pub const STOPWATCH: &str = "\u{E916}";

/// Colour of things that are off, on either background.
pub const GREY: Color32 = Color32::from_rgb(140, 134, 132);

pub fn art(p: &egui::Painter, c: egui::Pos2, glyph: &str, size: f32, color: Color32) {
    let s = Stroke::new((size / 14.0).max(1.2), color);
    let at = |x: f32, y: f32| c + vec2(x, y) * size;
    let curve = |a: (f32, f32), b: (f32, f32), d: (f32, f32)| (0..=12).map(|i| {
        let (t, u) = (i as f32 / 12.0, 1.0 - i as f32 / 12.0);
        at(u * u * a.0 + 2.0 * u * t * b.0 + t * t * d.0, u * u * a.1 + 2.0 * u * t * b.1 + t * t * d.1)
    }).collect::<Vec<_>>();
    let path = |parts: &[[(f32, f32); 3]]| { p.add(Shape::line(parts.iter().flat_map(|q| curve(q[0], q[1], q[2])).collect(), s)); };
    match glyph {
        SPROUT => {
            path(&[[(0.0, 0.48), (0.0, 0.2), (0.0, -0.02)]]);
            path(&[[(0.0, 0.08), (-0.06, -0.26), (-0.44, -0.28)], [(-0.44, -0.28), (-0.40, 0.08), (0.0, 0.08)]]);
            path(&[[(0.0, -0.02), (0.02, -0.42), (0.44, -0.46)], [(0.44, -0.46), (0.42, -0.04), (0.0, -0.02)]]);
        }
        ROCKET => {
            path(&[[(0.46, -0.46), (0.02, -0.44), (-0.22, 0.02)], [(-0.22, 0.02), (-0.10, 0.10), (-0.02, 0.22)], [(-0.02, 0.22), (0.44, -0.02), (0.46, -0.46)]]);
            path(&[[(-0.10, -0.16), (-0.32, -0.18), (-0.44, 0.04)], [(-0.44, 0.04), (-0.32, 0.0), (-0.22, 0.02)]]);
            path(&[[(0.16, 0.10), (0.18, 0.32), (-0.04, 0.44)], [(-0.04, 0.44), (0.0, 0.32), (-0.02, 0.22)]]);
            path(&[[(-0.26, 0.16), (-0.44, 0.22), (-0.46, 0.46)], [(-0.46, 0.46), (-0.22, 0.44), (-0.16, 0.26)]]);
            p.circle_stroke(at(0.16, -0.16), size * 0.09, s);
        }
        NODES => {
            let (top, l, r) = (at(0.0, -0.32), at(-0.32, 0.32), at(0.32, 0.32));
            for q in [top, l, r] { p.circle_stroke(q, size * 0.13, s); }
            p.line_segment([at(0.0, -0.19), at(0.0, 0.02)], s);
            for x in [-1.0, 1.0] { p.line_segment([at(0.0, 0.02), at(0.24 * x, 0.22)], s); }
        }
        PROMPT => {
            p.add(Shape::line(vec![at(-0.42, -0.30), at(-0.08, 0.0), at(-0.42, 0.30)], s));
            p.line_segment([at(0.04, 0.32), at(0.44, 0.32)], s);
        }
        CUBE => {
            let (top, l, r, mid) = (at(0.0, -0.48), at(-0.42, -0.24), at(0.42, -0.24), at(0.0, 0.0));
            p.add(Shape::closed_line(vec![top, r, at(0.42, 0.24), at(0.0, 0.48), at(-0.42, 0.24), l], s));
            p.add(Shape::line(vec![l, mid, r], s));
            p.line_segment([mid, at(0.0, 0.48)], s);
        }
        BARS => for (x, h) in [(-0.42, 0.35), (-0.14, 0.62), (0.14, 0.5), (0.42, 0.9)] {
            let b = Stroke::new(s.width * 1.5, color);
            p.line_segment([at(x, 0.45), at(x, 0.45 - h)], b);
        },
        g => paint_icon(p, c, g, size, color),
    }
}

/// One line of text at an exact place, with "…" where it does not fit.
pub fn cut(ui: &egui::Ui, left: egui::Pos2, max: f32, text: &str, font: FontId, color: Color32) {
    let mut job = egui::text::LayoutJob::simple_singleline(text.into(), font, color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(max.max(0.0));
    let g = ui.painter().layout_job(job);
    ui.painter().galley(pos2(left.x, left.y - g.size().y / 2.0), g, color);
}

/// How wide `pill` draws this text.
pub fn pill_width(ui: &egui::Ui, text: &str) -> f32 { ui.painter().layout_no_wrap(text.into(), FontId::proportional(12.0), GREY).size().x + 30.0 }

pub fn menu_item(ui: &mut egui::Ui, glyph: &str, text: &str) -> bool {
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), text));
    if resp.hovered() || resp.has_focus() { ui.painter().rect_filled(r, 6.0, ui.visuals().widgets.hovered.weak_bg_fill); }
    let ink = ui.visuals().text_color().gamma_multiply(if ui.is_enabled() { 1.0 } else { 0.4 });
    paint_icon(ui.painter(), pos2(r.left() + 16.0, r.center().y), glyph, 14.0, ink);
    cut(ui, pos2(r.left() + 34.0, r.center().y), r.width() - 40.0, text, FontId::proportional(13.5), ink);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

/// Whether a project can run, as a word and its colour.
pub fn ready_text(r: Ready) -> (&'static str, Color32, &'static str) {
    match r {
        Ready::Yes => (t("Hazır", "Ready"), GREEN, ""),
        Ready::NoPhp => (t("PHP yok", "No PHP"), RED, t("PHP kurulu değil", "PHP is not installed")),
        Ready::NoVendor => (t("Paketler eksik", "No packages"), AMBER, t("Composer paketleri kurulu değil", "Composer packages are not installed")),
        Ready::NoEnv => (t(".env yok", "No .env"), AMBER, t(".env dosyası yok", "There is no .env file")),
        Ready::NoKey => (t("Anahtar yok", "No key"), AMBER, t("APP_KEY boş", "APP_KEY is empty")),
    }
}

const VALUE_W: f32 = 148.0;

/// "Mark  name        value" with the value in a column of its own at the right.
fn line<R>(ui: &mut egui::Ui, mark: Mark, name: &str, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::hover());
    mark.paint(ui, pos2(r.left() + 12.0, r.center().y), 15.0);
    let x = r.right() - VALUE_W;
    cut(ui, pos2(r.left() + 32.0, r.center().y), x - r.left() - 38.0, name, FontId::proportional(13.0), ui.visuals().text_color());
    let mut inner = ui.new_child(egui::UiBuilder::new().id_salt(("line", name)).max_rect(Rect::from_min_max(pos2(x, r.top()), r.max)).layout(Layout::left_to_right(Align::Center)));
    add(&mut inner)
}

/// Value in a box, as wide as the drop-downs below it.
fn value_box(ui: &mut egui::Ui, text: &str, dot: Option<Color32>) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 27.0), Sense::hover());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, text));
    ui.painter().rect(r, 6.0, ui.visuals().widgets.inactive.bg_fill.gamma_multiply(0.7), Stroke::new(1.0, tones(ui).line), StrokeKind::Inside);
    if let Some(c) = dot { ui.painter().circle_filled(pos2(r.left() + 14.0, r.center().y), 4.0, c); }
    let x = r.left() + if dot.is_some() { 25.0 } else { 11.0 };
    cut(ui, pos2(x, r.center().y), r.right() - x - 6.0, text, FontId::proportional(13.0), ui.visuals().text_color());
    resp
}

/// Small bordered button: icon, text, and an arrow when it opens another window.
fn shortcut(ui: &mut egui::Ui, icon: &str, text: &str, outside: bool, width: f32) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(vec2(width, 34.0), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), text));
    let ink = ui.visuals().text_color().gamma_multiply(if ui.is_enabled() { 1.0 } else { 0.4 });
    let hot = resp.hovered() || resp.has_focus();
    ui.painter().rect(r, 7.0, ui.visuals().widgets.inactive.bg_fill.gamma_multiply(0.7), Stroke::new(1.0, if hot { EMBER.gamma_multiply(0.8) } else { tones(ui).line }), StrokeKind::Inside);
    art(ui.painter(), pos2(r.left() + 16.0, r.center().y), icon, 14.0, ink);
    cut(ui, pos2(r.left() + 29.0, r.center().y), r.width() - 49.0, text, FontId::proportional(12.0), ink);
    paint_icon(ui.painter(), pos2(r.right() - 13.0, r.center().y), if outside { ico::OPEN } else { ico::RIGHT }, 10.5, tones(ui).dim);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(text)
}

impl Ui {
    pub fn lara_side(&mut self, ui: &mut egui::Ui, site: &Site) {
        ScrollArea::vertical().id_salt("laraside").auto_shrink(false).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 5.0;
            self.side_title(ui, site);
            ui.add_space(3.0);
            hairline(ui);
            self.side_facts(ui, site);

            section(ui, t("Hızlı Erişim", "Quick Access"));
            let w = (ui.available_width() - 8.0) / 2.0;
            let logs = site.dir.join("storage").join("logs");
            let log = self.lara.facts.log_file.clone();
            let free = self.lara.running.is_none();
            ui.horizontal(|ui| {
                if shortcut(ui, ico::DOC, t("Kayıtlar (Loglar)", "Logs"), true, w).clicked() { win::shell_open(log.unwrap_or(logs)); }
                if shortcut(ui, ico::FOLDER, t("Depolama (Storage)", "Storage"), true, w).clicked() { win::shell_open(site.dir.join("storage")); }
            });
            ui.horizontal(|ui| {
                ui.add_enabled_ui(free, |ui| if shortcut(ui, NODES, t("Rotalar (Routes)", "Routes"), false, w).clicked() { self.run_artisan(site, vec!["route:list".into()]); });
                ui.add_enabled_ui(self.lara.facts.env.is_some(), |ui| if shortcut(ui, ico::DOC, t(".env Dosyası", ".env File"), true, w).clicked() { self.edit_env(site); });
            });

            section(ui, t("Araçlar", "Tools"));
            ui.spacing_mut().item_spacing.y = 0.0;
            let ink = ui.visuals().text_color();
            let horizon = self.lara.facts.horizon.is_some();
            ui.add_enabled_ui(horizon, |ui| {
                if link(ui, Mark::Icon(ico::CHART, ink), t("Horizon'u aç", "Open Horizon"), true).on_disabled_hover_text(t("Projede laravel/horizon kurulu değil", "laravel/horizon is not installed in this project")).clicked() { self.open_horizon(site); }
            });
            ui.add_enabled_ui(free, |ui| if link(ui, Mark::Icon(ico::CALENDAR, ink), t("Scheduler görevleri", "Scheduled tasks"), false).clicked() { self.run_artisan(site, vec!["schedule:list".into()]); });
            if link(ui, Mark::Icon(ico::LAYERS, ink), t("Kuyruklar", "Queues"), false).clicked() { self.lara.go(Spot::Workers); }
            if link(ui, Mark::Icon(OPEN_BOOK, ink), t("Laravel belgeleri", "Laravel documentation"), true).clicked() {
                let major = self.lara.facts.laravel.as_deref().and_then(|v| version_key(v).first().copied());
                win::shell_open(major.map_or("https://laravel.com/docs".into(), |m| format!("https://laravel.com/docs/{m}.x")));
            }
        });
    }

    pub fn open_horizon(&mut self, site: &Site) {
        let path = self.lara.facts.get("HORIZON_PATH").filter(|p| !p.is_empty()).unwrap_or_else(|| "horizon".into());
        win::shell_open(format!("{}/{}", site.url(&self.app.config).trim_end_matches('/'), path.trim_matches('/')));
    }

    fn side_title(&mut self, ui: &mut egui::Ui, site: &Site) {
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(40.0, 42.0), Sense::hover());
            ui.painter().rect_filled(Rect::from_center_size(r.center(), vec2(40.0, 40.0)), 8.0, EMBER.gamma_multiply(0.14));
            paint_icon(ui.painter(), r.center(), ico::FOLDER, 20.0, EMBER);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let b = icon_button(ui, ico::MORE, "", false, vec2(0.0, 0.0)).on_hover_text(t("Diğer işlemler", "More actions"));
                egui::Popup::menu(&b).width(220.0).show(|ui| {
                    ui.set_width(220.0);
                    ui.spacing_mut().item_spacing.y = 1.0;
                    if menu_item(ui, ico::GLOBE, t("Tarayıcıda aç", "Open in browser")) { win::shell_open(site.url(&self.app.config)); }
                    for (n, exe) in self.editors.clone() { if menu_item(ui, ico::CODE, n) { let r = env::open_editor(&exe, &site.dir); self.check(r); } }
                    if menu_item(ui, ico::PROMPT, "Terminal") { let r = env::open_terminal(&self.app, &site.dir, ""); self.check(r); }
                    if menu_item(ui, ico::FOLDER, t("Proje klasörü", "Project folder")) { win::shell_open(&site.dir); }
                    if self.status.pids.contains_key("mailpit") && menu_item(ui, ico::MAIL, t("Gelen e-postalar", "Mail inbox")) { win::shell_open(format!("http://127.0.0.1:{}/", self.app.config.ports.mail_ui)); }
                    if menu_item(ui, ico::BOX, t("Proje dosyası (snc.toml)", "Project file (snc.toml)")) { self.open_project_file(&site.name); }
                    if menu_item(ui, ico::BUG, t("Xdebug ile hata ayıkla", "Debug with Xdebug")) { self.open_xdebug(&site.name); }
                    if menu_item(ui, ico::UPLOAD, t("GitHub'a gönder, Git", "Send to GitHub, Git")) { self.open_git(&site.name); }
                    if menu_item(ui, ico::GEAR, t("Proje ayarları", "Project settings")) { self.edit_site(&site.name); }
                });
                if let Some((text, c, why)) = self.lara_ready(&site.name) {
                    let s = state(ui, text, c);
                    if !why.is_empty() { s.on_hover_text(why); }
                }
                ui.with_layout(Layout::top_down(Align::Min), |ui| {
                    ui.spacing_mut().item_spacing.y = 1.0;
                    ui.add_space(3.0);
                    let l = ui.add(egui::Label::new(bold(&site.host).size(16.0)).truncate().sense(Sense::click()));
                    if l.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(site.url(&self.app.config)).clicked() { win::shell_open(site.url(&self.app.config)); }
                    ui.add(egui::Label::new(RichText::new(t("Laravel projesi", "Laravel project")).size(12.5).color(tones(ui).dim)).truncate());
                });
            });
        });
    }

    fn side_facts(&mut self, ui: &mut egui::Ui, site: &Site) {
        let f = &self.lara.facts;
        let ink = ui.visuals().text_color();
        let icon = |g: &'static str| Mark::Icon(g, ink);
        let none = || "—".to_string();
        line(ui, Mark::Logo("laravel"), t("Laravel sürümü", "Laravel version"), |ui| value_box(ui, &f.laravel.clone().unwrap_or_else(none), None));
        line(ui, Mark::Logo("php"), t("PHP sürümü", "PHP version"), |ui| value_box(ui, &f.php.clone().unwrap_or_else(none), None));
        hairline(ui);
        let (text, c) = match &f.env {
            None => (t("Dosya yok", "Missing"), RED),
            Some(_) if f.get("APP_KEY").unwrap_or_default().is_empty() => (t("APP_KEY boş", "APP_KEY is empty"), AMBER),
            Some(_) => (t("Yapılandırılmış", "Configured"), GREEN),
        };
        line(ui, icon(ico::DOC), t(".env durumu", ".env state"), |ui| value_box(ui, text, Some(c)));
        let modern = f.laravel.as_deref().and_then(|v| version_key(v).first().copied()).is_none_or(|m| m >= 11);
        let rows: [(&str, &str, &str, &[&str]); 3] = [
            (ico::LAYERS, t("Kuyruk sürücüsü", "Queue driver"), "QUEUE_CONNECTION", &["sync", "database", "redis", "beanstalkd", "sqs"]),
            (ico::BOLT, t("Önbellek sürücüsü", "Cache driver"), f.cache_key, &["file", "database", "redis", "memcached", "array"]),
            (ico::DB, t("Veritabanı bağlantısı", "Database connection"), "DB_CONNECTION", if modern { &["sqlite", "mysql", "mariadb", "pgsql", "sqlsrv"] } else { &["sqlite", "mysql", "pgsql", "sqlsrv"] }),
        ];
        let mut change = None;
        for (glyph, name, key, list) in rows {
            let now = f.get(key);
            line(ui, icon(glyph), name, |ui| ui.add_enabled_ui(f.env.is_some(), |ui| {
                let shown = now.clone().filter(|v| !v.is_empty()).unwrap_or_else(|| t("Seçilmemiş", "Not set").into());
                egui::ComboBox::from_id_salt(("driver", key)).width(ui.available_width()).truncate().selected_text(RichText::new(shown).size(13.0)).show_ui(ui, |ui| for v in list {
                    if ui.selectable_label(now.as_deref() == Some(v), *v).clicked() && now.as_deref() != Some(v) { change = Some((key, *v)); }
                }).response.on_hover_text(format!("{key} · .env"));
            }));
        }
        if let Some((key, value)) = change { self.set_driver(site, key, value); }

        let bad = self.lara.checks.as_ref().filter(|c| c.0 == site.name).map_or(0, |c| c.1.iter().filter(|c| !c.ok).count());
        if bad > 0 {
            let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::click());
            let text = if bad == 1 { t("1 konu ilgi bekliyor", "1 thing to look at").to_string() } else { format!("{bad} {}", t("konu ilgi bekliyor", "things to look at")) };
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &text));
            ui.painter().rect(r, 7.0, AMBER.gamma_multiply(0.12), Stroke::new(1.0, AMBER.gamma_multiply(if resp.hovered() { 0.9 } else { 0.4 })), StrokeKind::Inside);
            paint_icon(ui.painter(), pos2(r.left() + 16.0, r.center().y), ico::WARN, 13.0, readable(ui, AMBER));
            ui.painter().text(pos2(r.left() + 32.0, r.center().y), Align2::LEFT_CENTER, text, FontId::proportional(13.0), ink);
            paint_icon(ui.painter(), pos2(r.right() - 14.0, r.center().y), ico::DOWN, 10.0, tones(ui).dim);
            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() { self.lara.go(Spot::Health); }
        }
    }

    fn set_driver(&mut self, site: &Site, key: &'static str, value: &'static str) {
        let s = site.clone();
        let worker = laravel::worker_id(site, "queue");
        self.later(move |app| laravel::set_env(&app, &s, key, value), move |ui, r| {
            ui.lara.asked = None;
            ui.lara.checks = None;
            if ui.check(r).is_none() { return; }
            ui.toast(format!("{key}={value} · {}", t("eski .env backup/env klasöründe", "previous .env is in backup/env")));
            // A listener reads its connection only when it starts.
            if key == "QUEUE_CONNECTION" && ui.status.pids.contains_key(&worker) { ui.restart_worker(worker); }
        });
    }
}
