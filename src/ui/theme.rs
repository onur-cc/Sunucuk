use eframe::egui::{self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, Margin, RichText, Stroke, Theme, Visuals};
use std::sync::Arc;

pub const EMBER: Color32 = Color32::from_rgb(240, 148, 60);
pub const GREEN: Color32 = Color32::from_rgb(78, 201, 100);
pub const AMBER: Color32 = Color32::from_rgb(232, 180, 60);
pub const RED: Color32 = Color32::from_rgb(232, 90, 80);
pub const VIOLET: Color32 = Color32::from_rgb(176, 120, 220);
pub const BLUE: Color32 = Color32::from_rgb(104, 148, 240);

pub struct Tones { pub nav: Color32, pub card: Color32, pub line: Color32, pub dim: Color32 }

pub fn tones(ui: &egui::Ui) -> Tones {
    if ui.visuals().dark_mode {
        Tones { nav: Color32::from_rgb(17, 15, 16), card: Color32::from_rgb(24, 22, 24), line: Color32::from_rgb(50, 45, 46), dim: Color32::from_rgb(170, 162, 158) }
    } else {
        Tones { nav: Color32::from_rgb(240, 235, 231), card: Color32::WHITE, line: Color32::from_rgb(224, 215, 209), dim: Color32::from_rgb(104, 94, 88) }
    }
}

pub fn install(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    let dir = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into()) + r"\Fonts\";
    for (name, file, family) in [("ui", "segoeui.ttf", FontFamily::Proportional), ("mono", "consola.ttf", FontFamily::Monospace)] {
        if let Ok(b) = std::fs::read(dir.clone() + file) {
            fonts.font_data.insert(name.into(), Arc::new(FontData::from_owned(b)));
            fonts.families.entry(family).or_default().insert(0, name.into());
        }
    }
    if let Ok(b) = std::fs::read(dir + "seguisb.ttf") {
        fonts.font_data.insert("bold".into(), Arc::new(FontData::from_owned(b)));
    }
    // Windows' own line icons: Fluent on 11, MDL2 on 10. Both use the same code points.
    for f in ["SegoeIcons.ttf", "segmdl2.ttf"] {
        if let Ok(b) = std::fs::read(std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into()) + r"\Fonts\" + f) {
            fonts.font_data.insert("icons".into(), Arc::new(FontData::from_owned(b)));
            break;
        }
    }
    let mut icons = fonts.families[&FontFamily::Proportional].clone();
    if fonts.font_data.contains_key("icons") { icons.insert(0, "icons".into()); }
    fonts.families.insert(FontFamily::Name("icons".into()), icons);
    let mut bold = fonts.families[&FontFamily::Proportional].clone();
    if fonts.font_data.contains_key("bold") { bold.insert(0, "bold".into()); }
    fonts.families.insert(FontFamily::Name("bold".into()), bold);
    ctx.set_fonts(fonts);

    for (theme, mut v) in [(Theme::Dark, Visuals::dark()), (Theme::Light, Visuals::light())] {
        let dark = theme == Theme::Dark;
        let (bg, text, widget, hover, line) = if dark {
            (Color32::from_rgb(13, 12, 13), Color32::from_rgb(243, 239, 236), Color32::from_rgb(38, 35, 37), Color32::from_rgb(54, 49, 50), Color32::from_rgb(50, 45, 46))
        } else {
            (Color32::from_rgb(249, 246, 243), Color32::from_rgb(40, 32, 28), Color32::from_rgb(238, 231, 226), Color32::from_rgb(228, 218, 210), Color32::from_rgb(224, 215, 209))
        };
        v.panel_fill = bg;
        v.window_fill = bg;
        v.extreme_bg_color = if dark { Color32::from_rgb(9, 8, 9) } else { Color32::WHITE };
        v.override_text_color = Some(text);
        v.hyperlink_color = if dark { Color32::from_rgb(246, 164, 84) } else { Color32::from_rgb(170, 78, 14) };
        v.selection.bg_fill = EMBER.gamma_multiply(if dark { 0.45 } else { 0.3 });
        v.selection.stroke = Stroke::new(1.0, text);
        for (w, fill) in [(&mut v.widgets.inactive, widget), (&mut v.widgets.hovered, hover), (&mut v.widgets.active, hover), (&mut v.widgets.open, hover)] {
            w.bg_fill = fill;
            w.weak_bg_fill = fill;
            w.bg_stroke = Stroke::new(1.0, line);
            w.corner_radius = CornerRadius::same(6);
            w.expansion = 0.0;
        }
        v.widgets.hovered.bg_stroke = Stroke::new(1.0, EMBER.gamma_multiply(0.7));
        v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, line);
        ctx.set_visuals_of(theme, v);
    }
    ctx.all_styles_mut(|s| {
        s.spacing.item_spacing = egui::vec2(8.0, 8.0);
        s.spacing.button_padding = egui::vec2(11.0, 5.0);
        s.spacing.interact_size.y = 28.0;
        for (k, size) in [(egui::TextStyle::Body, 14.0), (egui::TextStyle::Button, 14.0), (egui::TextStyle::Small, 12.0), (egui::TextStyle::Monospace, 13.0), (egui::TextStyle::Heading, 22.0)] {
            if let Some(f) = s.text_styles.get_mut(&k) { f.size = size; }
        }
    });
}

