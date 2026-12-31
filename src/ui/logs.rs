//! The logs page: entries of every log in one list, with filters, pinned entries and stack traces.
use super::{Page, Ui, kit::{self, Mark}, theme::*};
use eframe::egui::{self, Align, Color32, FontId, Layout, Rect, RichText, ScrollArea, Sense, Stroke, StrokeKind, pos2, text::{LayoutJob, TextFormat}, vec2};
use std::{os::windows::process::CommandExt, path::{Path, PathBuf}, sync::{Arc, Mutex}, time::{Duration, Instant}};
use sunucuk::{i18n::{is_turkish, t}, logs::{self as core, Entry, Filter, Kind, Level, LogFile, Period, Reader, Snapshot, Tab, Trace}, win};
use time::{OffsetDateTime, UtcOffset};

const ROW: f32 = 33.0;
const CROSS: &str = "\u{EA39}";
/// Consolas sits high in its line; this puts it level with the text beside it.
const DROP: f32 = 2.0;
const TABS: [Tab; 4] = [Tab::Services, Tab::Projects, Tab::Own, Tab::Requests];

/// Rows for one filter and one reading.
#[derive(Default)]
struct View { filter: Filter, rev: u64, at: Option<Instant>, rows: Vec<Arc<Entry>>, groups: Vec<String> }

pub struct State {
    filter: Filter,
    /// `form.log_file` as last seen; another page sets it to show one file here.
    asked: Option<PathBuf>,
    follow: bool,
    paused: bool,
    reader: Arc<Mutex<Reader>>,
    snap: Snapshot,
    /// Since when a reading or filtering is under way.
    reading: Option<Instant>,
    filtering: Option<Instant>,
    read_at: Option<(Instant, OffsetDateTime)>,
    view: View,
    /// A new number gives the list a fresh scroll position.
    fresh: u32,
    goto: Option<usize>,
    chosen: Option<Arc<Entry>>,
    trace: Option<(u64, Trace)>,
    pins: Option<Vec<Arc<Entry>>>,
    whole: bool,
    /// Files offered for clearing; the first line, without a file, is Sunucuk's own activity.
    clearing: Option<Vec<(Option<LogFile>, bool)>>,
    zone: UtcOffset,
}

impl Default for State {
    fn default() -> Self {
        Self { filter: Default::default(), asked: None, follow: true, paused: false, reader: Default::default(), snap: Default::default(), reading: None, filtering: None, read_at: None, view: Default::default(),
            fresh: 0, goto: None, chosen: None, trace: None, pins: None, whole: false, clearing: None, zone: core::local() }
    }
}

fn color(l: Level) -> Color32 { match l { Level::Error => RED, Level::Warn => AMBER, Level::Info => BLUE, Level::Debug => GREEN } }
fn sign(l: Level) -> &'static str { match l { Level::Error => CROSS, Level::Warn => ico::WARN, Level::Info => ico::INFO, Level::Debug => ico::BUG } }

fn period_name(p: Period) -> &'static str {
    match p { Period::Quarter => t("Son 15 dakika", "Last 15 minutes"), Period::Hour => t("Son 1 saat", "Last hour"), Period::Today => t("Bugün", "Today"), Period::Day => t("Son 24 saat", "Last 24 hours"), Period::Week => t("Son 7 gün", "Last 7 days"), Period::All => t("Tüm zamanlar", "All time") }
}

/// 1284 → "1.284" in Turkish, "1,284" in English.
fn grouped(n: usize) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() { if i > 0 && (s.len() - i) % 3 == 0 { out.push(if is_turkish() { '.' } else { ',' }); } out.push(c); }
    out
}

/// One line of text, cut short with "…" where it does not fit.
fn line(ui: &egui::Ui, parts: &[(&str, Color32)], font: FontId, width: f32) -> Arc<egui::Galley> {
    let mut job = LayoutJob::default();
    job.wrap = egui::text::TextWrapping { max_width: width, max_rows: 1, break_anywhere: true, overflow_character: Some('…') };
    for (s, c) in parts {
        let end = s.char_indices().nth(600).map_or(s.len(), |x| x.0);
        job.append(&s[..end], 0.0, TextFormat::simple(font.clone(), *c));
    }
    ui.painter().layout_job(job)
}

