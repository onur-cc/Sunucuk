//! The settings page. Its nine sections edit a copy of the settings; "Ayarları kaydet" applies all of it together.
use super::{TITLE, Page, Ui, kit::{self, Mark}, theme::*};
use eframe::egui::{self, Align, Align2, Color32, FontId, Layout, Margin, Rect, RichText, ScrollArea, Sense, Stroke, StrokeKind, pos2, vec2};
use sunucuk::{config::Config, env, i18n::t, shell, ssl, win};

#[derive(Clone, Copy, PartialEq, Default)]
pub enum Section { #[default] General, Start, Theme, Taskbar, Notify, Keys, Folders, Updates, Advanced }

#[derive(Default)]
pub struct State {
    section: Section,
    /// Command that a click on the last Windows notification runs.
    pub note: String,
    ask_reset: bool,
    /// Ids and names behind "Eylem ekle", collected when it opens because that takes a while with many projects.
    pub all: Vec<(String, String)>,
}

fn sections() -> [(Section, &'static str, &'static str, &'static str); 9] {
    use Section::*;
    [
        (General, ico::GEAR, t("Genel", "General"), t("Uygulama ve çalışma tercihleri", "How Sunucuk works")),
        (Start, ico::POWER, t("Başlangıç", "Startup"), t("Uygulama açılış davranışı", "What happens at launch")),
        (Theme, ico::PALETTE, t("Tema", "Appearance"), t("Görünüm ve arayüz boyutu", "Theme and interface size")),
        (Taskbar, ico::LAPTOP, t("Görev Çubuğu", "Taskbar"), t("Hızlı panel, tepsi ve menü", "Quick panel, tray and menu")),
        (Notify, ico::BELL, t("Bildirimler", "Notifications"), t("Uyarılar ve bilgilendirmeler", "Warnings and news")),
        (Keys, ico::KEYBOARD, t("Kısayollar", "Shortcuts"), t("Klavye kısayolları ve eylemler", "Keyboard shortcuts")),
        (Folders, ico::FOLDER, t("Yol ve Dizinler", "Folders"), t("Çalışma dizinleri ve araç yolları", "Folders, files and PATH")),
        (Updates, ico::REFRESH, t("Güncellemeler", "Updates"), t("Sürüm ve güncelleme denetimi", "Version and update check")),
        (Advanced, ico::CODE, t("Gelişmiş", "Advanced"), t("Portlar, ağ ve sertifika", "Ports, network, certificate")),
    ]
}

// ---- Blocks of this page ----------------------------------------------------------------------

/// Card with a titled head and an ember glow. `add` gets the place of the head, where `right_w` points stay free at the right.
pub fn block(ui: &mut egui::Ui, icon: &str, title: &str, sub: &str, right_w: f32, add: impl FnOnce(&mut egui::Ui, Rect)) {
    let back = ui.painter().add(egui::Shape::Noop);
    let r = egui::Frame::new().inner_margin(Margin::same(11)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 8.0;
        let w = ui.available_width();
        let sub_text = ui.painter().layout(sub.into(), FontId::proportional(12.5), tones(ui).dim, (w - 54.0 - right_w).max(120.0));
        let (r, _) = ui.allocate_exact_size(vec2(w, (24.0 + sub_text.size().y).max(42.0)), Sense::hover());
        let ib = Rect::from_min_size(r.min, vec2(42.0, 42.0));
        ui.painter().rect_filled(ib, 9.0, EMBER.gamma_multiply(0.18));
        paint_icon(ui.painter(), ib.center(), icon, 21.0, kit::readable(ui, EMBER));
        ui.painter().text(pos2(r.left() + 54.0, r.top() + 10.0), Align2::LEFT_CENTER, title, kit::bold_font(16.5), ui.visuals().text_color());
        ui.painter().galley(pos2(r.left() + 54.0, r.top() + 22.0), sub_text, tones(ui).dim);
        add(ui, r);
    }).response.rect;
    // Ember light from above, gone at the sides and further down.
    let mut m = egui::Mesh::default();
    let (cols, rows, h) = (28u32, 8u32, 80.0f32.min(r.height() - 2.0));
    for y in 0..=rows { for x in 0..=cols {
        let (u, v) = (x as f32 / cols as f32, y as f32 / rows as f32);
        let a = 0.22 * (u * std::f32::consts::PI).sin().powi(2) * (0.4 + 0.6 * u) * (1.0 - v).powi(2);
        m.colored_vertex(pos2(r.left() + 6.0 + (r.width() - 12.0) * u, r.top() + 1.0 + h * v), EMBER.gamma_multiply(a));
        if x > 0 && y > 0 { let k = y * (cols + 1) + x; m.add_triangle(k, k - 1, k - cols - 1); m.add_triangle(k - 1, k - cols - 1, k - cols - 2); }
    } }
    let t = tones(ui);
    ui.painter().set(back, egui::Shape::Vec(vec![egui::epaint::RectShape::new(r, 12.0, t.card, Stroke::new(1.0, t.line.lerp_to_gamma(EMBER, 0.12)), StrokeKind::Inside).into(), m.into()]));
}

/// Box for lines that belong together.
pub fn inset(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    let t = tones(ui);
    egui::Frame::new().fill(t.card.lerp_to_gamma(ui.visuals().panel_fill, 0.45)).stroke(Stroke::new(1.0, t.line)).corner_radius(10).inner_margin(Margin::symmetric(11, 3)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 0.0;
        add(ui);
    });
}