pub fn bold(s: impl Into<String>) -> RichText { RichText::new(s).family(FontFamily::Name("bold".into())) }

pub fn dim(ui: &mut egui::Ui, s: impl Into<String>) -> egui::Response {
    let c = tones(ui).dim;
    ui.add(egui::Label::new(RichText::new(s).color(c)).wrap())
}

pub fn card<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let t = tones(ui);
    egui::Frame::new().fill(t.card).stroke(Stroke::new(1.0, t.line)).corner_radius(CornerRadius::same(12)).inner_margin(Margin::same(14))
        .show(ui, |ui| { ui.set_width(ui.available_width()); add(ui) }).inner
}

pub fn banner<R>(ui: &mut egui::Ui, color: Color32, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    egui::Frame::new().fill(color.gamma_multiply(0.14)).stroke(Stroke::new(1.0, color.gamma_multiply(0.6))).corner_radius(CornerRadius::same(8)).inner_margin(Margin::symmetric(12, 8))
        .show(ui, |ui| { ui.set_width(ui.available_width()); add(ui) }).inner
}

pub fn dot(ui: &mut egui::Ui, color: Color32) {
    let (r, _) = ui.allocate_exact_size(egui::vec2(12.0, 18.0), egui::Sense::hover());
    ui.painter().circle_filled(r.center(), 5.0, color);
}

pub fn primary(text: &str) -> egui::Button<'static> {
    egui::Button::new(bold(text).color(Color32::from_rgb(30, 14, 6))).fill(EMBER)
}

// ---- Icons, badges and controls of the dashboard --------------------------------------------

pub mod ico {
    pub const HOME: &str = "\u{E80F}"; pub const FOLDER: &str = "\u{E8B7}"; pub const LAYERS: &str = "\u{E81E}"; pub const GLOBE: &str = "\u{E774}"; pub const CLOUD: &str = "\u{E753}";
    pub const DOC: &str = "\u{E8A5}"; pub const PROMPT: &str = "\u{E756}"; pub const GEAR: &str = "\u{E713}"; pub const SEARCH: &str = "\u{E721}";
    pub const BELL: &str = "\u{EA8F}"; pub const ADD: &str = "\u{E710}"; pub const OPEN: &str = "\u{E8A7}"; pub const PLAY: &str = "\u{E768}";
    pub const STOP: &str = "\u{E71A}"; pub const RIGHT: &str = "\u{E76C}"; pub const LOCK: &str = "\u{E72E}"; pub const MAIL: &str = "\u{E715}";
    pub const COPY: &str = "\u{E8C8}"; pub const TRASH: &str = "\u{E74D}"; pub const BOX: &str = "\u{E7B8}";
    pub const CODE: &str = "\u{E943}"; pub const MIN: &str = "\u{E921}"; pub const MAX: &str = "\u{E922}"; pub const RESTORE: &str = "\u{E923}";
    pub const CLOSE: &str = "\u{E8BB}"; pub const EXPAND: &str = "\u{E740}"; pub const PLUG: &str = "\u{EA86}";
    pub const MORE: &str = "\u{E712}"; pub const UP: &str = "\u{E70E}"; pub const DOWN: &str = "\u{E70D}"; pub const REFRESH: &str = "\u{E72C}"; pub const POWER: &str = "\u{E7E8}";
    pub const EDIT: &str = "\u{E70F}"; pub const SAVE: &str = "\u{E74E}"; pub const DOWNLOAD: &str = "\u{E896}"; pub const UPLOAD: &str = "\u{E898}";
    pub const PIN: &str = "\u{E718}"; pub const UNPIN: &str = "\u{E77A}"; pub const LINK: &str = "\u{E71B}"; pub const CALENDAR: &str = "\u{E787}";
    pub const HISTORY: &str = "\u{E81C}"; pub const CLOCK: &str = "\u{E823}"; pub const SYNC: &str = "\u{E895}";
    pub const CHECK: &str = "\u{E73E}"; pub const WARN: &str = "\u{E7BA}"; pub const INFO: &str = "\u{E946}"; pub const HELP: &str = "\u{E897}";
    pub const LEFT: &str = "\u{E76B}"; pub const STAR: &str = "\u{E734}"; pub const STAR_ON: &str = "\u{E735}"; pub const CPU: &str = "\u{E950}"; pub const RAM: &str = "\u{EEA0}"; pub const DISK: &str = "\u{EDA2}";
    pub const KEY: &str = "\u{E8D7}"; pub const EYE: &str = "\u{E7B3}"; pub const EYE_OFF: &str = "\u{ED1A}"; pub const PAUSE: &str = "\u{E769}"; pub const PALETTE: &str = "\u{E790}"; pub const KEYBOARD: &str = "\u{E765}";
    pub const SHIELD: &str = "\u{EA18}"; pub const GRID: &str = "\u{F0E2}"; pub const LIST: &str = "\u{EA37}"; pub const BOLT: &str = "\u{E945}"; pub const BUG: &str = "\u{EBE8}"; pub const PICTURE: &str = "\u{E8B9}";
    pub const SHARE: &str = "\u{E72D}"; pub const LAPTOP: &str = "\u{E7F8}"; pub const CHART: &str = "\u{E9D2}"; pub const BOOK: &str = "\u{E82D}"; pub const TAG: &str = "\u{E8EC}";
    pub const SLIDERS: &str = "\u{E9E9}"; pub const SWAP: &str = "\u{E8AB}"; pub const USER: &str = "\u{E77B}"; pub const NETWORK: &str = "\u{E968}"; pub const TOOLS: &str = "\u{E90F}"; pub const EXIT: &str = "\u{F3B1}";
    /// Not in the Windows font; painted by hand.
    pub const DB: &str = "db";
}