impl Ui {
    pub fn logs(&mut self, ui: &mut egui::Ui) {
        if self.form.log_file != self.logs.asked {
            self.logs.asked = self.form.log_file.clone();
            if let Some(f) = &self.logs.asked { self.logs.filter = Filter { file: Some(f.clone()), period: Period::All, ..Default::default() }; }
        }
        if self.logs.pins.is_none() { self.logs.pins = Some(core::load_pins(&self.app.paths).into_iter().map(Arc::new).collect()); }
        self.read_logs();

        kit::header(ui, Mark::Icon(ico::DOC, EMBER), t("Kayıtlar", "Logs"), t("Servis, uygulama ve sistem günlüklerini görüntüleyin.", "View the logs of services, applications and Sunucuk itself."), |_| ());
        let s = &self.logs.snap;
        let dim = tones(ui).dim;
        let hit = kit::stats(ui, &[
            kit::Stat { icon: ico::WARN, color: AMBER, name: t("Uyarı", "Warnings"), value: grouped(s.warnings_day), note: Some((t("Son 24 sa.", "Last 24 h").into(), dim)), meter: None },
            kit::Stat { icon: CROSS, color: RED, name: if ui.available_width() < 800.0 { t("Bugünkü hata", "Errors today") } else { t("Bugün oluşan hata", "Errors today") }, value: grouped(s.errors_today), note: Some((t("Bugün", "Today").into(), dim)), meter: None },
            kit::Stat { icon: ico::LAYERS, color: GREEN, name: t("Aktif süreç", "Running processes"), value: self.status.pids.len().to_string(), note: None, meter: None },
            kit::Stat { icon: ico::SWAP, color: BLUE, name: t("Son istekler", "Recent requests"), value: grouped(s.requests_15), note: Some((t("Son 15 dk.", "Last 15 min").into(), dim)), meter: None },
        ]);
        match hit {
            Some(0) => self.show_logs(Filter { level: Some(Level::Warn), ..Default::default() }),
            Some(1) => self.show_logs(Filter { level: Some(Level::Error), period: Period::Today, ..Default::default() }),
            Some(2) => { self.open_page(Page::Home); return; }
            Some(3) => self.show_logs(Filter { tab: Tab::Requests, period: Period::Quarter, ..Default::default() }),
            _ => {}
        }

        let (main, side) = kit::split(ui, 350.0, 420.0, 560.0);
        panel_at(ui, main, "loglist", |ui| self.log_list(ui));
        panel_at(ui, side, "logside", |ui| self.log_side(ui));
        self.whole_window(ui.ctx());
        self.clear_window(ui.ctx());
    }

    /// Opens the page with one file, or with Sunucuk's own activity.
    pub fn open_log(&mut self, file: Option<PathBuf>) {
        if file.is_none() { self.show_logs(Filter { tab: Tab::Own, ..Default::default() }); }
        self.form.log_file = file;
        self.open_page(super::Page::Logs);
    }

    fn show_logs(&mut self, f: Filter) {
        self.form.log_file = f.file.clone();
        self.logs.asked = f.file.clone();
        self.logs.filter = f;
        self.logs.chosen = None;
    }

    /// Keeps the entries and the filtered rows up to date; both are made off the UI thread.
    fn read_logs(&mut self) {
        // A failed thread never answers, so waiting ends after a while.
        let idle = |since: &Option<Instant>| since.is_none_or(|s| s.elapsed() > Duration::from_secs(20));
        let s = &mut self.logs;
        if (!s.paused || s.read_at.is_none()) && idle(&s.reading) && s.read_at.is_none_or(|r| r.0.elapsed() > Duration::from_millis(1500)) {
            s.reading = Some(Instant::now());
            let (reader, own) = (s.reader.clone(), self.log.clone());
            self.later(move |app| reader.lock().unwrap_or_else(|e| e.into_inner()).read(&app, &own), |ui, snap| {
                ui.logs.reading = None;
                ui.logs.read_at = Some((Instant::now(), OffsetDateTime::now_utc().to_offset(ui.logs.zone)));
                ui.logs.snap = snap;
            });
        }
        let s = &mut self.logs;
        // The period moves on even when nothing is written.
        let old = s.view.at.is_none_or(|a| !s.paused && a.elapsed() > Duration::from_secs(20));
        if idle(&s.filtering) && (old || s.view.rev != s.snap.rev || s.view.filter != s.filter) {
            s.filtering = Some(Instant::now());
            let (f, all, rev, zone) = (s.filter.clone(), s.snap.entries.clone(), s.snap.rev, s.zone);
            self.later(move |_| { let (rows, groups) = f.apply(&all, OffsetDateTime::now_utc().to_offset(zone)); View { filter: f, rev, at: Some(Instant::now()), rows, groups } }, |ui, v| {
                let s = &mut ui.logs;
                s.filtering = None;
                if v.filter != s.view.filter { s.fresh += 1; }
                s.view = v;
            });
        }
        self.ctx.request_repaint_after(Duration::from_millis(1600));
    }

