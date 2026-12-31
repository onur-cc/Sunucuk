//! The two small windows outside the main one: the quick panel at the tray and the command palette.
use super::{Msg, TITLE, Ui, commands::Entry, kit::Mark, theme::*};
use eframe::egui::{self, Color32, Key, Modifiers, Rect, RichText, ScrollArea, Stroke, ViewportBuilder, ViewportId, pos2, vec2};
use std::time::{Duration, Instant};
use sunucuk::{config::Menus, i18n::t, shell};

#[derive(Clone, Copy, PartialEq)]
pub enum Kind { Panel, Palette }

pub struct Popup {
    kind: Kind,
    /// Pixels on the desktop.
    pos: (i32, i32),
    size: egui::Vec2,
    since: Instant,
    /// Frames in which we still ask Windows for the keyboard.
    tries: u8,
    /// Had the keyboard once, so losing it means the user went elsewhere.
    focused: bool,
    q: String,
    sel: usize,
    hits: Vec<Entry>,
    asked: Option<(String, Instant)>,
}

pub fn viewport() -> ViewportId { ViewportId::from_hash_of("popup") }

pub fn window_title(kind: Kind) -> &'static str { match kind { Kind::Panel => "Sunucuk Panel", Kind::Palette => "Sunucuk Komut" } }

const PANEL_SITES: usize = 5;
const TILE_GAP: f32 = 8.0;

/// Buttons side by side and their height.
pub fn tile_shape(m: &Menus) -> (usize, f32) { if m.layout == "list" { (1, 36.0) } else { ((m.width() as usize - 28) / 90, 76.0) } }

impl Ui {
    /// Opens a popup, or closes it when it is already there. `at` is where the tray icon is.
    pub fn open_popup(&mut self, kind: Kind, at: Option<(i32, i32)>) {
        if self.popup.take().is_some_and(|p| p.kind == kind) { self.popup_closed = Instant::now(); return; }
        // Pressing the tray icon takes the focus away and so closes the panel; the same click must not open it again.
        if at.is_some() && self.popup_closed.elapsed() < Duration::from_millis(350) { return; }
        if self.quitting { return; }
        let a = shell::work_area(at);
        // Points of our own, which the interface size in the settings makes larger or smaller.
        let a = shell::Area { scale: a.scale * self.ctx.zoom_factor(), ..a };
        let room = vec2((a.right - a.left) as f32, (a.bottom - a.top) as f32) / a.scale;
        let size = match kind {
            Kind::Palette => vec2(660.0, 452.0),
            Kind::Panel => {
                let m = &self.app.config.menus;
                let some = |on: bool, n: usize, row: f32| if !on || n == 0 { 0.0 } else { n as f32 * row + 9.0 };
                let sites = self.app.sites.len();
                let (per, tile) = tile_shape(m);
                let rows = self.panel_buttons(m).len().div_ceil(per);
                vec2(m.width() as f32, 134.0 + some(true, rows, tile + TILE_GAP) + some(m.services, self.service_ids().len(), 34.0) + some(m.projects, sites.min(PANEL_SITES) + usize::from(sites > PANEL_SITES), 32.0))
            }
        }.min(room - vec2(20.0, 20.0));
        let (w, h, gap) = ((size.x * a.scale) as i32, (size.y * a.scale) as i32, (10.0 * a.scale) as i32);
        let pos = match kind {
            Kind::Palette => ((a.left + a.right - w) / 2, a.top + (a.bottom - a.top - h) / 4),
            Kind::Panel => {
                let (x, y) = at.unwrap_or((a.right, a.bottom));
                // A taskbar at the top puts the icon above the usable area.
                (((x - w / 2).min(a.right - w - gap)).max(a.left + gap), if y < a.top + gap { a.top + gap } else { a.bottom - h - gap })
            }
        };
        self.popup = Some(Popup { kind, pos, size, since: Instant::now(), tries: 5, focused: false, q: String::new(), sel: 0, hits: vec![], asked: None });
        // Without this a minimised main window would not run the frame that creates the popup.
        self.ctx.send_viewport_cmd_to(ViewportId::ROOT, egui::ViewportCommand::RequestPaintWhileHidden);
        self.ctx.request_repaint_of(ViewportId::ROOT);
    }