pub fn icon_font(size: f32) -> egui::FontId { egui::FontId::new(size, FontFamily::Name("icons".into())) }

pub fn paint_icon(p: &egui::Painter, center: egui::Pos2, glyph: &str, size: f32, color: Color32) {
    if glyph != ico::DB {
        p.text(center, egui::Align2::CENTER_CENTER, glyph, icon_font(size), color);
        return;
    }
    let (w, h, e) = (size * 0.40, size * 0.42, size * 0.15);
    let s = Stroke::new((size / 15.0).max(1.2), color);
    let arc = |cy: f32, from: f32, to: f32| (0..=16).map(|i| { let a = from + (to - from) * i as f32 / 16.0; center + egui::vec2(w * a.cos(), cy + e * a.sin()) }).collect::<Vec<_>>();
    use std::f32::consts::{PI, TAU};
    p.add(egui::Shape::line(arc(-h + e, 0.0, TAU), s));
    for cy in [-h + e + (h - e) * 0.75, h - e] { p.add(egui::Shape::line(arc(cy, 0.0, PI), s)); }
    for x in [-w, w] { p.line_segment([center + egui::vec2(x, -h + e), center + egui::vec2(x, h - e)], s); }
}

/// Button with a line icon before its text; empty text gives a square icon button.
pub fn icon_button(ui: &mut egui::Ui, glyph: &str, text: &str, strong: bool, min: egui::Vec2) -> egui::Response {
    let font = egui::TextStyle::Button.resolve(ui.style());
    let galley = ui.painter().layout_no_wrap(text.into(), if strong { egui::FontId::new(font.size, FontFamily::Name("bold".into())) } else { font }, Color32::PLACEHOLDER);
    let gap = if text.is_empty() { 0.0 } else { 8.0 };
    let want = egui::vec2(16.0 + gap + galley.size().x + if text.is_empty() { 14.0 } else { 24.0 }, 30.0).max(min);
    let (r, resp) = ui.allocate_exact_size(want, egui::Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), text));
    let on = ui.is_enabled();
    let vis = *ui.style().interact(&resp);
    let ink = if strong { Color32::from_rgb(34, 18, 4) } else { ui.visuals().text_color() }.gamma_multiply(if on { 1.0 } else { 0.4 });
    let fill = if strong { if resp.hovered() { Color32::from_rgb(250, 168, 88) } else { EMBER } } else { vis.weak_bg_fill }.gamma_multiply(if on { 1.0 } else { 0.5 });
    let line = if resp.hovered() || resp.has_focus() { EMBER.gamma_multiply(0.8) } else if strong { EMBER } else { tones(ui).line };
    ui.painter().rect(r, 7.0, fill, Stroke::new(1.0, line), egui::StrokeKind::Inside);
    let left = r.center().x - (16.0 + gap + galley.size().x) / 2.0;
    paint_icon(ui.painter(), egui::pos2(left + 8.0, r.center().y), glyph, 14.0, ink);
    ui.painter().galley_with_override_text_color(egui::pos2(left + 16.0 + gap, r.center().y - galley.size().y / 2.0), galley, ink);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// On/off switch. Returns true when clicked.
