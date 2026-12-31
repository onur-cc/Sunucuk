//! Settings section "Görev Çubuğu": the tray icon, what the quick panel, the right-click menu and the Jump List contain, and their preview.
use super::{Ui, commands::{fold, list_title}, kit::{self, Mark}, settings::{block, inset, only_if, option, pick, radio, toggle}, theme::*};
use eframe::egui::{self, Align2, EventFilter, FontId, Key, Rect, ScrollArea, Sense, Stroke, StrokeKind, pos2, vec2};
use sunucuk::{config::{Menus, PANEL_SIZES}, i18n::t, packages};

#[derive(Clone, Copy, PartialEq, Default)]
pub enum Tab { #[default] Panel, Tray, Taskbar }

fn list(m: &mut Menus, tab: Tab) -> &mut Vec<String> {
    match tab { Tab::Tray => &mut m.tray, Tab::Taskbar => &mut m.taskbar, Tab::Panel => &mut m.panel }
}

/// The lists that fill themselves make no sense everywhere.
fn extra(tab: Tab) -> &'static [&'static str] {
    match tab { Tab::Tray => &["@projects", "@services", "@php", "-"], Tab::Taskbar => &["@projects", "-"], Tab::Panel => &[] }
}

/// Offered beside the list with one click; everything else is behind "Eylem ekle".
const COMMON: &[&str] = &["start", "stop", "reload", "page:logs", "root", "db", "page:laravel", "terminal", "web", "editor", "composer", "mail", "palette", "page:settings", "open", "page:sites", "page:services", "page:packages", "quit"];

const ROW: f32 = 35.0;

fn moved(ids: &[String], from: usize, to: usize) -> Vec<String> {
    let mut v = ids.to_vec();
    let x = v.remove(from);
    v.insert(to.min(v.len()), x);
    v
}

