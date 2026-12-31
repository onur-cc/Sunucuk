//! Custom title bar with search and notifications, and the dashboard page.
use super::{Page, Ui, theme::*};
use eframe::egui::{self, Color32, Rect, RichText, ScrollArea, Stroke, ViewportCommand, pos2, vec2};
use std::{path::PathBuf, time::{Duration, Instant}};
use sunucuk::{app::OPTIONAL, env, i18n::t, laravel, packages, services, sites, sites::Site, win};

#[derive(Default)]
pub struct State {
    search: String,
    site: Option<String>,
    /// Log file shown in the console; `None` is Sunucuk's own activity.
    file: Option<PathBuf>,
    tail: Option<(Instant, String)>,
    ribbons: Option<egui::TextureHandle>,
}

impl State {
    #[cfg(debug_assertions)]
    pub fn site(&self) -> Option<&str> { self.site.as_deref() }
}

enum Hit { Site(String), Go(Page) }

pub fn pages() -> [(Page, &'static str, &'static str); 11] {
    [(Page::Dash, ico::HOME, t("Genel bakış", "Dashboard")), (Page::Home, ico::LAYERS, t("Servisler", "Services")), (Page::Sites, ico::GLOBE, t("Siteler", "Sites")), (Page::Laravel, ico::CODE, "Laravel"), (Page::Watch, ico::EYE, t("İzleyici", "Watcher")),
        (Page::Packages, ico::BOX, t("Paketler", "Packages")), (Page::Php, ico::PLUG, "PHP"), (Page::Database, ico::DB, t("Veritabanı", "Database")), (Page::Logs, ico::DOC, t("Kayıtlar", "Logs")),
        (Page::Backup, ico::SHIELD, t("Yedekleme", "Backup")), (Page::Settings, ico::GEAR, t("Ayarlar", "Settings"))]
}

pub fn console_line(job: &mut egui::text::LayoutJob, line: &str, text: Color32, dim: Color32) {
    let f = |c| egui::TextFormat { font_id: egui::FontId::monospace(12.5), color: c, line_height: Some(19.0), ..Default::default() };
    let mut rest = line;
    if line.len() > 10 && line.as_bytes()[2] == b':' && line.as_bytes()[5] == b':' {
        job.append(&format!("[{}]  ", &line[..8]), 0.0, f(dim));
        rest = line[8..].trim_start();
    }
    if let Some((k, r)) = rest.strip_prefix('[').and_then(|r| r.split_once(']')) && k.len() < 14 && k.bytes().all(|b| b.is_ascii_lowercase()) {
        job.append(&format!("{:<13}", format!("[{k}]")), 0.0, f(tag(k).1.lerp_to_gamma(text, 0.25)));
        rest = r.trim_start();
    }
    let low = rest.to_lowercase();
    let c = if rest.starts_with('×') || low.contains("error") || low.contains("fatal") { RED } else if low.contains("warn") { AMBER } else { text };
    if let Some(r) = rest.strip_prefix('✓') { job.append("✓", 0.0, f(GREEN)); job.append(r, 0.0, f(c)); } else { job.append(rest, 0.0, f(c)); }
    job.append("\n", 0.0, f(c));
}

impl Ui {
    /// The window has no system frame, so its edges have to start a resize themselves.
    pub fn resize_edges(&self, ctx: &egui::Context) {
        use egui::viewport::ResizeDirection as D;
        if ctx.input(|i| i.viewport().maximized.unwrap_or(false)) { return; }
        let Some(p) = ctx.pointer_hover_pos() else { return };
        let (r, m) = (ctx.content_rect(), 5.0);
        let (w, e, n, s) = (p.x < r.left() + m, p.x > r.right() - m, p.y < r.top() + m, p.y > r.bottom() - m);
        let (d, c) = match (n, s, w, e) {
            (true, _, true, _) => (D::NorthWest, egui::CursorIcon::ResizeNwSe), (true, _, _, true) => (D::NorthEast, egui::CursorIcon::ResizeNeSw),
            (_, true, true, _) => (D::SouthWest, egui::CursorIcon::ResizeNeSw), (_, true, _, true) => (D::SouthEast, egui::CursorIcon::ResizeNwSe),
            (true, ..) => (D::North, egui::CursorIcon::ResizeVertical), (_, true, ..) => (D::South, egui::CursorIcon::ResizeVertical),
            (_, _, true, _) => (D::West, egui::CursorIcon::ResizeHorizontal), (_, _, _, true) => (D::East, egui::CursorIcon::ResizeHorizontal),
            _ => return,
        };
        ctx.set_cursor_icon(c);
        if ctx.input(|i| i.pointer.primary_pressed()) { ctx.send_viewport_cmd(ViewportCommand::BeginResize(d)); }
    }