pub fn switch(ui: &mut egui::Ui, on: bool, name: &str) -> bool {
    let (r, resp) = ui.allocate_exact_size(egui::vec2(40.0, 22.0), egui::Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Switch, ui.is_enabled(), on, name));
    let f = ui.ctx().animate_bool(resp.id, on);
    let a = if ui.is_enabled() { 1.0 } else { 0.45 };
    let off = if ui.visuals().dark_mode { Color32::from_rgb(62, 58, 60) } else { Color32::from_rgb(196, 186, 180) };
    ui.painter().rect_filled(r, 11.0, off.lerp_to_gamma(EMBER, f).gamma_multiply(a));
    if resp.has_focus() { ui.painter().rect_stroke(r.expand(2.0), 13.0, Stroke::new(1.0, EMBER), egui::StrokeKind::Outside); }
    ui.painter().circle_filled(egui::pos2(r.left() + 11.0 + 18.0 * f, r.center().y), 8.0, Color32::WHITE.gamma_multiply(a));
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

/// One of our own pictures as a texture that stays smooth when it is drawn smaller.
pub fn picture(ctx: &egui::Context, name: &str, (w, h, px): crate::brand::Picture) -> egui::TextureHandle {
    ctx.load_texture(name, egui::ColorImage::from_rgba_premultiplied([w as usize, h as usize], px), egui::TextureOptions { mipmap_mode: Some(egui::TextureFilter::Linear), ..egui::TextureOptions::LINEAR })
}

include!(concat!(env!("OUT_DIR"), "/logos.rs"));

/// Marks too dark for a dark card; drawn in the text colour there and in their own colours on a light one.
const DARK_MARKS: &[&str] = &["adminer", "mariadb", "mysql", "ngrok", "symfony", "deno"];

/// The service's own logo, or a letter badge where there is none.
pub fn badge(ui: &mut egui::Ui, id: &str) {
    let (r, _) = ui.allocate_exact_size(egui::vec2(30.0, 26.0), egui::Sense::hover());
    logo(ui, r.center(), 26.0, id);
}

/// The same at an exact place, `size` points high.
pub fn logo(ui: &egui::Ui, center: egui::Pos2, size: f32, id: &str) {
    let kind = match id.split(':').next().unwrap_or("") { "lara" => "laravel", "wpcli" => "wordpress", "compass" => "mongodb", k => k };
    let r = egui::Rect::from_center_size(center, egui::vec2(size * 1.15, size));
    if let Some((_, px)) = LOGOS.iter().find(|l| l.0 == kind) {
        let mono = ui.visuals().dark_mode && DARK_MARKS.contains(&kind);
        let key = egui::Id::unique(("logo", kind, mono));
        let tex = ui.data(|d| d.get_temp::<egui::TextureHandle>(key)).unwrap_or_else(|| {
            // Whitened copies take any colour through the tint.
            let px: Vec<u8> = if mono { px.chunks(4).flat_map(|p| [p[3]; 4]).collect() } else { px.to_vec() };
            let t = ui.ctx().load_texture(kind, egui::ColorImage::from_rgba_premultiplied([96, 96], &px), egui::TextureOptions { mipmap_mode: Some(egui::TextureFilter::Linear), ..egui::TextureOptions::LINEAR });
            ui.data_mut(|d| d.insert_temp(key, t.clone()));
            t
        });
        let whole = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
        // Mailpit's envelope is white, so a light card needs a plate behind it.
        let plate = !ui.visuals().dark_mode && kind == "mailpit";
        if plate { ui.painter().rect_filled(egui::Rect::from_center_size(r.center(), egui::vec2(size, size)), 6.0, Color32::from_rgb(52, 60, 70)); }
        let side = if plate { size * 0.73 } else { size };
        ui.painter().image(tex.id(), egui::Rect::from_center_size(r.center(), egui::vec2(side, side)), whole, if mono { ui.visuals().text_color() } else { Color32::WHITE });
        return;
    }
    let (text, c) = tag(kind);
    ui.painter().rect(r.shrink2(egui::vec2(0.0, 1.0)), 6.0, c.gamma_multiply(0.22), Stroke::new(1.0, c.gamma_multiply(0.7)), egui::StrokeKind::Inside);
    let ink = if ui.visuals().dark_mode { c.lerp_to_gamma(Color32::WHITE, 0.35) } else { c.lerp_to_gamma(Color32::BLACK, 0.45) };
    ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, text, egui::FontId::new(size * 0.44, FontFamily::Name("bold".into())), ink);
}