    /// Queues a command, so it runs in the main window's turn and not inside the popup's.
    fn send(&mut self, id: impl Into<String>) {
        let _ = self.tx.send(Msg::Run(id.into()));
        self.ctx.request_repaint_of(ViewportId::ROOT);
    }

    pub fn popup_window(&mut self) {
        let Some(mut p) = self.popup.take() else { return };
        let ctx = self.ctx.clone();
        let (title, k) = (window_title(p.kind), ctx.pixels_per_point());
        let b = ViewportBuilder::default().with_title(title).with_decorations(false).with_taskbar(false).with_always_on_top().with_resizable(false)
            .with_inner_size(p.size).with_position(pos2(p.pos.0 as f32, p.pos.1 as f32) / k);
        let keep = cfg!(debug_assertions) && std::env::var("SUNUCUK_CLICKS").is_ok_and(|c| !c.contains("focus"));
        let close = ctx.show_viewport_immediate(viewport(), b, |ui, _| {
            let (focused, gone, esc) = ui.input(|i| (i.viewport().focused.unwrap_or(false), i.viewport().close_requested(), i.key_pressed(Key::Escape)));
            let lost = p.focused && !focused && !keep;
            if focused { (p.focused, p.tries) = (true, 0); }
            let frame = egui::Frame::new().fill(ui.visuals().panel_fill).stroke(Stroke::new(1.0, tones(ui).line)).inner_margin(14);
            let done = egui::CentralPanel::default().frame(frame).show(ui, |ui| match p.kind { Kind::Panel => self.panel(ui), Kind::Palette => self.palette(ui, &mut p) }).inner;
            lost || gone || esc || done
        });
        if p.tries > 0 {
            // The first call also moves the window to its exact place on monitors with another scale.
            p.tries -= 1;
            shell::place_popup(title, p.pos.0, p.pos.1);
            ctx.request_repaint_after(Duration::from_millis(80));
        }
        if close && p.since.elapsed() > Duration::from_millis(100) { self.popup_closed = Instant::now(); ctx.request_repaint_of(ViewportId::ROOT); }
        // A command may have opened another popup meanwhile; none does today, but it would win.
        else if self.popup.is_none() { self.popup = Some(p); }
    }

    pub fn panel_buttons(&self, m: &Menus) -> Vec<Entry> { Menus::shown(&m.panel).filter_map(|i| self.entry(i)).collect() }