    pub fn title_bar(&mut self, ui: &mut egui::Ui) {
        let r = ui.max_rect();
        let ctx = ui.ctx().clone();
        let maxed = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
        let drag = ui.interact(r, egui::Id::unique("titlebar"), egui::Sense::click_and_drag());
        if drag.double_clicked() { ctx.send_viewport_cmd(ViewportCommand::Maximized(!maxed)); } else if drag.drag_started_by(egui::PointerButton::Primary) { ctx.send_viewport_cmd(ViewportCommand::StartDrag); }

        let light = !ui.visuals().dark_mode;
        let art = if light { crate::brand::TITLE_LIGHT } else { crate::brand::TITLE_DARK };
        let logo = self.title[light as usize].get_or_insert_with(|| picture(&ctx, "title", art)).id();
        let cy = r.center().y;
        let name = Rect::from_min_size(pos2(r.left() + 18.0, cy - 21.0), vec2(42.0 * art.0 as f32 / art.1 as f32, 42.0));
        ui.painter().image(logo, name, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
        let (ink, soft) = (ui.visuals().text_color(), tones(ui).dim);
        if r.width() > 1060.0 {
            ui.painter().vline(name.right() + 18.0, cy - 13.0..=cy + 13.0, Stroke::new(1.0, tones(ui).line));
            ui.painter().text(pos2(name.right() + 36.0, cy), egui::Align2::LEFT_CENTER, t("Yerel geliştirme ortamı", "Local development environment"), egui::FontId::proportional(13.0), soft);
        }

        // Window buttons
        for (i, (g, cmd)) in [(ico::CLOSE, ViewportCommand::Close), (if maxed { ico::RESTORE } else { ico::MAX }, ViewportCommand::Maximized(!maxed)), (ico::MIN, ViewportCommand::Minimized(true))].into_iter().enumerate() {
            let b = Rect::from_center_size(pos2(r.right() - 28.0 - 44.0 * i as f32, cy), vec2(38.0, 32.0));
            let resp = ui.interact(b, egui::Id::unique(("win", i)), egui::Sense::click());
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, [t("Kapat", "Close"), t("Büyüt", "Maximize"), t("Küçült", "Minimize")][i]));
            if resp.hovered() { ui.painter().rect_filled(b, 6.0, if i == 0 { RED } else { ui.visuals().widgets.hovered.bg_fill }); }
            paint_icon(ui.painter(), b.center(), g, 11.0, ink);
            if resp.clicked() { ctx.send_viewport_cmd(cmd); }
        }