pub fn tag(kind: &str) -> (&'static str, Color32) {
    let rgb = Color32::from_rgb;
    match kind.split(':').next().unwrap_or("") {
        "nginx" => ("N", rgb(60, 180, 90)), "apache" => ("A", rgb(214, 70, 90)), "php" => ("php", rgb(130, 136, 210)), "mysql" => ("My", rgb(70, 160, 200)),
        "mariadb" => ("Ma", rgb(170, 120, 90)), "postgresql" => ("Pg", rgb(80, 130, 200)), "mongodb" => ("Mo", rgb(80, 170, 90)), "redis" => ("R", rgb(224, 80, 66)),
        "memcached" => ("Mc", rgb(60, 160, 150)), "mailpit" => ("@", rgb(226, 178, 60)), "meilisearch" => ("Ms", rgb(230, 90, 150)), "lara" | "laravel" => ("L", rgb(240, 100, 70)),
        "proc" | "cron" => ("P", rgb(150, 150, 160)), "heidisql" => ("H", rgb(110, 180, 80)),
        "seaweedfs" => ("S3", rgb(70, 170, 130)), "dbgate" => ("Db", rgb(70, 140, 220)), "redisdesktop" => ("RD", rgb(224, 80, 66)), _ => ("•", rgb(150, 150, 160)),
    }
}

/// Status label with a dot; `right` is the middle of its right edge.
pub fn pill(ui: &egui::Ui, right: egui::Pos2, text: &str, color: Color32) {
    let ink = if ui.visuals().dark_mode { color } else { color.lerp_to_gamma(Color32::BLACK, 0.4) };
    let g = ui.painter().layout_no_wrap(text.into(), egui::FontId::proportional(12.0), ink);
    let r = egui::Rect::from_min_max(right - egui::vec2(g.size().x + 30.0, 12.0), right + egui::vec2(0.0, 12.0));
    ui.painter().rect_filled(r, 12.0, color.gamma_multiply(0.16));
    ui.painter().circle_filled(egui::pos2(r.left() + 12.0, r.center().y), 3.5, color);
    ui.painter().galley(egui::pos2(r.left() + 20.0, r.center().y - g.size().y / 2.0), g, ink);
}

/// Card at an exact place, for the dashboard grid.
pub fn panel_at<R>(ui: &mut egui::Ui, r: egui::Rect, id: &str, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let t = tones(ui);
    ui.painter().rect(r, 12.0, t.card, Stroke::new(1.0, t.line), egui::StrokeKind::Inside);
    ui.scope_builder(egui::UiBuilder::new().id_salt(id).max_rect(r.shrink2(egui::vec2(14.0, 12.0))), |ui| { ui.set_clip_rect(ui.clip_rect().intersect(r.shrink(1.0))); add(ui) }).inner
}

/// Soft ember ribbons for the bottom of the sidebar, drawn once.
pub fn ribbons() -> egui::ColorImage {
    let (w, h) = (190usize, 300usize);
    let mut px = Vec::with_capacity(w * h);
    for y in 0..h {
        for x in 0..w {
            let (u, v) = (x as f32 / w as f32, y as f32 / h as f32);
            let glow = |base: f32, amp: f32, f: f32, ph: f32, soft: f32| { let d = v - (base - u * 0.28 + amp * (u * f + ph).sin()); if d < 0.0 { (d * 90.0).exp() } else { (-d * soft).exp() } };
            let a = (0.55 * glow(0.52, 0.06, 4.2, 0.4, 7.0) + 0.38 * glow(0.86, 0.08, 3.4, 2.0, 9.0)) * (v * 3.0).min(1.0) * (0.35 + 0.65 * (1.0 - u));
            px.push(Color32::from_rgba_unmultiplied(226, 104, 34, (a.clamp(0.0, 1.0) * 120.0) as u8));
        }
    }
    egui::ColorImage::new([w, h], px)
}
