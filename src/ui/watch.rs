//! The watcher page: what a Laravel site does while it runs, one line per request, command or job.
use super::{Msg, Ui, kit::{self, Mark}, theme::*};
use eframe::egui::{self, Align, Color32, FontId, Layout, Rect, RichText, ScrollArea, Sense, Stroke, StrokeKind, pos2, text::{LayoutJob, TextFormat}, vec2};
use std::{collections::HashMap, path::{Path, PathBuf}, sync::Arc, time::{Duration, Instant}};
use sunucuk::{i18n::{is_turkish, t}, laravel, logs, watch::{self as core, Entry, Event, Kind, Place, Repeat, Watcher, What}, win};

const ROW: f32 = 36.0;
/// The monospaced font sits higher in its line than the other one.
const MONO: f32 = 2.5;

/// What the list needs to know of an entry, worked out once for each state of it.
struct Sum { len: usize, done: bool, queries: u64, sql_ms: f64, slowest: f64, repeats: Vec<Repeat>, failed: bool, hit: bool }

#[derive(Clone, Copy, PartialEq)]
enum Tab { Info, Sql, Errors, Dumps, Jobs, Mail, Log }

pub struct State {
    pub live: Option<Watcher>,
    site: Option<String>,
    snap: Vec<Arc<Entry>>,
    rev: u64,
    sums: HashMap<u64, Sum>,
    kind: Option<Kind>,
    only: [bool; 3],
    query: String,
    /// The query the sums were made for.
    asked: String,
    chosen: Option<u64>,
    tab: Tab,
    /// The query, repeated or not, that is shown in full.
    sql: Option<usize>,
    only_same: Option<u64>,
    whole_trace: bool,
    /// Queue processes that started too early, and another process that watches.
    deaf: Vec<String>,
    other: Option<(String, u32)>,
    looked: Option<Instant>,
    zone: time::UtcOffset,
}

impl Default for State {
    fn default() -> Self {
        Self { live: None, site: None, snap: vec![], rev: 0, sums: HashMap::new(), kind: None, only: [false; 3], query: String::new(), asked: String::new(), chosen: None, tab: Tab::Info, sql: None, only_same: None,
            whole_trace: false, deaf: vec![], other: None, looked: None, zone: logs::local() }
    }
}

impl State {
    /// Which site the page offers; the one being watched stays.
    pub fn select(&mut self, site: &str) { if self.live.is_none() { self.site = Some(site.into()); } }
}

fn ms_text(ms: f64) -> String {
    let n = |s: String| if is_turkish() { s.replace('.', ",") } else { s };
    if ms >= 1000.0 { format!("{} {}", n(format!("{:.2}", ms / 1000.0)), t("sn", "s")) } else if ms >= 10.0 { format!("{ms:.0} ms") } else { n(format!("{ms:.1} ms")) }
}

fn status_color(e: &Entry) -> Color32 {
    match (e.kind, e.status) {
        (_, None) => AMBER,
        (Kind::Request, Some(s)) => if s >= 500 { RED } else if s >= 400 { AMBER } else { GREEN },
        (_, Some(s)) => if s == 0 { GREEN } else { RED },
    }
}

fn status_text(e: &Entry) -> String {
    match (e.kind, e.status) {
        _ if !e.done => "…".into(),
        (_, None) => "–".into(),
        (Kind::Job, Some(s)) => if s == 0 { t("tamam", "done").into() } else { t("hata", "failed").into() },
        (_, Some(s)) => s.to_string(),
    }
}

/// One line, cut short with "…".
fn one(ui: &egui::Ui, parts: &[(&str, Color32)], font: FontId, width: f32) -> Arc<egui::Galley> {
    let mut job = LayoutJob::default();
    job.wrap = egui::text::TextWrapping { max_width: width.max(10.0), max_rows: 1, break_anywhere: true, overflow_character: Some('…') };
    for (s, c) in parts {
        let end = s.char_indices().nth(400).map_or(s.len(), |x| x.0);
        job.append(&s[..end].replace(['\n', '\r', '\t'], " "), 0.0, TextFormat::simple(font.clone(), *c));
    }
    ui.painter().layout_job(job)
}

/// Box with text that can be selected and copied.
fn code(ui: &mut egui::Ui, id: impl std::hash::Hash + std::fmt::Debug, text: &str, max: f32) {
    let r = egui::Frame::new().fill(ui.visuals().extreme_bg_color).stroke(Stroke::new(1.0, tones(ui).line)).corner_radius(8.0).inner_margin(10.0).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ScrollArea::vertical().id_salt(id).max_height(max).auto_shrink([false, true]).show(ui, |ui| ui.add(egui::Label::new(RichText::new(text).font(FontId::monospace(12.0))).wrap().selectable(true)));
    }).response.rect;
    let b = Rect::from_center_size(r.right_top() + vec2(-20.0, 18.0), vec2(26.0, 26.0));
    let resp = ui.interact(b, ui.scope_id().with(("copy", r.top() as i32)), Sense::click()).on_hover_text(t("Kopyala", "Copy"));
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, t("Kopyala", "Copy")));
    if resp.hovered() { ui.painter().rect_filled(b, 6.0, ui.visuals().widgets.hovered.bg_fill); }
    paint_icon(ui.painter(), b.center(), ico::COPY, 13.0, tones(ui).dim);
    if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() { ui.ctx().copy_text(text.into()); }
}