    /// Logo, state and the three fixed buttons. The preview in the settings shows the same with `live` off.
    pub fn panel_head(&self, ui: &mut egui::Ui, live: bool) -> Option<&'static str> {
        let mut run = None;
        let color = self.health().color().map_or(tones(ui).dim, |[r, g, b]| Color32::from_rgb(r, g, b));
        let ready = self.app.active(&self.app.config.web_server).is_some() && self.app.active("php").is_some();
        let text = if self.health() == super::tray::Health::Off && ready { format!("{} · {} {}", t("Ortam hazır", "Ready"), self.service_ids().len(), t("servis kapalı", if self.service_ids().len() == 1 { "service off" } else { "services off" })) } else { self.health_text() };
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(34.0, 36.0), egui::Sense::hover());
            if let Some(l) = &self.logo { ui.painter().image(l.id(), Rect::from_center_size(r.center(), vec2(32.0, 32.0)), Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE); }
            let (side, gap, font) = if live { (30.0, 6.0, 12.0) } else { (24.0, 3.0, 11.0) };
            ui.vertical(|ui| {
                ui.set_max_width((ui.available_width() - 3.0 * (side + gap) - 8.0).max(40.0));
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.label(bold(TITLE).size(16.0));
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 5.0;
                    let (d, _) = ui.allocate_exact_size(vec2(8.0, 14.0), egui::Sense::hover());
                    ui.painter().circle_filled(d.center(), 4.0, color);
                    ui.add(egui::Label::new(RichText::new(&text).size(font).color(tones(ui).dim)).truncate()).on_hover_text(&text);
                });
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for (g, tip, id) in [(ico::POWER, t("Çıkış", "Quit"), "quit"), (ico::GEAR, t("Ayarlar", "Settings"), "page:settings"), (ico::OPEN, t("Sunucuk'u aç", "Open Sunucuk"), "open")] {
                    if live { if icon_button(ui, g, "", false, vec2(0.0, 0.0)).on_hover_text(tip).clicked() { run = Some(id); } continue; }
                    let (r, _) = ui.allocate_exact_size(vec2(side, side), egui::Sense::hover());
                    ui.painter().rect(r, 7.0, ui.visuals().widgets.inactive.weak_bg_fill, Stroke::new(1.0, tones(ui).line), egui::StrokeKind::Inside);
                    paint_icon(ui.painter(), r.center(), g, side * 0.47, ui.visuals().text_color());
                }
            });
        });
        run
    }

    /// The panel's buttons in the chosen shape. Returns the id of the one that was clicked.
    pub fn panel_tiles(&self, ui: &mut egui::Ui, m: &Menus, live: bool) -> Option<String> {
        let (buttons, (per, h)) = (self.panel_buttons(m), tile_shape(m));
        let w = (ui.available_width() - TILE_GAP * (per - 1) as f32) / per as f32;
        let (idle, off) = (self.busy.is_none(), self.status.pids.is_empty());
        let mut run = None;
        ui.spacing_mut().item_spacing = vec2(TILE_GAP, TILE_GAP);
        for line in buttons.chunks(per) {
            ui.horizontal(|ui| for e in line {
                let on = match e.id.as_str() { "start" | "reload" => idle, "stop" => idle && !off, i => idle || !i.starts_with("svc:") };
                let strong = match e.id.as_str() { "start" => off, "stop" => !off, _ => false };
                if tile(ui, e, &self.mark(&e.id), vec2(w, h), strong, on, live) { run = Some(e.id.clone()); }
            });
        }
        run
    }

    /// Quick panel. Returns true when it should close.
    fn panel(&mut self, ui: &mut egui::Ui) -> bool {
        let idle = self.busy.is_none();
        let m = self.app.config.menus.clone();
        let mut run: Option<(String, bool)> = self.panel_head(ui, true).map(|id| (id.into(), true));
        ui.add_space(4.0);
        let foot = 34.0;
        ScrollArea::vertical().max_height((ui.available_height() - foot - 8.0).max(60.0)).auto_shrink([false, true]).show(ui, |ui| {
            // Start, stop and services report back in the panel itself, so it stays open for them.
            if let Some(id) = ui.scope(|ui| self.panel_tiles(ui, &m, true)).inner { let stay = matches!(id.as_str(), "start" | "stop" | "reload") || id.starts_with("svc:"); run = Some((id, !stay)); }
            ui.spacing_mut().item_spacing.y = 4.0;
            let ids = if m.services { self.service_ids() } else { vec![] };
            if !ids.is_empty() { ui.separator(); }
            for id in &ids {
                let up = self.status.pids.contains_key(id);
                ui.horizontal(|ui| {
                    ui.set_height(30.0);
                    badge(ui, id);
                    ui.label(bold(self.service_name(id)).size(13.5));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.add_enabled_ui(idle, |ui| if switch(ui, up, id) { run = Some((format!("svc:{id}"), false)); });
                        if let Some(c) = self.status.conflicts.iter().find(|c| c.0 == *id) { ui.label(RichText::new(format!("{} {}", c.1, t("dolu", "in use"))).size(12.0).color(AMBER)).on_hover_text(&c.2); }
                    });
                });
            }
            if !m.projects || self.app.sites.is_empty() { return; }
            ui.separator();
            let live = self.status.pids.contains_key(&self.app.config.web_server);
            for s in self.app.sites.iter().take(PANEL_SITES) {
                let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), egui::Sense::click());
                resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &s.host));
                if resp.hovered() { ui.painter().rect_filled(r, 6.0, ui.visuals().widgets.inactive.bg_fill); }
                ui.painter().circle_filled(pos2(r.left() + 10.0, r.center().y), 4.0, if live && s.enabled { GREEN } else { tones(ui).line });
                ui.painter().with_clip_rect(Rect::from_min_max(r.min, r.max - vec2(66.0, 0.0))).text(pos2(r.left() + 24.0, r.center().y), egui::Align2::LEFT_CENTER, &s.host, egui::FontId::proportional(13.5), ui.visuals().text_color());
                if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() { run = Some((format!("site:{}", s.name), true)); }
                let mut x = r.right() - 14.0;
                let mut small = |g: &str, k: &str, tip: &str| {
                    let b = Rect::from_center_size(pos2(x, r.center().y), vec2(26.0, 26.0));
                    x -= 28.0;
                    let a = ui.interact(b, ui.scope_id().with((k, &s.name)), egui::Sense::click()).on_hover_text(tip);
                    a.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("{tip}: {}", s.host)));
                    paint_icon(ui.painter(), b.center(), g, 13.0, if a.hovered() { EMBER } else { tones(ui).dim });
                    a.clicked()
                };
                if small(ico::PROMPT, "term", "Terminal") { run = Some((format!("term:{}", s.name), true)); }
                if let Some(e) = self.editors.first() && small(ico::CODE, "edit", e.0) { run = Some((format!("edit:{}", s.name), true)); }
            }
            if self.app.sites.len() > PANEL_SITES && ui.add(egui::Label::new(RichText::new(format!("+{} {}", self.app.sites.len() - PANEL_SITES, t("proje daha", "more projects"))).size(12.5).color(tones(ui).dim)).sense(egui::Sense::click())).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                run = Some(("page:sites".into(), true));
            }
        });
        ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| ui.horizontal(|ui| {
            let active = self.app.active("php").map(|p| p.name.clone()).unwrap_or_default();
            let mut sel = active.clone();
            ui.add_enabled_ui(idle, |ui| egui::ComboBox::from_id_salt("panelphp").width(104.0).selected_text(format!("PHP {}", sunucuk::packages::version_in(&active).unwrap_or_default())).show_ui(ui, |ui| {
                for p in self.app.packages.iter().filter(|p| p.kind == "php") { ui.selectable_value(&mut sel, p.name.clone(), p.version()); }
            }));
            if sel != active { run = Some((format!("php:{sel}"), false)); }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if icon_button(ui, ico::SEARCH, t("Komut paleti", "Command palette"), false, vec2(0.0, 0.0)).clicked() { run = Some(("palette".into(), true)); }
            });
        }));
        let Some((id, close)) = run else { return false };
        self.send(id);
        close
    }

    /// Command palette. Returns true when it should close.
    fn palette(&mut self, ui: &mut egui::Ui, p: &mut Popup) -> bool {
        // Taken before the text field, which would move its cursor with them.
        let (up, down, enter) = ui.input_mut(|i| (i.consume_key(Modifiers::NONE, Key::ArrowUp), i.consume_key(Modifiers::NONE, Key::ArrowDown), i.consume_key(Modifiers::NONE, Key::Enter)));
        let (bar, _) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), egui::Sense::hover());
        paint_icon(ui.painter(), pos2(bar.left() + 16.0, bar.center().y), ico::SEARCH, 17.0, EMBER);
        let e = ui.put(Rect::from_min_max(pos2(bar.left() + 38.0, bar.top() + 6.0), bar.max), egui::TextEdit::singleline(&mut p.q).frame(egui::Frame::NONE).font(egui::FontId::proportional(18.0))
            .hint_text(t("Proje, servis, PHP sürümü, port 3306…", "Project, service, PHP version, port 3306…")));
        if !e.has_focus() { e.request_focus(); }
        ui.separator();
        // Also refreshed while it stays open: states and port owners change.
        if p.asked.as_ref().is_none_or(|a| a.0 != p.q || a.1.elapsed() > Duration::from_secs(1)) {
            if p.asked.as_ref().is_none_or(|a| a.0 != p.q) { p.sel = 0; }
            p.hits = if p.q.trim().is_empty() { self.suggestions() } else { self.find(&p.q, 40) };
            p.asked = Some((p.q.clone(), Instant::now()));
            ui.ctx().request_repaint_after(Duration::from_millis(1050));
        }
        let n = p.hits.len();
        if n > 0 {
            p.sel = p.sel.min(n - 1);
            if down { p.sel = (p.sel + 1) % n; }
            if up { p.sel = (p.sel + n - 1) % n; }
        }
        let mut pick = (enter && n > 0).then_some(p.sel);
        let moved = ui.input(|i| i.pointer.delta() != egui::Vec2::ZERO);
        ScrollArea::vertical().max_height(ui.available_height() - 30.0).auto_shrink(false).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            if n == 0 { ui.add_space(12.0); dim(ui, t("Sonuç yok", "No results")); }
            for (i, h) in p.hits.iter().enumerate() {
                let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 38.0), egui::Sense::click());
                resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, i == p.sel, &h.title));
                if resp.hovered() && moved { p.sel = i; }
                if i == p.sel {
                    ui.painter().rect(r, 7.0, EMBER.gamma_multiply(0.18), Stroke::new(1.0, EMBER.gamma_multiply(0.7)), egui::StrokeKind::Inside);
                    if up || down { resp.scroll_to_me(None); }
                }
                paint_icon(ui.painter(), pos2(r.left() + 20.0, r.center().y), h.icon, 15.0, if i == p.sel { EMBER } else { tones(ui).dim });
                let hint = ui.painter().text(pos2(r.right() - 12.0, r.center().y), egui::Align2::RIGHT_CENTER, &h.hint, egui::FontId::proportional(12.0), tones(ui).dim);
                ui.painter().with_clip_rect(Rect::from_min_max(r.min, pos2(hint.left() - 8.0, r.bottom()))).text(pos2(r.left() + 42.0, r.center().y), egui::Align2::LEFT_CENTER, &h.title, egui::FontId::proportional(14.5), ui.visuals().text_color());
                if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() { pick = Some(i); }
            }
        });
        ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
            ui.label(RichText::new(t("↑ ↓ seç   ·   Enter çalıştır   ·   Esc kapat", "↑ ↓ select   ·   Enter run   ·   Esc close")).size(12.0).color(tones(ui).dim));
        });
        let Some(e) = pick.and_then(|i| p.hits.get(i)) else { return false };
        let id = e.id.clone();
        self.recent.retain(|r| *r != id);
        if !id.starts_with("port:") { self.recent.insert(0, id.clone()); self.recent.truncate(4); }
        self.send(id);
        true
    }

    /// What the palette shows before anything is typed: the last commands, then common ones.
    fn suggestions(&self) -> Vec<Entry> {
        let mut ids = self.recent.clone();
        ids.push(if self.status.pids.is_empty() { "start" } else { "stop" }.into());
        ids.extend(self.app.sites.iter().take(4).map(|s| format!("site:{}", s.name)));
        ids.extend(["web", "terminal", "db", "mail", "page:laravel", "page:settings"].map(String::from));
        let mut seen = std::collections::HashSet::new();
        ids.iter().filter(|i| seen.insert(i.as_str())).filter_map(|i| self.entry(i)).collect()
    }
}