        // Notifications
        let notes = if self.busy.is_some() { 0 } else { self.status.conflicts.len() + usize::from(!self.status.hosts_ok) } + usize::from(self.app.config.lan_access) + usize::from(self.hotkey.is_err()) + usize::from(self.status.runtime.is_some()) + usize::from(self.backup.trouble.is_some()) + self.updates.len() + usize::from(self.own_waits()) + self.status.php.len();
        let b = Rect::from_center_size(pos2(r.right() - 172.0, cy), vec2(38.0, 36.0));
        let bell = ui.interact(b, egui::Id::unique("bell"), egui::Sense::click()).on_hover_text(t("Bildirimler", "Notifications"));
        ui.painter().rect(b, 8.0, ui.visuals().widgets.inactive.bg_fill, Stroke::new(1.0, tones(ui).line), egui::StrokeKind::Inside);
        paint_icon(ui.painter(), b.center(), ico::BELL, 16.0, ink);
        if notes > 0 { ui.painter().circle_filled(b.right_top() + vec2(-9.0, 9.0), 4.5, EMBER); }
        egui::Popup::from_toggle_button_response(&bell).width(460.0).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
            ui.set_width(460.0);
            ui.label(bold(t("Bildirimler", "Notifications")));
            if notes == 0 { dim(ui, t("Her şey yolunda.", "All good.")); } else { ScrollArea::vertical().max_height(480.0).auto_shrink([false, true]).show(ui, |ui| { self.notices(ui); self.own_banner(ui); self.update_rows(ui, None); }); }
        });

        // Search
        let width = (r.width() * 0.40).clamp(220.0, 560.0);
        let field = Rect::from_min_size(pos2((r.right() - 210.0 - width).max(name.right() + 20.0), cy - 18.0), vec2(width, 36.0));
        ui.painter().rect(field, 8.0, ui.visuals().widgets.inactive.bg_fill.gamma_multiply(0.7), Stroke::new(1.0, tones(ui).line), egui::StrokeKind::Inside);
        paint_icon(ui.painter(), pos2(field.left() + 20.0, cy), ico::SEARCH, 14.0, soft);
        let e = ui.put(Rect::from_min_max(pos2(field.left() + 36.0, field.top() + 6.0), field.max - vec2(8.0, 4.0)),
            egui::TextEdit::singleline(&mut self.dash.search).frame(egui::Frame::NONE).hint_text(t("Proje, servis veya sayfa ara…  (Ctrl+K)", "Search projects, services or pages…  (Ctrl+K)")));
        if !self.form.capturing && ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::K)) { e.request_focus(); }
        let q = self.dash.search.trim().to_lowercase();
        if q.is_empty() { return; }
        let has = |s: &str| s.to_lowercase().contains(&q);
        let mut hits: Vec<(&str, String, Hit)> = self.app.sites.iter().filter(|s| has(&s.name) || has(&s.host)).take(6).map(|s| (ico::FOLDER, s.host.clone(), Hit::Site(s.name.clone()))).collect();
        hits.extend(pages().into_iter().filter(|p| has(p.2)).map(|p| (p.1, p.2.to_string(), Hit::Go(p.0))));
        hits.extend(packages::KINDS.iter().filter(|k| has(k.title)).take(5).map(|k| (ico::BOX, k.title.to_string(), Hit::Go(if OPTIONAL.contains(&k.id) && self.app.active(k.id).is_some() { Page::Home } else { Page::Packages }))));
        let enter = e.lost_focus() && ctx.input(|i| i.key_pressed(egui::Key::Enter));
        let mut pick = if enter && !hits.is_empty() { Some(0) } else { None };
        egui::Popup::from_response(&e).open(true).width(width).close_behavior(egui::PopupCloseBehavior::IgnoreClicks).show(|ui| {
            ui.set_width(width - 20.0);
            if hits.is_empty() { dim(ui, t("Sonuç yok", "No results")); }
            for (i, h) in hits.iter().enumerate() {
                let (row, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), egui::Sense::click());
                if resp.hovered() || (i == 0 && e.has_focus()) { ui.painter().rect_filled(row, 6.0, ui.visuals().widgets.hovered.bg_fill); }
                paint_icon(ui.painter(), pos2(row.left() + 16.0, row.center().y), h.0, 14.0, EMBER);
                ui.painter().text(pos2(row.left() + 34.0, row.center().y), egui::Align2::LEFT_CENTER, &h.1, egui::FontId::proportional(14.0), ui.visuals().text_color());
                if resp.clicked() { pick = Some(i); }
            }
        });
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) { self.dash.search.clear(); }
        if let Some(i) = pick {
            self.dash.search.clear();
            match hits.swap_remove(i).2 { Hit::Site(n) => { self.dash.site = Some(n); self.open_page(Page::Dash); } Hit::Go(p) => self.open_page(p) }
        }
    }

    pub fn nav(&mut self, ui: &mut egui::Ui) {
        let full = ui.max_rect().expand(12.0);
        if ui.visuals().dark_mode {
            let tex = self.dash.ribbons.get_or_insert_with(|| ui.ctx().load_texture("ribbons", ribbons(), egui::TextureOptions::LINEAR)).id();
            ui.painter().image(tex, Rect::from_min_max(pos2(full.left(), full.bottom() - 330.0), full.max), Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
        }
        ui.spacing_mut().item_spacing.y = 4.0;
        let ink = ui.visuals().text_color();
        // Above the box and the version at the bottom, also in the smallest window.
        let high = ((ui.available_height() - 88.0) / pages().len() as f32 - 4.0).clamp(30.0, 40.0);
        for (p, glyph, name) in pages() {
            let on = self.page == p;
            let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), high), egui::Sense::click());
            resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, name));
            if on {
                let mut m = egui::Mesh::default();
                let (a, b) = (EMBER.gamma_multiply(0.50), EMBER.gamma_multiply(0.20));
                let i = r.shrink(1.0);
                for (pt, c) in [(i.left_top(), a), (i.right_top(), b), (i.right_bottom(), b), (i.left_bottom(), a)] { m.colored_vertex(pt, c); }
                m.add_triangle(0, 1, 2);
                m.add_triangle(0, 2, 3);
                ui.painter().add(m);
                ui.painter().rect_stroke(r, 6.0, Stroke::new(1.0, EMBER.gamma_multiply(0.75)), egui::StrokeKind::Inside);
            } else if resp.hovered() || resp.has_focus() { ui.painter().rect_filled(r, 6.0, ui.visuals().widgets.hovered.bg_fill.gamma_multiply(0.7)); }
            paint_icon(ui.painter(), pos2(r.left() + 22.0, r.center().y), glyph, 17.0, if on && !ui.visuals().dark_mode { ink } else if on { Color32::from_rgb(255, 206, 150) } else { ink });
            ui.painter().text(pos2(r.left() + 44.0, r.center().y), egui::Align2::LEFT_CENTER, name, egui::FontId::new(15.0, if on { egui::FontFamily::Name("bold".into()) } else { egui::FontFamily::Proportional }), ink);
            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() { self.open_page(p); }
        }
        let up = self.status.pids.len();
        ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
            dim(ui, format!("Sunucuk v{}{}", env!("CARGO_PKG_VERSION"), if env!("CARGO_PKG_VERSION").starts_with("0.") { " beta" } else { "" }));
            ui.add_space(4.0);
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 52.0), egui::Sense::hover());
            let c = if up > 0 { GREEN } else { tones(ui).dim };
            ui.painter().rect(r, 8.0, tones(ui).card, Stroke::new(1.0, c.gamma_multiply(0.45)), egui::StrokeKind::Inside);
            ui.painter().circle_filled(pos2(r.left() + 18.0, r.center().y), 5.0, c);
            let head = match &self.busy { Some(b) => b.clone(), None if up > 0 => t("Ortam çalışıyor", "Environment running").into(), None => t("Ortam kapalı", "Environment off").into() };
            ui.painter().text(pos2(r.left() + 34.0, r.center().y - 9.0), egui::Align2::LEFT_CENTER, head, egui::FontId::new(13.0, egui::FontFamily::Name("bold".into())), ink);
            ui.painter().text(pos2(r.left() + 34.0, r.center().y + 9.0), egui::Align2::LEFT_CENTER, format!("{up} {}", t("servis açık", if up == 1 { "service running" } else { "services running" })), egui::FontId::proportional(12.0), tones(ui).dim);
        });
    }

    // ---- Dashboard ------------------------------------------------------------------------

    pub fn dashboard(&mut self, ui: &mut egui::Ui) {
        let web = self.app.config.web_server.clone();
        if self.app.active(&web).is_none() || self.app.active("php").is_none() { self.welcome(ui); }
        self.runtime_notice(ui);
        self.php_notices(ui);
        self.own_banner(ui);
        self.update_banner(ui);
        self.laragon_notice(ui);
        let sql_up = self.sql_up();
        if sql_up && self.form.dbs.is_none() && !self.dbs_asked { self.dbs_asked = true; self.load_dbs(); }
        if !sql_up { self.dbs_asked = false; self.form.dbs = None; }

        let area = ui.available_rect_before_wrap();
        let (w, h, gap) = (area.width(), area.height().max(600.0), 14.0);
        let (all, _) = ui.allocate_exact_size(vec2(w, h), egui::Sense::hover());
        let at = |x: f32, y: f32, w: f32, h: f32| Rect::from_min_size(all.min + vec2(x, y), vec2(w, h));

        let ids = self.service_ids();
        let up = ids.iter().filter(|i| self.status.pids.contains_key(*i)).count();
        let workers = self.app.worker_ids();
        let wup = workers.iter().filter(|i| self.status.pids.contains_key(*i)).count();
        let dbs = match &self.form.dbs { Some(Ok(l)) => l.len().to_string(), _ => "–".into() };
        let on = |b: bool, yes: &'static str, no: &'static str| if b { (yes, GREEN) } else { (no, tones(ui).dim) };
        let sw = (w - 3.0 * gap) / 4.0;
        let narrow = sw < 195.0;
        let stats = [
            (ico::FOLDER, EMBER, t("Projeler", "Projects"), self.app.sites.len().to_string(), on(self.status.pids.contains_key(&web), t("Yayında", "Live"), t("Kapalı", "Off")), Page::Sites),
            (ico::LAYERS, GREEN, if narrow { t("Servisler", "Services") } else { t("Açık servisler", "Running services") }, format!("{up} / {}", ids.len()), on(up > 0, t("Çalışıyor", "Running"), t("Kapalı", "Off")), Page::Home),
            (ico::DB, VIOLET, t("Veritabanları", "Databases"), dbs, on(sql_up, t("Bağlı", "Connected"), t("Kapalı", "Off")), Page::Database),
            (ico::CODE, BLUE, if narrow { t("İşçiler", "Workers") } else { t("Laravel işçileri", "Laravel workers") }, wup.to_string(), on(wup > 0, t("Çalışıyor", "Running"), t("Kapalı", "Off")), Page::Laravel),
        ];
        for (i, (glyph, c, name, value, (state, sc), page)) in stats.into_iter().enumerate() {
            let r = at(i as f32 * (sw + gap), 0.0, sw, 86.0);
            let resp = ui.interact(r, egui::Id::unique(("stat", i)), egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("{name}: {value}")));
            let dark = ui.visuals().dark_mode;
            ui.painter().rect(r, 12.0, tones(ui).card.lerp_to_gamma(c, if dark { 0.11 } else { 0.07 }), Stroke::new(1.0, c.gamma_multiply(if resp.hovered() { 0.9 } else { 0.42 })), egui::StrokeKind::Inside);
            let ib = Rect::from_center_size(pos2(r.left() + 40.0, r.center().y), vec2(50.0, 50.0));
            ui.painter().rect_filled(ib, 10.0, c.gamma_multiply(0.14));
            paint_icon(ui.painter(), ib.center(), glyph, 26.0, if dark { c } else { c.lerp_to_gamma(Color32::BLACK, 0.25) });
            let clip = ui.painter().with_clip_rect(r.shrink(6.0));
            clip.text(pos2(r.left() + 78.0, r.top() + 26.0), egui::Align2::LEFT_CENTER, name, egui::FontId::proportional(13.5), ui.visuals().text_color());
            clip.text(pos2(r.left() + 78.0, r.top() + 56.0), egui::Align2::LEFT_CENTER, value, egui::FontId::new(26.0, egui::FontFamily::Name("bold".into())), ui.visuals().text_color());
            if sw > 215.0 { pill(ui, pos2(r.right() - 10.0, r.top() + 60.0), state, sc); }
            if resp.clicked() { self.open_page(page); }
        }

        let top = 86.0 + gap;
        let side = if w > 900.0 { 318.0 } else { 0.0 };
        let left = if side > 0.0 { w - side - gap } else { w };
        let console = ((h - top) * 0.38).clamp(170.0, 330.0);
        let mid = h - top - gap - console;
        let list = (left * 0.40).clamp(230.0, 340.0);
        let site = self.app.sites.iter().find(|s| Some(&s.name) == self.dash.site.as_ref()).or_else(|| self.app.sites.iter().find(|s| laravel::is_laravel(s))).or(self.app.sites.first()).cloned();
        panel_at(ui, at(0.0, top, list, mid), "projects", |ui| self.dash_projects(ui, site.as_ref()));
        panel_at(ui, at(list + gap, top, left - list - gap, mid), "services", |ui| self.dash_services(ui, &ids, up));
        panel_at(ui, at(0.0, top + mid + gap, left, console), "console", |ui| self.dash_console(ui));
        if side > 0.0 { panel_at(ui, at(left + gap, top, side, h - top), "detail", |ui| self.dash_site(ui, site.as_ref())); }
    }

    fn dash_head(&mut self, ui: &mut egui::Ui, glyph: &str, name: &str, right: impl FnOnce(&mut egui::Ui, &mut Self)) {
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(22.0, 30.0), egui::Sense::hover());
            paint_icon(ui.painter(), r.center(), glyph, 17.0, ui.visuals().text_color());
            ui.label(bold(name).size(16.0));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| right(ui, self));
        });
        ui.separator();
    }

    fn dash_projects(&mut self, ui: &mut egui::Ui, sel: Option<&Site>) {
        let n = self.app.sites.len();
        self.dash_head(ui, ico::FOLDER, &format!("{} ({n})", t("Projeler", "Projects")), |ui, me| {
            if icon_button(ui, ico::ADD, "", false, vec2(0.0, 0.0)).on_hover_text(t("Yeni proje", "New project")).clicked() { me.open_page(Page::Sites); }
            if icon_button(ui, ico::OPEN, "", false, vec2(0.0, 0.0)).on_hover_text(t("Proje klasörünü aç", "Open projects folder")).clicked() { win::shell_open(me.app.config.www(&me.app.paths)); }
        });
        let live = self.status.pids.contains_key(&self.app.config.web_server);
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            if n == 0 { dim(ui, t("Henüz proje yok. + ile oluşturun ya da klasörünüzü www içine koyun.", "No projects yet. Create one with +, or put a folder in www.")); }
            ui.spacing_mut().item_spacing.y = 5.0;
            for s in self.app.sites.clone() {
                let on = sel.is_some_and(|x| x.name == s.name);
                let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 54.0), egui::Sense::click());
                resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, &s.host));
                if on { ui.painter().rect(r, 8.0, EMBER.gamma_multiply(0.20), Stroke::new(1.0, EMBER.gamma_multiply(0.9)), egui::StrokeKind::Inside); }
                else if resp.hovered() { ui.painter().rect_filled(r, 8.0, ui.visuals().widgets.inactive.bg_fill); }
                paint_icon(ui.painter(), pos2(r.left() + 22.0, r.center().y), ico::FOLDER, 18.0, EMBER);
                let p = ui.painter().with_clip_rect(Rect::from_min_max(r.min, r.max - vec2(24.0, 0.0)));
                p.text(pos2(r.left() + 44.0, r.center().y - 10.0), egui::Align2::LEFT_CENTER, &s.host, egui::FontId::new(14.5, egui::FontFamily::Name("bold".into())), ui.visuals().text_color());
                p.text(pos2(r.left() + 44.0, r.center().y + 10.0), egui::Align2::LEFT_CENTER, format!("{} · {}", s.framework, s.name), egui::FontId::proportional(12.0), tones(ui).dim);
                ui.painter().circle_filled(pos2(r.right() - 14.0, r.center().y), 4.5, if live && s.enabled { GREEN } else { tones(ui).line });
                if resp.double_clicked() { win::shell_open(s.url(&self.app.config)); }
                if resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(s.dir.display().to_string()).clicked() { self.dash.site = Some(s.name.clone()); }
            }
        });
    }

    fn dash_services(&mut self, ui: &mut egui::Ui, ids: &[String], up: usize) {
        self.dash_head(ui, ico::LAYERS, t("Servisler", "Services"), |ui, me| {
            let idle = me.busy.is_none();
            ui.add_enabled_ui(idle && !me.status.pids.is_empty(), |ui| if icon_button(ui, ico::STOP, t("Durdur", "Stop all"), false, vec2(0.0, 0.0)).clicked() { me.stop_all(); });
            ui.add_enabled_ui(idle, |ui| if icon_button(ui, ico::PLAY, t("Tümünü başlat", "Start all"), up == 0, vec2(0.0, 0.0)).clicked() { me.start_all(); });
            if !idle { ui.spinner(); }
        });
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 3.0;
            for (i, id) in ids.iter().enumerate() {
                if i > 0 { ui.separator(); }
                let pid = self.status.pids.contains_key(id);
                let clash = self.status.conflicts.iter().find(|c| c.0 == *id).cloned();
                let (title, ports, wrong) = match self.app.spec(id) { Ok(s) => (s.title, s.ports, None), Err(e) => (packages::kind(id).map_or(id.as_str(), |k| k.title).to_string(), vec![], Some(format!("{e:#}"))) };
                let absent = wrong.is_some() && packages::kind(id).is_some() && self.app.active(id).is_none();
                let (name, ver) = if wrong.is_some() { (title.clone(), String::new()) } else { title.rsplit_once(' ').map_or((title.clone(), String::new()), |(a, b)| (a.to_string(), format!("v{b}"))) };
                ui.horizontal(|ui| {
                    ui.set_height(30.0);
                    badge(ui, id);
                    let x = ui.cursor().left();
                    ui.label(bold(name));
                    ui.add_space((x + 104.0 - ui.cursor().left()).max(0.0));
                    let (word, c) = if pid { (t("Çalışıyor", "Running"), GREEN) } else if clash.is_some() { (t("Port dolu", "Port in use"), AMBER) } else if absent { (t("Kurulu değil", "Not installed"), tones(ui).dim) } else if wrong.is_some() { (t("Eksik", "Incomplete"), AMBER) } else { (t("Kapalı", "Stopped"), tones(ui).dim) };
                    let (d, _) = ui.allocate_exact_size(vec2(9.0, 18.0), egui::Sense::hover());
                    ui.painter().circle_filled(d.center(), 4.0, c);
                    let l = ui.label(RichText::new(word).color(if ui.visuals().dark_mode { c } else { c.lerp_to_gamma(Color32::BLACK, 0.35) }));
                    if let Some((_, p, who)) = &clash { l.on_hover_text(format!("{p}: {who}")); } else if let Some(e) = &wrong { l.on_hover_text(e); }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.add_enabled_ui(self.busy.is_none(), |ui| if absent { if ui.button(t("Kur", "Install")).clicked() { self.open_page(Page::Packages); } } else if switch(ui, pid, &title) { self.service(id.clone(), !pid); });
                        ui.add_space(8.0);
                        if ui.available_width() > 60.0 { ui.label(RichText::new(ver).size(13.0).color(tones(ui).dim)).on_hover_text(ports.iter().map(|p| format!("port {p}")).collect::<Vec<_>>().join(", ")); }
                    });
                });
            }
        });
    }

    fn dash_console(&mut self, ui: &mut egui::Ui) {
        let mut files: Vec<PathBuf> = std::fs::read_dir(self.app.paths.logs()).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "log")).collect();
        files.sort();
        let name = |p: &PathBuf| p.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        self.dash_head(ui, ico::DOC, t("Kayıtlar", "Logs"), |ui, me| {
            if icon_button(ui, ico::EXPAND, "", false, vec2(0.0, 0.0)).on_hover_text(t("Kayıtlar sayfasında aç", "Open on the Logs page")).clicked() { let f = me.dash.file.clone(); me.open_log(f); }
            if me.dash.file.is_none() && icon_button(ui, ico::TRASH, t("Temizle", "Clear"), false, vec2(0.0, 0.0)).clicked() { me.log.clear(); }
            let all = t("Tüm etkinlik", "All activity");
            let before = me.dash.file.clone();
            egui::ComboBox::from_id_salt("dashlog").width(150.0).selected_text(me.dash.file.as_ref().map_or(all.to_string(), name)).show_ui(ui, |ui| {
                ui.selectable_value(&mut me.dash.file, None, all);
                for f in &files { ui.selectable_value(&mut me.dash.file, Some(f.clone()), name(f)); }
            });
            if before != me.dash.file { me.dash.tail = None; }
            if icon_button(ui, ico::PROMPT, "Terminal", false, vec2(0.0, 0.0)).clicked() { let r = env::open_terminal(&me.app, &me.app.config.www(&me.app.paths), ""); me.check(r); }
        });
        let (ink, soft) = (ui.visuals().text_color(), tones(ui).dim);
        let mut job = egui::text::LayoutJob::default();
        match &self.dash.file {
            None => for l in self.log.iter().skip(self.log.len().saturating_sub(300)) { for l in l.lines() { console_line(&mut job, l, ink, soft); } },
            Some(f) => {
                if self.dash.tail.as_ref().is_none_or(|x| x.0.elapsed() > Duration::from_secs(1)) { self.dash.tail = Some((Instant::now(), services::tail(f, 200))); }
                for l in self.dash.tail.iter().flat_map(|x| x.1.lines()) { console_line(&mut job, l, ink, soft); }
            }
        }
        ScrollArea::both().auto_shrink(false).stick_to_bottom(true).show(ui, |ui| {
            if job.is_empty() { dim(ui, t("Servisleri başlatınca olanlar burada görünür.", "Activity shows up here once you start services.")); }
            else { ui.add(egui::Label::new(job).extend().selectable(true)); }
        });
    }

    fn dash_site(&mut self, ui: &mut egui::Ui, site: Option<&Site>) {
        let Some(s) = site else { dim(ui, t("Bir proje seçin.", "Pick a project.")); return };
        let c = self.app.config.clone();
        let url = s.url(&c);
        let live = s.enabled && self.status.pids.contains_key(&c.web_server);
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(38.0, 40.0), egui::Sense::hover());
                ui.painter().rect_filled(Rect::from_center_size(r.center(), vec2(38.0, 38.0)), 8.0, EMBER.gamma_multiply(0.14));
                paint_icon(ui.painter(), r.center(), ico::FOLDER, 20.0, EMBER);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 1.0;
                    ui.add(egui::Label::new(bold(&s.host).size(16.0)).truncate());
                    let v = self.status.laravel.get(&s.name).map(|v| format!(" {v}")).unwrap_or_default();
                    dim(ui, format!("{}{v} · {}", s.framework, t("yerel site", "local site")));
                });
            });
            ui.add_space(4.0);
            let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), egui::Sense::click());
            let g = if live { GREEN } else { tones(ui).dim };
            ui.painter().rect(r, 8.0, g.gamma_multiply(0.12), Stroke::new(1.0, g.gamma_multiply(if resp.hovered() { 1.0 } else { 0.5 })), egui::StrokeKind::Inside);
            ui.painter().circle_filled(pos2(r.left() + 16.0, r.center().y), 4.5, g);
            ui.painter().text(pos2(r.left() + 28.0, r.center().y), egui::Align2::LEFT_CENTER, if live { t("Yayında", "Live") } else { t("Kapalı", "Off") }, egui::FontId::new(13.5, egui::FontFamily::Name("bold".into())), ui.visuals().text_color());
            paint_icon(ui.painter(), pos2(r.right() - 16.0, r.center().y), ico::OPEN, 13.0, ui.visuals().text_color());
            let clip = ui.painter().with_clip_rect(Rect::from_min_max(pos2(r.left() + 86.0, r.top()), r.max));
            clip.text(pos2(r.right() - 30.0, r.center().y), egui::Align2::RIGHT_CENTER, url.trim_end_matches('/'), egui::FontId::proportional(12.5), ui.visuals().text_color());
            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(&url).clicked() { win::shell_open(&url); }
            ui.add_space(2.0);

            let line = |ui: &mut egui::Ui, glyph: &str, name: &str, add: &mut dyn FnMut(&mut egui::Ui)| {
                ui.horizontal(|ui| {
                    ui.set_height(27.0);
                    let (r, _) = ui.allocate_exact_size(vec2(18.0, 18.0), egui::Sense::hover());
                    paint_icon(ui.painter(), r.center(), glyph, 14.0, tones(ui).dim);
                    let x = ui.cursor().left();
                    ui.label(RichText::new(name).size(13.0).color(tones(ui).dim));
                    ui.add_space((x + 92.0 - ui.cursor().left()).max(0.0));
                    add(ui);
                });
            };
            line(ui, ico::PLUG, t("PHP sürümü", "PHP version"), &mut |ui| { let w = ui.available_width() - 8.0; self.site_php_box(ui, s, w); });
            line(ui, ico::GLOBE, t("Adres", "Hostname"), &mut |ui| { ui.add(egui::Label::new(&s.host).truncate()); });
            line(ui, ico::LAYERS, "Port", &mut |ui| { ui.label(if s.ssl { format!("{} · {}", c.ports.http, c.ports.https) } else { c.ports.http.to_string() }); });
            line(ui, ico::LOCK, "HTTPS", &mut |ui| self.https_switch(ui, s));
            line(ui, ico::FOLDER, t("Klasör", "Folder"), &mut |ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if icon_button(ui, ico::COPY, "", false, vec2(0.0, 0.0)).on_hover_text(t("Yolu kopyala", "Copy path")).clicked() { ui.ctx().copy_text(s.dir.display().to_string()); }
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| ui.add(egui::Label::new(s.dir.display().to_string()).truncate()));
                });
            });
            ui.separator();
            ui.label(bold(t("Hızlı işlemler", "Quick actions")).size(15.0));
            let bw = vec2((ui.available_width() - 8.0) / 2.0, 36.0);
            ui.horizontal(|ui| {
                if icon_button(ui, ico::OPEN, t("Siteyi aç", "Open site"), true, bw).clicked() { win::shell_open(&url); }
                let ed = self.editors.first().cloned();
                ui.add_enabled_ui(ed.is_some(), |ui| if icon_button(ui, ico::CODE, ed.as_ref().map_or(t("Editör yok", "No editor"), |e| e.0), false, bw).clicked() && let Some(e) = &ed { let r = env::open_editor(&e.1, &s.dir); self.check(r); });
            });
            ui.horizontal(|ui| {
                if icon_button(ui, ico::FOLDER, t("Klasörü aç", "Open folder"), false, bw).clicked() { win::shell_open(&s.dir); }
                if icon_button(ui, ico::PROMPT, "Terminal", false, bw).clicked() { let r = env::open_terminal(&self.app, &s.dir, ""); self.check(r); }
            });

            ui.separator();
            ui.label(bold(t("Daha fazla", "More")).size(15.0));
            ui.spacing_mut().item_spacing.y = 0.0;
            let mut more: Vec<(&str, &str, u8)> = vec![];
            if laravel::is_laravel(s) { more.push((ico::CODE, t("Laravel araçları", "Laravel tools"), 0)); }
            if s.dir.join(".env").is_file() { more.push((ico::DOC, t(".env dosyasını düzenle", "Edit .env"), 1)); }
            more.push((ico::DB, t("Veritabanı aracı", "Database tool"), 2));
            if self.status.pids.contains_key("mailpit") { more.push((ico::MAIL, t("Gelen e-postalar", "Mail inbox"), 3)); }
            more.push((ico::GEAR, t("Proje ayarları", "Project settings"), 4));
            for (g, name, what) in more {
                let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 36.0), egui::Sense::click());
                resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
                if resp.hovered() { ui.painter().rect_filled(r, 6.0, ui.visuals().widgets.inactive.bg_fill); }
                paint_icon(ui.painter(), pos2(r.left() + 14.0, r.center().y), g, 15.0, ui.visuals().text_color());
                ui.painter().text(pos2(r.left() + 34.0, r.center().y), egui::Align2::LEFT_CENTER, name, egui::FontId::proportional(13.5), ui.visuals().text_color());
                paint_icon(ui.painter(), pos2(r.right() - 12.0, r.center().y), ico::RIGHT, 10.0, tones(ui).dim);
                ui.painter().hline(r.x_range(), r.bottom(), Stroke::new(1.0, tones(ui).line));
                if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    match what {
                        0 => { self.lara.select(&s.name); self.open_page(Page::Laravel); }
                        1 => self.edit_env(s),
                        2 => self.open_db_tool(),
                        3 => win::shell_open(format!("http://127.0.0.1:{}/", c.ports.mail_ui)),
                        _ => self.edit_site(&s.name),
                    }
                }
            }
        });
    }

    pub fn local_home(&self) -> String { sites::url("localhost", &self.app.config) }
}