/// "Icon, title, explanation, control" line. The control moves below the text where `right_w` leaves too little for it.
pub fn option(ui: &mut egui::Ui, icon: &str, title: &str, sub: &str, right_w: f32, add: impl FnOnce(&mut egui::Ui)) {
    let first = ui.min_rect().height() < 1.0;
    let w = ui.available_width();
    let below = right_w > 60.0 && w - 38.0 - right_w < 150.0;
    let text_w = w - 38.0 - if below { 0.0 } else { right_w + 8.0 };
    let head = ui.painter().layout(title.into(), kit::bold_font(13.5), ui.visuals().text_color(), text_w);
    let quiet = tones(ui).dim;
    let tail = (!sub.is_empty()).then(|| ui.painter().layout(sub.into(), FontId::proportional(12.5), quiet, text_w));
    let text_h = head.size().y + tail.as_ref().map_or(0.0, |g| g.size().y);
    let line = (text_h + 11.0).max(45.0);
    let (r, _) = ui.allocate_exact_size(vec2(w, line + if below { 36.0 } else { 0.0 }), Sense::hover());
    if !first { ui.painter().hline(r.x_range(), r.top(), Stroke::new(1.0, tones(ui).line.gamma_multiply(0.7))); }
    let y = r.top() + line / 2.0;
    paint_icon(ui.painter(), pos2(r.left() + 14.0, y), icon, 16.0, ui.visuals().text_color().gamma_multiply(0.9));
    let at = pos2(r.left() + 38.0, y - text_h / 2.0);
    let gap = head.size().y;
    ui.painter().galley(at, head, quiet);
    if let Some(g) = tail { ui.painter().galley(at + vec2(0.0, gap), g, quiet); }
    let (area, layout) = if below { (Rect::from_min_max(pos2(at.x, r.top() + line - 4.0), r.max - vec2(0.0, 6.0)), Layout::left_to_right(Align::Center)) }
        else { (Rect::from_min_max(pos2(r.right() - right_w, r.top()), r.max), Layout::right_to_left(Align::Center)) };
    let mut inner = ui.new_child(egui::UiBuilder::new().id_salt(("option", title)).max_rect(area).layout(layout));
    inner.spacing_mut().item_spacing.x = 8.0;
    add(&mut inner);
}

/// Further lines of the same box that only count while `on`.
pub fn only_if(ui: &mut egui::Ui, on: bool, add: impl FnOnce(&mut egui::Ui)) {
    ui.painter().hline(ui.max_rect().x_range(), ui.cursor().top(), Stroke::new(1.0, tones(ui).line.gamma_multiply(0.7)));
    ui.add_enabled_ui(on, |ui| { ui.spacing_mut().item_spacing.y = 0.0; add(ui); });
}

/// Option with a switch. Returns true when it was clicked.
pub fn toggle(ui: &mut egui::Ui, icon: &str, title: &str, sub: &str, on: &mut bool) -> bool {
    let mut hit = false;
    option(ui, icon, title, sub, 44.0, |ui| hit = switch(ui, *on, title));
    *on ^= hit;
    hit
}

pub fn pick(ui: &mut egui::Ui, id: &str, value: &mut String, list: &[(&str, &str)], width: f32) {
    let now = list.iter().find(|x| x.0 == *value).or(list.first()).map_or("", |x| x.1);
    egui::ComboBox::from_id_salt(id).width(width - 8.0).truncate().selected_text(now).show_ui(ui, |ui| for (v, n) in list { ui.selectable_value(value, v.to_string(), *n); });
}

/// One choice of a group. Returns true when clicked.
pub fn radio(ui: &mut egui::Ui, on: bool, text: &str) -> bool {
    let g = ui.painter().layout_no_wrap(text.into(), FontId::proportional(13.0), ui.visuals().text_color());
    let (r, resp) = ui.allocate_exact_size(vec2(g.size().x + 24.0, 26.0), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, on, text));
    let c = pos2(r.left() + 9.0, r.center().y);
    ui.painter().circle_stroke(c, 7.5, Stroke::new(1.6, if on || resp.hovered() || resp.has_focus() { EMBER } else { tones(ui).dim }));
    if on { ui.painter().circle_filled(c, 3.8, EMBER); }
    ui.painter().galley(pos2(r.left() + 24.0, r.center().y - g.size().y / 2.0), g, ui.visuals().text_color());
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

/// Little window in the colours of a theme.
fn theme_card(ui: &mut egui::Ui, w: f32, on: bool, name: &str, dark: &[bool]) -> bool {
    let (r, resp) = ui.allocate_exact_size(vec2(w, 128.0), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, on, name));
    ui.painter().rect(r, 10.0, tones(ui).card.lerp_to_gamma(EMBER, if on { 0.16 } else { 0.0 }), Stroke::new(1.0, if on || resp.hovered() || resp.has_focus() { EMBER } else { tones(ui).line }), StrokeKind::Inside);
    let pic = Rect::from_min_max(r.min + vec2(10.0, 10.0), pos2(r.right() - 10.0, r.bottom() - 32.0));
    let part = pic.width() / dark.len() as f32;
    for (i, d) in dark.iter().enumerate() {
        let p = ui.painter().with_clip_rect(Rect::from_min_size(pos2(pic.left() + part * i as f32, pic.top()), vec2(part, pic.height())).intersect(ui.clip_rect()));
        let (back, card, ink) = if *d { (Color32::from_rgb(13, 12, 13), Color32::from_rgb(38, 35, 37), Color32::from_rgb(120, 113, 110)) } else { (Color32::from_rgb(249, 246, 243), Color32::from_rgb(228, 218, 210), Color32::from_rgb(150, 138, 130)) };
        p.rect(pic, 6.0, back, Stroke::new(1.0, card), StrokeKind::Inside);
        let nav = pic.width() * 0.24;
        for y in 0..4 { p.rect_filled(Rect::from_min_size(pic.min + vec2(8.0, 10.0 + 13.0 * y as f32), vec2(nav - 12.0, 6.0)), 3.0, if y == 1 { EMBER } else { card }); }
        p.rect_filled(Rect::from_min_max(pic.min + vec2(nav + 4.0, 10.0), pic.max - vec2(8.0, pic.height() * 0.5)), 4.0, card);
        for y in 0..2 { p.rect_filled(Rect::from_min_size(pos2(pic.left() + nav + 4.0, pic.center().y + 8.0 + 11.0 * y as f32), vec2(pic.width() * (0.5 - 0.15 * y as f32), 5.0)), 2.0, ink); }
    }
    ui.painter().text(pos2(r.center().x, r.bottom() - 16.0), Align2::CENTER_CENTER, name, if on { kit::bold_font(13.5) } else { FontId::proportional(13.5) }, ui.visuals().text_color());
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