/// "routes/web.php:12"; a click asks for the editor.
fn place(ui: &mut egui::Ui, p: &Place, root: &Path, open: &mut Option<(PathBuf, u32)>) {
    let (name, file) = logs::locate(&p.path, &[root.to_path_buf()]);
    let c = kit::readable(ui, BLUE);
    let g = one(ui, &[(&name, c), (&format!(":{}", p.line), kit::readable(ui, EMBER))], FontId::monospace(12.0), ui.available_width());
    let (r, resp) = ui.allocate_exact_size(vec2(g.size().x, 18.0), if file.is_some() { Sense::click() } else { Sense::hover() });
    ui.painter().galley(pos2(r.left(), r.center().y - g.size().y / 2.0 + MONO), g, c);
    let Some(file) = file else { return };
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Link, true, &name));
    if resp.hovered() || resp.has_focus() { ui.painter().hline(r.x_range(), r.bottom() - 1.0, Stroke::new(1.0, c)); }
    if resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(format!("{name}:{}\n{}", p.line, t("Tıklayınca editörde açılır", "A click opens it in the editor"))).clicked() { *open = Some((file, p.line)); }
}

/// Button that stays pressed.
fn toggle(ui: &mut egui::Ui, on: &mut bool, text: &str, color: Color32) {
    let ink = if *on { kit::readable(ui, color) } else { ui.visuals().text_color() };
    let g = ui.painter().layout_no_wrap(text.into(), if *on { kit::bold_font(13.0) } else { FontId::proportional(13.0) }, ink);
    let (r, resp) = ui.allocate_exact_size(vec2(g.size().x + 20.0, 30.0), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, *on, text));
    ui.painter().rect(r, 7.0, if *on { color.gamma_multiply(0.18) } else { tones(ui).card }, Stroke::new(1.0, if *on || resp.hovered() || resp.has_focus() { color.gamma_multiply(0.8) } else { tones(ui).line }), StrokeKind::Inside);
    ui.painter().galley(r.center() - g.size() / 2.0, g, ink);
    if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() { *on = !*on; }
}

fn says(e: &Event, q: &str) -> bool {
    let has = |s: &str| s.to_lowercase().contains(q);
    match &e.what {
        What::Query { sql, .. } => has(sql),
        What::Error { class, text, .. } => has(class) || has(text),
        What::Log { level, text, .. } => has(text) || has(level),
        What::Dump { text, .. } => has(text),
        What::Mail { subject, to, .. } => has(subject) || has(to),
        What::Queued { name, .. } | What::Ran { name, .. } => has(name),
    }
}

impl Ui {
    fn start_watching(&mut self, name: String) {
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        self.job(Some(t("İzleyici açılıyor…", "Starting the watcher…")), None, move |a, _| {
            let wake = ctx.clone();
            let w = Watcher::start(&a, &name, move || wake.request_repaint_of(egui::ViewportId::ROOT))?;
            let _ = tx.send(Msg::Then(Box::new(move |ui: &mut Ui| { ui.watcher = State { live: Some(w), site: Some(name), ..Default::default() }; })));
            Ok(())
        });
    }

    fn stop_watching(&mut self) {
        // While another job runs nothing may be lost: the watcher stays where it is.
        if self.busy.is_some() { return; }
        let Some(w) = self.watcher.live.take() else { return };
        self.watcher = State { site: self.watcher.site.take(), ..Default::default() };
        self.job(Some(t("İzleyici kapatılıyor…", "Stopping the watcher…")), None, move |a, _| w.stop(&a));
    }

    /// Takes over what arrived since the last frame.
    fn read_watcher(&mut self) {
        let s = &mut self.watcher;
        if let Some(w) = &s.live {
            let d = w.data();
            if d.rev != s.rev { s.rev = d.rev; s.snap = d.entries.iter().rev().cloned().collect(); }
        }
        let q = s.query.trim().to_lowercase();
        if q != s.asked { s.asked = q.clone(); s.sums.clear(); }
        let mut old = std::mem::take(&mut s.sums);
        for e in &s.snap {
            let sum = old.remove(&e.id).filter(|x| x.len == e.events.len() && x.done == e.done).unwrap_or_else(|| Sum { len: e.events.len(), done: e.done, queries: e.query_count(), sql_ms: e.query_ms(), slowest: e.slowest(),
                repeats: e.repeats(), failed: e.failed(), hit: q.is_empty() || e.name.to_lowercase().contains(&q) || e.detail.action.to_lowercase().contains(&q) || e.events.iter().any(|x| says(x, &q)) });
            s.sums.insert(e.id, sum);
        }
        if s.looked.is_none_or(|l| l.elapsed() > Duration::from_secs(3)) {
            s.looked = Some(Instant::now());
            self.later(|a| (core::current(&a.paths).filter(|l| l.pid != std::process::id()).map(|l| (l.site.clone(), l.pid)), core::deaf(&a)), |ui, (other, deaf)| (ui.watcher.other, ui.watcher.deaf) = (other, deaf));
        }
        self.ctx.request_repaint_after(Duration::from_millis(3100));
    }

