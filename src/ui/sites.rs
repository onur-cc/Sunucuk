//! Sites page: figures, a table of all projects with their PHP and HTTPS on the spot, and details of the selected one.
//! Creating and rare settings live in windows (`site_windows.rs`).
use super::{Page, Ui, kit::{self, Mark, Stat}, pages::row, theme::*};
pub use super::site_windows::Backup;
use eframe::egui::{self, Align, Align2, Color32, FontId, Layout, Rect, RichText, ScrollArea, Sense, Stroke, StrokeKind, pos2, vec2};
use std::{path::Path, time::{Duration, Instant}};
use sunucuk::{config::SiteConfig, env, hosts, i18n::t, laravel, packages, sites::{self, Site}, ssl, webconf, win};

const LINE: f32 = 54.0;
const SIDE: f32 = 320.0;
const PER_PAGE: [usize; 3] = [10, 25, 50];

#[derive(Default)]
pub struct State {
    /// Site shown at the side.
    site: Option<String>,
    // Filters; None lets everything through.
    kind: Option<&'static str>,
    on: Option<bool>,
    ssl: Option<bool>,
    php: Option<String>,
    sort: Col,
    down: bool,
    per: usize,
    page: usize,
    /// How much room the side panel took last time.
    side_h: f32,
    facts: Option<(String, Instant, Facts)>,
    asking: bool,
    /// Site whose virtual host the user wants to edit.
    pub vhost: Option<String>,
}

impl State {
    /// Reads the selected site's files again.
    pub fn forget(&mut self) { self.facts = None; }
}

#[derive(Clone, Copy, Default, PartialEq)]
enum Col { #[default] Site, Kind, Php, Ssl, Port, Root, Tools }

/// Read from the project's files off the UI thread.
#[derive(Clone, Default)]
struct Facts { env: bool, db: Option<String>, own_vhost: bool }

/// Logo that stands for a project of this kind; None gives a folder.
pub fn logo(framework: &str) -> Option<&'static str> {
    match framework {
        "Laravel" => Some("laravel"),
        "WordPress" => Some("wordpress"),
        "React" => Some("react"),
        "Next.js" | "Node.js" | "Vite" => Some("nodejs"),
        "Django" => Some("python"),
        "PHP" | "Symfony" | "Drupal" | "Joomla" | "CodeIgniter" => Some("php"),
        _ => None,
    }
}

pub fn mark(ui: &mut egui::Ui, kind: Option<&str>) {
    if let Some(k) = kind { badge(ui, k); return; }
    let (r, _) = ui.allocate_exact_size(vec2(30.0, 26.0), Sense::hover());
    paint_icon(ui.painter(), r.center(), ico::FOLDER, 20.0, EMBER);
}

fn kind_mark(framework: &str) -> Mark<'static> { logo(framework).map_or(Mark::Icon(ico::DOC, EMBER), Mark::Logo) }

fn kind_name(framework: &str) -> &str { if framework == "PHP" { t("PHP (Sade)", "PHP (plain)") } else { framework } }

/// Serves PHP itself; the others are static files or have a server of their own.
fn runs_php(s: &Site) -> bool { s.proxy.is_none() && !["HTML", "React", "Vite", "Next.js", "Node.js", "Django"].contains(&s.framework) }

fn menu_item(ui: &mut egui::Ui, glyph: &str, text: &str, on: bool) -> bool {
    ui.add_enabled_ui(on, |ui| {
        let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::click());
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, on, text));
        if on && (resp.hovered() || resp.has_focus()) { ui.painter().rect_filled(r, 6.0, ui.visuals().widgets.hovered.weak_bg_fill); }
        let ink = ui.visuals().text_color().gamma_multiply(if on { 1.0 } else { 0.4 });
        paint_icon(ui.painter(), pos2(r.left() + 16.0, r.center().y), glyph, 14.0, ink);
        ui.painter().text(pos2(r.left() + 34.0, r.center().y), Align2::LEFT_CENTER, text, FontId::proportional(13.5), ink);
        resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
    }).inner
}

/// Path in the free width. Its end tells projects apart, so the beginning goes first.
fn path_label(ui: &mut egui::Ui, p: &Path) {
    let (full, w) = (p.display().to_string(), ui.available_width());
    let fits = |s: &str| ui.painter().layout_no_wrap(s.into(), FontId::proportional(13.0), Color32::WHITE).size().x <= w;
    let mut text = full.clone();
    let mut rest = full.as_str();
    while !fits(&text) && let Some((_, r)) = rest.split_once('\\') { rest = r; text = format!("…\\{r}"); }
    ui.add(egui::Label::new(RichText::new(text).size(13.0)).truncate()).on_hover_text(full);
}

fn small_button(ui: &mut egui::Ui, glyph: &str, hint: &str) -> bool { icon_button(ui, glyph, "", false, vec2(0.0, 0.0)).on_hover_text(hint).clicked() }