    fn log_list(&mut self, ui: &mut egui::Ui) {
        ui.spacing_mut().item_spacing.y = 8.0;
        let names = [(ico::DOC, t("Servis günlükleri", "Service logs")), (ico::BOX, t("Uygulama kayıtları", "Application logs")), (ico::PROMPT, "Terminal"), (ico::GLOBE, t("HTTP istekleri", "HTTP requests"))];
        let mut tab = TABS.iter().position(|x| *x == self.logs.filter.tab).unwrap_or(0);
        if kit::tabs(ui, &names.map(|(g, n)| (Some(Mark::Icon(g, EMBER)), n.to_string())), &mut tab) {
            self.show_logs(Filter { tab: TABS[tab], period: self.logs.filter.period, ..Default::default() });
        }
        kit::hairline(ui);
        self.log_tools(ui);
        kit::hairline(ui);
        let foot = 42.0;
        let r = ui.available_rect_before_wrap();
        let list = Rect::from_min_max(r.min, pos2(r.right(), r.top() + ((r.height() - foot) / ROW).floor() * ROW));
        ui.scope_builder(egui::UiBuilder::new().id_salt("rows").max_rect(list), |ui| { ui.set_clip_rect(ui.clip_rect().intersect(list)); self.log_rows(ui); });

        let bar = Rect::from_min_max(pos2(r.left(), r.bottom() - foot), r.max);
        ui.painter().hline(bar.x_range(), bar.top() + 4.0, Stroke::new(1.0, tones(ui).line));
        ui.scope_builder(egui::UiBuilder::new().id_salt("foot").max_rect(Rect::from_min_max(bar.min + vec2(0.0, 8.0), bar.max)).layout(Layout::right_to_left(Align::Center)), |ui| {
            let s = &mut self.logs;
            if icon_button(ui, if s.paused { ico::PLAY } else { ico::PAUSE }, if s.paused { t("Devam et", "Resume") } else { t("Duraklat", "Pause") }, false, vec2(0.0, 32.0)).clicked() { s.paused = !s.paused; }
            ui.add_space(4.0);
            if switch(ui, s.follow, t("Otomatik kaydır", "Auto-scroll")) { s.follow = !s.follow; s.fresh += u32::from(s.follow); }
            ui.label(t("Otomatik kaydır", "Auto-scroll"));
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                dot(ui, if s.paused { AMBER } else { GREEN });
                let mut text = format!("{} {}", t("Toplam", "Total"), match (s.view.rows.len(), is_turkish()) { (n, true) => format!("{} kayıt", grouped(n)), (1, _) => "1 entry".into(), (n, _) => format!("{} entries", grouped(n)) });
                if let Some((_, at)) = s.read_at { text += &format!("  •  {} {:02}:{:02}:{:02}", if s.paused { t("Duraklatıldı:", "Paused at:") } else { t("Son güncelleme:", "Updated:") }, at.hour(), at.minute(), at.second()); }
                if s.snap.files.iter().any(|f| f.size > core::TAIL) { text += t("  •  büyük dosyaların yalnız sonu", "  •  only the ends of big files"); }
                let c = tones(ui).dim;
                ui.add(egui::Label::new(RichText::new(text).size(13.0).color(c)).truncate())
                    .on_hover_text(t("Büyük dosyaların son 1 MB'ı okunur, en çok 20.000 kayıt tutulur.", "The last 1 MB of big files is read, and up to 20,000 entries are kept."));
            });
        });
    }

    fn log_tools(&mut self, ui: &mut egui::Ui) {
        let wide = ui.available_width() > 700.0;
        let zone = self.logs.zone;
        ui.horizontal(|ui| {
            ui.set_min_height(32.0);
            ui.spacing_mut().interact_size.y = 32.0;
            let f = &mut self.logs.filter;
            let all = t("Tümü", "All");
            let name = match f.tab { Tab::Projects => t("Proje", "Project"), Tab::Requests => t("Adres", "Host"), _ => t("Servis", "Service") };
            if wide { ui.label(name); }
            let of = |p: &Path| p.file_name().unwrap_or_default().to_string_lossy().into_owned();
            let shown = f.file.as_deref().map(of).or(f.group.clone()).unwrap_or(if wide { all.into() } else { format!("{name}: {all}") });
            let short = if shown.chars().count() > 20 { shown.chars().take(19).chain(['…']).collect() } else { shown.clone() };
            let mut file = None;
            let room = (ui.ctx().content_rect().bottom() - ui.cursor().top() - 70.0).clamp(160.0, 560.0);
            egui::ComboBox::from_id_salt("loggroup").width(if wide { 112.0 } else { 120.0 }).selected_text(short).height(room).show_ui(ui, |ui| {
                ui.set_min_width(200.0);
                if ui.selectable_label(f.file.is_none() && f.group.is_none(), all).clicked() { f.group = None; file = Some(None); }
                for g in &self.logs.view.groups { if ui.selectable_label(f.file.is_none() && f.group.as_ref() == Some(g), g).clicked() { f.group = Some(g.clone()); file = Some(None); } }
                let list: Vec<&LogFile> = self.logs.snap.files.iter().filter(|x| x.size > 0 && match f.tab { Tab::Services => true, Tab::Projects => x.about.kind == Kind::Project, Tab::Requests => x.about.kind == Kind::Request, Tab::Own => false }).collect();
                if list.is_empty() { return; }
                ui.separator();
                dim(ui, t("Tek dosya", "One file"));
                for x in list { if ui.selectable_label(f.file.as_deref() == Some(&*x.path), format!("{}  ({})", x.name(), kit::size_text(x.size))).clicked() { f.group = None; file = Some(Some(x.path.to_path_buf())); } }
            }).response.on_hover_text(shown);
            if let Some(p) = file { f.file = p.clone(); self.logs.asked = p.clone(); self.form.log_file = p; }

            let name = t("Seviye", "Level");
            if wide { ui.label(name); }
            egui::ComboBox::from_id_salt("loglevel").width(if wide { 84.0 } else { 112.0 }).selected_text(f.level.map_or(if wide { all.into() } else { format!("{name}: {all}") }, |l| l.name().into())).show_ui(ui, |ui| {
                ui.selectable_value(&mut f.level, None, all);
                for l in Level::ALL { ui.selectable_value(&mut f.level, Some(l), RichText::new(l.name()).color(kit::readable(ui, color(l)))); }
            });

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let more = icon_button(ui, ico::MORE, "", false, vec2(34.0, 32.0)).on_hover_text(t("Diğer işlemler", "More actions"));
                egui::Popup::menu(&more).show(|ui| {
                    ui.set_min_width(210.0);
                    if ui.button(t("Süzgeçleri sıfırla", "Reset filters")).clicked() { let tab = self.logs.filter.tab; self.show_logs(Filter { tab, ..Default::default() }); }
                    if ui.add_enabled(!self.logs.view.rows.is_empty(), egui::Button::new(t("Listedekileri kopyala", "Copy the list"))).clicked() { ui.ctx().copy_text(core::export(&self.logs.view.rows, zone)); }
                    if ui.add_enabled(self.logs.chosen.is_some(), egui::Button::new(t("Seçili kaydı kopyala", "Copy the selected entry"))).clicked() && let Some(e) = &self.logs.chosen { ui.ctx().copy_text(e.raw.clone()); }
                    if ui.button(t("Kayıt klasörünü aç", "Open the log folder")).clicked() { win::shell_open(self.app.paths.logs()); }
                });
                if icon_button(ui, ico::REFRESH, "", false, vec2(34.0, 32.0)).on_hover_text(t("Yeniden oku", "Read again")).clicked() {
                    // Not while a reading runs: that one would hold up drawing.
                    if let Ok(mut r) = self.logs.reader.try_lock() { r.forget(); }
                    self.logs.read_at = None;
                }
                let f = &mut self.logs.filter;
                let mut job = LayoutJob::default();
                job.append(ico::CALENDAR, 0.0, TextFormat { valign: Align::Center, ..TextFormat::simple(icon_font(13.0), tones(ui).dim) });
                job.append(period_name(f.period), 8.0, TextFormat { valign: Align::Center, ..TextFormat::simple(FontId::proportional(13.5), ui.visuals().text_color()) });
                egui::ComboBox::from_id_salt("logperiod").width(150.0).selected_text(job).show_ui(ui, |ui| for p in Period::ALL { ui.selectable_value(&mut f.period, p, period_name(p)); });
                let w = ui.available_width();
                let e = kit::search(ui, &mut f.query, if w > 215.0 { t("Günlüklerde ara…  (Ctrl+F)", "Search the logs…  (Ctrl+F)") } else { t("Ara…  (Ctrl+F)", "Search…  (Ctrl+F)") }, w);
                if ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::F)) { e.request_focus(); }
                if e.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Escape)) { f.query.clear(); }
            });
        });
    }

    fn log_rows(&mut self, ui: &mut egui::Ui) {
        if self.logs.view.rows.is_empty() {
            ui.add_space(26.0);
            if self.logs.read_at.is_none() || self.logs.view.at.is_none() { ui.vertical_centered(|ui| ui.spinner()); return; }
            let none = !self.logs.snap.entries.iter().any(|e| self.logs.filter.tab.holds(e));
            ui.vertical_centered(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(40.0, 40.0), Sense::hover());
                paint_icon(ui.painter(), r.center(), ico::DOC, 28.0, tones(ui).dim);
                let c = tones(ui).dim;
                ui.label(RichText::new(if none && self.logs.filter.tab == Tab::Projects { t("Laravel projelerinizin kayıtları burada görünür.", "The logs of your Laravel projects show up here.") } else if none { t("Henüz kayıt yok. Servisleri başlatınca olanlar burada görünür.", "Nothing here yet. Entries appear once you start services.") } else { t("Bu süzgeçlere uyan kayıt yok.", "No entry matches these filters.") }).color(c));
                if !none && ui.button(t("Bütün kayıtları göster", "Show all entries")).clicked() { let tab = self.logs.filter.tab; self.show_logs(Filter { tab, period: Period::All, ..Default::default() }); }
            });
            return;
        }
        let s = &mut self.logs;
        ui.spacing_mut().item_spacing.y = 0.0;
        let mut area = ScrollArea::vertical().id_salt(("logrows", s.fresh)).auto_shrink(false).stick_to_bottom(s.follow && s.goto.is_none());
        if let Some(i) = s.goto.take() { area = area.vertical_scroll_offset((i as f32 * ROW - ui.available_height() / 2.0).max(0.0)); }
        let (tab, zone) = (s.view.filter.tab, s.zone);
        let (mut chosen, mut pin, mut whole) = (None, None, false);
        area.show_rows(ui, ROW, s.view.rows.len(), |ui, range| {
            ui.set_width(ui.available_width() - 6.0);
            let (ink, soft) = (ui.visuals().text_color(), tones(ui).dim);
            let table = kit::Table::new(ui, &[166.0, 58.0, if tab == Tab::Requests || tab == Tab::Projects { 128.0 } else { 78.0 }, -1.0, 16.0]);
            for e in &s.view.rows[range] {
                let on = s.chosen.as_ref().is_some_and(|c| c.id == e.id || c.same(e));
                let row = table.row(ui, &e.message, ROW, on);
                if !on && e.level == Level::Error && e.has_trace() { ui.painter().rect(row.rect.shrink2(vec2(0.0, 1.0)), 6.0, RED.gamma_multiply(0.13), Stroke::new(1.0, RED.gamma_multiply(0.45)), StrokeKind::Inside); }
                let time = if e.timed { core::time_text(e.at, zone) } else { "–".into() };
                row.cell(ui, 0, |ui| ui.painter().text(ui.max_rect().left_center() + vec2(0.0, DROP), egui::Align2::LEFT_CENTER, time, FontId::monospace(12.5), if e.timed { ink } else { soft }));
                row.cell(ui, 1, |ui| kit::chip(ui, e.level.name(), color(e.level)));
                row.cell(ui, 2, |ui| ui.add(egui::Label::new(tab.group(e)).truncate().selectable(false)));
                row.cell(ui, 3, |ui| {
                    let mono = FontId::monospace(12.5);
                    let g = match &e.http {
                        Some(h) => {
                            let c = |c| kit::readable(ui, c);
                            let status = if h.status >= 500 { c(RED) } else if h.status >= 400 { c(AMBER) } else { c(GREEN) };
                            let ms = h.ms.map(|m| format!("   ({} ms)", grouped(m as usize))).unwrap_or_default();
                            // The end matters more than a long address.
                            let end = line(ui, &[("  ⇒ ", soft), (&h.status.to_string(), status), (&ms, if h.ms.is_some_and(|m| m >= core::SLOW) { c(AMBER) } else { ink })], mono.clone(), f32::INFINITY);
                            let start = line(ui, &[(&h.method, ink), (" ", ink), (&h.path, ink)], mono, (ui.available_width() - end.size().x).max(20.0));
                            let p = ui.max_rect().left_center() + vec2(0.0, DROP);
                            ui.painter().galley(p - vec2(0.0, start.size().y / 2.0), start.clone(), ink);
                            ui.painter().galley(p + vec2(start.size().x, -end.size().y / 2.0), end, ink);
                            start
                        }
                        None => { let g = line(ui, &[(&e.message, ink)], mono, ui.available_width()); ui.painter().galley(ui.max_rect().left_center() + vec2(0.0, DROP - g.size().y / 2.0), g.clone(), ink); g }
                    };
                    if g.elided { row.resp.clone().on_hover_text(e.message.chars().take(1200).collect::<String>()); }
                });
                let pinned = s.pins.iter().flatten().any(|p| p.same(e));
                if on || pinned || row.resp.hovered() || row.resp.contains_pointer() {
                    let at = row.cell(ui, 4, |ui| ui.max_rect().center());
                    let resp = ui.interact(Rect::from_center_size(at, vec2(24.0, ROW - 4.0)), row.resp.id.with("pin"), Sense::click()).on_hover_text(if pinned { t("Sabitlemeyi kaldır", "Unpin") } else { t("Sabitle", "Pin") });
                    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Switch, true, pinned, t("Sabitle", "Pin")));
                    paint_icon(ui.painter(), at, ico::PIN, 13.0, if pinned || resp.hovered() { kit::readable(ui, EMBER) } else { soft });
                    if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() { pin = Some(e.clone()); }
                }
                if row.resp.double_clicked() { whole = true; }
                if row.resp.clicked() { chosen = Some(e.clone()); }
            }
        });
        if let Some(e) = chosen { s.chosen = if !whole && s.chosen.as_ref().is_some_and(|c| c.same(&e)) { None } else { Some(e) }; }
        s.whole |= whole;
        if let Some(e) = pin { self.toggle_pinned_log(e); }
    }

    fn toggle_pinned_log(&mut self, e: Arc<Entry>) {
        let pins = self.logs.pins.get_or_insert_default();
        let before = pins.len();
        pins.retain(|p| !p.same(&e));
        if pins.len() == before { pins.insert(0, e); pins.truncate(100); }
        let (list, paths) = (pins.iter().map(|p| (**p).clone()).collect::<Vec<_>>(), self.app.paths.clone());
        let r = core::save_pins(&paths, &list);
        self.check(r);
    }

    /// The entry whose trace is shown: the chosen one, else the newest error with a trace.
    fn traced(&self) -> Option<Arc<Entry>> {
        self.logs.chosen.clone().or_else(|| self.logs.view.rows.iter().rev().chain(self.logs.snap.entries.iter().rev()).find(|e| e.level == Level::Error && e.has_trace()).cloned())
    }

    fn log_side(&mut self, ui: &mut egui::Ui) {
        ui.spacing_mut().item_spacing.y = 6.0;
        let bottom = ui.max_rect().bottom();
        let pins = self.logs.pins.clone().unwrap_or_default();
        let fresh = self.logs.chosen.clone().filter(|c| !pins.iter().any(|p| p.same(c)));
        let mut toggle = None;
        kit::head(ui, Mark::Icon(ico::PIN, EMBER), t("Sabitlenmiş olaylar", "Pinned entries"), |ui| {
            ui.add_enabled_ui(fresh.is_some(), |ui| {
                let hint = t("Listeden bir kayıt seçin, sonra buradan sabitleyin.", "Choose an entry in the list, then pin it here.");
                if icon_button(ui, ico::ADD, "", false, vec2(0.0, 0.0)).on_hover_text(t("Seçili kaydı sabitle", "Pin the selected entry")).on_disabled_hover_text(hint).clicked() { toggle = fresh.clone(); }
            });
        });
        if pins.is_empty() {
            dim(ui, t("Önemli bir kaydı iğnesine basarak burada tutabilirsiniz. Günlük temizlense de kalır.", "Click the pin of an entry to keep it here, even after the log is cleared."));
        } else {
            let today = core::time_text(core::millis(OffsetDateTime::now_utc()), self.logs.zone);
            let (row, n) = (46.0, pins.len());
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), row * n.min(3) as f32), Sense::hover());
            ui.painter().rect_stroke(r, 8.0, Stroke::new(1.0, tones(ui).line), StrokeKind::Inside);
            ui.scope_builder(egui::UiBuilder::new().id_salt("pins").max_rect(r), |ui| { ui.spacing_mut().item_spacing.y = 0.0; ScrollArea::vertical().auto_shrink(false).show_rows(ui, row, n, |ui, range| {
                for i in range {
                    let e = &pins[i];
                    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), row), Sense::click());
                    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &e.message));
                    if resp.hovered() || resp.has_focus() { ui.painter().rect_filled(r.shrink(1.0), 8.0, ui.visuals().widgets.inactive.bg_fill.gamma_multiply(0.7)); }
                    if i > 0 { ui.painter().hline(r.x_range(), r.top(), Stroke::new(1.0, tones(ui).line)); }
                    let b = Rect::from_center_size(pos2(r.left() + 25.0, r.center().y), vec2(32.0, 32.0));
                    ui.painter().rect_filled(b, 7.0, color(e.level).gamma_multiply(0.13));
                    paint_icon(ui.painter(), b.center(), sign(e.level), 16.0, kit::readable(ui, color(e.level)));
                    let w = r.width() - 50.0 - 44.0;
                    let name = core::trace(e).text;
                    let g = line(ui, &[(&name, ui.visuals().text_color())], FontId::proportional(13.5), w);
                    ui.painter().galley(pos2(r.left() + 50.0, r.center().y - 9.0 - g.size().y / 2.0), g, Color32::WHITE);
                    let time = core::time_text(e.at, self.logs.zone);
                    let time = if !e.timed { "–" } else if time.get(..10) == today.get(..10) { time.get(11..19).unwrap_or("–") } else { time.get(..16).unwrap_or("–") };
                    let from = if e.origin == e.source { e.source.clone() } else { format!("{} · {}", e.source, e.origin) };
                    let g = line(ui, &[(&format!("{time}  ·  {from}"), tones(ui).dim)], FontId::proportional(12.0), w);
                    ui.painter().galley(pos2(r.left() + 50.0, r.center().y + 10.0 - g.size().y / 2.0), g, Color32::WHITE);
                    let b = Rect::from_center_size(pos2(r.right() - 24.0, r.center().y), vec2(28.0, 28.0));
                    let off = ui.interact(b, resp.id.with("off"), Sense::click()).on_hover_text(t("Sabitlemeyi kaldır", "Unpin"));
                    off.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, t("Sabitlemeyi kaldır", "Unpin")));
                    ui.painter().rect_filled(b, 6.0, EMBER.gamma_multiply(if off.hovered() { 0.3 } else { 0.13 }));
                    paint_icon(ui.painter(), b.center(), if off.hovered() { ico::UNPIN } else { ico::PIN }, 13.0, kit::readable(ui, EMBER));
                    if off.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() { toggle = Some(e.clone()); }
                    else if resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(e.message.chars().take(600).collect::<String>()).clicked() {
                        self.logs.goto = self.logs.view.rows.iter().position(|x| x.same(e));
                        // The one in the list knows its file.
                        self.logs.chosen = Some(self.logs.goto.map_or(e, |i| &self.logs.view.rows[i]).clone());
                    }
                }
            }) });
        }
        if let Some(e) = toggle { self.toggle_pinned_log(e); }

        kit::hairline(ui);
        let shown = self.traced();
        ui.horizontal(|ui| {
            ui.set_min_height(28.0);
            Mark::Icon(ico::CODE, ui.visuals().text_color()).show(ui, 17.0);
            ui.label(bold(t("Stack trace (önizleme)", "Stack trace (preview)")).size(16.0));
            if shown.is_some() {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(10.0, 16.0), Sense::hover());
                    paint_icon(ui.painter(), r.center(), ico::RIGHT, 9.0, tones(ui).dim);
                    if ui.add(egui::Label::new(t("Tümünü aç", "Open all")).sense(Sense::click())).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() { self.logs.chosen = shown.clone(); self.logs.whole = true; }
                });
            }
        });
        let actions = 4.0 * 6.0 + 26.0 + 3.0 * 36.0 + 8.0;
        let h = (bottom - ui.cursor().top() - actions - 6.0).max(110.0);
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::hover());
        ui.painter().rect(r, 8.0, ui.visuals().extreme_bg_color, Stroke::new(1.0, tones(ui).line), StrokeKind::Inside);
        ui.scope_builder(egui::UiBuilder::new().id_salt("trace").max_rect(r.shrink(10.0)), |ui| {
            ui.set_clip_rect(ui.clip_rect().intersect(r.shrink(2.0)));
            ScrollArea::vertical().auto_shrink(false).show(ui, |ui| match &shown {
                Some(e) => self.trace_text(ui, e, 5),
                None => { dim(ui, t("Bir kayıt seçin; hatanın kodda nereden geldiği burada görünür.", "Choose an entry to see where in the code it came from.")); }
            });
        });

        kit::hairline(ui);
        ui.label(bold(t("Hızlı işlemler", "Quick actions")).size(15.0));
        let size = vec2(ui.available_width(), 36.0);
        ui.add_enabled_ui(!self.logs.view.rows.is_empty(), |ui| {
            if icon_button(ui, ico::DOWNLOAD, t("Kayıtları dışa aktar", "Export logs"), ui.is_enabled(), size).on_hover_text(t("Listede görünen kayıtları bir dosyaya yazar.", "Writes the entries of the list to a file.")).clicked() { self.export_logs(); }
        });
        if icon_button(ui, ico::TRASH, t("Kayıtları temizle", "Clear logs"), false, size).clicked() { self.ask_clear(); }
        let file = self.logs.chosen.as_ref().and_then(|e| e.file.as_deref().map(Path::to_path_buf)).or(self.logs.filter.file.clone());
        match file {
            Some(f) => if icon_button(ui, ico::FOLDER, t("Kayıt dosyasını aç", "Open log file"), false, size).on_hover_text(f.display().to_string()).clicked() { win::shell_open(f); },
            None => if icon_button(ui, ico::FOLDER, t("Kayıt klasörünü aç", "Open log folder"), false, size).on_hover_text(t("Bir kayıt seçiliyken onun dosyasını açar.", "Opens the file of an entry while one is selected.")).clicked() { win::shell_open(self.app.paths.logs()); },
        }
    }

    /// Exception, message and the places in the code; `max` of them, the project's own before those of packages.
    fn trace_text(&mut self, ui: &mut egui::Ui, e: &Entry, max: usize) {
        if self.logs.trace.as_ref().is_none_or(|x| x.0 != e.id || e.id == 0) { self.logs.trace = Some((e.id, core::trace(e))); }
        let Some((_, tr)) = &self.logs.trace else { return };
        let (ink, mono) = (ui.visuals().text_color(), FontId::monospace(12.0));
        let mut job = LayoutJob::default();
        let f = |c| TextFormat { font_id: mono.clone(), color: c, line_height: Some(17.0), ..Default::default() };
        if let Some(c) = &tr.class { job.append(&format!("{c}: "), 0.0, f(kit::readable(ui, RED))); }
        let end = tr.text.char_indices().nth(if max < 100 { 400 } else { 20_000 }).map_or(tr.text.len(), |x| x.0);
        job.append(&tr.text[..end], 0.0, f(ink));
        ui.add(egui::Label::new(job).wrap().selectable(true));
        if tr.frames.is_empty() { return; }
        let mut roots: Vec<PathBuf> = self.app.sites.iter().map(|s| s.dir.clone()).collect();
        // The project the entry came from is looked at first when a moved folder has to be guessed.
        if let Some(s) = self.app.sites.iter().find(|s| s.name == e.origin) { roots.insert(0, s.dir.clone()); }
        roots.push(self.app.config.www(&self.app.paths));
        let foreign = |p: &str| p.replace('\\', "/").contains("/vendor/");
        let mut frames: Vec<&core::Frame> = tr.frames.iter().collect();
        if frames.len() > max { let first = frames.remove(0); frames.sort_by_key(|f| foreign(&f.path)); frames.insert(0, first); frames.truncate(max); }
        let mut open = None;
        for fr in frames {
            let (name, file) = core::locate(&fr.path, &roots);
            let mut job = LayoutJob::default();
            job.wrap = egui::text::TextWrapping { max_width: ui.available_width() - 24.0, ..Default::default() };
            let c = kit::readable(ui, VIOLET.lerp_to_gamma(BLUE, 0.35));
            job.append(&name, 0.0, f(if ui.visuals().dark_mode { c.lerp_to_gamma(Color32::WHITE, 0.35) } else { c }));
            job.append(&format!(":{}", fr.line), 0.0, f(kit::readable(ui, EMBER)));
            let g = ui.painter().layout_job(job);
            let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), g.size().y + 2.0), if file.is_some() { Sense::click() } else { Sense::hover() });
            let (x, y) = (r.left() + 8.0, r.top() + 9.0);
            let s = Stroke::new(1.0, tones(ui).dim);
            for l in [[pos2(x, y - 5.0), pos2(x, y)], [pos2(x, y), pos2(x + 8.0, y)], [pos2(x + 5.5, y - 2.5), pos2(x + 8.0, y)], [pos2(x + 5.5, y + 2.5), pos2(x + 8.0, y)]] { ui.painter().line_segment(l, s); }
            ui.painter().galley(pos2(r.left() + 24.0, r.top()), g, ink);
            let Some(file) = file else { continue };
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Link, true, &name));
            if resp.hovered() || resp.has_focus() { ui.painter().rect_filled(r, 4.0, EMBER.gamma_multiply(0.14)); }
            let with = self.editors.first().map_or(t("Not Defteri", "Notepad"), |e| e.0);
            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(format!("{} {with}", t("Aç:", "Open in"))).clicked() { open = Some((file, fr.line)); }
        }
        if let Some((file, line)) = open { self.open_code(file, line); }
    }

    pub fn open_code(&mut self, file: PathBuf, line: u32) {
        let editor = self.editors.first().cloned();
        self.later(move |_| {
            anyhow::ensure!(file.is_file(), "{}\n{}", t("Bu dosya artık yok:", "This file no longer exists:"), file.display());
            let mut c = match &editor {
                Some((name, exe)) => { let mut c = std::process::Command::new(exe); c.args(core::editor_args(name, &file, line)); c }
                None => { let mut c = std::process::Command::new("notepad.exe"); c.arg(&file); c }
            };
            c.creation_flags(win::NO_WINDOW).spawn()?;
            Ok(())
        }, |ui, r| { ui.check(r); });
    }

    fn export_logs(&mut self) {
        let now = core::time_text(core::millis(OffsetDateTime::now_utc()), self.logs.zone);
        let Some(f) = rfd::FileDialog::new().add_filter(t("Kayıt", "Log"), &["log", "txt"]).set_file_name(format!("sunucuk-{}.log", &now[..10])).save_file() else { return };
        let (rows, zone) = (self.logs.view.rows.clone(), self.logs.zone);
        self.later(move |_| Ok(std::fs::write(&f, core::export(&rows, zone)).map(|_| f)?), |ui, r| if let Some(f) = ui.check(r) { ui.toast(format!("{} {}", t("Yazıldı:", "Written:"), f.display())); });
    }

    fn ask_clear(&mut self) {
        let f = &self.logs.filter;
        let mut list = vec![];
        if !self.log.is_empty() { list.push((None, f.tab == Tab::Own && f.file.is_none())); }
        for x in self.logs.snap.files.iter().filter(|x| x.size > 0) {
            let project = x.about.source == "Laravel";
            // A project's log is only ticked when that project was chosen.
            let on = match (&f.file, &f.group) {
                (Some(p), _) => **p == *x.path,
                (_, Some(g)) => match f.tab { Tab::Services => x.about.source == *g && !project, Tab::Projects => x.about.origin == *g, _ => false },
                _ => match f.tab { Tab::Services => !project, Tab::Requests => x.about.kind == Kind::Request, _ => false },
            };
            list.push((Some(x.clone()), on));
        }
        self.logs.clearing = Some(list);
    }

    fn clear_window(&mut self, ctx: &egui::Context) {
        let Some(list) = &mut self.logs.clearing else { return };
        let m = egui::Modal::new(egui::Id::unique("clearlogs")).show(ctx, |ui| {
            ui.set_width(460.0);
            ui.label(bold(t("Kayıtlar temizlensin mi?", "Clear these logs?")).size(18.0));
            dim(ui, t("İşaretli kayıtların içi boşaltılır, geri getirilemez. Sabitlediğiniz olaylar kalır.", "The ticked logs are emptied. This cannot be undone. Your pinned entries stay."));
            if list.is_empty() { dim(ui, t("Temizlenecek kayıt yok.", "There is nothing to clear.")); }
            let room = ui.ctx().content_rect().height() - 260.0;
            ScrollArea::vertical().max_height(room).auto_shrink([false, true]).show(ui, |ui| for (f, on) in list.iter_mut() {
                ui.spacing_mut().item_spacing.y = 0.0;
                let f = f.as_ref();
                let name = f.map_or(t("Sunucuk etkinliği", "Sunucuk activity").to_string(), |f| f.name());
                super::pages::row(ui, |ui| { ui.checkbox(on, name).on_hover_text(f.map_or(String::new(), |f| f.path.display().to_string())); }, |ui| if let Some(f) = f { dim(ui, kit::size_text(f.size)); });
            });
            let n = list.iter().filter(|x| x.1).count();
            ui.horizontal(|ui| (ui.add_enabled(n > 0, egui::Button::new(bold(format!("{} ({n})", t("Temizle", "Clear"))).color(Color32::WHITE)).fill(Color32::from_rgb(180, 52, 52))).clicked(), ui.button(t("Vazgeç", "Cancel")).clicked())).inner
        });
        let (yes, no) = m.inner;
        if yes {
            let list = self.logs.clearing.take().unwrap_or_default();
            if list.iter().any(|x| x.1 && x.0.is_none()) { self.log.clear(); }
            let files: Vec<PathBuf> = list.into_iter().filter(|x| x.1).filter_map(|x| x.0).map(|f| f.path.to_path_buf()).collect();
            self.later(move |app| core::clear(&app, &files), |ui, r| {
                ui.logs.read_at = None;
                ui.logs.chosen = None;
                if ui.check(r).is_some() { ui.toast(t("Kayıtlar temizlendi", "Logs cleared")); }
            });
        } else if no || m.should_close() { self.logs.clearing = None; }
    }

    /// One entry in full.
    fn whole_window(&mut self, ctx: &egui::Context) {
        if !self.logs.whole { return; }
        let Some(e) = self.logs.chosen.clone() else { self.logs.whole = false; return };
        let size = ctx.content_rect().size();
        let mut close = false;
        let pinned = self.logs.pins.iter().flatten().any(|p| p.same(&e));
        let m = egui::Modal::new(egui::Id::unique("logentry")).frame(egui::Frame::popup(&ctx.global_style()).inner_margin(18).corner_radius(12)).show(ctx, |ui| {
            ui.set_width((size.x - 120.0).min(900.0));
            ui.horizontal(|ui| {
                kit::chip(ui, e.level.name(), color(e.level));
                ui.label(bold(if e.origin == e.source { e.source.clone() } else { format!("{} · {}", e.source, e.origin) }).size(16.0));
                if e.timed { dim(ui, core::time_text(e.at, self.logs.zone)); }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    close = icon_button(ui, ico::CLOSE, "", false, vec2(0.0, 0.0)).on_hover_text(t("Kapat", "Close")).clicked();
                    if icon_button(ui, ico::COPY, "", false, vec2(0.0, 0.0)).on_hover_text(t("Kopyala", "Copy")).clicked() { ui.ctx().copy_text(e.raw.clone()); }
                    if icon_button(ui, if pinned { ico::UNPIN } else { ico::PIN }, "", false, vec2(0.0, 0.0)).on_hover_text(if pinned { t("Sabitlemeyi kaldır", "Unpin") } else { t("Sabitle", "Pin") }).clicked() { self.toggle_pinned_log(e.clone()); }
                });
            });
            if let Some(f) = &e.file { let c = tones(ui).dim; ui.add(egui::Label::new(RichText::new(f.display().to_string()).size(12.0).color(c)).truncate()); }
            kit::hairline(ui);
            let h = (size.y - 230.0).max(200.0);
            let places = core::trace(&e).frames.len() > 0;
            if places {
                ScrollArea::vertical().id_salt("places").max_height(h * 0.5).auto_shrink([false, true]).show(ui, |ui| self.trace_text(ui, &e, usize::MAX));
                kit::hairline(ui);
                dim(ui, t("Dosyadaki hâli", "As written in the file"));
            }
            ScrollArea::both().id_salt("raw").max_height(if places { h * 0.42 } else { h }).auto_shrink([false, true]).show(ui, |ui| ui.add(egui::Label::new(RichText::new(&e.raw).monospace().size(12.0)).selectable(true).extend()));
        });
        if close || m.should_close() { self.logs.whole = false; }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn thousands_are_set_apart() {
        let plain = |n| super::grouped(n).replace(['.', ','], "_");
        assert_eq!([plain(0), plain(999), plain(1284), plain(1234567)], ["0", "999", "1_284", "1_234_567"]);
    }
}