    pub fn watcher(&mut self, ui: &mut egui::Ui) {
        self.read_watcher();
        let sites: Vec<String> = self.app.sites.iter().filter(|s| s.enabled && laravel::is_laravel(s)).map(|s| s.name.clone()).collect();
        // The site was removed or switched off meanwhile.
        if let Some(w) = &self.watcher.live && !sites.contains(&w.site) { self.stop_watching(); }
        if self.watcher.site.as_ref().is_none_or(|s| !sites.contains(s)) { self.watcher.site = sites.first().cloned(); }
        let site = self.watcher.site.clone();
        let on = self.watcher.live.is_some();
        let mut act = None;
        let busy = self.busy.is_some();
        kit::header(ui, Mark::Icon(ico::EYE, EMBER), t("İzleyici", "Watcher"), t("Laravel sitenizin yaptıklarını canlı görün.", "See live what your Laravel site does."), |ui| {
            let Some(name) = &site else { return };
            ui.add_enabled_ui(!busy && (on || self.watcher.other.is_none()), |ui| if switch(ui, on, t("İzle", "Watch")) { act = Some(!on); });
            ui.label(if on { t("Açık", "On") } else { t("Kapalı", "Off") });
            ui.add_space(6.0);
            ui.add_enabled_ui(!on && !busy, |ui| {
                let short: String = if name.chars().count() > 24 { name.chars().take(23).chain(['…']).collect() } else { name.clone() };
                egui::ComboBox::from_id_salt("watchsite").width(150.0).selected_text(short).show_ui(ui, |ui| for s in &sites { ui.selectable_value(&mut self.watcher.site, Some(s.clone()), s); })
                    .response.on_disabled_hover_text(t("Başka bir siteyi izlemek için önce kapatın.", "Switch it off first to watch another site."));
            });
            if on {
                let waiting = self.watcher.snap.is_empty();
                let paused = self.watcher.live.as_ref().is_some_and(|w| w.data().paused);
                let (s, c) = if paused { (t("Duraklatıldı", "Paused"), AMBER) } else if waiting { (t("Bekliyor", "Waiting"), BLUE) } else { (t("Alıyor", "Receiving"), GREEN) };
                kit::state(ui, s, c);
            }
        });
        if act == Some(true) && let Some(n) = site.clone() { self.start_watching(n); }
        if act == Some(false) { self.stop_watching(); }

        if !self.watcher.deaf.is_empty() && on {
            banner(ui, AMBER, |ui| super::pages::row(ui, |ui| {
                ui.add(egui::Label::new(t("Kuyruk ya da zamanlayıcı izleme başlamadan önce açılmış; işleri burada görünmez.", "The queue or the scheduler was started before watching began; its jobs do not show up here.")).truncate());
            }, |ui| if ui.add_enabled(!busy, egui::Button::new(t("Yeniden başlat", "Restart it"))).clicked() {
                let ids = std::mem::take(&mut self.watcher.deaf);
                self.job(Some(t("Yeniden başlatılıyor…", "Restarting…")), None, move |a, log| { for id in ids { a.stop(&id); a.start(&id)?; log(a.started_line(&id)); } Ok(()) });
            }));
            ui.add_space(4.0);
        }
        if !on && self.watcher.snap.is_empty() { return self.watcher_intro(ui, site); }
        let (main, side) = kit::split(ui, (ui.available_width() * 0.5).clamp(480.0, 760.0), 380.0, 520.0);
        panel_at(ui, main, "watchlist", |ui| self.watch_list(ui));
        panel_at(ui, side, "watchside", |ui| self.watch_side(ui));
    }