impl Ui {
    /// Icon in the menus: a program's own logo where it has one.
    pub fn mark(&self, id: &str) -> Mark<'static> {
        let code = || if self.editors.first().is_some_and(|e| e.0 == "VS Code") { Mark::Logo("vscode") } else { Mark::Icon(ico::CODE, EMBER) };
        let plain = egui::Color32::from_rgb(196, 188, 183);
        match id.split_once(':').unwrap_or((id, "")) {
            ("start", _) => Mark::Icon(ico::PLAY, EMBER),
            ("db", _) | ("page", "database") => Mark::Icon(ico::DB, VIOLET),
            ("composer", _) => Mark::Logo("composer"),
            ("page", "laravel") | ("lara", _) => Mark::Logo("laravel"),
            ("editor" | "edit", _) => code(),
            ("svc", s) => packages::kind(s.split(':').next().unwrap_or("")).map_or(Mark::Icon(ico::PLAY, EMBER), |k| Mark::Logo(k.id)),
            ("quit", _) => Mark::Icon(ico::EXIT, plain),
            ("-", _) => Mark::Icon(ico::MIN, plain),
            _ => Mark::Icon(list_title(id).map(|l| l.0).or_else(|| self.entry(id).map(|e| e.icon)).unwrap_or(ico::HELP), plain),
        }
    }

    /// Name of a menu line in the editor; `None` for something that is no longer there.
    fn line_title(&self, id: &str) -> Option<String> {
        if id == "-" { return Some(t("Ayırıcı çizgi", "Separator").into()); }
        if let Some((_, title)) = list_title(id) { return Some(format!("{title} ({})", t("liste", "list"))); }
        let e = self.entry(id)?;
        Some(match id.strip_prefix("svc:") { Some(s) => format!("{}: {}", t("Aç/kapat", "Toggle"), self.service_name(s)), None => e.title })
    }

    pub fn set_taskbar(&mut self, ui: &mut egui::Ui, m: &mut Menus, stays: bool) {
        block(ui, ico::LAPTOP, t("Görev Çubuğu", "Taskbar"), t("Sistem tepsisinde (görev çubuğunda) Sunucuk'a hızlı erişim, panel ve menü ayarları.", "Quick access to Sunucuk from the system tray, with its panel and menus."), 0.0, |ui, _| inset(ui, |ui| {
            toggle(ui, ico::LAPTOP, t("Sistem tepsisinde (tray) göster", "Show in the system tray"), if stays { t("Uygulama kapatılsa bile arka planda çalışmaya devam eder.", "Keeps running in the background when the window is closed.") }
                else { t("Saatin yanında bir simge gösterir.", "Shows an icon next to the clock.") }, &mut m.icon);
            only_if(ui, m.icon, |ui| {
                toggle(ui, ico::BOLT, t("Hızlı paneli etkinleştir", "Enable the quick panel"), t("Tepsi simgesine tıklandığında hızlı işlemler panelini açar.", "Opens the quick actions when you click the tray icon."), &mut m.panel_on);
                toggle(ui, ico::BOX, t("Menüde proje ve servis özetini göster", "Show projects and services in the menu"), t("Hızlı menüde açık servis sayısı ve aktif projeleri gösterir.", "The right-click menu starts with running services and active projects."), &mut m.summary);
                option(ui, ico::DOC, t("Panel açılış davranışı", "Click behaviour"), "", 220.0, |ui| {
                    let mut all = vec![("window", t("Sol tık: Sunucuk'u aç", "Left click: open Sunucuk")), ("menu", t("Sol tık: Hızlı menüyü aç", "Left click: open the menu"))];
                    if m.panel_on { all.insert(0, ("panel", t("Sol tık: Hızlı paneli aç", "Left click: open the panel"))); }
                    let now = m.left_click();
                    let mut sel = now.to_string();
                    pick(ui, "click", &mut sel, &all, 210.0);
                    if sel != now { m.click = sel; }
                });
            });
        }));
        self.quick_actions(ui, m);
    }

    fn quick_actions(&mut self, ui: &mut egui::Ui, m: &mut Menus) {
        let tab = self.form.menu_tab;
        let (title, sub) = match tab {
            Tab::Panel => (t("Hızlı İşlemler (Hızlı Panel)", "Quick actions (panel)"), t("Hızlı panelde görünecek işlemleri düzenleyin. Sürükle-bırakarak sıralamayı değiştirebilir, hangi işlemlerin görüneceğini seçebilirsiniz.", "Choose what the quick panel shows. Drag to change the order, switch off what you do not need.")),
            Tab::Tray => (t("Hızlı İşlemler (Sağ Tık Menüsü)", "Quick actions (right-click menu)"), t("Saatin yanındaki simgeye sağ tıklayınca açılan menü. Sürükle-bırakarak sıralayın.", "The menu that opens with a right click on the icon next to the clock. Drag to change the order.")),
            Tab::Taskbar => (t("Hızlı İşlemler (Görev Çubuğu Menüsü)", "Quick actions (taskbar menu)"), t("Görev çubuğundaki Sunucuk düğmesine sağ tıklayınca açılır. Projeler üstte ayrı bir grupta durur.", "Opens with a right click on Sunucuk's taskbar button. Projects sit in their own group at the top.")),
        };
        let mut ids = list(m, tab).clone();
        let before = ids.clone();
        let mut add = None;
        block(ui, ico::LAYERS, title, sub, 124.0, |ui, head| {
            let mut at = ui.new_child(egui::UiBuilder::new().id_salt("addaction").max_rect(head).layout(egui::Layout::right_to_left(egui::Align::Center)));
            add = self.add_button(&mut at, tab, &before);
            let mut sel = [Tab::Panel, Tab::Tray, Tab::Taskbar].iter().position(|x| *x == tab).unwrap_or(0);
            let default = list(&mut Menus::default(), tab).clone();
            ui.horizontal_wrapped(|ui| {
                if kit::tabs(ui, &[(None, t("Hızlı panel", "Quick panel").into()), (None, t("Sağ tık menüsü", "Right-click menu").into()), (None, t("Görev çubuğu", "Taskbar").into())], &mut sel) { self.form.menu_tab = [Tab::Panel, Tab::Tray, Tab::Taskbar][sel]; }
                if ids != default && icon_button(ui, ico::HISTORY, "", false, vec2(32.0, 32.0)).on_hover_text(t("Bu listeyi varsayılana döndür", "Restore this list")).clicked() { ids = default; }
            });
            let (w, narrow) = (ui.available_width(), ui.available_width() < 480.0);
            let left = if narrow { w } else { (w - 10.0) * 0.61 };
            let mut show = |ui: &mut egui::Ui| {
                let down = egui::Layout::top_down(egui::Align::Min);
                let r = ui.allocate_ui_with_layout(vec2(left, 0.0), down, |ui| inset(ui, |ui| if let Some(v) = self.order(ui, &before) { ids = v; })).response.rect;
                ui.allocate_ui_with_layout(vec2(if narrow { w } else { w - left - 10.0 }, 0.0), down, |ui| inset(ui, |ui| if let Some(id) = self.offers(ui, tab, &before, if narrow { 0.0 } else { r.height() }) { add = Some(id); }));
            };
            if narrow { show(ui); } else { ui.horizontal_top(|ui| { ui.spacing_mut().item_spacing.x = 10.0; show(ui); }); }
            if let Some(id) = add.take() { ids.push(id); }
            inset(ui, |ui| {
                option(ui, ico::GRID, t("Hızlı panel düzeni", "Panel layout"), t("Hızlı panelin görünüm şeklini belirler.", "How the buttons are arranged."), 220.0, |ui| {
                    ui.spacing_mut().item_spacing.x = 14.0;
                    for (v, n) in [("list", t("Liste", "List")), ("grid", t("Izgara (önerilen)", "Grid (recommended)"))] { if radio(ui, m.layout == v, n) { m.layout = v.into(); } }
                });
                option(ui, ico::EXPAND, t("Panel boyutu", "Panel size"), t("Hızlı panelin varsayılan genişliği.", "Width of the quick panel."), 190.0, |ui| {
                    let names = PANEL_SIZES.map(|(k, w)| (k, format!("{} ({w} px)", match k { "small" => t("Küçük", "Small"), "medium" => t("Orta", "Medium"), _ => t("Büyük", "Large") })));
                    pick(ui, "size", &mut m.size, &names.each_ref().map(|(k, n)| (*k, n.as_str())), 180.0);
                });
                option(ui, ico::LIST, t("Panelde ayrıca göster", "Also in the panel"), t("Düğmelerin altındaki listeler.", "Lists below the buttons."), 190.0, |ui| {
                    ui.checkbox(&mut m.projects, t("Projeler", "Projects"));
                    ui.checkbox(&mut m.services, t("Servisler", "Services"));
                });
            });
        });
        if ids != before { *list(m, tab) = ids; }
    }

    /// The list in its order. Drag the handle, or focus it and use the arrow keys, or take the "…" menu.
    fn order(&mut self, ui: &mut egui::Ui, ids: &[String]) -> Option<Vec<String>> {
        let (mut new, mut drag, n) = (None, None, ids.len());
        if n == 0 { ui.add_space(10.0); dim(ui, t("Liste boş. Yandan ya da \"Eylem ekle\" ile ekleyin.", "Nothing here yet. Add something.")); ui.add_space(10.0); }
        let top = ui.cursor().top();
        for (i, id) in ids.iter().enumerate() {
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::hover());
            if i > 0 { ui.painter().hline(r.x_range(), r.top(), Stroke::new(1.0, tones(ui).line.gamma_multiply(0.7))); }
            let bare = id.trim_start_matches('!');
            let (on, title) = (!id.starts_with('!'), self.line_title(bare));
            let name = title.clone().unwrap_or_else(|| format!("{} ({})", bare.split_once(':').map_or(bare, |x| x.1), t("artık yok", "no longer there")));

            let grip = Rect::from_min_size(r.min, vec2(26.0, ROW));
            let g = ui.interact(grip, ui.scope_id().with(("grip", i)), Sense::click_and_drag()).on_hover_cursor(egui::CursorIcon::Grab);
            g.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("{}: {name}", t("Taşı", "Move"))));
            let c = if g.hovered() || g.has_focus() || g.dragged() { EMBER } else { tones(ui).dim };
            for x in [-3.0, 3.0] { for y in [-5.0, 0.0, 5.0] { ui.painter().circle_filled(grip.center() + vec2(x, y), 1.5, c); } }
            if g.clicked() { g.request_focus(); }
            // Once per frame: the focus moves on with the entry, and the next line must not take the same key press.
            if new.is_none() && ui.memory(|m| m.has_focus(g.id)) {
                ui.memory_mut(|m| m.set_focus_lock_filter(g.id, EventFilter { vertical_arrows: true, ..Default::default() }));
                let to = ui.input(|k| if k.key_pressed(Key::ArrowUp) { i.checked_sub(1) } else if k.key_pressed(Key::ArrowDown) { Some(i + 1).filter(|x| *x < n) } else { None });
                if let Some(to) = to { new = Some(moved(ids, i, to)); ui.memory_mut(|m| m.request_focus(ui.scope_id().with(("grip", to)))); }
            }
            if let Some(p) = g.interact_pointer_pos() && (g.dragged() || g.drag_stopped()) {
                let to = (((p.y - top) / ROW).floor().max(0.0) as usize).min(n - 1);
                if g.drag_stopped() { if to != i { new = Some(moved(ids, i, to)); } } else {
                    drag = Some((i, to));
                    ui.set_cursor_icon(egui::CursorIcon::Grabbing);
                    // Scrolls along when the pointer gets near the edge.
                    ui.scroll_to_rect(Rect::from_center_size(p, vec2(1.0, 2.0 * ROW)), None);
                }
            }

            let fade = if drag.is_some_and(|d| d.0 == i) { 0.35 } else if on { 1.0 } else { 0.5 };
            ui.scope(|ui| { ui.multiply_opacity(fade); self.mark(bare).paint(ui, pos2(r.left() + 42.0, r.center().y), 15.0); });
            let ink = if title.is_some() { ui.visuals().text_color() } else { tones(ui).dim }.gamma_multiply(fade);
            text_in(ui, Rect::from_min_max(pos2(r.left() + 64.0, r.top()), pos2(r.right() - 86.0, r.bottom())), &name, kit::bold_font(13.5), ink);

            let mut right = ui.new_child(egui::UiBuilder::new().id_salt(("order", i)).max_rect(r).layout(egui::Layout::right_to_left(egui::Align::Center)));
            let more = right.add(egui::Button::new(egui::RichText::new(ico::MORE).font(icon_font(13.0))).frame(false).min_size(vec2(28.0, 26.0))).on_hover_text(t("Diğer işlemler", "More"));
            more.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("{}: {name}", t("Diğer işlemler", "More"))));
            egui::Popup::menu(&more).show(|ui| {
                ui.set_min_width(150.0);
                if ui.add_enabled(i > 0, egui::Button::new(t("En üste taşı", "Move to top"))).clicked() { new = Some(moved(ids, i, 0)); }
                if ui.add_enabled(i > 0, egui::Button::new(t("Yukarı taşı", "Move up"))).clicked() { new = Some(moved(ids, i, i - 1)); }
                if ui.add_enabled(i + 1 < n, egui::Button::new(t("Aşağı taşı", "Move down"))).clicked() { new = Some(moved(ids, i, i + 1)); }
                ui.separator();
                if ui.button(t("Listeden kaldır", "Remove from the list")).clicked() { let mut v = ids.to_vec(); v.remove(i); new = Some(v); }
            });
            if switch(&mut right, on, &name) { let mut v = ids.to_vec(); v[i] = if on { format!("!{bare}") } else { bare.into() }; new = Some(v); }
        }
        if let Some((from, to)) = drag {
            let y = top + ROW * (to + usize::from(to > from)) as f32;
            ui.painter().hline(ui.min_rect().x_range(), y, Stroke::new(2.0, EMBER));
        }
        new
    }

    /// Common actions that are not in the list yet, as many as fit beside it.
    fn offers(&self, ui: &mut egui::Ui, tab: Tab, ids: &[String], height: f32) -> Option<String> {
        ui.add_space(6.0);
        ui.label(bold(t("Mevcut eylemler", "Available actions")).size(13.5));
        ui.add(egui::Label::new(egui::RichText::new(t("Listeye ekleyebileceğiniz diğer işlemler.", "Other actions you can add.")).size(12.0).color(tones(ui).dim)).wrap());
        ui.add_space(6.0);
        let has = |id: &str| id != "-" && ids.iter().any(|x| x.trim_start_matches('!') == id);
        let (mut hit, max) = (None, ((height - 62.0) / 32.0).max(6.0) as usize);
        for (i, id) in extra(tab).iter().chain(COMMON).filter(|i| !has(i) && !(tab == Tab::Panel && **i == "panel")).filter_map(|i| self.line_title(i).map(|n| (*i, n))).take(max).enumerate() {
            let (id, name) = id;
            let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::click());
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("{}: {name}", t("Ekle", "Add"))));
            if i > 0 { ui.painter().hline(r.x_range(), r.top(), Stroke::new(1.0, tones(ui).line.gamma_multiply(0.7))); }
            let hot = resp.hovered() || resp.has_focus();
            self.mark(id).paint(ui, pos2(r.left() + 12.0, r.center().y), 13.5);
            text_in(ui, Rect::from_min_max(pos2(r.left() + 30.0, r.top()), pos2(r.right() - 32.0, r.bottom())), &name, FontId::proportional(13.0), ui.visuals().text_color());
            let b = Rect::from_center_size(pos2(r.right() - 14.0, r.center().y), vec2(24.0, 24.0));
            ui.painter().rect(b, 6.0, ui.visuals().widgets.inactive.bg_fill, Stroke::new(1.0, if hot { EMBER } else { tones(ui).line }), StrokeKind::Inside);
            paint_icon(ui.painter(), b.center(), ico::ADD, 10.0, if hot { kit::readable(ui, EMBER) } else { ui.visuals().text_color() });
            if resp.on_hover_text(t("Listeye ekle", "Add to the list")).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() { hit = Some(id.to_string()); }
        }
        hit
    }

    /// "Eylem ekle" with a search over everything Sunucuk can do.
    fn add_button(&mut self, ui: &mut egui::Ui, tab: Tab, ids: &[String]) -> Option<String> {
        let mut hit = None;
        let add = icon_button(ui, ico::ADD, t("Eylem ekle", "Add action"), false, vec2(116.0, 32.0));
        ui.painter().rect_stroke(add.rect, 7.0, Stroke::new(1.0, EMBER.gamma_multiply(0.7)), StrokeKind::Inside);
        if add.clicked() {
            let ids = extra(tab).iter().map(|s| s.to_string()).chain(self.entries().into_iter().map(|e| e.id));
            self.set.all = ids.filter_map(|i| self.line_title(&i).map(|t| (i, t))).collect();
        }
        egui::Popup::from_toggle_button_response(&add).width(340.0).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
            ui.set_width(340.0);
            let field = kit::search(ui, &mut self.form.menu_filter, t("Ara…", "Search…"), 340.0);
            if add.clicked() { field.request_focus(); }
            let q = fold(&self.form.menu_filter);
            ScrollArea::vertical().max_height(300.0).auto_shrink([false, true]).show(ui, |ui| {
                for (id, title) in &self.set.all {
                    // A line may repeat, anything else only once.
                    if id != "-" && ids.iter().any(|x| x.trim_start_matches('!') == id) || tab == Tab::Panel && id == "panel" { continue; }
                    if !q.split_whitespace().all(|w| fold(title).contains(w)) { continue; }
                    if kit::link(ui, self.mark(id), title, false).clicked() { hit = Some(id.clone()); }
                }
            });
        });
        hit
    }

    // ---- Preview --------------------------------------------------------------------------

    /// The panel and the menu as they will be once the settings are saved.
    pub fn quick_preview(&self, ui: &mut egui::Ui, m: &Menus) {
        ui.horizontal(|ui| {
            Mark::Icon(ico::STAR, EMBER).show(ui, 18.0);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 1.0;
                ui.label(bold(t("Hızlı Panel Önizlemesi", "Quick panel preview")).size(15.5));
                ui.add(egui::Label::new(egui::RichText::new(t("Yaptığınız değişiklikleri anında görün.", "See your changes right away.")).size(12.5).color(tones(ui).dim)).wrap());
            });
        });
        kit::hairline(ui);
        ui.add_space(2.0);
        if !m.icon || !m.panel_on {
            dim(ui, if m.icon { t("Hızlı panel kapalı.", "The quick panel is off.") } else { t("Tepsi simgesi kapalı; panel ve menü açılmaz.", "The tray icon is off, so panel and menu do not open.") });
        } else {
            let fill = ui.visuals().panel_fill.lerp_to_gamma(EMBER, 0.06);
            egui::Frame::new().fill(fill).stroke(Stroke::new(1.0, EMBER.gamma_multiply(0.7))).corner_radius(10).inner_margin(11).show(ui, |ui| {
                ui.set_width(ui.available_width());
                self.panel_head(ui, false);
                ui.add_space(2.0);
                if self.panel_buttons(m).is_empty() { dim(ui, t("Panelde düğme yok.", "The panel has no buttons.")); }
                ui.scope(|ui| self.panel_tiles(ui, m, false));
                // The lists are long; a line each is enough to see that they are there.
                let mut lists = vec![];
                if m.services { lists.push(format!("{} {}", self.service_ids().len(), t("servis", "services"))); }
                if m.projects { lists.push(format!("{} {}", self.app.sites.len(), t("proje", "projects"))); }
                if !lists.is_empty() { kit::hairline(ui); dim(ui, format!("{}: {}", t("Altındaki listeler", "Lists below"), lists.join(", "))); }
            });
        }
        if !m.icon && self.form.menu_tab != Tab::Taskbar { return; }
        ui.add_space(4.0);
        kit::hairline(ui);
        let bar = self.form.menu_tab == Tab::Taskbar;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            ui.label(bold(if bar { t("Görev Çubuğu Menüsü", "Taskbar menu") } else { t("Hızlı Menü", "Quick menu") }).size(14.5));
            ui.label(t("(Sağ Tık)", "(right click)"));
        });
        let (w, inner) = (ui.available_width(), (ui.available_width() - 40.0).min(250.0));
        ui.horizontal(|ui| {
            ui.add_space((w - inner) / 2.0);
            egui::Frame::new().fill(ui.visuals().widgets.inactive.bg_fill.lerp_to_gamma(tones(ui).card, 0.5)).stroke(Stroke::new(1.0, EMBER.gamma_multiply(0.55))).corner_radius(8).inner_margin(egui::Margin::symmetric(8, 6)).show(ui, |ui| {
                ui.vertical(|ui| { ui.set_width(inner - 16.0); ui.spacing_mut().item_spacing.y = 0.0; self.menu_lines(ui, m, bar); });
            });
        });
    }

    fn menu_lines(&self, ui: &mut egui::Ui, m: &Menus, bar: bool) {
        let line = |ui: &mut egui::Ui, mark: Option<Mark>, text: &str, more: bool, quiet: bool| {
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 29.0), Sense::hover());
            if let Some(k) = mark { k.paint(ui, pos2(r.left() + 14.0, r.center().y), 13.0); }
            let ink = if quiet { tones(ui).dim } else { ui.visuals().text_color() };
            text_in(ui, Rect::from_min_max(pos2(r.left() + if bar { 8.0 } else { 34.0 }, r.top()), pos2(r.right() - 18.0, r.bottom())), text, FontId::proportional(13.0), ink);
            if more { paint_icon(ui.painter(), pos2(r.right() - 8.0, r.center().y), ico::RIGHT, 9.0, tones(ui).dim); }
        };
        let rule = |ui: &mut egui::Ui| { ui.add_space(3.0); kit::hairline(ui); ui.add_space(3.0); };
        if bar {
            // Windows draws this one: projects first under their own title, then the rest without icons of their own.
            if Menus::shown(&m.taskbar).any(|i| i == "@projects") && !self.app.sites.is_empty() {
                line(ui, None, t("Projeler", "Projects"), false, true);
                for s in self.app.sites.iter().filter(|s| s.enabled).take(6) { line(ui, None, &s.host, false, false); }
                rule(ui);
            }
        } else if m.summary {
            let (services, projects) = self.summary();
            line(ui, None, &services, false, true);
            line(ui, None, &projects, true, false);
            rule(ui);
        }
        let mut last = "-";
        for id in Menus::shown(if bar { &m.taskbar } else { &m.tray }) {
            if id == "-" { if last != "-" { rule(ui); } last = id; continue; }
            if bar && id.starts_with('@') { continue; }
            last = id;
            if let Some((_, title)) = list_title(id) { line(ui, Some(self.mark(id)), title, true, false); continue; }
            let up = |s: &str| self.status.pids.contains_key(s).then_some(Mark::Icon(ico::CHECK, EMBER));
            match (self.entry(id), id.strip_prefix("svc:")) {
                (Some(_), Some(s)) if bar => line(ui, None, &format!("{}: {}", t("Aç/kapat", "Toggle"), self.service_name(s)), false, false),
                (Some(_), Some(s)) => line(ui, up(s), &self.service_name(s), false, false),
                (Some(e), None) => line(ui, (!bar).then(|| self.mark(id)), &e.title, false, false),
                (None, _) => if !bar { line(ui, None, id.split_once(':').map_or(id, |x| x.1), false, true); },
            }
        }
    }
}

/// One line of text at the left of `r`, cut short with "…".
fn text_in(ui: &egui::Ui, r: Rect, text: &str, font: FontId, ink: egui::Color32) {
    let mut job = egui::text::LayoutJob::simple_singleline(text.into(), font, ink);
    job.wrap = egui::text::TextWrapping::truncate_at_width(r.width().max(10.0));
    let g = ui.painter().layout_job(job);
    ui.painter().galley(Align2::LEFT_CENTER.align_size_within_rect(g.size(), r).min, g, ink);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moving_an_entry() {
        let v: Vec<String> = ["a", "b", "c", "d"].map(String::from).to_vec();
        assert_eq!(moved(&v, 0, 2), ["b", "c", "a", "d"]);
        assert_eq!(moved(&v, 3, 0), ["d", "a", "b", "c"]);
        assert_eq!(moved(&v, 1, 9), ["a", "c", "d", "b"]);
    }
}