impl Ui {
    pub fn sites(&mut self, ui: &mut egui::Ui) {
        let list = self.app.sites.clone();
        kit::header(ui, Mark::Icon(ico::GLOBE, EMBER), t("Siteler", "Sites"), t("Yerel alan adlarınızı ve sanal host (vhost) yapılandırmalarınızı yönetin.", "Manage your local domains and virtual hosts."), |ui| {
            if small_button(ui, ico::FOLDER, t("Projeler klasörünü aç", "Open the projects folder")) { win::shell_open(self.app.config.www(&self.app.paths)); }
            self.hosts_button(ui, t("Hosts dosyasını aç", "Open hosts file"), ico::DOC, vec2(0.0, 34.0));
            if icon_button(ui, ico::ADD, t("Yeni site oluştur", "Create new site"), true, vec2(0.0, 34.0)).clicked() { self.form.new_open = true; }
        });
        self.notices(ui);
        self.sharing(ui);
        if self.form.creating && !self.form.new_open {
            banner(ui, EMBER, |ui| row(ui, |ui| { ui.spinner(); ui.label(format!("{} {}", self.form.new_name, t("oluşturuluyor…", "is being created…"))); }, |ui| if ui.button(t("Göster", "Show")).clicked() { self.form.new_open = true; }));
        }
        if list.is_empty() { self.no_sites(ui); return; }
        let web_up = self.status.pids.contains_key(&self.app.config.web_server);
        if !web_up {
            banner(ui, tones(ui).dim.gamma_multiply(0.5), |ui| row(ui, |ui| { ui.label(t("Servisler kapalı. Siteler açılmak için onları bekliyor.", "The services are off. Sites open once they run.")); }, |ui| {
                ui.add_enabled_ui(self.busy.is_none(), |ui| if icon_button(ui, ico::PLAY, t("Başlat", "Start"), false, vec2(0.0, 0.0)).clicked() { self.start_all(); });
            }));
            ui.add_space(4.0);
        }

        let shown = self.shown_sites(&list);
        let per = PER_PAGE[self.sites.per];
        self.sites.page = self.sites.page.min(shown.len().saturating_sub(1) / per);
        let current: Vec<&Site> = shown.iter().skip(self.sites.page * per).take(per).copied().collect();
        let sel = self.sites.site.as_ref().and_then(|n| shown.iter().find(|s| s.name == *n)).or(current.first()).copied().cloned();

        let beside = ui.available_width() - SIDE - kit::GAP >= 520.0;
        let (main, side) = kit::split(ui, SIDE, if beside { self.sites.side_h.max(530.0) } else { 530.0 }, self.sites.side_h.max(200.0));
        ui.scope_builder(egui::UiBuilder::new().id_salt("sitesmain").max_rect(main), |ui| {
            self.site_stats(ui, &list, web_up);
            let r = Rect::from_min_max(ui.cursor().min, main.max);
            panel_at(ui, r, "sitelist", |ui| self.site_table(ui, &list, shown.len(), &current, sel.as_ref(), web_up));
        });
        let h = panel_at(ui, side, "siteside", |ui| {
            match &sel { Some(s) => self.site_side(ui, s, web_up), None => { dim(ui, t("Ayrıntıları görmek için bir site seçin.", "Pick a site to see its details.")); } }
            ui.min_rect().height() + 24.0
        });
        if (h - self.sites.side_h).abs() > 1.0 { self.sites.side_h = h; ui.ctx().request_repaint(); }
    }

    /// Shown only: Windows lets just administrators save this file, and Sunucuk looks after its own lines.
    fn hosts_button(&mut self, ui: &mut egui::Ui, text: &str, glyph: &str, min: egui::Vec2) {
        let hint = t("Not Defteri'nde açar. Değiştirip kaydetmek için Not Defteri'nin yönetici olarak açılması gerekir. Sitelerinizin satırlarını Sunucuk kendisi yazar.",
            "Opens it in Notepad. Saving changes needs Notepad to run as administrator. Sunucuk writes the lines of your sites itself.");
        if icon_button(ui, glyph, text, false, min).on_hover_text(hint).clicked() {
            self.later(|_| notepad(&hosts::hosts_file()), |ui, r| { ui.check(r); });
        }
    }

    fn php_of(&self, s: &Site) -> String { webconf::site_php(&self.app, Some(s)).map(|p| p.version()).unwrap_or_default() }

    /// The port of its address.
    fn port_of(&self, s: &Site) -> u16 { if s.ssl { self.app.config.ports.https } else { self.app.config.ports.http } }

    fn site_state(&self, ui: &egui::Ui, s: &Site, web_up: bool) -> (&'static str, Color32) {
        if !s.enabled { return (t("Kapalı", "Off"), tones(ui).dim); }
        if !web_up { return (t("Servis kapalı", "Service off"), tones(ui).dim); }
        let php = webconf::site_php(&self.app, Some(s)).is_some_and(|p| self.status.pids.contains_key(&format!("php:{}", p.name)));
        if runs_php(s) && !php { return (t("PHP çalışmıyor", "PHP is not running"), AMBER); }
        (t("Aktif", "Active"), GREEN)
    }