    fn watcher_intro(&mut self, ui: &mut egui::Ui, site: Option<String>) {
        card(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 8.0;
            let Some(name) = site else {
                ui.label(bold(t("Henüz Laravel projesi yok", "No Laravel project yet")).size(17.0));
                dim(ui, t("Projeler klasörüne bir Laravel projesi ekleyince buradan izleyebilirsiniz.", "Add a Laravel project to the projects folder to watch it here."));
                return;
            };
            ui.label(bold(format!("{name}: {}", t("istekler, sorgular, hatalar tek listede", "requests, queries and errors in one list"))).size(17.0));
            for (icon, a, b) in [
                (ico::SWAP, t("İstekler, artisan komutları ve kuyruk işleri", "Requests, artisan commands and queue jobs"), t("süresi, durumu ve belleğiyle", "with their time, status and memory")),
                (ico::DB, t("SQL sorguları", "SQL queries"), t("yavaş olanlar ve aynı sorguyu tekrarlayan satır işaretlenir", "slow ones and the line that repeats a query are marked")),
                (ico::BUG, t("Hatalar, dump(), kayıtlar ve e-postalar", "Errors, dump(), log lines and mails"), t("tıklayınca kodun o satırı açılır", "a click opens that line of the code")),
            ] { ui.horizontal(|ui| { Mark::Icon(icon, EMBER).show(ui, 15.0); ui.label(a); dim(ui, b); }); }
            kit::hairline(ui);
            dim(ui, t("Projeye dosya eklenmez. Yalnız bu site izlenir; açıp kaparken PHP bir an yeniden başlar. Parola ve anahtarlar gizlenir, hiçbir şey diske yazılmaz, kapatınca silinir.",
                "Nothing is added to the project. Only this site is watched; PHP restarts briefly when you switch it on or off. Passwords and keys are hidden, nothing is written to disk, and it is gone once you switch it off."));
            if let Some((s, pid)) = &self.watcher.other { ui.label(RichText::new(format!("{s}: {} (PID {pid})", t("başka bir pencere ya da snc watch izliyor", "another window or snc watch is watching"))).color(kit::readable(ui, AMBER))); }
            else if ui.add_enabled(self.busy.is_none(), primary(t("İzlemeye başla", "Start watching"))).clicked() { self.start_watching(name); }
        });
    }

    fn watch_list(&mut self, ui: &mut egui::Ui) {
        ui.spacing_mut().item_spacing.y = 8.0;
        let kinds = [(None, t("Tümü", "All")), (Some(Kind::Request), t("İstekler", "Requests")), (Some(Kind::Command), t("Komutlar", "Commands")), (Some(Kind::Job), t("İşler", "Jobs"))];
        ui.horizontal(|ui| {
            let s = &mut self.watcher;
            ui.spacing_mut().interact_size.y = 30.0;
            egui::ComboBox::from_id_salt("watchkind").width(92.0).selected_text(kinds.iter().find(|k| k.0 == s.kind).map_or("", |k| k.1)).show_ui(ui, |ui| for (k, n) in kinds { ui.selectable_value(&mut s.kind, k, n); });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if icon_button(ui, ico::TRASH, "", false, vec2(32.0, 30.0)).on_hover_text(t("Listeyi temizle", "Clear the list")).clicked() {
                    if let Some(w) = &s.live { w.data().clear(); }
                    (s.snap, s.chosen) = (vec![], None);
                }
                if let Some(w) = &s.live {
                    let mut d = w.data();
                    let (i, n) = if d.paused { (ico::PLAY, t("Devam et", "Resume")) } else { (ico::PAUSE, t("Duraklat: yeni gelenler kaydedilmez", "Pause: what comes in is not recorded")) };
                    if icon_button(ui, i, "", false, vec2(32.0, 30.0)).on_hover_text(n).clicked() { d.paused = !d.paused; }
                }
                kit::search(ui, &mut s.query, t("Yol, SQL, hata…", "Path, SQL, error…"), ui.available_width());
            });
        });
        ui.horizontal(|ui| {
            let s = &mut self.watcher;
            for (i, (n, c)) in [(t("Yavaş", "Slow"), AMBER), (t("Tekrarlı", "Repeated"), VIOLET), (t("Hatalı", "Errors"), RED)].into_iter().enumerate() { toggle(ui, &mut s.only[i], n, c); }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let mut v = self.app.config.slow_query;
                let r = ui.add(egui::DragValue::new(&mut v).range(1..=10_000).speed(2).suffix(" ms")).on_hover_text(t("Bu süreden uzun sorgular yavaş sayılır.", "Queries that take longer than this count as slow."));
                self.app.config.slow_query = v;
                if r.drag_stopped() || (r.changed() && !r.dragged()) { self.save(); }
                dim(ui, t("Yavaş sınırı", "Slow from"));
            });
        });
        let slow = f64::from(self.app.config.slow_query);
        let s = &mut self.watcher;
        let rows: Vec<&Arc<Entry>> = s.snap.iter().filter(|e| {
            let Some(x) = s.sums.get(&e.id) else { return false };
            s.kind.is_none_or(|k| k == e.kind) && x.hit && (!s.only[0] || x.slowest >= slow) && (!s.only[1] || !x.repeats.is_empty()) && (!s.only[2] || x.failed)
        }).collect();
        let table = kit::Table::new(ui, &[58.0, -1.0, 50.0, 66.0, 60.0]);
        table.header(ui, &["", t("Yol ya da ad", "Path or name"), t("Durum", "Status"), t("Süre", "Time"), "SQL"]);
        let foot = 26.0;
        let r = ui.available_rect_before_wrap();
        let list = Rect::from_min_max(r.min, pos2(r.right(), r.bottom() - foot));
        let mut chosen = None;
        ui.scope_builder(egui::UiBuilder::new().id_salt("rows").max_rect(list), |ui| {
            ui.set_clip_rect(ui.clip_rect().intersect(list));
            ui.spacing_mut().item_spacing.y = 0.0;
            if rows.is_empty() {
                ui.add_space(24.0);
                let (web, url) = (self.status.pids.contains_key(&self.app.config.web_server), self.app.sites.iter().find(|x| Some(&x.name) == s.site.as_ref()).map(|x| x.url(&self.app.config)));
                let mut start = false;
                ui.vertical_centered(|ui| {
                    ui.spacing_mut().item_spacing.y = 8.0;
                    if !s.snap.is_empty() { dim(ui, t("Bu süzgeçlere uyan kayıt yok.", "Nothing matches these filters.")); }
                    else if !web { dim(ui, t("Web sunucusu kapalı.", "The web server is stopped.")); start = ui.button(t("Servisleri başlat", "Start the services")).clicked(); }
                    else { dim(ui, t("Dinliyor. Siteyi açın, istekler burada belirir.", "Listening. Open the site and its requests appear here.")); if let Some(u) = url && ui.button(t("Siteyi aç", "Open the site")).clicked() { win::shell_open(u); } }
                });
                if start { chosen = Some(None); }
                return;
            }
            ScrollArea::vertical().id_salt("watchrows").auto_shrink(false).show_rows(ui, ROW, rows.len(), |ui, range| {
                for e in &rows[range] {
                    let x = &s.sums[&e.id];
                    let row = table.row(ui, &e.name, ROW, s.chosen == Some(e.id));
                    let (ink, soft) = (ui.visuals().text_color(), tones(ui).dim);
                    row.cell(ui, 0, |ui| { let (n, c) = match e.kind { Kind::Request => (e.method.as_str(), if e.method == "GET" || e.method == "HEAD" { BLUE } else { EMBER }), Kind::Command => (t("komut", "cmd"), VIOLET), Kind::Job => (t("iş", "job"), GREEN) }; kit::chip(ui, n, c); });
                    row.cell(ui, 1, |ui| {
                        let g = one(ui, &[(&e.name, ink)], FontId::proportional(13.5), ui.available_width());
                        ui.painter().galley(pos2(ui.max_rect().left(), ui.max_rect().center().y - g.size().y / 2.0), g.clone(), ink);
                        if g.elided { row.resp.clone().on_hover_text(e.name.chars().take(600).collect::<String>()); }
                    });
                    let c = kit::readable(ui, status_color(e));
                    row.cell(ui, 2, |ui| ui.label(RichText::new(status_text(e)).color(c)));
                    row.cell(ui, 3, |ui| ui.label(RichText::new(e.ms.map_or("…".into(), ms_text)).size(13.0)));
                    row.cell(ui, 4, |ui| {
                        if x.queries == 0 { dim(ui, "–"); return; }
                        let c = if x.slowest >= slow { AMBER } else if !x.repeats.is_empty() { VIOLET } else { soft };
                        let marked = c != soft;
                        let r = ui.label(if marked { bold(x.queries.to_string()).color(kit::readable(ui, c)) } else { RichText::new(x.queries.to_string()) });
                        if marked { paint_icon(ui.painter(), r.rect.right_center() + vec2(12.0, 0.0), if x.slowest >= slow { ico::CLOCK } else { ico::SYNC }, 11.0, kit::readable(ui, c)); }
                        let mut tip = format!("{} · {}", x.queries, ms_text(x.sql_ms));
                        if x.slowest >= slow { tip += &format!("\n{} {}", t("En yavaşı", "Slowest"), ms_text(x.slowest)); }
                        if let Some(r) = x.repeats.first() { tip += &format!("\n{}× {}", core::plus(r.count, e.more.0), t("aynı sorgu", "the same query")); }
                        r.on_hover_text(tip);
                    });
                    if x.failed { ui.painter().rect_filled(Rect::from_min_size(row.rect.left_top() + vec2(0.0, 7.0), vec2(3.0, ROW - 14.0)), 2.0, RED); }
                    if row.resp.clicked() { chosen = Some(Some(e.id)); }
                }
            });
        });
        let text = format!("{} / {}  •  {} {} {}", rows.len(), s.snap.len(), t("en çok", "up to"), core::KEEP, t("kayıt tutulur, yalnız bellekte", "entries are kept, in memory only"));
        ui.painter().with_clip_rect(r).text(pos2(r.left() + 4.0, r.bottom() - 9.0), egui::Align2::LEFT_CENTER, text, FontId::proportional(12.0), tones(ui).dim);
        match chosen { Some(None) => self.start_all(), Some(id) => self.choose(id), None => {} }
    }

    fn choose(&mut self, id: Option<u64>) {
        let s = &mut self.watcher;
        if s.chosen == id { return; }
        (s.chosen, s.sql, s.only_same, s.whole_trace) = (id, None, None, false);
        if let Some(x) = id.and_then(|i| s.sums.get(&i)) && x.failed { s.tab = Tab::Errors; }
    }

    fn watch_side(&mut self, ui: &mut egui::Ui) {
        ui.spacing_mut().item_spacing.y = 8.0;
        let Some(e) = self.watcher.chosen.and_then(|id| self.watcher.snap.iter().find(|e| e.id == id)).cloned() else {
            ui.add_space(30.0);
            ui.vertical_centered(|ui| { let (r, _) = ui.allocate_exact_size(vec2(40.0, 40.0), Sense::hover()); paint_icon(ui.painter(), r.center(), ico::EYE, 28.0, tones(ui).dim); dim(ui, t("Ayrıntısını görmek için listeden bir satır seçin.", "Choose a line of the list to see its details.")); });
            return;
        };
        let root = self.app.sites.iter().find(|s| Some(&s.name) == self.watcher.site.as_ref()).map(|s| s.dir.clone()).unwrap_or_default();
        let mut open = None;
        let count = |f: fn(&What) -> bool| e.events.iter().filter(|x| f(&x.what)).count();
        let tabs: Vec<(Tab, String)> = [
            (Tab::Info, t("Özet", "Overview"), 1), (Tab::Sql, "SQL", e.query_count() as usize), (Tab::Errors, t("Hatalar", "Errors"), count(|w| matches!(w, What::Error { .. }))), (Tab::Dumps, "Dump", count(|w| matches!(w, What::Dump { .. }))),
            (Tab::Jobs, t("İşler", "Jobs"), count(|w| matches!(w, What::Queued { .. } | What::Ran { .. }))), (Tab::Mail, t("E-posta", "Mail"), count(|w| matches!(w, What::Mail { .. }))), (Tab::Log, t("Kayıtlar", "Logs"), count(|w| matches!(w, What::Log { .. }))),
        ].into_iter().filter(|x| x.2 > 0).map(|(k, n, c)| (k, if k == Tab::Info { n.into() } else { format!("{n} {c}") })).collect();
        let mut at = tabs.iter().position(|x| x.0 == self.watcher.tab).unwrap_or(0);
        let g = one(ui, &[(&if e.kind == Kind::Request { format!("{} ", e.method) } else { String::new() }, tones(ui).dim), (&e.name, ui.visuals().text_color())], kit::bold_font(16.0), ui.available_width());
        let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 22.0), Sense::hover());
        ui.painter().galley(r.min, g, Color32::WHITE);
        resp.on_hover_text(e.name.chars().take(1000).collect::<String>());
        if kit::tabs(ui, &tabs.iter().map(|x| (None, x.1.clone())).collect::<Vec<_>>(), &mut at) { self.watcher.tab = tabs[at].0; }
        kit::hairline(ui);
        match tabs[at].0 {
            Tab::Sql => self.watch_sql(ui, &e, &root, &mut open),
            tab => { ScrollArea::vertical().id_salt(("watchtab", e.id, at)).auto_shrink(false).show(ui, |ui| {
                ui.set_width(ui.available_width() - 8.0);
                if tab == Tab::Info { self.watch_info(ui, &e, &root, &mut open); return; }
                for (i, x) in e.events.iter().enumerate() { self.watch_event(ui, tab, i, x, &root, &mut open); }
            }); }
        }
        if let Some((file, line)) = open { self.open_code(file, line); }
    }

    fn watch_info(&mut self, ui: &mut egui::Ui, e: &Entry, root: &Path, open: &mut Option<(PathBuf, u32)>) {
        ui.spacing_mut().item_spacing.y = 2.0;
        let slow = f64::from(self.app.config.slow_query);
        let when = logs::time_text(e.at, self.watcher.zone);
        kit::fact_text(ui, ico::CLOCK, t("Zaman", "Time"), when.get(11..19).unwrap_or(&when));
        let c = kit::readable(ui, status_color(e));
        kit::fact(ui, ico::INFO, if e.kind == Kind::Command { t("Çıkış kodu", "Exit code") } else { t("Durum", "Status") }, |ui| ui.label(RichText::new(if e.cut { t("yarıda kesildi", "broke off").into() } else if e.done { status_text(e) } else { t("sürüyor", "running").into() }).color(c)));
        if let Some(ms) = e.ms { kit::fact_text(ui, ico::BOLT, t("Süre", "Duration"), &if e.total > ms + 5.0 { format!("{}  ({} {})", ms_text(ms), t("yanıttan sonrasıyla", "with the rest after the answer"), ms_text(e.total)) } else { ms_text(ms) }); }
        if e.mem > 0 { kit::fact_text(ui, ico::RAM, t("Bellek", "Memory"), &kit::size_text(e.mem)); }
        if e.query_count() > 0 { kit::fact_text(ui, ico::DB, "SQL", &format!("{} · {}", e.query_count(), ms_text(e.query_ms()))); }
        if e.kind == Kind::Job { kit::fact_text(ui, ico::LAYERS, t("Kuyruk", "Queue"), &e.place); kit::fact_text(ui, ico::REFRESH, t("Deneme", "Attempt"), &e.attempt.to_string()); }
        if e.kind == Kind::Request { kit::fact_text(ui, ico::GLOBE, t("Adres", "Host"), &e.place); }
        let d = &e.detail;
        for (i, n, v) in [(ico::LINK, t("Rota", "Route"), d.route.clone()), (ico::CODE, t("Çalışan kod", "Action"), d.action.clone()), (ico::SHARE, t("Yönlendirdiği yer", "Redirects to"), d.location.clone()),
            (ico::DOC, t("Yanıt", "Response"), [d.kind.clone(), d.size.map(kit::size_text).unwrap_or_default()].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join(" · "))] {
            if !v.is_empty() { kit::fact(ui, i, n, |ui| ui.add(egui::Label::new(&v).truncate())); }
        }
        ui.spacing_mut().item_spacing.y = 6.0;
        for r in e.repeats().iter().take(3) { self.watch_repeat(ui, e, r, root, open); }
        for x in e.events.iter().filter(|x| matches!(&x.what, What::Query { ms, .. } if *ms >= slow)).take(3) {
            let What::Query { sql, ms, .. } = &x.what else { continue };
            banner(ui, AMBER, |ui| {
                ui.set_width(ui.available_width());
                ui.label(bold(format!("{}: {}", t("Yavaş sorgu", "Slow query"), ms_text(*ms))));
                let g = one(ui, &[(sql, ui.visuals().text_color())], FontId::monospace(12.0), ui.available_width());
                let (r, _) = ui.allocate_exact_size(g.size(), Sense::hover());
                ui.painter().galley(r.min, g, Color32::WHITE);
                if let Some(p) = core::place(x, root) { place(ui, p, root, open); }
            });
        }
        if !d.input.is_empty() { kit::section(ui, t("Gelen veri", "Input")); code(ui, "input", &d.input, 220.0); }
        if !d.headers.is_empty() {
            kit::section(ui, t("İstek başlıkları", "Request headers"));
            code(ui, "headers", &d.headers.iter().map(|(k, v)| format!("{k}: {v}")).collect::<Vec<_>>().join("\n"), 260.0);
        }
    }

    fn watch_repeat(&mut self, ui: &mut egui::Ui, e: &Entry, r: &Repeat, root: &Path, open: &mut Option<(PathBuf, u32)>) {
        banner(ui, VIOLET, |ui| {
            ui.set_width(ui.available_width());
            super::pages::row(ui, |ui| { ui.label(bold(format!("{}× {} · {}", core::plus(r.count, e.more.0), t("aynı sorgu", "the same query"), ms_text(r.ms)))); if r.equal { dim(ui, t("değerleri de aynı", "with the same values")); } }, |ui| {
                let on = self.watcher.only_same == Some(r.same) && self.watcher.tab == Tab::Sql;
                if ui.button(if on { t("Hepsini göster", "Show all") } else { t("Listele", "List them") }).clicked() { (self.watcher.tab, self.watcher.only_same, self.watcher.sql) = (Tab::Sql, (!on).then_some(r.same), None); }
            });
            let g = one(ui, &[(&r.sql, ui.visuals().text_color())], FontId::monospace(12.0), ui.available_width());
            let (at, resp) = ui.allocate_exact_size(vec2(ui.available_width(), g.size().y), Sense::hover());
            ui.painter().galley(at.min, g, Color32::WHITE);
            resp.on_hover_text(r.sql.chars().take(1000).collect::<String>());
            if let Some(p) = &r.at { place(ui, p, root, open); }
        });
    }

    fn watch_sql(&mut self, ui: &mut egui::Ui, e: &Entry, root: &Path, open: &mut Option<(PathBuf, u32)>) {
        let slow = f64::from(self.app.config.slow_query);
        let repeats = e.repeats();
        if let Some(r) = self.watcher.only_same.and_then(|s| repeats.iter().find(|r| r.same == s)).or(repeats.first()) { self.watch_repeat(ui, e, r, root, open); }
        let same = self.watcher.only_same;
        let list: Vec<(usize, &Arc<Event>)> = e.events.iter().enumerate().filter(|x| matches!(&x.1.what, What::Query { same: s, .. } if same.is_none_or(|w| w == *s))).collect();
        if let Some((_, x)) = self.watcher.sql.and_then(|i| list.iter().find(|x| x.0 == i)) && let What::Query { sql, bind, ms, db, .. } = &x.what {
            code(ui, ("sql", e.id, self.watcher.sql), sql, 150.0);
            if !bind.is_empty() { code(ui, ("bind", e.id, self.watcher.sql), &bind.iter().enumerate().map(|(i, b)| format!("{}: {b}", i + 1)).collect::<Vec<_>>().join("\n"), 90.0); }
            ui.horizontal(|ui| { dim(ui, format!("{} · {db}", ms_text(*ms))); if let Some(p) = core::place(x, root) { place(ui, p, root, open); } });
            kit::hairline(ui);
        }
        if e.more.0 > 0 { dim(ui, format!("{} {}", e.more.0, t("sorgu daha var; yalnız sayıldı.", "more queries were only counted."))); }
        ui.spacing_mut().item_spacing.y = 0.0;
        ScrollArea::vertical().id_salt(("sqlrows", e.id, same)).auto_shrink(false).min_scrolled_height(160.0).show_rows(ui, 46.0, list.len(), |ui, range| {
            ui.set_width(ui.available_width() - 8.0);
            let (ink, soft) = (ui.visuals().text_color(), tones(ui).dim);
            for (i, x) in &list[range] {
                let What::Query { sql, bind, ms, same, .. } = &x.what else { continue };
                let on = self.watcher.sql == Some(*i);
                let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 46.0), Sense::click());
                resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, sql));
                if on { ui.painter().rect_filled(r, 8.0, EMBER.gamma_multiply(0.16)); } else if resp.hovered() || resp.has_focus() { ui.painter().rect_filled(r, 8.0, ui.visuals().widgets.inactive.bg_fill.gamma_multiply(0.6)); }
                ui.painter().hline(r.x_range(), r.bottom(), Stroke::new(1.0, tones(ui).line.gamma_multiply(0.7)));
                let c = if *ms >= slow { kit::readable(ui, AMBER) } else { soft };
                ui.painter().text(pos2(r.left() + 62.0, r.top() + 15.0), egui::Align2::RIGHT_CENTER, ms_text(*ms), if *ms >= slow { kit::bold_font(12.5) } else { FontId::proportional(12.5) }, c);
                if repeats.iter().any(|p| p.same == *same) { paint_icon(ui.painter(), pos2(r.left() + 54.0, r.top() + 33.0), ico::SYNC, 11.0, kit::readable(ui, VIOLET)); }
                let left = r.left() + 74.0;
                let g = one(ui, &[(sql, ink)], FontId::monospace(12.0), r.right() - left - 6.0);
                ui.painter().galley(pos2(left, r.top() + 15.0 - g.size().y / 2.0 + MONO), g, ink);
                let mut below = ui.new_child(egui::UiBuilder::new().id_salt(("place", i)).max_rect(Rect::from_min_max(pos2(left, r.top() + 24.0), pos2(r.right() - 6.0, r.bottom() - 4.0))).layout(Layout::left_to_right(Align::Center)));
                if let Some(p) = core::place(x, root) { place(&mut below, p, root, open); }
                let g = one(ui, &[(&bind.join(", "), soft)], FontId::monospace(11.5), below.available_width() - 6.0);
                if below.available_width() > 40.0 { ui.painter().galley(pos2(r.right() - 6.0 - g.size().x, r.top() + 33.0 - g.size().y / 2.0 + MONO), g, soft); }
                if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() { self.watcher.sql = (!on).then_some(*i); }
            }
        });
    }

    fn watch_event(&mut self, ui: &mut egui::Ui, tab: Tab, i: usize, x: &Event, root: &Path, open: &mut Option<(PathBuf, u32)>) {
        let at = core::place(x, root);
        let line = |ui: &mut egui::Ui, open: &mut Option<(PathBuf, u32)>| if let Some(p) = at { place(ui, p, root, open); };
        match (&x.what, tab) {
            (What::Error { class, text, trace, because, logged }, Tab::Errors) => {
                ui.label(bold(class).size(14.0).color(kit::readable(ui, RED)));
                if !text.is_empty() { ui.add(egui::Label::new(text).wrap().selectable(true)); }
                line(ui, open);
                if !logged { dim(ui, t("Laravel bunu kayda yazmadı; yalnız yanıta dönüştürdü.", "Laravel did not log this one; it only became the response.")); }
                for (c, s, p) in because { ui.horizontal_wrapped(|ui| { dim(ui, t("Nedeni:", "Because of:")); ui.label(format!("{c}: {s}")); if let Some(p) = p { place(ui, p, root, open); } }); }
                let own = |f: &core::Frame| !f.at.path.replace('\\', "/").contains("/vendor/");
                let hidden = trace.iter().filter(|f| !own(f)).count();
                ui.spacing_mut().item_spacing.y = 3.0;
                for f in trace.iter().filter(|f| self.watcher.whole_trace || own(f)) { ui.horizontal(|ui| { ui.add_space(10.0); place(ui, &f.at, root, open); if ui.available_width() > 60.0 { ui.add(egui::Label::new(RichText::new(&f.call).size(12.0).color(tones(ui).dim)).truncate()); } }); }
                if hidden > 0 && ui.link(if self.watcher.whole_trace { t("Paketlerin satırlarını gizle", "Hide the lines of packages").to_string() } else { format!("{} {hidden} {}", t("Paketlerdeki", "Show"), t("satırı da göster", "lines of packages, too")) }).clicked() { self.watcher.whole_trace = !self.watcher.whole_trace; }
            }
            (What::Dump { label, text }, Tab::Dumps) => { ui.horizontal(|ui| { if !label.is_empty() { ui.label(bold(label)); } line(ui, open); }); code(ui, ("dump", i), text, 420.0); }
            (What::Queued { name, queue, on }, Tab::Jobs) => { ui.horizontal(|ui| { kit::chip(ui, t("kuyruğa girdi", "queued"), BLUE); ui.add(egui::Label::new(bold(name)).truncate()); }); ui.horizontal(|ui| { dim(ui, [on.as_str(), queue].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ")); line(ui, open); }); }
            (What::Ran { name, ms, ok }, Tab::Jobs) => { ui.horizontal(|ui| { if *ok { kit::chip(ui, t("hemen çalıştı", "ran at once"), GREEN); } else { kit::chip(ui, t("hata", "failed"), RED); } ui.add(egui::Label::new(bold(name)).truncate()); }); ui.horizontal(|ui| { dim(ui, ms_text(*ms)); line(ui, open); }); }
            (What::Mail { subject, from, to, cc, bcc, text }, Tab::Mail) => {
                ui.add(egui::Label::new(bold(if subject.is_empty() { t("(konusuz)", "(no subject)") } else { subject }).size(15.0)).wrap().selectable(true));
                for (n, v) in [(t("Kimden", "From"), from), (t("Kime", "To"), to), ("Cc", cc), ("Bcc", bcc)] { if !v.is_empty() { ui.horizontal(|ui| { dim(ui, n); ui.add(egui::Label::new(v).truncate()); }); } }
                line(ui, open);
                code(ui, ("mail", i), text, 360.0);
            }
            (What::Log { level, text, context }, Tab::Log) => {
                let c = match level.as_str() { "debug" => GREEN, "info" | "notice" => BLUE, "warning" => AMBER, _ => RED };
                ui.horizontal(|ui| { kit::chip(ui, &level.to_uppercase(), c); line(ui, open); });
                ui.add(egui::Label::new(text).wrap().selectable(true));
                if !context.is_empty() { code(ui, ("context", i), context, 200.0); }
            }
            _ => return,
        }
        ui.add_space(4.0);
        kit::hairline(ui);
        ui.add_space(4.0);
    }
}