/// One button of the panel: a line with the icon at the left, or a taller tile with the icon above up to two lines of text.
fn tile(ui: &mut egui::Ui, e: &Entry, mark: &Mark, size: egui::Vec2, strong: bool, on: bool, live: bool) -> bool {
    let (r, resp) = ui.allocate_exact_size(size, if live && on { egui::Sense::click() } else { egui::Sense::hover() });
    if live { resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, on, &e.title)); }
    let (hot, rest) = (live && on && (resp.hovered() || resp.has_focus()), ui.visuals().widgets.inactive.weak_bg_fill);
    let fill = if strong { tones(ui).card.lerp_to_gamma(EMBER, 0.28) } else if hot { ui.visuals().widgets.hovered.weak_bg_fill } else { rest };
    let line = if strong || hot { EMBER.gamma_multiply(0.9) } else { tones(ui).line };
    let ink = ui.visuals().text_color().gamma_multiply(if on || !live { 1.0 } else { 0.4 });
    let p = ui.painter().with_clip_rect(ui.clip_rect().intersect(r));
    p.rect(r, 8.0, fill, Stroke::new(1.0, line), egui::StrokeKind::Inside);
    let flat = size.y < 50.0;
    let font = if flat { 13.5 } else if size.x < 74.0 { 11.0 } else { 12.5 };
    let mut job = egui::text::LayoutJob::simple(e.title.clone(), egui::FontId::proportional(font), ink, size.x - if flat { 44.0 } else { 8.0 });
    job.wrap.max_rows = if flat { 1 } else { 2 };
    if !flat { job.halign = egui::Align::Center; }
    let g = p.layout_job(job);
    if flat {
        mark.paint(ui, pos2(r.left() + 20.0, r.center().y), 15.0);
        p.galley(pos2(r.left() + 38.0, r.center().y - g.size().y / 2.0), g, ink);
    } else {
        let icon = if size.x < 74.0 { 17.0 } else { 19.0 };
        mark.paint(ui, pos2(r.center().x, r.top() + 22.0), icon);
        p.galley(pos2(r.center().x, r.top() + 54.0 - g.size().y / 2.0), g, ink);
    }
    if !live { return false; }
    resp.on_hover_text(&e.title).on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}