    /// What passes the search and the filters, in the chosen order.
    fn shown_sites<'a>(&self, list: &'a [Site]) -> Vec<&'a Site> {
        let (q, f) = (self.form.filter.trim().to_lowercase(), &self.sites);
        let mut v: Vec<&Site> = list.iter()
            .filter(|s| f.kind.is_none_or(|k| s.framework == k) && f.on.is_none_or(|b| s.enabled == b) && f.ssl.is_none_or(|b| s.ssl == b) && f.php.as_ref().is_none_or(|p| self.php_of(s) == *p))
            .filter(|s| q.is_empty() || s.name.to_lowercase().contains(&q) || s.names().iter().any(|n| n.contains(&q)) || s.framework.to_lowercase().contains(&q)).collect();
        match f.sort {
            Col::Site | Col::Tools => v.sort_by(|a, b| a.host.cmp(&b.host)),
            Col::Kind => v.sort_by(|a, b| (a.framework, &a.host).cmp(&(b.framework, &b.host))),
            Col::Php => v.sort_by_cached_key(|s| (packages::version_key(&self.php_of(s)), s.host.clone())),
            Col::Ssl => v.sort_by_key(|s| (!s.ssl, &s.host)),
            Col::Port => v.sort_by_key(|s| (self.port_of(s), &s.host)),
            Col::Root => v.sort_by(|a, b| a.root.cmp(&b.root)),
        }
        if f.down { v.reverse(); }
        v
    }

    fn site_stats(&mut self, ui: &mut egui::Ui, list: &[Site], web_up: bool) {
        let on = list.iter().filter(|s| s.enabled).count();
        let ports: Vec<String> = std::iter::once(self.app.config.ports.http).chain(self.app.any_ssl().then_some(self.app.config.ports.https)).map(|p| p.to_string()).collect();
        let (up, off) = ((t("Aktif", "Active").to_string(), GREEN), (t("Kapalı", "Off").to_string(), tones(ui).dim));
        // Longer port numbers leave no room for a label next to the count, so they take its place.
        let long = web_up && ports.concat().len() > 6 && ui.available_width() >= 760.0;
        let hit = kit::stats(ui, &[
            Stat { icon: ico::FOLDER, color: EMBER, name: t("Toplam site", "Total sites"), value: list.len().to_string(), note: None, meter: None },
            Stat { icon: ico::LOCK, color: GREEN, name: t("SSL etkin", "SSL enabled"), value: format!("{} / {}", list.iter().filter(|s| s.ssl).count(), list.len()), note: None, meter: None },
            Stat { icon: ico::LAYERS, color: VIOLET, name: if ui.available_width() < 760.0 { t("Sanal host", "Vhosts") } else { t("Sanal host (vhost)", "Virtual hosts") }, value: on.to_string(), note: Some(if web_up { up } else { off.clone() }), meter: None },
            Stat { icon: ico::NETWORK, color: BLUE, name: t("Açık portlar", "Open ports"), value: if long { ports.join(" · ") } else if web_up { ports.len().to_string() } else { "0".into() }, note: (!long).then(|| if web_up { (ports.join(", "), BLUE) } else { off }), meter: None },
        ]);
        let f = &mut self.sites;
        match hit {
            Some(0) => { (f.kind, f.on, f.ssl, f.php) = (None, None, None, None); self.form.filter.clear(); }
            Some(1) => f.ssl = if f.ssl == Some(true) { None } else { Some(true) },
            Some(2) => f.on = if f.on == Some(true) { None } else { Some(true) },
            Some(3) => self.open_page(Page::Settings),
            _ => {}
        }
    }

    fn site_table(&mut self, ui: &mut egui::Ui, list: &[Site], total: usize, current: &[&Site], sel: Option<&Site>, web_up: bool) {
        // Text that can be selected would take the clicks meant for the line.
        ui.style_mut().interaction.selectable_labels = false;
        let w = ui.available_width();
        ui.horizontal_top(|ui| {
            ui.allocate_ui_with_layout(vec2(w - 148.0, 32.0), Layout::top_down(Align::Min), |ui| {
                ui.set_width(w - 148.0);
                let mut kinds: Vec<(&'static str, usize)> = vec![];
                for s in list { match kinds.iter_mut().find(|k| k.0 == s.framework) { Some(k) => k.1 += 1, None => kinds.push((s.framework, 1)) } }
                kinds.sort_by_key(|k| (std::cmp::Reverse(k.1), k.0));
                let mut tabs = vec![(None, format!("{} ({})", t("Tümü", "All"), list.len()))];
                tabs.extend(kinds.iter().map(|k| (Some(kind_mark(k.0)), format!("{} ({})", k.0, k.1))));
                let mut i = self.sites.kind.and_then(|k| kinds.iter().position(|x| x.0 == k)).map_or(0, |i| i + 1);
                if kit::tabs(ui, &tabs, &mut i) { self.sites.kind = (i > 0).then(|| kinds[i - 1].0); self.sites.page = 0; }
            });
            ui.with_layout(Layout::right_to_left(Align::Min), |ui| self.site_filters(ui, list));
        });
        let hint = format!("{} {})…", t("Site ara (ör.", "Search sites (e.g."), list[0].host);
        if kit::search(ui, &mut self.form.filter, &hint, w).changed() { self.sites.page = 0; }

        // Narrow windows do without the folder, then without the names of the frameworks.
        let mut cols = vec![(Col::Site, -1.5), (Col::Kind, if w < 700.0 { 34.0 } else { 104.0 }), (Col::Php, 78.0), (Col::Ssl, 78.0), (Col::Port, 46.0)];
        if w >= 740.0 { cols.push((Col::Root, -1.0)); }
        cols.push((Col::Tools, 4.0 * 30.0 + 3.0 * 4.0));
        let table = kit::Table::new(ui, &cols.iter().map(|c| c.1).collect::<Vec<_>>());
        ui.spacing_mut().item_spacing.y = 2.0;
        self.site_head(ui, &table, &cols, w < 700.0);
        ScrollArea::vertical().id_salt("siterows").max_height((ui.available_height() - 46.0).max(LINE)).auto_shrink(false).show(ui, |ui| {
            if current.is_empty() { ui.add_space(10.0); dim(ui, t("Aramaya ve filtrelere uyan site yok.", "No site matches the search and the filters.")); }
            for s in current { self.site_line(ui, &table, &cols, s, sel.is_some_and(|x| x.name == s.name), web_up); }
        });
        self.site_foot(ui, total, current.len());
    }

    fn site_filters(&mut self, ui: &mut egui::Ui, list: &[Site]) {
        let f = &self.sites;
        let n = [f.on.is_some(), f.ssl.is_some(), f.php.is_some()].iter().filter(|x| **x).count();
        let text = if n > 0 { format!("{} ({n})", t("Filtreler", "Filters")) } else { t("Filtreler", "Filters").into() };
        let b = icon_button(ui, ico::SLIDERS, &text, false, vec2(if n > 0 { 140.0 } else { 126.0 }, 32.0));
        paint_icon(ui.painter(), pos2(b.rect.right() - 13.0, b.rect.center().y), ico::DOWN, 9.0, ui.visuals().text_color());
        let mut php: Vec<String> = list.iter().map(|s| self.php_of(s)).filter(|v| !v.is_empty()).collect();
        php.sort_by_key(|v| packages::version_key(v));
        php.dedup();
        let f = &mut self.sites;
        egui::Popup::menu(&b).id(egui::Id::unique("sitefilters")).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
            ui.set_width(210.0);
            let mut hit = false;
            let all = t("Tümü", "All");
            ui.label(bold(t("Durum", "State")));
            ui.horizontal(|ui| for (v, n) in [(None, all), (Some(true), t("Açık", "On")), (Some(false), t("Kapalı", "Off"))] { hit |= ui.selectable_value(&mut f.on, v, n).changed(); });
            ui.label(bold("SSL"));
            ui.horizontal(|ui| for (v, n) in [(None, all), (Some(true), t("Etkin", "On")), (Some(false), t("Yok", "Off"))] { hit |= ui.selectable_value(&mut f.ssl, v, n).changed(); });
            ui.label(bold("PHP"));
            ui.horizontal_wrapped(|ui| {
                hit |= ui.selectable_value(&mut f.php, None, all).changed();
                for v in php { hit |= ui.selectable_value(&mut f.php, Some(v.clone()), v).changed(); }
            });
            ui.separator();
            if ui.add_enabled(n > 0, egui::Button::new(t("Filtreleri temizle", "Clear filters"))).clicked() { (f.on, f.ssl, f.php) = (None, None, None); hit = true; }
            if hit { f.page = 0; }
        });
    }

    fn site_head(&mut self, ui: &mut egui::Ui, table: &kit::Table, cols: &[(Col, f32)], narrow: bool) {
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 42.0), Sense::hover());
        ui.painter().rect_filled(r, 8.0, ui.visuals().widgets.inactive.bg_fill.gamma_multiply(0.55));
        for ((col, _), c) in cols.iter().zip(table.cells(r)) {
            let name = match col {
                Col::Site => t("Site (Yerel alan adı)", "Site (local domain)"),
                Col::Kind => if narrow { "" } else { t("Framework /\nÇalışma Ortamı", "Framework /\nRuntime") },
                Col::Php => "PHP", Col::Ssl => "SSL", Col::Port => "Port",
                Col::Root => t("Kök klasör\n(Document Root)", "Root folder\n(Document Root)"),
                Col::Tools => t("İşlemler", "Actions"),
            };
            let sorts = *col != Col::Tools && !name.is_empty();
            let resp = ui.interact(c, ui.scope_id().with(("sitecol", *col as u8)), if sorts { Sense::click() } else { Sense::hover() });
            let on = self.sites.sort == *col && sorts;
            let ink = if on || (sorts && resp.hovered()) { ui.visuals().text_color() } else { tones(ui).dim };
            let g = ui.painter().layout(name.into(), FontId::proportional(12.5), ink, f32::INFINITY);
            let end = c.left() + g.size().x;
            ui.painter().with_clip_rect(c.intersect(ui.clip_rect())).galley(pos2(c.left(), c.center().y - g.size().y / 2.0), g, ink);
            if on { paint_icon(ui.painter(), pos2(end + 10.0, c.center().y), if self.sites.down { ico::DOWN } else { ico::UP }, 8.5, ink); }
            if !sorts { continue; }
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() { self.sites.down = on && !self.sites.down; self.sites.sort = *col; }
        }
    }

    fn site_line(&mut self, ui: &mut egui::Ui, table: &kit::Table, cols: &[(Col, f32)], s: &Site, selected: bool, web_up: bool) {
        let line = table.row(ui, &s.host, LINE, selected);
        if line.resp.clicked() { self.sites.site = Some(s.name.clone()); }
        line.resp.context_menu(|ui| self.site_menu(ui, s, web_up));
        let (state, color) = self.site_state(ui, s, web_up);
        for (i, (col, w)) in cols.iter().enumerate() {
            line.cell(ui, i, |ui| match col {
                Col::Site => {
                    if !s.enabled { ui.multiply_opacity(0.6); }
                    let (r, _) = ui.allocate_exact_size(vec2(30.0, 30.0), Sense::hover());
                    ui.painter().rect(r, 7.0, ui.visuals().widgets.inactive.bg_fill.gamma_multiply(0.6), Stroke::new(1.0, tones(ui).line), StrokeKind::Inside);
                    paint_icon(ui.painter(), r.center(), ico::GLOBE, 16.0, ui.visuals().text_color());
                    ui.allocate_ui_with_layout(vec2(ui.available_width(), 38.0), Layout::top_down(Align::Min), |ui| {
                        ui.spacing_mut().item_spacing.y = 1.0;
                        ui.spacing_mut().interact_size.y = 16.0;
                        ui.add(egui::Label::new(bold(&s.host)).truncate());
                        if self.php_fix(ui, s, true) { return; }
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 5.0;
                            let (d, _) = ui.allocate_exact_size(vec2(8.0, 14.0), Sense::hover());
                            ui.painter().circle_filled(d.center(), 3.5, color);
                            ui.add(egui::Label::new(RichText::new(state).size(12.0).color(if color == AMBER { kit::readable(ui, AMBER) } else { tones(ui).dim })).truncate());
                        });
                    });
                }
                Col::Kind => {
                    let v = self.status.laravel.get(&s.name).and_then(|v| v.split('.').next()).map(|v| format!(" {v}")).unwrap_or_default();
                    let name = format!("{}{v}", kind_name(s.framework));
                    let (r, resp) = ui.allocate_exact_size(vec2(24.0, 26.0), Sense::hover());
                    kind_mark(s.framework).paint(ui, r.center(), 18.0);
                    if *w > 40.0 { ui.add(egui::Label::new(RichText::new(name).size(13.5)).truncate()); } else { resp.on_hover_text(name); }
                }
                Col::Php => if s.proxy.is_some() { ui.add(egui::Label::new(RichText::new(t("yönlendirme", "proxy")).size(12.5).color(tones(ui).dim)).truncate()).on_hover_text(s.proxy.as_deref().unwrap_or_default()); } else {
                    let w = &mut ui.visuals_mut().widgets;
                    for v in [&mut w.inactive, &mut w.hovered, &mut w.open, &mut w.active] { v.corner_radius = 13.into(); }
                    ui.spacing_mut().button_padding.x = 8.0;
                    ui.spacing_mut().interact_size.y = 26.0;
                    self.site_php_box(ui, s, 76.0);
                },
                Col::Ssl => self.ssl_pill(ui, s, "SSL", t("Yok", "Off")),
                Col::Port => { ui.label(RichText::new(self.port_of(s).to_string()).size(13.5)); }
                Col::Root => path_label(ui, &s.root),
                Col::Tools => {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    ui.add_enabled_ui(s.enabled, |ui| if small_button(ui, ico::OPEN, if web_up { t("Siteyi tarayıcıda aç", "Open the site in the browser") } else { t("Servisleri başlatıp siteyi açar", "Starts the services and opens the site") }) { self.run(&format!("site:{}", s.name)); });
                    if small_button(ui, ico::FOLDER, t("Klasörü aç", "Open folder")) { win::shell_open(&s.dir); }
                    let ed = self.editors.first().map(|e| e.0);
                    ui.add_enabled_ui(ed.is_some(), |ui| if icon_button(ui, ico::CODE, "", false, vec2(0.0, 0.0)).on_hover_text(ed.unwrap_or_default()).on_disabled_hover_text(t("Editör bulunamadı", "No editor found")).clicked() { self.run(&format!("edit:{}", s.name)); });
                    if small_button(ui, ico::GEAR, t("Site ayarları", "Site settings")) { self.edit_site(&s.name); }
                }
            });
        }
    }

    fn site_foot(&mut self, ui: &mut egui::Ui, total: usize, here: usize) {
        kit::hairline(ui);
        ui.add_space(4.0);
        let per = PER_PAGE[self.sites.per];
        let (page, last) = (self.sites.page, total.saturating_sub(1) / per);
        row(ui, |ui| {
            let from = page * per + 1;
            ui.label(RichText::new(if last == 0 { format!("{} {total} {}", t("Toplam", "Showing"), t("site gösteriliyor.", if total == 1 { "site." } else { "sites." })) }
                else { format!("{total} {} {from}-{} {}", t("siteden", "sites,"), from + here - 1, t("arası gösteriliyor.", "shown.")) }).size(13.0));
        }, |ui| {
            ui.spacing_mut().item_spacing.x = 5.0;
            let mut go = page;
            if ui.add_enabled_ui(page < last, |ui| small_button(ui, ico::RIGHT, t("Sonraki sayfa", "Next page"))).inner { go += 1; }
            // Five numbers around the current page; laid out from the right.
            let first = page.saturating_sub(2).min(last.saturating_sub(4));
            for i in (first..=last.min(first + 4)).rev() {
                let on = i == page;
                let text = if on { bold((i + 1).to_string()) } else { RichText::new((i + 1).to_string()) };
                let mut b = egui::Button::new(text).min_size(vec2(30.0, 30.0));
                if on { b = b.fill(EMBER.gamma_multiply(0.35)).stroke(Stroke::new(1.0, EMBER)); }
                if ui.add(b).clicked() { go = i; }
            }
            if ui.add_enabled_ui(page > 0, |ui| small_button(ui, ico::LEFT, t("Önceki sayfa", "Previous page"))).inner { go = page - 1; }
            self.sites.page = go;
            ui.add_space(8.0);
            egui::ComboBox::from_id_salt("sitesper").width(60.0).selected_text(per.to_string()).show_ui(ui, |ui| for (i, n) in PER_PAGE.iter().enumerate() {
                if ui.selectable_value(&mut self.sites.per, i, n.to_string()).changed() { self.sites.page = 0; }
            });
            ui.label(RichText::new(t("Sayfa başına:", "Per page:")).size(13.0));
        });
    }

    /// Says that the PHP of a Laravel site does not suit it; a click puts it right. False where all is well.
    fn php_fix(&mut self, ui: &mut egui::Ui, s: &Site, small: bool) -> bool {
        let Some((_, why, fix)) = self.status.php.iter().find(|p| p.0 == s.name).cloned() else { return false };
        let text = match &fix { Some(p) => format!("{} {}", t("PHP'yi düzelt:", "Fix PHP, use"), packages::version_in(p).unwrap_or_default()), None => t("PHP uymuyor, uygununu ekle", "Wrong PHP, add a suitable one").into() };
        let ink = if ui.visuals().dark_mode { RED.lerp_to_gamma(Color32::WHITE, 0.35) } else { RED.lerp_to_gamma(Color32::BLACK, 0.3) };
        let click = if small {
            ui.add_enabled(self.busy.is_none(), egui::Label::new(RichText::new(text).size(12.0).color(ink).underline()).truncate().sense(Sense::click())).on_hover_text(why).on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
        } else {
            banner(ui, RED, |ui| { ui.label(RichText::new(why).size(13.0)); ui.add_enabled(self.busy.is_none(), egui::Button::new(RichText::new(text).size(13.0).color(ink))).clicked() })
        };
        if click { match fix { Some(p) => { self.status.php.retain(|x| x.0 != s.name); self.run(&format!("sitephp:{}|{p}", s.name)); } None => { self.open_page(Page::Packages); self.manage("php"); } } }
        true
    }

    // ---- Selected site ---------------------------------------------------------------------

    fn load_facts(&mut self, s: &Site) {
        if self.sites.asking || self.sites.facts.as_ref().is_some_and(|f| f.0 == s.name && f.1.elapsed() < Duration::from_secs(3)) { return; }
        self.sites.asking = true;
        let (s, name) = (s.clone(), s.name.clone());
        self.later(move |app| {
            let env = std::fs::read_to_string(s.dir.join(".env")).ok();
            let wp = || [&s.root, &s.dir].iter().find_map(|d| std::fs::read_to_string(d.join("wp-config.php")).ok()).and_then(|x| sites::wp_database(&x));
            Facts { db: env.as_deref().and_then(sites::env_database).or_else(wp), env: s.dir.join(".env").is_file(), own_vhost: webconf::vhost_files(&app, &s).1.is_file() }
        }, move |ui, f| { ui.sites.asking = false; ui.sites.facts = Some((name, Instant::now(), f)); });
    }

    fn site_side(&mut self, ui: &mut egui::Ui, s: &Site, web_up: bool) {
        self.load_facts(s);
        let known = self.sites.facts.as_ref().filter(|f| f.0 == s.name).map(|f| f.2.clone());
        let f = known.clone().unwrap_or_default();
        let url = s.url(&self.app.config);
        let (state, color) = self.site_state(ui, s, web_up);
        ui.spacing_mut().item_spacing.y = 0.0;
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(40.0, 40.0), Sense::hover());
            ui.painter().rect_filled(r, 9.0, EMBER.gamma_multiply(0.16));
            paint_icon(ui.painter(), r.center(), ico::FOLDER, 21.0, kit::readable(ui, EMBER));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let b = icon_button(ui, ico::MORE, "", false, vec2(0.0, 0.0)).on_hover_text(t("Diğer işlemler", "More actions"));
                egui::Popup::menu(&b).id(egui::Id::unique("sidemenu")).width(240.0).show(|ui| self.site_menu(ui, s, web_up));
                ui.allocate_ui_with_layout(vec2(ui.available_width(), 40.0), Layout::top_down(Align::Min), |ui| {
                    ui.add(egui::Label::new(bold(&s.host).size(16.5)).truncate());
                    ui.add(egui::Label::new(RichText::new(format!("{} • {}", t("Yerel site", "Local site"), s.framework)).size(12.5).color(tones(ui).dim)).truncate());
                });
            });
        });
        ui.add_space(4.0);
        if self.php_fix(ui, s, false) { ui.add_space(6.0); }
        self.url_row(ui, s, url.trim_end_matches('/'), color);
        kit::fact(ui, ico::LOCK, "HTTPS (SSL)", |ui| self.ssl_pill(ui, s, t("Etkin", "On"), t("Kapalı", "Off")));
        let end = |ui: &mut egui::Ui, add: &mut dyn FnMut(&mut egui::Ui), value: &mut dyn FnMut(&mut egui::Ui)| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| { ui.spacing_mut().item_spacing.x = 6.0; ui.scope(|ui| add(ui)); ui.with_layout(Layout::left_to_right(Align::Center), |ui| value(ui)); });
        };
        kit::fact(ui, ico::FOLDER, t("Kök klasör", "Document root"), |ui| end(ui, &mut |ui| if small_tool(ui, ico::COPY, t("Yolu kopyala", "Copy path")) {
            ui.ctx().copy_text(s.root.display().to_string());
            self.toast(t("Yol kopyalandı", "Path copied"));
        }, &mut |ui| path_label(ui, &s.root)));
        kit::fact(ui, ico::DB, t("Veritabanı", "Database"), |ui| match &f.db {
            Some(d) => end(ui, &mut |ui| if small_tool(ui, ico::OPEN, t("Veritabanı aracını aç", "Open the database tool")) { self.run("db"); }, &mut |ui| { ui.add(egui::Label::new(d).truncate()); }),
            None => { ui.label(RichText::new(if known.is_some() { t("Tanımlı değil", "Not set") } else { "…" }).color(tones(ui).dim)); }
        });
        kit::fact(ui, ico::DOC, t("Ortam dosyası", "Environment"), |ui| if f.env {
            end(ui, &mut |ui| if small_tool(ui, ico::EDIT, t(".env dosyasını düzenle", "Edit .env")) { self.edit_env(s); }, &mut |ui| { ui.label(".env"); });
        } else { ui.label(RichText::new(if known.is_some() { t("Yok", "None") } else { "…" }).color(tones(ui).dim)); });

        kit::section(ui, t("Site bilgileri", "Site details"));
        kit::fact(ui, ico::LAYERS, "Framework", |ui| {
            let v = self.status.laravel.get(&s.name).map(|v| format!(" {v}")).unwrap_or_default();
            kind_mark(s.framework).show(ui, 15.0);
            ui.add(egui::Label::new(format!("{}{v}", kind_name(s.framework))).truncate());
        });
        kit::fact(ui, ico::PLUG, t("PHP sürümü", "PHP version"), |ui| match &s.proxy {
            Some(_) => { ui.label(RichText::new(t("Kullanılmıyor", "Not used")).color(tones(ui).dim)); }
            None => { Mark::Logo("php").show(ui, 15.0); let v = self.php_of(s); ui.label(if v.is_empty() { t("Kurulu değil", "Not installed").into() } else { v }); }
        });
        if let Some(p) = &s.proxy { kit::fact_text(ui, ico::SWAP, t("Yönlendirme", "Proxied to"), p); }
        let c = &self.app.config.ports;
        kit::fact_text(ui, ico::NETWORK, "Port", &if s.ssl { format!("{}, {}", c.http, c.https) } else { c.http.to_string() });
        kit::fact(ui, ico::GLOBE, t("Sanal host", "Virtual host"), |ui| {
            kit::state(ui, state, color);
            if f.own_vhost { kit::chip(ui, t("özel", "custom"), VIOLET).on_hover_text(t("Bu site sizin sanal host dosyanızla çalışıyor.", "This site runs on your own virtual host file.")); }
        });
        if !s.aliases.is_empty() { kit::fact_text(ui, ico::TAG, t("Ek adresler", "Extra addresses"), &s.aliases.join(", ")); }

        kit::section(ui, t("Hızlı işlemler", "Quick actions"));
        ui.add_space(2.0);
        ui.scope(|ui| {
            if let Some(b) = ui.style_mut().text_styles.get_mut(&egui::TextStyle::Button) { b.size = 13.0; }
            ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
            let half = vec2((ui.available_width() - 8.0) / 2.0, 34.0);
            ui.horizontal(|ui| {
                ui.add_enabled_ui(s.enabled, |ui| if icon_button(ui, ico::OPEN, t("Tarayıcıda aç", "Open site"), true, half).clicked() { self.run(&format!("site:{}", s.name)); });
                if icon_button(ui, ico::FOLDER, t("Klasörü aç", "Open folder"), false, half).clicked() { win::shell_open(&s.dir); }
            });
            ui.horizontal(|ui| {
                self.hosts_button(ui, t("Hosts'u düzenle", "Edit hosts"), ico::CODE, half);
                let hint = if f.own_vhost { t("Bu sitenin kendi sanal host dosyasını açar.", "Opens this site's own virtual host file.") } else { t("Sanal host dosyasını Sunucuk yazar. Size özel bir dosyaya çevirip düzenleyebilirsiniz.", "Sunucuk writes the virtual host file. You can turn it into your own and edit it.") };
                if icon_button(ui, ico::GEAR, t("Vhost'u düzenle", "Edit vhost"), false, half).on_hover_text(hint).clicked() {
                    let own = webconf::vhost_files(&self.app, s).1;
                    if own.is_file() { self.edit_file(&own); } else { self.sites.vhost = Some(s.name.clone()); }
                }
            });
        });

        kit::section(ui, t("Daha fazla", "More"));
        let ink = ui.visuals().text_color();
        if kit::link(ui, Mark::Icon(ico::GEAR, ink), t("Site ayarları", "Site settings"), false).clicked() { self.edit_site(&s.name); }
        ui.add_enabled_ui(f.env, |ui| if kit::link(ui, Mark::Icon(ico::DOC, ink), t(".env dosyasını düzenle", "Edit .env"), false).on_disabled_hover_text(t("Bu projede .env dosyası yok.", "This project has no .env file.")).clicked() { self.edit_env(s); });
        if kit::link(ui, Mark::Icon(ico::BOX, ink), t("Proje dosyası (snc.toml)", "Project file (snc.toml)"), false).on_hover_text(t("Projenin ihtiyaçları: eksikleri kurar ve projeyi başlatır.", "What the project needs: installs what is missing and starts it.")).clicked() { self.open_project_file(&s.name); }
        if sunucuk::project::runs_php(s) && kit::link(ui, Mark::Icon(ico::BUG, ink), t("Adım adım hata ayıkla (Xdebug)", "Step debugging (Xdebug)"), false).clicked() { self.open_xdebug(&s.name); }
        if kit::link(ui, Mark::Logo("git"), t("GitHub'a gönder, Git", "Send to GitHub, Git"), false).clicked() { self.open_git(&s.name); }
        if kit::link(ui, Mark::Icon(ico::DB, ink), t("Veritabanını yönet", "Manage database"), false).clicked() { self.open_page(Page::Database); }
        if kit::link(ui, Mark::Icon(ico::LIST, ink), t("Site kayıtlarını görüntüle", "View site logs"), false).on_hover_text(if laravel::is_laravel(s) { t("Projenin Laravel kaydı", "The project's Laravel log") } else { t("Web sunucusunun hata kaydı, bütün siteler için ortaktır", "The web server's error log, shared by all sites") }).clicked() {
            self.form.log_file = Some(laravel::log_file(s).filter(|_| laravel::is_laravel(s)).unwrap_or_else(|| self.app.paths.logs().join(format!("{}_error.log", self.app.config.web_server))));
            self.open_page(Page::Logs);
        }
    }

    fn url_row(&mut self, ui: &mut egui::Ui, s: &Site, url: &str, color: Color32) {
        let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), if s.enabled { Sense::click() } else { Sense::hover() });
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, s.enabled, url));
        ui.painter().rect(r, 7.0, ui.visuals().widgets.inactive.bg_fill.gamma_multiply(0.6), Stroke::new(1.0, if resp.hovered() && s.enabled { EMBER.gamma_multiply(0.7) } else { tones(ui).line }), StrokeKind::Inside);
        ui.painter().circle_filled(pos2(r.left() + 14.0, r.center().y), 4.0, color);
        ui.painter().text(pos2(r.left() + 28.0, r.center().y), Align2::LEFT_CENTER, "URL", FontId::proportional(13.0), ui.visuals().text_color());
        let mut u = ui.new_child(egui::UiBuilder::new().id_salt("siteurl").max_rect(Rect::from_min_max(pos2(r.left() + 66.0, r.top()), pos2(r.right() - 32.0, r.bottom()))).layout(Layout::right_to_left(Align::Center)));
        u.add(egui::Label::new(RichText::new(url).size(13.0)).selectable(false).truncate());
        paint_icon(ui.painter(), pos2(r.right() - 17.0, r.center().y), ico::OPEN, 13.0, ui.visuals().text_color());
        if s.enabled && resp.on_hover_text(t("Siteyi tarayıcıda aç", "Open the site in the browser")).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() { self.run(&format!("site:{}", s.name)); }
        ui.add_space(2.0);
    }

    // ---- Shared by the table, the side panel and other pages -------------------------------

    /// PHP version of a site, changed on the spot.
    pub fn site_php_box(&mut self, ui: &mut egui::Ui, s: &Site, width: f32) {
        let before = self.app.config.sites.get(&s.name).and_then(|c| c.php.clone());
        let mut php = before.clone();
        let short = |n: &str| packages::version_in(n).unwrap_or(n.into());
        let default = self.app.active("php").map(|p| p.version()).unwrap_or_default();
        ui.add_enabled_ui(self.busy.is_none(), |ui| {
            egui::ComboBox::from_id_salt(("sitephp", &s.name)).width(width).selected_text(php.as_deref().map_or(default.clone(), short)).show_ui(ui, |ui| {
                ui.selectable_value(&mut php, None, format!("{} ({default})", t("Varsayılan", "Default")));
                for p in self.app.packages.iter().filter(|p| p.kind == "php") { ui.selectable_value(&mut php, Some(p.name.clone()), p.version()); }
            });
        });
        if php != before { self.change_site(&s.name, |c| c.php = php); }
    }

    /// Saves a change to one site and lets the web server take it over.
    pub fn change_site(&mut self, name: &str, f: impl FnOnce(&mut SiteConfig)) {
        if self.busy.is_some() { return; }
        let c = self.app.config.sites.entry(name.into()).or_default();
        f(c);
        if *c == SiteConfig::default() { self.app.config.sites.remove(name); }
        self.save();
        if self.status.pids.contains_key(&self.app.config.web_server) { self.reload(); }
    }

    pub fn https_switch(&mut self, ui: &mut egui::Ui, s: &Site) {
        let mut hit = false;
        let r = ui.add_enabled_ui(self.busy.is_none() && s.enabled, |ui| hit = switch(ui, s.ssl, &format!("HTTPS {}", s.host))).response;
        r.on_hover_text(https_hint(s.ssl));
        if hit { self.set_https(s, !s.ssl); }
    }

    /// The same switch as a label with a lock, so that it reads as a state and still looks like something to click.
    fn ssl_pill(&mut self, ui: &mut egui::Ui, s: &Site, on: &str, off: &str) {
        let (text, can) = (if s.ssl { on } else { off }, self.busy.is_none() && s.enabled);
        let color = if s.ssl { GREEN } else { tones(ui).dim };
        let hit = ui.add_enabled_ui(can, |ui| {
            let ink = if s.ssl { kit::readable(ui, GREEN) } else { color }.gamma_multiply(if can { 1.0 } else { 0.6 });
            let g = ui.painter().layout_no_wrap(text.into(), kit::bold_font(12.0), ink);
            let (r, resp) = ui.allocate_exact_size(vec2(g.size().x + 54.0, 25.0), Sense::click());
            resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Switch, can, s.ssl, format!("HTTPS {}", s.host)));
            let edge = if resp.hovered() || resp.has_focus() { EMBER } else { color.gamma_multiply(0.45) };
            ui.painter().rect(r, 12.5, color.gamma_multiply(0.14), Stroke::new(1.0, edge), StrokeKind::Inside);
            paint_icon(ui.painter(), pos2(r.left() + 14.0, r.center().y), ico::LOCK, 11.5, ink);
            let (end, y) = (r.left() + 23.0 + g.size().x, r.center().y);
            ui.painter().galley(pos2(r.left() + 23.0, y - g.size().y / 2.0), g, ink);
            let track = Rect::from_min_size(pos2(end + 5.0, y - 5.5), vec2(19.0, 11.0));
            let f = ui.ctx().animate_bool(resp.id, s.ssl);
            ui.painter().rect_filled(track, 5.5, color.gamma_multiply(if s.ssl { 0.9 } else { 0.45 }));
            ui.painter().circle_filled(pos2(track.left() + 5.5 + 8.0 * f, y), 4.0, Color32::WHITE);
            resp.on_hover_text(https_hint(s.ssl)).on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
        }).inner;
        if hit { self.set_https(s, !s.ssl); }
    }

    fn set_https(&mut self, s: &Site, on: bool) {
        let r = self.app.set_ssl(&s.name, on);
        let Some(env) = self.check(r) else { return };
        self.save();
        let mut text = format!("{}: HTTPS {}", s.host, if on { t("açıldı", "on") } else { t("kapatıldı", "off") });
        if env { text += t(" · .env içindeki APP_URL güncellendi", " · APP_URL in .env updated"); }
        self.toast(text);
        if self.status.pids.contains_key(&self.app.config.web_server) { self.reload(); }
        if on {
            self.trusted = Some(ssl::is_trusted(&self.app.paths));
            self.form.ask_trust = self.trusted == Some(false);
        }
    }

    /// What has no button of its own; behind "…" at the side and a right click on a line.
    fn site_menu(&mut self, ui: &mut egui::Ui, s: &Site, web_up: bool) {
        ui.set_width(240.0);
        ui.spacing_mut().item_spacing.y = 1.0;
        let mut done = false;
        if laravel::is_laravel(s) && menu_item(ui, ico::CODE, t("Laravel araçları", "Laravel tools"), true) { self.lara.select(&s.name); self.open_page(Page::Laravel); done = true; }
        if menu_item(ui, ico::PROMPT, t("Terminalde aç", "Open in terminal"), true) { self.run(&format!("term:{}", s.name)); done = true; }
        if menu_item(ui, ico::UPLOAD, t("GitHub'a gönder, Git", "Send to GitHub, Git"), true) { self.open_git(&s.name); done = true; }
        if menu_item(ui, ico::COPY, t("Adresi kopyala", "Copy address"), true) { let u = s.url(&self.app.config); ui.ctx().copy_text(u); self.toast(t("Adres kopyalandı", "Address copied")); done = true; }
        let can = s.enabled && web_up && !self.tunnel_busy && self.tunnel.is_none();
        if menu_item(ui, ico::SHARE, t("İnternette paylaş", "Share on the internet"), can) { self.share(s.clone()); done = true; }
        ui.separator();
        if menu_item(ui, ico::REFRESH, t("Web sunucusunu yenile", "Reload the web server"), web_up && self.busy.is_none()) { self.reload(); done = true; }
        if self.sites.facts.as_ref().is_some_and(|f| f.0 == s.name && f.2.own_vhost) && menu_item(ui, ico::HISTORY, t("Sunucuk'un vhost dosyasına dön", "Back to Sunucuk's vhost file"), self.busy.is_none()) { self.drop_vhost(s.clone()); done = true; }
        if menu_item(ui, ico::POWER, if s.enabled { t("Siteyi kapat", "Turn site off") } else { t("Siteyi aç", "Turn site on") }, self.busy.is_none()) { let off = s.enabled; self.change_site(&s.name, |c| c.disabled = off); done = true; }
        if done { ui.close(); }
    }

    fn drop_vhost(&mut self, s: Site) {
        self.later(move |app| webconf::drop_own_vhost(&app, &s), |ui, r| {
            ui.sites.forget();
            let Some(kept) = ui.check(r) else { return };
            ui.toast(format!("{} {}", t("Dosyanız şu adla duruyor:", "Your file is kept as"), kept.file_name().unwrap_or_default().to_string_lossy()));
            if ui.status.pids.contains_key(&ui.app.config.web_server) { ui.reload(); }
        });
    }

    /// Opens one file in the editor found on this computer, else in Notepad.
    pub fn edit_file(&mut self, f: &Path) {
        let (ed, f) = (self.editors.first().cloned(), f.to_path_buf());
        self.later(move |_| match ed { Some(e) => env::open_editor(&e.1, &f), None => notepad(&f) }, |ui, r| { ui.check(r); });
    }

    pub fn edit_env(&mut self, s: &Site) { self.edit_file(&s.dir.join(".env")); }

    fn sharing(&mut self, ui: &mut egui::Ui) {
        if let Some(tn) = &self.tunnel {
            let (site, url) = (tn.site.clone(), tn.url.clone());
            banner(ui, GREEN, |ui| row(ui, |ui| { ui.label(format!("{site} {}", t("internete açık, adresi bilen herkes görebilir:", "is public, anyone with the address can open it:"))); ui.hyperlink(&url); }, |ui| {
                if ui.button(t("Paylaşımı kapat", "Stop sharing")).clicked() { self.tunnel = None; }
                if ui.button(t("Kopyala", "Copy")).clicked() { ui.ctx().copy_text(url.clone()); }
            }));
        } else if self.tunnel_busy {
            ui.horizontal(|ui| { ui.spinner(); ui.label(t("Tünel açılıyor…", "Opening tunnel…")); });
        }
    }

    fn no_sites(&mut self, ui: &mut egui::Ui) {
        card(ui, |ui| ui.vertical_centered(|ui| {
            ui.add_space(40.0);
            let (r, _) = ui.allocate_exact_size(vec2(48.0, 48.0), Sense::hover());
            paint_icon(ui.painter(), r.center(), ico::GLOBE, 38.0, EMBER);
            ui.label(bold(t("Henüz site yok", "No sites yet")).size(18.0));
            dim(ui, t("Yeni bir proje oluşturun ya da var olan projenizi şu klasöre koyun, kendiliğinden siteye dönüşür:", "Create a project, or put an existing one into this folder and it becomes a site automatically:"));
            ui.monospace(self.app.config.www(&self.app.paths).display().to_string());
            ui.add_space(8.0);
            if ui.add(primary(t("Yeni site oluştur", "Create new site"))).clicked() { self.form.new_open = true; }
            ui.add_space(40.0);
        }));
    }

}

fn notepad(f: &Path) -> anyhow::Result<()> { Ok(std::process::Command::new("notepad.exe").arg(f).spawn().map(|_| ())?) }

fn https_hint(on: bool) -> &'static str {
    if on { t("HTTPS açık. Kapatmak için tıklayın.", "HTTPS is on. Click to turn it off.") } else { t("HTTPS kapalı. Açmak için tıklayın.", "HTTPS is off. Click to turn it on.") }
}

/// Square button that fits a line of the side panel.
fn small_tool(ui: &mut egui::Ui, glyph: &str, hint: &str) -> bool {
    let (r, resp) = ui.allocate_exact_size(vec2(26.0, 26.0), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, hint));
    ui.painter().rect(r, 6.0, ui.visuals().widgets.inactive.bg_fill.gamma_multiply(0.6), Stroke::new(1.0, if resp.hovered() || resp.has_focus() { EMBER.gamma_multiply(0.8) } else { tones(ui).line }), StrokeKind::Inside);
    paint_icon(ui.painter(), r.center(), glyph, 12.5, ui.visuals().text_color());
    resp.on_hover_text(hint).on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}