impl Ui {
    pub fn open_settings(&mut self, s: Section) { self.set.section = s; self.open_page(Page::Settings); }

    /// Parts of the look that live outside the pages: the size of everything and the tray icon.
    pub fn apply_look(&self) {
        let zoom = self.app.config.zoom.clamp(80, 150) as f32 / 100.0;
        if (self.ctx.zoom_factor() - zoom).abs() > 0.001 {
            self.ctx.set_zoom_factor(zoom);
            self.ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::MinInnerSize(vec2(900.0, 600.0)));
        }
        if let Some(tray) = &self.tray { let _ = tray.set_visible(self.app.config.menus.icon); }
    }

    pub fn settings(&mut self, ui: &mut egui::Ui) {
        // Taken out for this frame, so the sections can use the rest of `self` freely.
        let mut c = std::mem::take(&mut self.form.settings);
        let dirty = c.over(&self.app.config) != self.app.config;
        self.settings_head(ui, &mut c, dirty);

        // The page fills the window and scrolls inside, so the save button never leaves the view.
        let a = ui.available_rect_before_wrap();
        let (r, _) = ui.allocate_exact_size(vec2(a.width(), (ui.clip_rect().bottom() - a.top()).max(360.0)), Sense::hover());
        let (wide, preview) = (r.width() >= 1000.0, self.set.section == Section::Taskbar);
        let (nav, side) = (if wide { 210.0 } else { 166.0 }, if wide && preview { 330.0 } else { 0.0 });
        self.settings_nav(ui, Rect::from_min_size(r.min, vec2(nav, r.height())));
        let gap = if wide { kit::GAP } else { 10.0 };
        let main = Rect::from_min_max(pos2(r.left() + nav + gap, r.top()), pos2(r.right() - if side > 0.0 { side + gap } else { 0.0 }, r.bottom()));
        ui.scope_builder(egui::UiBuilder::new().id_salt("setmain").max_rect(main), |ui| ScrollArea::vertical().id_salt(self.set.section as u8).auto_shrink(false).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 12.0;
            match self.set.section {
                Section::General => self.set_general(ui, &mut c),
                Section::Start => self.set_start(ui, &mut c),
                Section::Theme => self.set_theme(ui, &mut c),
                Section::Taskbar => { let stays = c.minimize_to_tray; self.set_taskbar(ui, &mut c.menus, stays); if !wide { card(ui, |ui| self.quick_preview(ui, &c.menus)); } }
                Section::Notify => self.set_notify(ui, &mut c),
                Section::Keys => self.set_keys(ui, &mut c),
                Section::Folders => self.set_folders(ui, &mut c),
                Section::Updates => self.set_updates(ui, &mut c),
                Section::Advanced => self.set_advanced(ui, &mut c),
            }
        }));
        if side > 0.0 {
            panel_at(ui, Rect::from_min_max(pos2(r.right() - side, r.top()), r.max), "setside", |ui| ScrollArea::vertical().id_salt("setside").auto_shrink(false).show(ui, |ui| self.quick_preview(ui, &c.menus)));
        }
        self.reset_window(ui.ctx(), &mut c);
        self.form.settings = c;
    }

    fn settings_head(&mut self, ui: &mut egui::Ui, c: &mut Config, dirty: bool) {
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 50.0), Sense::hover());
        let ib = Rect::from_min_size(r.min, vec2(44.0, 44.0));
        ui.painter().rect_filled(ib, 9.0, EMBER.gamma_multiply(0.20));
        paint_icon(ui.painter(), ib.center(), ico::GEAR, 22.0, kit::readable(ui, EMBER));
        let small = r.width() < 760.0;
        let mut right = ui.new_child(egui::UiBuilder::new().id_salt("sethead").max_rect(Rect::from_min_max(pos2(r.left() + 58.0, r.top()), pos2(r.right(), r.top() + 44.0))).layout(Layout::right_to_left(Align::Center)));
        let (mut save, mut discard) = (false, false);
        right.add_enabled_ui(self.busy.is_none(), |ui| save = icon_button(ui, ico::CHECK, t("Ayarları kaydet", "Save settings"), true, vec2(0.0, 36.0)).clicked());
        if icon_button(&mut right, ico::HISTORY, if small { "" } else { t("Varsayılanlara dön", "Restore defaults") }, false, vec2(36.0, 36.0)).on_hover_text(t("Varsayılanlara dön", "Restore defaults")).clicked() { self.set.ask_reset = true; }
        if dirty { discard = icon_button(&mut right, ico::CLOSE, t("Vazgeç", "Discard"), false, vec2(0.0, 36.0)).clicked(); }
        let text = Rect::from_min_max(pos2(r.left() + 58.0, r.top()), pos2(right.min_rect().left() - 12.0, r.bottom()));
        ui.painter().text(pos2(text.left(), r.top() + 13.0), Align2::LEFT_CENTER, t("Ayarlar", "Settings"), kit::bold_font(20.0), ui.visuals().text_color());
        let (sub, ink) = if dirty { (t("Kaydedilmemiş değişiklikler var.", "You have unsaved changes."), kit::readable(ui, AMBER)) } else { (t("Sunucuk'un çalışma şeklini, görünümünü ve kısayollarını özelleştirin.", "Change how Sunucuk works, looks and opens."), tones(ui).dim) };
        let mut low = ui.new_child(egui::UiBuilder::new().id_salt("setsub").max_rect(Rect::from_min_max(pos2(text.left(), r.top() + 26.0), text.max)));
        low.add(egui::Label::new(RichText::new(sub).size(13.0).color(ink)).truncate());
        kit::hairline(ui);
        ui.add_space(4.0);
        if discard { *c = self.app.config.clone(); if std::mem::take(&mut self.form.capturing) { self.set_hotkey(); } }
        if save && !dirty { self.toast(t("Kaydedilecek değişiklik yok", "Nothing to save")); }
        else if save { *c = c.over(&self.app.config); self.save_settings(c); }
    }

    fn settings_nav(&mut self, ui: &mut egui::Ui, r: Rect) {
        let t = tones(ui);
        ui.painter().rect(r, 12.0, t.card, Stroke::new(1.0, t.line), StrokeKind::Inside);
        let (list, two) = (sections(), r.width() > 190.0 && r.height() > 420.0);
        let h = ((r.height() - 12.0) / list.len() as f32).min(if two { 57.0 } else { 46.0 });
        for (i, (s, icon, name, sub)) in list.into_iter().enumerate() {
            let line = Rect::from_min_size(pos2(r.left() + 6.0, r.top() + 6.0 + h * i as f32), vec2(r.width() - 12.0, h));
            let resp = ui.interact(line, egui::Id::unique(("section", i)), Sense::click());
            let on = self.set.section == s;
            resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, true, on, name));
            let b = line.shrink2(vec2(0.0, 1.0));
            if on { ui.painter().rect(b, 8.0, t.card.lerp_to_gamma(EMBER, 0.24), Stroke::new(1.0, EMBER.gamma_multiply(0.9)), StrokeKind::Inside); }
            else if resp.hovered() || resp.has_focus() { ui.painter().rect_filled(b, 8.0, ui.visuals().widgets.inactive.bg_fill); }
            else if i > 0 && self.set.section != sections()[i - 1].0 { ui.painter().hline(line.shrink(8.0).x_range(), line.top(), Stroke::new(1.0, t.line.gamma_multiply(0.7))); }
            let ink = ui.visuals().text_color();
            paint_icon(ui.painter(), pos2(line.left() + 20.0, line.center().y), icon, 17.0, if on { kit::readable(ui, EMBER) } else { ink });
            let p = ui.painter().with_clip_rect(line.shrink(2.0).intersect(ui.clip_rect()));
            let x = line.left() + 41.0;
            p.text(pos2(x, line.center().y - if two { 9.0 } else { 0.0 }), Align2::LEFT_CENTER, name, kit::bold_font(13.5), ink);
            if two { p.text(pos2(x, line.center().y + 9.0), Align2::LEFT_CENTER, sub, FontId::proportional(11.0), t.dim); }
            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() { self.set.section = s; if std::mem::take(&mut self.form.capturing) { self.set_hotkey(); } }
        }
    }

    fn reset_window(&mut self, ctx: &egui::Context, c: &mut Config) {
        if !self.set.ask_reset { return; }
        let m = egui::Modal::new(egui::Id::unique("reset")).show(ctx, |ui| {
            ui.set_width(460.0);
            ui.label(bold(t("Varsayılan ayarlara dönülsün mü?", "Restore the default settings?")).size(18.0));
            dim(ui, t("Bütün bölümler ilk hâline döner: portlar, adres kalıbı, tema, menüler ve kısayol da. Siteleriniz, seçili sürümler, bağlı klasörler, veritabanı parolası ve proje klasörü olduğu gibi kalır.",
                "Every section goes back to its defaults, including ports, address pattern, theme, menus and the shortcut. Your sites, chosen versions, linked folders, the database password and the projects folder stay as they are."));
            dim(ui, t("Siz \"Ayarları kaydet\" diyene kadar hiçbir şey uygulanmaz.", "Nothing is applied until you press \"Save settings\"."));
            ui.horizontal(|ui| (ui.add(primary(t("Varsayılanlara dön", "Restore defaults"))).clicked(), ui.button(t("Vazgeç", "Cancel")).clicked())).inner
        });
        let (yes, no) = m.inner;
        if yes { *c = Config { document_root: c.document_root.clone(), ..Config::default() }.over(&self.app.config); }
        if yes || no || m.should_close() { self.set.ask_reset = false; }
    }

    // ---- Sections -------------------------------------------------------------------------

    fn set_general(&mut self, ui: &mut egui::Ui, c: &mut Config) {
        block(ui, ico::GEAR, t("Genel", "General"), t("Uygulamanın dili ve pencere kapanınca ne olacağı.", "Language, and what happens when the window closes."), 0.0, |ui, _| inset(ui, |ui| {
            option(ui, ico::GLOBE, t("Dil", "Language"), t("Otomatik, Windows'un dilini kullanır.", "Automatic follows Windows."), 190.0, |ui| pick(ui, "lang", &mut c.language, &[("auto", t("Otomatik", "Automatic")), ("tr", "Türkçe"), ("en", "English")], 180.0));
            let tray = c.menus.icon;
            only_if(ui, tray, |ui| { toggle(ui, ico::EXIT, t("Pencere kapanınca tepside çalışmaya devam et", "Keep running in the tray when the window closes"),
                if tray { t("Kapalıyken pencereyi kapatmak Sunucuk'tan çıkar.", "When off, closing the window quits Sunucuk.") } else { t("Tepsi simgesi kapalı olduğu için pencereyi kapatmak Sunucuk'tan çıkar.", "The tray icon is off, so closing the window quits Sunucuk.") }, &mut c.minimize_to_tray); });
            toggle(ui, ico::STOP, t("Çıkarken servisleri durdur", "Stop services on quit"), t("Kapalıyken servisler Sunucuk kapandıktan sonra da çalışır.", "When off, services keep running after Sunucuk quits."), &mut c.stop_on_exit);
        }));
        block(ui, ico::GLOBE, t("Siteler", "Sites"), t("Yeni sitelerin adresi ve varsayılanları.", "Address and defaults of new sites."), 0.0, |ui, _| inset(ui, |ui| {
            option(ui, ico::LINK, t("Adres kalıbı", "Address pattern"), t("{name} proje klasörünün adıdır. {name}.localhost yazarsanız yönetici izni gerekmez.", "{name} is the project folder. {name}.localhost needs no administrator rights."), 190.0, |ui| { ui.add(egui::TextEdit::singleline(&mut c.hostname).desired_width(164.0)); });
            toggle(ui, ico::ADD, t("Klasör eklenince siteyi otomatik aç", "Create sites automatically when folders appear"), t("Proje klasörüne eklenen her klasör bir site olur.", "Every new folder in the projects folder becomes a site."), &mut c.auto_vhosts);
            toggle(ui, ico::LOCK, t("HTTPS varsayılan olarak açık", "HTTPS on by default"), t("Siteler sayfasında site site değiştirilebilir.", "Can be changed per site on the Sites page."), &mut c.ssl);
        }));
        block(ui, ico::HELP, t("Yardım", "Help"), t("Bir şey çalışmadığında.", "When something does not work."), 0.0, |ui, _| inset(ui, |ui| {
            option(ui, ico::BUG, t("Sorun bildir", "Report a problem"), t("Sürümleri, ayarları ve kayıtları parolalar olmadan tek dosyada toplar. Önce size gösterir, hiçbir yere göndermez.", "Collects versions, settings and logs in one file, without passwords. Shows it to you first and sends nothing."), 150.0, |ui| if ui.button(t("Rapor hazırla…", "Make a report…")).clicked() { self.run("report"); });
        }));
    }

    fn set_start(&mut self, ui: &mut egui::Ui, c: &mut Config) {
        block(ui, ico::POWER, t("Başlangıç", "Startup"), t("Windows ve Sunucuk açıldığında olacaklar.", "What happens when Windows and Sunucuk start."), 0.0, |ui, _| inset(ui, |ui| {
            let mut auto = self.form.autostart;
            if toggle(ui, ico::POWER, t("Windows ile başla", "Start with Windows"), t("Oturum açtığınızda tepside sessizce başlar. Hemen uygulanır.", "Starts quietly in the tray when you sign in. Applies at once."), &mut auto) {
                let r = env::set_autostart(auto);
                self.check(r);
                self.form.autostart = env::autostart_enabled();
            }
            toggle(ui, ico::PLAY, t("Sunucuk açılınca servisleri başlat", "Start services when Sunucuk opens"), t("\"Tümünü başlat\" düğmesine basılmış gibi.", "As if you had pressed \"Start all\"."), &mut c.start_services_on_launch);
            let tray = c.menus.icon;
            only_if(ui, tray, |ui| { toggle(ui, ico::MIN, t("Tepside gizli başla", "Start hidden in the tray"), if tray { t("Pencere açılmaz, yalnızca simge görünür.", "Only the icon appears, not the window.") } else { t("Önce Görev Çubuğu bölümünden tepsi simgesini açın.", "Switch the tray icon on first, under Taskbar.") }, &mut c.start_minimized); });
        }));
    }

    fn set_theme(&mut self, ui: &mut egui::Ui, c: &mut Config) {
        block(ui, ico::PALETTE, t("Tema", "Appearance"), t("Renkler ve arayüzün boyutu.", "Colours and the size of the interface."), 0.0, |ui, _| {
            let w = ((ui.available_width() - 20.0) / 3.0).min(240.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                for (v, n, dark) in [("dark", t("Koyu", "Dark"), &[true][..]), ("light", t("Açık", "Light"), &[false]), ("system", t("Sistem", "System"), &[true, false])] {
                    if theme_card(ui, w, c.theme == v, n, dark) { c.theme = v.into(); }
                }
            });
            inset(ui, |ui| option(ui, ico::EXPAND, t("Arayüz boyutu", "Interface size"), t("Yazılar, düğmeler ve hızlı panel birlikte büyür ya da küçülür.", "Text, buttons and the quick panel grow and shrink together."), 130.0, |ui| {
                let mut z = c.zoom.to_string();
                pick(ui, "zoom", &mut z, &[("90", "% 90"), ("100", "% 100"), ("110", "% 110"), ("125", "% 125")], 120.0);
                c.zoom = z.parse().unwrap_or(100);
            }));
        });
    }

    fn set_notify(&mut self, ui: &mut egui::Ui, c: &mut Config) {
        block(ui, ico::BELL, t("Bildirimler", "Notifications"), t("Windows bildirimi olarak gösterilecekler.", "What Windows shows as a notification."), 0.0, |ui, _| {
            ui.add_enabled_ui(c.menus.icon, |ui| inset(ui, |ui| {
                toggle(ui, ico::WARN, t("Bir servis kendiliğinden durunca", "When a service stops on its own"), t("Bildirime tıklayınca Servisler sayfası açılır.", "A click opens the Services page."), &mut c.notify.crash);
                toggle(ui, ico::DOWNLOAD, t("Yeni sürüm çıkınca", "When a new version is out"), if c.check_updates { t("Kurulu paketler için. Her sürüm bir kez bildirilir.", "For installed packages. Each version is announced once.") } else { t("Güncelleme denetimi kapalı olduğu için bildirim gelmez.", "The update check is off, so nothing is announced.") }, &mut c.notify.updates);
                option(ui, ico::BELL, t("Deneme bildirimi", "Test notification"), t("Windows'un Sunucuk bildirimlerini gösterip göstermediğini görün.", "See whether Windows shows notifications from Sunucuk."), 100.0, |ui| {
                    if ui.button(t("Gönder", "Send")).clicked() && !self.tell(TITLE, t("Bildirimler çalışıyor.", "Notifications work."), "page:settings") { self.error = Some(t("Windows bildirimi kabul etmedi.", "Windows did not accept the notification.").into()); }
                });
            }));
            dim(ui, if c.menus.icon { t("Port çakışması, hosts dosyası ve PHP uyarıları her zaman üstteki zil simgesinde durur.", "Port conflicts, the hosts file and PHP warnings are always behind the bell at the top.") }
                else { t("Windows bildirimleri tepsi simgesinden gelir. Önce Görev Çubuğu bölümünden simgeyi açın.", "Windows notifications come from the tray icon. Switch it on first, under Taskbar.") });
        });
    }

    fn set_keys(&mut self, ui: &mut egui::Ui, c: &mut Config) {
        block(ui, ico::KEYBOARD, t("Kısayollar", "Shortcuts"), t("Her programdan ve Sunucuk'un içinden kullanılan tuşlar.", "Keys that work everywhere, and inside Sunucuk."), 0.0, |ui, _| {
            inset(ui, |ui| option(ui, ico::SEARCH, t("Komut paleti", "Command palette"), t("Hangi program açık olursa olsun paleti açar. Ctrl veya Alt içermelidir.", "Opens the palette from any program. Needs Ctrl or Alt."), 330.0, |ui| {
                let on = self.form.capturing;
                let text = if on { t("Tuşlara basın… (Esc: vazgeç)", "Press the keys… (Esc cancels)").to_string() } else if c.hotkey.is_empty() { t("Kapalı", "Off").into() } else { shell::hotkey_label(&c.hotkey) };
                let b = ui.add(egui::Button::selectable(on, text).min_size(vec2(150.0, 30.0)).stroke(Stroke::new(1.0, if on { EMBER } else { tones(ui).line }))).on_hover_text(t("Değiştirmek için tıklayın", "Click to change"));
                if b.clicked() {
                    // With the focus, the button would take Space and Enter for itself.
                    b.surrender_focus();
                    self.form.capturing = !on;
                    // The old shortcut must not open the palette while a new one is being pressed.
                    if !on { self.hotkey = Ok(None); } else { self.set_hotkey(); }
                }
                if !on && !c.hotkey.is_empty() && ui.button(t("Kapat", "Turn off")).clicked() { c.hotkey.clear(); }
                if !on && c.hotkey != "ctrl+alt+space" && ui.button(t("Varsayılan", "Default")).clicked() { c.hotkey = "ctrl+alt+space".into(); }
            }));
            if c.hotkey == self.app.config.hotkey && let Err(e) = &self.hotkey { banner(ui, AMBER, |ui| ui.label(e)); }
            if self.form.capturing {
                let pressed = ui.input(|i| i.events.iter().find_map(|e| match e { egui::Event::Key { key, pressed: true, modifiers, .. } => Some((*key, *modifiers)), _ => None }));
                if let Some((key, m)) = pressed {
                    let mut s = String::new();
                    for (on, n) in [(m.ctrl, "ctrl+"), (m.alt, "alt+"), (m.shift, "shift+")] { if on { s += n; } }
                    s += &key.name().to_ascii_lowercase();
                    let ok = shell::parse_hotkey(&s).is_some();
                    if ok { c.hotkey = s; }
                    if ok || key == egui::Key::Escape { self.form.capturing = false; self.set_hotkey(); }
                }
            }
            inset(ui, |ui| {
                let key = |ui: &mut egui::Ui, text: &str| { kit::chip(ui, text, EMBER); };
                option(ui, ico::SEARCH, t("Pencerede arama", "Search in the window"), t("Üstteki arama kutusuna gider: projeler, servisler, sayfalar.", "Goes to the search box at the top: projects, services, pages."), 110.0, |ui| key(ui, "Ctrl+K"));
                option(ui, ico::LIST, t("Palette gezinme", "Navigating the palette"), t("Seç, çalıştır, kapat.", "Select, run, close."), 150.0, |ui| for k in ["Esc", "Enter", "↑ ↓"] { key(ui, k) });
                option(ui, ico::SWAP, t("Menü sırasını değiştirme", "Changing the menu order"), t("Görev Çubuğu bölümünde, bir satırın tutamacı seçiliyken.", "Under Taskbar, while the handle of a line is selected."), 110.0, |ui| key(ui, "↑ ↓"));
            });
        });
    }

    fn set_folders(&mut self, ui: &mut egui::Ui, c: &mut Config) {
        let p = self.app.paths.clone();
        block(ui, ico::FOLDER, t("Yol ve Dizinler", "Folders"), t("Projelerin yeri, araç yolları ve Sunucuk'un kendi klasörleri.", "Where projects live, tool paths and Sunucuk's own folders."), 0.0, |ui, _| {
            inset(ui, |ui| {
                let own = c.document_root.is_some();
                option(ui, ico::FOLDER, t("Proje klasörü", "Projects folder"), &c.www(&p).display().to_string(), if own { 230.0 } else { 140.0 }, |ui| {
                    if ui.button(t("Seç…", "Choose…")).clicked() && let Some(d) = rfd::FileDialog::new().pick_folder() { c.document_root = Some(d); }
                    if own && ui.button(t("Varsayılan", "Default")).clicked() { c.document_root = None; }
                    if ui.button(t("Aç", "Open")).clicked() { win::shell_open(c.www(&p)); }
                });
                let mut path = self.form.in_path;
                if toggle(ui, ico::PROMPT, t("Araçları PATH'e ekle", "Add tools to PATH"), t("php, composer, node, mysql… her terminalde çalışır. Hemen uygulanır.", "php, composer, node, mysql… work in every terminal. Applies at once."), &mut path) {
                    let r = env::set_user_path(&self.app, path);
                    self.check(r);
                    self.form.in_path = env::in_user_path(&self.app.paths);
                }
            });
            let two = ui.available_width() > 560.0;
            let dirs = [(t("Programlar", "Programs"), p.bin()), (t("Veritabanı verileri", "Database data"), p.data()), (t("Kayıtlar", "Logs"), p.logs()), (t("Yedekler", "Backups"), p.backup()), (t("Yapılandırma", "Configuration"), p.etc())];
            let files = [("Procfile", p.procfile()), ("crontab", p.crontab()), ("quickapps.toml", p.quickapps()), ("sunucuk.toml", p.config())];
            let mut lists = |ui: &mut egui::Ui, w: f32| {
                ui.allocate_ui_with_layout(vec2(w, 0.0), Layout::top_down(Align::Min), |ui| inset(ui, |ui| {
                    ui.add_space(6.0);
                    ui.label(bold(t("Klasörü aç", "Open a folder")).size(13.5));
                    for (n, d) in &dirs { if kit::link(ui, Mark::Icon(ico::FOLDER, EMBER), n, true).on_hover_text(d.display().to_string()).clicked() { win::shell_open(d); } }
                    ui.add_space(6.0);
                }));
                ui.allocate_ui_with_layout(vec2(w, 0.0), Layout::top_down(Align::Min), |ui| inset(ui, |ui| {
                    ui.add_space(6.0);
                    ui.label(bold(t("Dosyayı düzenle", "Edit a file")).size(13.5));
                    for (n, f) in &files { if kit::link(ui, Mark::Icon(ico::DOC, EMBER), n, true).on_hover_text(f.display().to_string()).clicked() { let r = std::process::Command::new("notepad.exe").arg(f).spawn().map_err(Into::into); self.check(r); } }
                    ui.add_space(6.0);
                }));
            };
            let w = ui.available_width();
            if two { ui.horizontal_top(|ui| { ui.spacing_mut().item_spacing.x = 10.0; lists(ui, (w - 10.0) / 2.0); }); } else { lists(ui, w); }
        });
    }

    fn set_updates(&mut self, ui: &mut egui::Ui, c: &mut Config) {
        block(ui, ico::REFRESH, t("Güncellemeler", "Updates"), t("Kurulu paketlerin yeni sürümleri.", "New versions of installed packages."), 0.0, |ui, _| inset(ui, |ui| {
            self.own_option(ui);
            toggle(ui, ico::SYNC, t("Güncellemeleri açılışta kontrol et", "Check for updates at start"), t("Günde iki kez de yinelenir. Paketlerin kendi sitelerine sorar; projeleriniz hakkında hiçbir şey gönderilmez.", "And twice a day. Asks the packages' own sites; nothing about your projects is sent."), &mut c.check_updates);
            let when = match self.updates_store.checked { 0 => t("Henüz kontrol edilmedi.", "Not checked yet.").to_string(), s => format!("{}: {}", t("Son kontrol", "Last check"), local_time(s)) };
            option(ui, ico::HISTORY, t("Şimdi kontrol et", "Check now"), &when, 130.0, |ui| if self.checking { ui.spinner(); } else if ui.button(t("Kontrol et", "Check")).clicked() { self.check_updates_now(); });
            let n = self.updates.len();
            option(ui, ico::BOX, t("Bekleyen güncellemeler", "Available updates"), &if n == 0 { t("Bilinen yeni sürüm yok.", "No newer version known.").to_string() } else { format!("{n} {}", t("yeni sürüm var.", if n == 1 { "newer version." } else { "newer versions." })) }, 130.0, |ui| if ui.button(t("Paketleri aç", "Open packages")).clicked() { self.run("page:packages"); });
        }));
    }

    fn set_advanced(&mut self, ui: &mut egui::Ui, c: &mut Config) {
        block(ui, ico::CODE, t("Gelişmiş", "Advanced"), t("Portlar, ağ erişimi ve sertifika. Çalışan servisler kaydedince yeniden başlar.", "Ports, network access and the certificate. Running services restart when you save."), 0.0, |ui, _| {
            inset(ui, |ui| {
                ui.add_space(8.0);
                ui.label(bold(t("Portlar", "Ports")).size(13.5));
                ui.add_space(4.0);
                let p = &mut c.ports;
                let mut list = [("HTTP", &mut p.http), ("HTTPS", &mut p.https), ("MySQL / MariaDB", &mut p.mysql), ("PostgreSQL", &mut p.postgresql), ("MongoDB", &mut p.mongodb), ("Redis", &mut p.redis),
                    ("Memcached", &mut p.memcached), ("SMTP", &mut p.mail_smtp), (t("E-posta arayüzü", "Mail UI"), &mut p.mail_ui), ("Meilisearch", &mut p.meilisearch), ("SeaweedFS (S3)", &mut p.s3)];
                let all: Vec<u16> = list.iter().map(|x| *x.1).collect();
                let per = ((ui.available_width() / 205.0) as usize).clamp(1, 4);
                let w = (ui.available_width() - 18.0 * (per - 1) as f32) / per as f32;
                for line in list.chunks_mut(per) {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 18.0;
                        for (n, v) in line {
                            let (r, _) = ui.allocate_exact_size(vec2(w, 38.0), Sense::hover());
                            let twice = all.iter().filter(|x| **x == **v).count() > 1;
                            ui.painter().text(r.left_center(), Align2::LEFT_CENTER, *n, FontId::proportional(13.0), if twice { kit::readable(ui, RED) } else { ui.visuals().text_color() });
                            ui.put(Rect::from_min_max(pos2(r.right() - 74.0, r.top() + 5.0), r.max - vec2(0.0, 5.0)), egui::DragValue::new(*v).range(1..=65535).speed(0.2));
                        }
                    });
                }
                ui.add_space(6.0);
            });
            inset(ui, |ui| {
                option(ui, ico::CPU, t("PHP işçi sayısı", "PHP workers"), t("Her PHP sürümünün aynı anda karşıladığı istek sayısı.", "Requests each PHP version handles at once."), 80.0, |ui| { ui.add_sized(vec2(70.0, 28.0), egui::DragValue::new(&mut c.php_workers).range(1..=64)); });
                toggle(ui, ico::DOC, t("hosts dosyasını yönet", "Manage the hosts file"), t("Site adreslerini Windows'a tanıtır, değişince yönetici izni ister. .localhost adresleri için gerekmez.", "Tells Windows about site addresses and asks for administrator rights when they change. Not needed for .localhost."), &mut c.manage_hosts);
                toggle(ui, ico::NETWORK, t("Ağdaki diğer cihazlar erişebilsin", "Allow other devices on the network"), t("Aynı ağdaki herkes sitelerinizi açabilir. Güvendiğiniz ağlarda kullanın.", "Anyone on your network can open your sites. Use it on networks you trust."), &mut c.lan_access);
                let (word, trusted) = (match self.trusted { Some(true) => t("Güveniliyor.", "Trusted."), Some(false) => t("Henüz güvenilmiyor.", "Not trusted yet."), None => t("Kontrol ediliyor…", "Checking…") }, self.trusted == Some(true));
                let sub = format!("{word} {}", t("Tarayıcıların yerel sitelere güvenmesi için bu bilgisayarda üretilen sertifika otoritesini ekler. Anahtar yalnızca bu bilgisayarda kalır, kimseyle paylaşmayın.",
                    "Adds the certificate authority generated on this computer so browsers trust your local sites. Its key stays on this computer; never share it."));
                option(ui, ico::SHIELD, t("HTTPS sertifikası", "HTTPS certificate"), &sub, 160.0, |ui| {
                    if ui.add_enabled(self.trusted.is_some() && self.busy.is_none(), egui::Button::new(if trusted { t("Kaldır", "Remove") } else { t("Güvenilenlere ekle", "Trust") })).clicked() {
                        let tx = self.tx.clone();
                        self.job(Some(t("Sertifika…", "Certificate…")), None, move |a, _| {
                            let r = if trusted { ssl::untrust_ca() } else { ssl::trust_ca(&a.paths) };
                            let _ = tx.send(super::Msg::Trusted(ssl::is_trusted(&a.paths)));
                            r
                        });
                    }
                });
            });
        });
    }

    fn save_settings(&mut self, c: &Config) {
        if !c.hostname.contains("{name}") || !sunucuk::hosts::valid_hostname(&c.hostname.replace("{name}", "a")) {
            self.error = Some(t("Adres kalıbı {name} içermeli, örneğin {name}.test", "The address pattern must contain {name}, for example {name}.test").into());
            return;
        }
        let p = &c.ports;
        let mut all = vec![p.http, p.https, p.mysql, p.postgresql, p.mongodb, p.redis, p.memcached, p.mail_smtp, p.mail_ui, p.meilisearch, p.s3];
        all.sort();
        if all.windows(2).any(|w| w[0] == w[1]) { self.error = Some(t("İki servis aynı portu kullanamaz", "Two services cannot share a port").into()); return; }
        self.apply_config(c.clone());
    }
}

fn local_time(unix: u64) -> String {
    let at = time::OffsetDateTime::from_unix_timestamp(unix as i64).unwrap_or(time::OffsetDateTime::UNIX_EPOCH);
    let at = time::UtcOffset::current_local_offset().map_or(at, |o| at.to_offset(o));
    format!("{:02}.{:02}.{} {:02}:{:02}", at.day(), at.month() as u8, at.year(), at.hour(), at.minute())
}
