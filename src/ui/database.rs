//! The database page: servers as tabs, their databases, and the facts of the selected one.
use super::{Msg, Page, Ui, kit::{self, Mark}, pages::row, theme::*};
use eframe::egui::{self, Align, Align2, Color32, FontId, Layout, Rect, RichText, ScrollArea, Sense, Stroke, StrokeKind, pos2, vec2};
use std::{collections::{BTreeSet, HashMap}, path::PathBuf, time::{Duration, Instant}};
use sunucuk::{app::App, db::{self, Backup, Db, Link, Statement}, i18n::t, laravel, packages::{self, Package}, services, sites, win};

const KINDS: [&str; 4] = ["mysql", "mariadb", "postgresql", "mongodb"];

#[derive(Default)]
pub struct State {
    /// Server tab the user chose, and the one on screen.
    kind: Option<&'static str>,
    shown: Option<&'static str>,
    tab: usize,
    selected: HashMap<&'static str, String>,
    checked: BTreeSet<String>,
    by_size: bool,
    down: bool,
    info: Info,
    /// When `info` was read, after which job and with which servers running.
    read: Option<(Instant, Instant, Vec<&'static str>)>,
    reading: bool,
    recent: Option<Recent>,
    recent_busy: bool,
    log: Option<(&'static str, Instant, Option<PathBuf>, String)>,
    log_busy: bool,
    reveal: bool,
    drawn: Option<Instant>,
    window: Option<Window>,
}

#[derive(Default)]
struct Info {
    /// Also keeps the last list of a server that is off by now.
    servers: HashMap<&'static str, Server>,
    backups: Vec<Backup>,
    links: Vec<Link>,
    space: u64,
    disk: Option<(u64, u64)>,
}

struct Server { dbs: Result<Vec<Db>, String>, collations: Vec<(String, String)> }

/// Statements of one database; None where the server does not keep them.
struct Recent { kind: &'static str, db: String, at: Instant, list: Option<Vec<Statement>> }

enum Window { Create { collation: String }, Drop { db: Db, typed: String, backup: bool }, Put(Put), Password { show: bool, missed: Vec<&'static str> } }

/// Filling a database from a backup or a .sql file.
#[derive(Clone, Default)]
struct Put { import: bool, find: String, file: Option<(String, PathBuf)>, new: bool, into: String, empty: bool, ask: bool }

fn read(a: &App) -> Info {
    let servers = db::SQL_KINDS.iter().filter(|k| a.pid(k).is_some()).filter_map(|k| a.active(k)).map(|p| (p.kind, Server {
        dbs: db::databases(a, p).map_err(|e| format!("{e:#}")), collations: db::collations(a, p).unwrap_or_default(),
    })).collect();
    Info { servers, backups: db::backups(a), links: db::links(a), space: KINDS.iter().map(|k| db::space(a, k)).sum(), disk: win::disk(&a.paths.root) }
}

fn title_of(kind: &'static str) -> &'static str { packages::kind(kind).map_or(kind, |k| k.title) }

fn login(kind: &str, a: &App) -> (&'static str, u16) {
    let p = &a.config.ports;
    match kind { "postgresql" => ("postgres", p.postgresql), "mongodb" => ("", p.mongodb), _ => ("root", p.mysql) }
}

/// Programs that manage databases and the servers each one can open, in the order they are offered.
const DB_TOOLS: &[(&str, &[&str])] = &[("phpmyadmin", &["mysql", "mariadb"]), ("adminer", &["mysql", "mariadb", "postgresql"]), ("heidisql", &["mysql", "mariadb", "postgresql"]),
    ("compass", &["mongodb"]), ("dbgate", &["mysql", "mariadb", "postgresql", "mongodb"]), ("dbeaver", &["mysql", "mariadb", "postgresql"])];

fn open_text(tool: &str) -> &'static str {
    match tool {
        "phpmyadmin" => t("phpMyAdmin'i Aç", "Open phpMyAdmin"),
        "adminer" => t("Adminer'i Aç", "Open Adminer"),
        "heidisql" => t("HeidiSQL'i Aç", "Open HeidiSQL"),
        "compass" => t("Compass'ı Aç", "Open Compass"),
        "dbgate" => t("DbGate'i Aç", "Open DbGate"),
        _ => t("DBeaver'ı Aç", "Open DBeaver"),
    }
}

/// A connection for DBeaver's command line. The password stays out of it: every program can read command lines.
fn dbeaver_connection(kind: &'static str, user: &str, port: u16, db: &str) -> String {
    let driver = match kind { "postgresql" => "postgresql", "mariadb" => "mariadb", _ => "mysql8" };
    let mut s = format!("driver={driver}|name=Sunucuk {}|host=127.0.0.1|port={port}|user={user}|create=true|save=true|connect=true", title_of(kind));
    if !db.is_empty() && !db.contains('|') { s += &format!("|database={db}"); }
    // MySQL 8 and later only hand out their key when asked.
    if driver == "mysql8" { s += "|prop.allowPublicKeyRetrieval=true"; }
    s
}

fn encode(s: &str) -> String { s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect() }

fn address(a: &App, kind: &str, db: &str, password: &str) -> String {
    let (user, port) = login(kind, a);
    let who = match (user, password) { ("", _) => String::new(), (u, "") => format!("{u}@"), (u, p) => format!("{u}:{p}@") };
    format!("{}://{who}127.0.0.1:{port}/{}", match kind { "postgresql" => "postgresql", "mongodb" => "mongodb", _ => "mysql" }, encode(db))
}

pub(super) fn local_time(unix: i64) -> String {
    let Ok(at) = time::OffsetDateTime::from_unix_timestamp(unix) else { return String::new() };
    let at = at.to_offset(time::UtcOffset::local_offset_at(at).unwrap_or(time::UtcOffset::UTC));
    format!("{:02}.{:02}.{} {:02}:{:02}", at.day(), at.month() as u8, at.year(), at.hour(), at.minute())
}

pub(super) fn ago(unix: i64) -> String {
    match db::now() - unix {
        ..60 => t("az önce", "just now").into(),
        s @ 60..3600 => format!("{} {}", s / 60, t("dk önce", "min ago")),
        s @ 3600..86400 => format!("{} {}", s / 3600, t("sa önce", "h ago")),
        s @ 86400..604800 => format!("{} {}", s / 86400, t("gün önce", "days ago")),
        _ => local_time(unix),
    }
}

/// Without the quotes around names the server adds.
fn plain(s: &str) -> String { s.replace('`', "").replace(" ( ", " (").replace(" )", ")").replace(" , ", ", ").replace(" . ", ".") }

// ---- Small parts ----------------------------------------------------------------------------

fn check(ui: &mut egui::Ui, on: bool, name: &str) -> bool {
    let (r, resp) = ui.allocate_exact_size(vec2(22.0, 28.0), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, on, name));
    let b = Rect::from_center_size(r.center(), vec2(17.0, 17.0));
    let line = if on || resp.hovered() || resp.has_focus() { EMBER } else { tones(ui).dim.gamma_multiply(0.7) };
    ui.painter().rect(b, 4.0, if on { EMBER } else { Color32::TRANSPARENT }, Stroke::new(1.2, line), StrokeKind::Inside);
    if on { paint_icon(ui.painter(), b.center(), ico::CHECK, 11.0, Color32::from_rgb(34, 18, 4)); }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

fn menu_item(ui: &mut egui::Ui, glyph: &str, text: &str, color: Option<Color32>, on: bool) -> bool {
    ui.add_enabled_ui(on, |ui| {
        let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::click());
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, on, text));
        if on && (resp.hovered() || resp.has_focus()) { ui.painter().rect_filled(r, 6.0, ui.visuals().widgets.hovered.weak_bg_fill); }
        let ink = color.map_or(ui.visuals().text_color(), |c| kit::readable(ui, c)).gamma_multiply(if on { 1.0 } else { 0.4 });
        paint_icon(ui.painter(), pos2(r.left() + 16.0, r.center().y), glyph, 14.0, ink);
        ui.painter().text(pos2(r.left() + 34.0, r.center().y), Align2::LEFT_CENTER, text, FontId::proportional(13.5), ink);
        resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
    }).inner
}

/// Bare icon that can be clicked, `right` is the middle of its right edge.
fn mini(ui: &mut egui::Ui, right: egui::Pos2, id: (&str, usize), glyph: &str, tip: &str) -> bool {
    let r = Rect::from_min_max(right - vec2(26.0, 13.0), right + vec2(0.0, 13.0));
    let resp = ui.interact(r, ui.scope_id().with(id), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tip));
    let lit = resp.hovered() || resp.has_focus();
    if lit { ui.painter().rect_filled(r, 5.0, ui.visuals().widgets.hovered.weak_bg_fill); }
    paint_icon(ui.painter(), r.center(), glyph, 13.5, if lit { ui.visuals().text_color() } else { tones(ui).dim });
    resp.on_hover_text(tip).on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

/// Button in a row that wraps. Disabled parts are scopes, which egui does not move to the next line by itself.
fn act(ui: &mut egui::Ui, on: bool, glyph: &str, text: &str, strong: bool) -> bool {
    let font = if strong { kit::bold_font(14.0) } else { FontId::proportional(14.0) };
    let w = ui.painter().layout_no_wrap(text.into(), font, Color32::WHITE).size().x + 50.0;
    if ui.available_size_before_wrap().x < w { ui.end_row(); }
    // The button fades itself; fading twice leaves nothing to read.
    ui.scope(|ui| { if !on { ui.disable(); ui.set_opacity(1.0); } icon_button(ui, glyph, text, strong, vec2(0.0, 34.0)).clicked() }).inner
}

fn part(ui: &mut egui::Ui, icon: &str, text: &str, right: impl FnOnce(&mut egui::Ui)) {
    ui.add_space(3.0);
    row(ui, |ui| { Mark::Icon(icon, EMBER).show(ui, 15.0); ui.label(bold(text).size(15.0)); }, right);
}

/// Box with a value and an arrow that leads somewhere.
fn go(ui: &mut egui::Ui, value: &str, quiet: &str, warn: Option<&str>, tip: &str) -> bool {
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, value));
    let lit = resp.hovered() || resp.has_focus();
    ui.painter().rect(r, 6.0, ui.visuals().widgets.inactive.bg_fill.gamma_multiply(0.6), Stroke::new(1.0, if lit { EMBER.gamma_multiply(0.7) } else { tones(ui).line }), StrokeKind::Inside);
    let p = ui.painter().with_clip_rect(Rect::from_min_max(r.min, pos2(r.right() - 28.0, r.bottom())).intersect(ui.clip_rect()));
    let mut x = r.left() + 10.0;
    if warn.is_some() { paint_icon(&p, pos2(x + 6.0, r.center().y), ico::WARN, 12.0, kit::readable(ui, AMBER)); x += 19.0; }
    let v = p.text(pos2(x, r.center().y), Align2::LEFT_CENTER, value, FontId::proportional(13.0), ui.visuals().text_color());
    if !quiet.is_empty() { p.text(pos2(v.right() + 5.0, r.center().y), Align2::LEFT_CENTER, quiet, FontId::proportional(13.0), tones(ui).dim); }
    paint_icon(ui.painter(), pos2(r.right() - 15.0, r.center().y), ico::OPEN, 12.5, tones(ui).dim);
    resp.on_hover_text(warn.unwrap_or(tip)).on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

fn window<R>(ctx: &egui::Context, id: &str, title: &str, width: f32, add: impl FnOnce(&mut egui::Ui) -> R) -> (R, bool) {
    let m = egui::Modal::new(egui::Id::unique(id)).frame(egui::Frame::popup(&ctx.global_style()).inner_margin(18).corner_radius(12)).show(ctx, |ui| {
        ui.set_width(width);
        let mut close = false;
        row(ui, |ui| { ui.add(egui::Label::new(bold(title).size(18.0)).truncate()); }, |ui| close = icon_button(ui, ico::CLOSE, "", false, vec2(0.0, 0.0)).on_hover_text(t("Kapat", "Close")).clicked());
        ui.add_space(4.0);
        (add(ui), close)
    });
    let shut = m.should_close();
    (m.inner.0, m.inner.1 || shut)
}

fn red(text: &str) -> egui::Button<'static> { egui::Button::new(bold(text).color(Color32::WHITE)).fill(Color32::from_rgb(180, 52, 52)).min_size(vec2(110.0, 34.0)) }

fn field(text: &mut String) -> egui::TextEdit<'_> { egui::TextEdit::singleline(text).margin(vec2(10.0, 7.0)) }

impl Ui {
    // ---- Tools ----------------------------------------------------------------------------

    pub fn open_db_tool(&mut self) {
        let kind = db::current(&self.app).map_or("mysql", |p| p.kind);
        match self.db_tools(kind).first() {
            Some(tool) => self.open_tool(kind, tool, ""),
            None => self.error = Some(t("Paketler'den phpMyAdmin, Adminer veya HeidiSQL kurun.", "Install phpMyAdmin, Adminer or HeidiSQL from Packages.").into()),
        }
    }

    /// Installed programs that can open this kind of server; the one used last comes first.
    fn db_tools(&self, kind: &str) -> Vec<&'static str> {
        let mut v: Vec<&'static str> = DB_TOOLS.iter().filter(|x| x.1.contains(&kind) && self.app.active(x.0).is_some()).map(|x| x.0).collect();
        v.sort_by_key(|x| *x != self.app.config.db_tool);
        v
    }

    pub fn open_tool(&mut self, kind: &'static str, tool: &'static str, db: &str) {
        let port = login(kind, &self.app).1;
        match tool {
            "adminer" => self.open_adminer(kind, db),
            "heidisql" => self.open_heidi(kind),
            "phpmyadmin" => {
                let at = if db.is_empty() { String::new() } else { format!("index.php?route=/database/structure&db={}", encode(db)) };
                self.open_page_of_server(&format!("phpmyadmin/{at}"));
            }
            // The others keep their own list of connections; these two take one along.
            _ => if let Some(p) = self.app.active(tool) {
                let mut cmd = std::process::Command::new(&p.exe);
                cmd.current_dir(&p.dir);
                if tool == "compass" { cmd.arg(format!("mongodb://127.0.0.1:{port}")); }
                if tool == "dbeaver" { cmd.args(["-con", &dbeaver_connection(kind, login(kind, &self.app).0, port, db)]); }
                let r = cmd.spawn().map(|_| ()).map_err(Into::into);
                self.check(r);
            }
        }
    }

    fn open_heidi(&mut self, kind: &str) {
        let Some(h) = self.app.active("heidisql") else { return };
        let (user, port) = login(kind, &self.app);
        let mut cmd = std::process::Command::new(&h.exe);
        if kind == "postgresql" { cmd.arg("-n=8"); }
        cmd.args(["-h=127.0.0.1", &format!("-u={user}"), &format!("-P={port}")]);
        if !self.app.config.db_password.is_empty() { cmd.arg(format!("-p={}", self.app.config.db_password)); }
        let r = cmd.spawn().map_err(Into::into);
        self.check(r);
    }

    /// Adminer is a page of the local web server, which is started first where it is off.
    fn open_adminer(&mut self, kind: &str, db: &str) {
        let (user, port) = login(kind, &self.app);
        let mut url = format!("{}adminer/?{}=127.0.0.1%3A{port}&username={user}", sites::url("localhost", &self.app.config), if kind == "postgresql" { "pgsql" } else { "server" });
        if !db.is_empty() { url += &format!("&db={}", encode(db)); }
        self.open_url_of_server(url);
    }

    fn open_page_of_server(&mut self, path: &str) { self.open_url_of_server(format!("{}{path}", sites::url("localhost", &self.app.config))); }

    fn open_url_of_server(&mut self, url: String) {
        if self.app.pid(&self.app.config.web_server).is_some() { win::shell_open(url); }
        else if self.busy.is_none() { self.open_after = Some(url); self.start_all(); }
    }

    fn tool_button(&mut self, ui: &mut egui::Ui, kind: &'static str, db: &str, strong: bool, up: bool) {
        let tools = self.db_tools(kind);
        let Some(&first) = tools.first() else {
            if act(ui, true, ico::DOWNLOAD, if kind == "mongodb" { t("Yönetim programı kur", "Install a manager") } else { t("Yönetim aracı kur", "Install a manager") }, strong) { self.open_page(Page::Packages); }
            return;
        };
        if act(ui, up, ico::OPEN, open_text(first), strong) { self.open_tool(kind, first, db); }
        if tools.len() < 2 { return; }
        let b = icon_button(ui, ico::DOWN, "", false, vec2(32.0, 34.0)).on_hover_text(t("Başka programla aç", "Open with another program"));
        egui::Popup::menu(&b).id(egui::Id::unique(("dbtool", kind, strong))).width(230.0).show(|ui| {
            ui.set_width(230.0);
            ui.spacing_mut().item_spacing.y = 1.0;
            for tool in tools {
                if menu_item(ui, ico::OPEN, open_text(tool), None, up) {
                    // The next click on the button takes the same one.
                    if self.app.config.db_tool != tool { self.app.config.db_tool = tool.into(); self.save(); }
                    self.open_tool(kind, tool, db);
                }
            }
        });
    }

    fn back_up(&mut self, kind: &'static str, dbs: Vec<String>) {
        self.job(Some(t("Yedekleniyor…", "Backing up…")), Some(t("Yedek alındı", "Backup finished")), move |a, log| {
            let p = server(&a, kind)?;
            // Nothing chosen means everything that is there now.
            let dbs = if dbs.is_empty() { db::list_on(&a, p)? } else { dbs };
            db::backup_on(&a, p, &dbs).map(|d| log(d.display().to_string()))
        });
    }

    fn put_window(&mut self, import: bool, db: &str) {
        let file = if import { let Some(f) = pick() else { return }; Some(f) } else { None };
        self.put_file(file, db);
    }

    /// Opens the window for a dump file, or without one for the backups.
    pub fn put_file(&mut self, file: Option<PathBuf>, db: &str) {
        let import = file.is_some();
        let have = self.database.info.backups.iter().any(|b| b.files.iter().any(|f| f.0 == db));
        let w = Put { import, find: if have { db.into() } else { String::new() }, new: db.is_empty(), into: db.into(), empty: !import, file: file.map(named), ask: false };
        self.form.db_name = w.file.as_ref().map_or(String::new(), |f| suggest(&f.0, &self.names(self.database.shown.unwrap_or("mysql"))));
        self.database.window = Some(Window::Put(w));
    }

    // ---- Reading --------------------------------------------------------------------------

    fn read_databases(&mut self) {
        let mut up: Vec<&'static str> = KINDS.into_iter().filter(|k| self.status.pids.contains_key(*k)).collect();
        up.sort();
        let s = &mut self.database;
        // Shown passwords do not outlive a visit.
        if s.drawn.is_none_or(|d| d.elapsed() > Duration::from_secs(1)) { s.reveal = false; }
        s.drawn = Some(Instant::now());
        let failed = s.info.servers.iter().any(|(k, v)| up.contains(k) && v.dbs.is_err());
        // The server needs some seconds to know the new sizes.
        let soon = self.last_job.elapsed() < Duration::from_secs(40);
        let old = s.read.as_ref().is_none_or(|r| r.0.elapsed() > Duration::from_secs(if failed { 5 } else if soon { 12 } else { 30 }) || r.1 != self.last_job || r.2 != up);
        if old && !s.reading && self.busy.is_none() {
            s.reading = true;
            let job = self.last_job;
            self.later(|a| read(&a), move |me, new| {
                let s = &mut me.database;
                let mut servers = std::mem::take(&mut s.info.servers);
                servers.extend(new.servers);
                s.info = Info { servers, ..new };
                (s.reading, s.read, s.recent) = (false, Some((Instant::now(), job, up)), None);
            });
        }
    }

    fn read_recent(&mut self, kind: &'static str, db: &str) {
        let s = &mut self.database;
        if s.recent_busy || self.busy.is_some() || s.recent.as_ref().is_some_and(|r| r.kind == kind && r.db == db && r.at.elapsed() < Duration::from_secs(10)) { return; }
        s.recent_busy = true;
        let name = db.to_string();
        self.later(move |a| { let l = a.active(kind).and_then(|p| db::statements(&a, p, &name).ok().flatten()); (name, l) }, move |me, (db, list)| {
            me.database.recent_busy = false;
            me.database.recent = Some(Recent { kind, db, at: Instant::now(), list });
        });
    }

    fn read_log(&mut self, kind: &'static str) {
        let s = &mut self.database;
        if s.log_busy || s.log.as_ref().is_some_and(|l| l.0 == kind && l.1.elapsed() < Duration::from_secs(2)) { return; }
        s.log_busy = true;
        self.later(move |a| {
            let file = [format!("{kind}_error.log"), format!("{kind}.log")].iter().map(|f| a.paths.logs().join(f)).find(|f| f.metadata().is_ok_and(|m| m.len() > 0));
            let text = file.as_ref().map(|f| services::tail(f, 200)).unwrap_or_default();
            (file, text)
        }, move |me, (file, text)| { me.database.log_busy = false; me.database.log = Some((kind, Instant::now(), file, text)); });
    }

    // ---- Page -----------------------------------------------------------------------------

    pub fn database(&mut self, ui: &mut egui::Ui) {
        kit::header(ui, Mark::Icon(ico::DB, EMBER), t("Veritabanı", "Database"), t("Yerel veritabanı sunucularınızı yönetin, veritabanları oluşturun, yedekleyin ve geri yükleyin.", "Manage your local database servers; create, back up and restore databases."), |_| ());
        let installed: Vec<&'static str> = KINDS.into_iter().filter(|k| self.app.active(k).is_some()).collect();
        let up: Vec<&str> = installed.iter().copied().filter(|k| self.status.pids.contains_key(*k)).collect();
        let Some(kind) = self.database.kind.filter(|k| installed.contains(k)).or(up.first().map(|k| *k))
            .or_else(|| installed.iter().copied().find(|k| self.app.config.is_enabled(k))).or(installed.first().copied()) else {
            card(ui, |ui| ui.vertical_centered(|ui| {
                ui.add_space(30.0);
                ui.label(bold(t("Kurulu veritabanı sunucusu yok", "No database server is installed")).size(17.0));
                dim(ui, t("MySQL, MariaDB, PostgreSQL ya da MongoDB'yi Paketler'den kurabilirsiniz.", "You can install MySQL, MariaDB, PostgreSQL or MongoDB from Packages."));
                if icon_button(ui, ico::BOX, t("Paketler", "Packages"), true, vec2(0.0, 34.0)).clicked() { self.open_page(Page::Packages); }
                ui.add_space(30.0);
            }));
            return;
        };
        self.database.shown = Some(kind);
        self.read_databases();
        let up = up.contains(&kind);
        let list: Vec<Db> = self.database.info.servers.get(kind).and_then(|s| s.dbs.as_ref().ok()).cloned().unwrap_or_default();
        let sel = self.database.selected.get(kind).and_then(|n| list.iter().find(|d| d.name.eq_ignore_ascii_case(n))).or(list.iter().min_by_key(|d| d.name.to_lowercase())).cloned();
        self.database.checked.retain(|c| list.iter().any(|d| d.name == *c));

        // Where the figures take two rows, the list keeps its height.
        let high = if ui.available_width() < 920.0 { 780.0 } else { 640.0 };
        let (main, side) = kit::split(ui, 382.0, high, 740.0);
        let mut m = ui.new_child(egui::UiBuilder::new().id_salt("dbmain").max_rect(main));
        self.figures(&mut m, &installed);
        self.engines(&mut m, &installed, kind);
        let rest = Rect::from_min_max(m.cursor().min, main.max);
        panel_at(&mut m, rest, "dbs", |ui| self.server_panel(ui, kind, up, list, sel.as_ref()));
        panel_at(ui, side, "dbside", |ui| ScrollArea::vertical().id_salt("dbsides").auto_shrink(false).show(ui, |ui| self.db_side(ui, kind, up, sel)));
    }

    fn figures(&mut self, ui: &mut egui::Ui, installed: &[&'static str]) {
        let on = installed.iter().filter(|k| self.status.pids.contains_key(**k)).count();
        let i = &self.database.info;
        let known: Vec<usize> = i.servers.iter().filter(|(k, _)| self.status.pids.contains_key(**k)).filter_map(|(_, s)| s.dbs.as_ref().ok().map(Vec::len)).collect();
        let week = i.backups.iter().filter(|b| db::now() - b.when < 7 * 86400).count();
        let read = self.database.read.is_some();
        let stat = |icon, color, name, value: String, meter| kit::Stat { icon, color, name, value, note: None, meter };
        let hit = kit::stats(ui, &[
            stat(ico::LAYERS, EMBER, t("Aktif sunucu", "Active servers"), format!("{on} / {}", installed.len()), None),
            stat(ico::DB, GREEN, t("Toplam veritabanı", "Total databases"), if known.is_empty() { "–".into() } else { known.iter().sum::<usize>().to_string() }, None),
            stat(ico::COPY, VIOLET, t("Yedek (son 7 gün)", "Backups (7 days)"), if read { week.to_string() } else { "–".into() }, None),
            stat(ico::DISK, BLUE, t("Kullanılan alan", "Space used"), if read { kit::size_text(i.space) } else { "–".into() }, i.disk.map(|(_, all)| i.space as f32 / all.max(1) as f32)),
        ]);
        match hit {
            Some(0) => self.open_page(Page::Home),
            Some(1) => self.database.read = None,
            Some(2) => win::shell_open(self.app.paths.backup()),
            Some(_) => win::shell_open(self.app.paths.data()),
            None => {}
        }
    }

    fn engines(&mut self, ui: &mut egui::Ui, installed: &[&'static str], kind: &'static str) {
        let n = installed.len() as f32;
        let w = ((ui.available_width() - 10.0 * (n - 1.0)) / n).min(196.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            for k in installed {
                let on = *k == kind;
                let count = self.database.info.servers.get(k).filter(|_| self.status.pids.contains_key(*k)).and_then(|s| s.dbs.as_ref().ok()).map(|l| format!(" ({})", l.len())).unwrap_or_default();
                let (r, resp) = ui.allocate_exact_size(vec2(w, 42.0), Sense::click());
                resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, true, on, title_of(k)));
                let fill = if on { tones(ui).card.lerp_to_gamma(EMBER, 0.24) } else if resp.hovered() { ui.visuals().widgets.hovered.bg_fill } else { tones(ui).card };
                ui.painter().rect(r, 9.0, fill, Stroke::new(1.0, if on || resp.hovered() || resp.has_focus() { EMBER } else { tones(ui).line }), StrokeKind::Inside);
                let ink = ui.visuals().text_color();
                let (name, count) = (ui.painter().layout_no_wrap(title_of(k).into(), kit::bold_font(14.0), ink), ui.painter().layout_no_wrap(count, FontId::proportional(14.0), ink));
                let x = r.center().x - (34.0 + name.size().x + count.size().x) / 2.0;
                logo(ui, pos2(x + 12.0, r.center().y), 24.0, k);
                let y = r.center().y - name.size().y / 2.0;
                let end = x + 34.0 + name.size().x;
                ui.painter().galley(pos2(x + 34.0, y), name, ink);
                ui.painter().galley(pos2(end, y), count, ink);
                if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() && !on { self.database.kind = Some(k); self.database.checked.clear(); self.database.tab = 0; }
            }
        });
        ui.add_space(kit::GAP - ui.spacing().item_spacing.y);
    }

    fn server_panel(&mut self, ui: &mut egui::Ui, kind: &'static str, up: bool, list: Vec<Db>, sel: Option<&Db>) {
        let sql = kind != "mongodb";
        let name = format!("{} {}", title_of(kind), if sql { t("Veritabanları", "databases") } else { t("Sunucusu", "server") });
        let version = self.app.active(kind).map(Package::version).unwrap_or_default();
        kit::head(ui, Mark::Logo(kind), &name, |ui| {
            self.server_menu(ui, kind, up);
            ui.add_space(2.0);
            dim(ui, format!("v{version}"));
            ui.add_space(2.0);
            let (text, color) = if up { (t("Bağlı", "Connected"), GREEN) } else { (t("Kapalı", "Stopped"), Color32::GRAY) };
            kit::state(ui, text, color);
        });
        if !sql { return self.mongo(ui, up); }
        ui.add_space(4.0);
        let idle = self.busy.is_none();
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(7.0, 6.0);
            self.tool_button(ui, kind, sel.map_or("", |d| &d.name), false, up);
            let n = self.database.checked.len();
            let text = if n == 0 { t("Tümünü yedekle", "Back up all").to_string() } else { format!("{} ({n})", t("Yedekle", "Back up")) };
            if act(ui, up && idle && !list.is_empty(), ico::DB, &text, false) { let l = self.database.checked.iter().cloned().collect(); self.back_up(kind, l); }
            if act(ui, up && idle, ico::HISTORY, t("Geri Yükle", "Restore"), false) { self.put_window(false, sel.map_or("", |d| &d.name)); }
            if act(ui, up && idle, ico::ADD, t("Veritabanı Oluştur", "Create database"), true) { self.form.db_name.clear(); self.database.window = Some(Window::Create { collation: String::new() }); }
            if act(ui, up && idle, ico::UPLOAD, t("Dump İçe Aktar", "Import dump"), false) { self.put_window(true, ""); }
        });
        ui.add_space(4.0);
        if !up {
            let port = login(kind, &self.app).1;
            let taken = self.status.conflicts.iter().find(|c| c.0 == kind || c.1 == port).map(|c| format!("{} {port} {} {}", t("Port", "Port"), t("dolu, kullanan:", "is in use by"), c.2));
            banner(ui, AMBER, |ui| row(ui, |ui| {
                let text = taken.unwrap_or_else(|| if list.is_empty() { format!("{} {}", title_of(kind), t("kapalı.", "is off.")) } else { format!("{} {}", title_of(kind), t("kapalı, liste son görülen hâli.", "is off; this is the list as last seen.")) });
                ui.add(egui::Label::new(text).truncate());
            }, |ui| if ui.add_enabled(idle, primary(t("Başlat", "Start"))).clicked() { self.service(kind.into(), true); }));
            if list.is_empty() { return self.nothing(ui, t("Veritabanlarını görmek için sunucuyu başlatın.", "Start the server to see its databases."), false); }
        } else {
            match self.database.info.servers.get(kind).map(|s| s.dbs.as_ref().err().cloned()) {
                None => { ui.vertical_centered(|ui| { ui.add_space(40.0); ui.spinner(); }); return; }
                Some(Some(e)) => {
                    ui.add(egui::Label::new(RichText::new(e).color(kit::readable(ui, RED))).wrap());
                    if ui.button(t("Yeniden dene", "Try again")).clicked() { self.database.read = None; }
                    return;
                }
                Some(None) if list.is_empty() => return self.nothing(ui, t("Henüz veritabanı yok.", "No databases yet."), idle),
                Some(None) => {}
            }
        }
        self.db_table(ui, kind, up, list, sel);
    }

    fn nothing(&mut self, ui: &mut egui::Ui, text: &str, create: bool) {
        ui.vertical_centered(|ui| {
            ui.add_space((ui.available_height() / 2.0 - 60.0).max(10.0));
            let (r, _) = ui.allocate_exact_size(vec2(44.0, 44.0), Sense::hover());
            paint_icon(ui.painter(), r.center(), ico::DB, 38.0, tones(ui).dim.gamma_multiply(0.7));
            dim(ui, text);
            if create && icon_button(ui, ico::ADD, t("Veritabanı Oluştur", "Create database"), true, vec2(0.0, 34.0)).clicked() { self.form.db_name.clear(); self.database.window = Some(Window::Create { collation: String::new() }); }
        });
    }

    fn db_table(&mut self, ui: &mut egui::Ui, kind: &'static str, up: bool, mut list: Vec<Db>, sel: Option<&Db>) {
        let s = &self.database;
        list.sort_by(|a, b| { let o = if s.by_size { a.size.cmp(&b.size) } else { a.name.to_lowercase().cmp(&b.name.to_lowercase()) }; if s.down { o.reverse() } else { o } });
        let wide = ui.available_width() > 640.0;
        let cols: &[f32] = if wide { &[22.0, -1.0, 98.0, 74.0, 46.0, 78.0, 104.0, 32.0] } else { &[22.0, -1.0, 46.0, 78.0, 104.0, 32.0] };
        let port = login(kind, &self.app).1.to_string();
        let mut names = vec!["", t("Veritabanı adı", "Database name"), t("Motor", "Engine"), "Host", "Port", t("Boyut", "Size"), t("Durum", "State"), ""];
        if !wide { names.drain(2..4); }
        let table = kit::Table::new(ui, cols);
        let top = ui.cursor().min;
        table.header(ui, &names);
        let cells = table.cells(Rect::from_min_size(top, vec2(ui.available_width(), 34.0)));
        let end = cells.len() - 1;
        for (i, by_size) in [(1, false), (end - 2, true)] {
            let resp = ui.interact(cells[i], ui.scope_id().with(("dbsort", i)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(t("Sırala", "Sort"));
            if self.database.by_size == by_size {
                let g = ui.painter().layout_no_wrap(names[i].into(), FontId::proportional(12.5), Color32::WHITE);
                paint_icon(ui.painter(), pos2(cells[i].left() + g.size().x + 12.0, cells[i].center().y), if self.database.down { ico::DOWN } else { ico::UP }, 9.0, tones(ui).dim);
            }
            if resp.clicked() { let s = &mut self.database; if s.by_size == by_size { s.down = !s.down; } else { (s.by_size, s.down) = (by_size, by_size); } }
        }
        let all = self.database.checked.len() == list.len();
        let mut c = ui.new_child(egui::UiBuilder::new().id_salt("dball").max_rect(cells[0]).layout(Layout::left_to_right(Align::Center)));
        if check(&mut c, all, t("Tümünü seç", "Select all")) { self.database.checked = if all { BTreeSet::new() } else { list.iter().map(|d| d.name.clone()).collect() }; }

        let room = (ui.available_height() - 40.0).max(60.0);
        ScrollArea::vertical().id_salt(("dblist", kind)).auto_shrink([false, false]).max_height(room).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            for d in &list {
                let r = table.row(ui, &d.name, 44.0, sel.is_some_and(|s| s.name == d.name));
                if r.resp.clicked() { self.database.selected.insert(kind, d.name.clone()); }
                let on = self.database.checked.contains(&d.name);
                if r.cell(ui, 0, |ui| check(ui, on, &d.name)) { if on { self.database.checked.remove(&d.name); } else { self.database.checked.insert(d.name.clone()); } }
                r.cell(ui, 1, |ui| {
                    let (i, _) = ui.allocate_exact_size(vec2(18.0, 20.0), Sense::hover());
                    paint_icon(ui.painter(), i.center(), ico::DB, 17.0, kit::readable(ui, EMBER));
                    ui.add(egui::Label::new(bold(&d.name)).truncate().selectable(false).sense(Sense::hover()));
                });
                if wide {
                    r.cell(ui, 2, |ui| {
                        let g = ui.painter().layout_no_wrap(title_of(kind).into(), FontId::proportional(12.0), ui.visuals().text_color());
                        let (b, _) = ui.allocate_exact_size(vec2((g.size().x + 32.0).min(98.0), 25.0), Sense::hover());
                        ui.painter().rect(b, 6.0, ui.visuals().widgets.inactive.bg_fill, Stroke::new(1.0, tones(ui).line), StrokeKind::Inside);
                        logo(ui, pos2(b.left() + 14.0, b.center().y), 15.0, kind);
                        ui.painter().galley(pos2(b.left() + 25.0, b.center().y - g.size().y / 2.0), g, ui.visuals().text_color());
                    });
                    r.cell(ui, 3, |ui| ui.add(egui::Label::new(RichText::new("127.0.0.1").size(13.0)).selectable(false)));
                }
                r.cell(ui, end - 3, |ui| ui.add(egui::Label::new(RichText::new(&port).size(13.0)).selectable(false)));
                r.cell(ui, end - 2, |ui| ui.add(egui::Label::new(RichText::new(kit::size_text(d.size)).size(13.0)).selectable(false)));
                r.cell(ui, end - 1, |ui| { let (text, color) = state_of(up, d); kit::state(ui, text, color); });
                r.cell_right(ui, end, |ui| self.db_menu(ui, kind, up, d));
            }
        });
        let bottom = ui.max_rect().bottom();
        ui.add_space((bottom - ui.cursor().top() - 28.0).max(0.0));
        kit::hairline(ui);
        let total: u64 = list.iter().map(|d| d.size).sum();
        row(ui, |ui| { dim(ui, format!("{} {}", list.len(), t("veritabanı listeleniyor", "databases listed"))); }, |ui| { ui.label(bold(kit::size_text(total))); dim(ui, t("Toplam boyut:", "Total size:")); });
    }

    fn db_menu(&mut self, ui: &mut egui::Ui, kind: &'static str, up: bool, d: &Db) {
        let b = icon_button(ui, ico::MORE, "", false, vec2(0.0, 0.0)).on_hover_text(t("Diğer işlemler", "More actions"));
        if b.clicked() { self.database.selected.insert(kind, d.name.clone()); }
        let on = up && self.busy.is_none();
        egui::Popup::menu(&b).id(egui::Id::unique(("dbmenu", kind, &d.name))).width(230.0).show(|ui| {
            ui.set_width(230.0);
            ui.spacing_mut().item_spacing.y = 1.0;
            for tool in self.db_tools(kind) { if menu_item(ui, ico::OPEN, open_text(tool), None, up) { self.open_tool(kind, tool, &d.name); } }
            if menu_item(ui, ico::COPY, t("Adını kopyala", "Copy name"), None, true) { ui.ctx().copy_text(d.name.clone()); self.toast(t("Kopyalandı", "Copied")); }
            ui.separator();
            if menu_item(ui, ico::DB, t("Yedekle", "Back up"), None, on) { self.back_up(kind, vec![d.name.clone()]); }
            if menu_item(ui, ico::HISTORY, t("Geri yükle…", "Restore…"), None, on) { self.put_window(false, &d.name); }
            if menu_item(ui, ico::UPLOAD, t(".sql içe aktar…", "Import .sql…"), None, on) { self.put_window(true, &d.name); }
            ui.separator();
            if menu_item(ui, ico::TRASH, t("Veritabanını sil…", "Drop database…"), Some(RED), on) { self.database.window = Some(Window::Drop { db: d.clone(), typed: String::new(), backup: true }); }
        });
    }

    fn server_menu(&mut self, ui: &mut egui::Ui, kind: &'static str, up: bool) {
        let b = icon_button(ui, ico::GEAR, t("Ayarlar", "Settings"), false, vec2(0.0, 0.0));
        let idle = self.busy.is_none();
        egui::Popup::menu(&b).id(egui::Id::unique(("dbserver", kind))).width(250.0).show(|ui| {
            ui.set_width(250.0);
            ui.spacing_mut().item_spacing.y = 1.0;
            let sql = kind != "mongodb";
            if menu_item(ui, if up { ico::STOP } else { ico::PLAY }, if up { t("Sunucuyu durdur", "Stop server") } else { t("Sunucuyu başlat", "Start server") }, None, idle) { self.service(kind.into(), !up); }
            if menu_item(ui, ico::REFRESH, t("Yenile", "Refresh"), None, true) { self.database.read = None; }
            if sql && menu_item(ui, ico::KEY, t("Parolayı değiştir…", "Change password…"), None, up && idle) {
                self.form.db_password.clear();
                self.database.window = Some(Window::Password { show: false, missed: db::password_missed(&self.app) });
            }
            for tool in self.db_tools(kind) { if menu_item(ui, ico::OPEN, open_text(tool), None, up) { self.open_tool(kind, tool, ""); } }
            ui.separator();
            let dirs = db::data_dirs(&self.app, kind);
            let conf = if kind == "postgresql" { dirs.iter().map(|d| d.join("postgresql.conf")).next_back() } else { self.app.active(kind).map(|p| self.app.paths.etc().join("mysql").join(format!("{}.ini", p.name))) };
            if let Some(f) = conf.filter(|f| sql && f.is_file()) && menu_item(ui, ico::DOC, t("Yapılandırma dosyası", "Configuration file"), None, true) { win::shell_open(f); }
            if menu_item(ui, ico::FOLDER, t("Veri klasörü", "Data folder"), None, !dirs.is_empty()) { win::shell_open(match &dirs[..] { [d] => d.clone(), _ => self.app.paths.data() }); }
            if sql && menu_item(ui, ico::FOLDER, t("Yedek klasörü", "Backup folder"), None, true) { win::shell_open(self.app.paths.backup()); }
            if menu_item(ui, ico::GEAR, t("Port ayarları", "Port settings"), None, true) { self.open_page(Page::Settings); }
        });
    }

    fn mongo(&mut self, ui: &mut egui::Ui, up: bool) {
        ui.add_space(8.0);
        if !up {
            banner(ui, AMBER, |ui| row(ui, |ui| { ui.label(format!("MongoDB {}", t("kapalı.", "is off."))); }, |ui| if ui.add_enabled(self.busy.is_none(), primary(t("Başlat", "Start"))).clicked() { self.service("mongodb".into(), true); }));
        }
        let (dirs, port) = (db::data_dirs(&self.app, "mongodb"), self.app.config.ports.mongodb);
        kit::fact_text(ui, ico::NETWORK, "Host", &format!("127.0.0.1:{port}"));
        kit::fact_text(ui, ico::FOLDER, t("Veri klasörü", "Data folder"), &dirs.first().map_or("–".into(), |d| d.display().to_string()));
        ui.add_space(10.0);
        dim(ui, t("MongoDB paketinde komut satırı istemcisi yok, bu yüzden veritabanları burada listelenemiyor. Bakmak için Paketler'deki MongoDB Compass ya da DbGate'i kullanın.",
            "The MongoDB package has no command line client, so its databases cannot be listed here. Use MongoDB Compass or DbGate from Packages to look at them."));
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| self.tool_button(ui, "mongodb", "", true, up));
    }

    // ---- Side panel -----------------------------------------------------------------------

    fn db_side(&mut self, ui: &mut egui::Ui, kind: &'static str, up: bool, sel: Option<Db>) {
        let sql = kind != "mongodb";
        let name = sel.as_ref().map_or(title_of(kind).to_string(), |d| d.name.clone());
        ui.horizontal(|ui| {
            let (b, _) = ui.allocate_exact_size(vec2(42.0, 42.0), Sense::hover());
            ui.painter().rect_filled(b, 9.0, EMBER.gamma_multiply(0.18));
            if sel.is_some() { paint_icon(ui.painter(), b.center(), ico::DB, 24.0, kit::readable(ui, EMBER)); } else { logo(ui, b.center(), 26.0, kind); }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if let (Some(d), Some(&tool)) = (sel.as_ref().filter(|_| up), self.db_tools(kind).first()) && icon_button(ui, ico::OPEN, "", false, vec2(0.0, 0.0)).on_hover_text(open_text(tool)).clicked() { self.open_tool(kind, tool, &d.name); }
                ui.with_layout(Layout::top_down(Align::Min), |ui| {
                    ui.spacing_mut().item_spacing.y = 1.0;
                    ui.add(egui::Label::new(bold(&name).size(17.0)).truncate());
                    ui.add(egui::Label::new(RichText::new(format!("{} · 127.0.0.1:{}", title_of(kind), login(kind, &self.app).1)).size(13.0).color(tones(ui).dim)).truncate());
                });
            });
        });
        kit::hairline(ui);
        row(ui, |ui| {
            let (text, color) = sel.as_ref().map_or(if up { (t("Çevrimiçi", "Online"), GREEN) } else { (t("Durduruldu", "Stopped"), Color32::GRAY) }, |d| state_of(up, d));
            kit::state(ui, text, color);
        }, |ui| if let Some(c) = sel.as_ref().and_then(|d| d.changed) { ui.label(RichText::new(format!("{} {}", t("Son değişiklik:", "Last change:"), ago(c))).size(12.5).color(tones(ui).dim)); });
        kit::hairline(ui);
        if let Some(d) = sel.as_ref().filter(|_| up && sql) { self.read_recent(kind, &d.name); }
        let recent = self.database.recent.as_ref().filter(|r| up && r.kind == kind && sel.as_ref().is_some_and(|d| d.name == r.db)).and_then(|r| r.list.clone());
        // PostgreSQL keeps no list of statements, so it has no such tab.
        let ask = up && matches!(kind, "mysql" | "mariadb") && sel.is_some() && (recent.is_some() || self.database.recent.is_none());
        let mut names = vec![(None, t("Genel", "General").to_string()), (None, t("Sorgular", "Queries").to_string()), (None, t("Kayıtlar (Loglar)", "Logs").to_string())];
        if !ask { names.remove(1); if self.database.tab == 1 { self.database.tab = 0; } }
        let mut at = if ask { self.database.tab } else { self.database.tab.min(1).max(self.database.tab / 2) };
        kit::tabs(ui, &names, &mut at);
        self.database.tab = if ask || at == 0 { at } else { 2 };
        match self.database.tab {
            1 => self.queries(ui, recent.unwrap_or_default()),
            2 => self.server_log(ui, kind),
            _ => {
                ui.spacing_mut().item_spacing.y = 6.0;
                self.connection(ui, kind, sel.as_ref());
                if let Some(d) = &sel {
                    kit::hairline(ui);
                    self.charset(ui, kind, up, d);
                    kit::hairline(ui);
                    self.linked(ui, kind, d);
                }
                if let Some(l) = recent.filter(|l| !l.is_empty()) {
                    kit::hairline(ui);
                    part(ui, ico::CLOCK, t("Son sorgular", "Recent queries"), |ui| if ui.link(RichText::new(format!("{} →", t("Tümünü gör", "See all"))).size(12.5).color(ui.visuals().hyperlink_color)).clicked() { self.database.tab = 1; });
                    ui.spacing_mut().item_spacing.y = 2.0;
                    for s in l.iter().take(3) { self.query_line(ui, s, false); }
                    ui.spacing_mut().item_spacing.y = 6.0;
                }
                if let Some(d) = sel.filter(|_| sql) {
                    kit::hairline(ui);
                    part(ui, ico::BOLT, t("Hızlı işlemler", "Quick actions"), |_| ());
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = vec2(7.0, 6.0);
                        self.tool_button(ui, kind, &d.name, true, up);
                        let on = up && self.busy.is_none();
                        if act(ui, on, ico::DB, t("Yedekle", "Back up"), false) { self.back_up(kind, vec![d.name.clone()]); }
                        if act(ui, on, ico::HISTORY, t("Geri Yükle", "Restore"), false) { self.put_window(false, &d.name); }
                    });
                }
            }
        }
    }

    fn connection(&mut self, ui: &mut egui::Ui, kind: &'static str, d: Option<&Db>) {
        part(ui, ico::KEY, t("Bağlantı bilgileri", "Connection details"), |_| ());
        let pw = self.app.config.db_password.clone();
        let (user, _) = login(kind, &self.app);
        let show = self.database.reveal;
        let dots = "•".repeat(10);
        let name = d.map_or("", |d| &d.name);
        let url = address(&self.app, kind, name, &encode(&pw));
        let shown = if show || pw.is_empty() { url.clone() } else { address(&self.app, kind, name, "••••") };
        // Label, what is shown, what is copied.
        let mut rows = vec![];
        if !user.is_empty() {
            rows.push((t("Kullanıcı adı", "User name"), user.to_string(), user.to_string()));
            rows.push((t("Parola", "Password"), if pw.is_empty() { t("yok (parolasız)", "none").into() } else if show { pw.clone() } else { dots }, pw.clone()));
        }
        if d.is_some() { rows.push((t("Veritabanı", "Database"), name.into(), name.into())); }
        rows.push((t("Bağlantı URL'si", "Connection URL"), shown, url));
        let (box_, _) = ui.allocate_exact_size(vec2(ui.available_width(), 31.0 * rows.len() as f32), Sense::hover());
        let (line, soft) = (Stroke::new(1.0, tones(ui).line), tones(ui).dim);
        ui.painter().rect(box_, 7.0, ui.visuals().widgets.inactive.bg_fill.gamma_multiply(0.5), line, StrokeKind::Inside);
        let x = box_.left() + 122.0;
        ui.painter().vline(x, box_.y_range(), line);
        for (i, (label, text, copy)) in rows.into_iter().enumerate() {
            let r = Rect::from_min_size(box_.min + vec2(0.0, 31.0 * i as f32), vec2(box_.width(), 31.0));
            if i > 0 { ui.painter().hline(r.x_range(), r.top(), line); }
            ui.painter().text(pos2(r.left() + 12.0, r.center().y), Align2::LEFT_CENTER, label, FontId::proportional(13.0), soft);
            let secret = label == t("Parola", "Password") && !copy.is_empty();
            let right = r.right() - 6.0 - if copy.is_empty() { 0.0 } else { 26.0 } - if secret { 28.0 } else { 0.0 };
            let ink = if copy.is_empty() { soft } else { ui.visuals().text_color() };
            let mut v = ui.new_child(egui::UiBuilder::new().id_salt(("dbfact", i)).max_rect(Rect::from_min_max(pos2(x + 11.0, r.top()), pos2(right, r.bottom()))).layout(Layout::left_to_right(Align::Center)));
            v.add(egui::Label::new(RichText::new(&text).size(13.0).color(ink)).truncate());
            if !copy.is_empty() && mini(ui, pos2(r.right() - 5.0, r.center().y), ("dbcopy", i), ico::COPY, &format!("{}: {}", t("Kopyala", "Copy"), label)) { ui.ctx().copy_text(copy); self.toast(format!("{label} {}", t("kopyalandı", "copied"))); }
            if secret && mini(ui, pos2(r.right() - 33.0, r.center().y), ("dbeye", i), if show { ico::EYE_OFF } else { ico::EYE }, if show { t("Parolayı gizle", "Hide password") } else { t("Parolayı göster", "Show password") }) { self.database.reveal = !show; }
        }
    }

    fn charset(&mut self, ui: &mut egui::Ui, kind: &'static str, up: bool, d: &Db) {
        let list = self.database.info.servers.get(kind).map(|s| s.collations.clone()).unwrap_or_default();
        let (a, b) = (t("Sıralama (Collation)", "Collation"), t("Kodlama (Encoding)", "Encoding"));
        if list.is_empty() {
            kit::fact_text(ui, ico::CODE, a, &d.collation);
            kit::fact_text(ui, ico::GLOBE, b, &d.charset);
            return;
        }
        let tip = t("Yeni tablolar için geçerli olur, var olan tablolar değişmez.", "Applies to new tables; existing tables stay as they are.");
        let (mut collation, mut charset) = (d.collation.clone(), d.charset.clone());
        let on = up && self.busy.is_none();
        ui.spacing_mut().item_spacing.y = 5.0;
        kit::fact(ui, ico::CODE, a, |ui| ui.add_enabled_ui(on, |ui| egui::ComboBox::from_id_salt("dbcollation").width(ui.available_width()).height(320.0).truncate().selected_text(&d.collation).show_ui(ui, |ui| {
            for (c, _) in list.iter().filter(|c| c.1 == d.charset) { ui.selectable_value(&mut collation, c.clone(), c); }
        }).response.on_hover_text(tip)));
        kit::fact(ui, ico::GLOBE, b, |ui| ui.add_enabled_ui(on, |ui| egui::ComboBox::from_id_salt("dbcharset").width(ui.available_width()).height(320.0).truncate().selected_text(&d.charset).show_ui(ui, |ui| {
            for c in list.iter().map(|c| &c.1).collect::<BTreeSet<_>>() { ui.selectable_value(&mut charset, c.clone(), c); }
        }).response.on_hover_text(tip)));
        ui.spacing_mut().item_spacing.y = 6.0;
        if collation != d.collation || charset != d.charset {
            let (name, collation) = (d.name.clone(), (charset == d.charset).then_some(collation));
            self.job(Some(t("Değiştiriliyor…", "Changing…")), Some(t("Değişti, yeni tablolar için geçerli", "Changed; applies to new tables")), move |a, _| db::set_collation(&a, server(&a, kind)?, &name, &charset, collation.as_deref()));
        }
    }

    fn linked(&mut self, ui: &mut egui::Ui, kind: &'static str, d: &Db) {
        let port = login(kind, &self.app).1;
        let pg = kind == "postgresql";
        let all: Vec<Link> = self.database.info.links.iter().filter(|l| l.pg == pg && l.db.eq_ignore_ascii_case(&d.name)).cloned().collect();
        let first = all.iter().find(|l| l.port == port).or(all.first()).and_then(|l| Some((l.clone(), self.app.sites.iter().find(|s| s.name == l.site)?.clone())));
        let Some((l, s)) = first else {
            kit::fact(ui, ico::LINK, t("Bağlı site", "Linked site"), |ui| dim(ui, t("yok", "none"))).on_hover_text(t("Hiçbir projenin .env dosyası bu veritabanını göstermiyor.", "No project's .env names this database."));
            return;
        };
        let more = if all.len() > 1 { format!("+{}", all.len() - 1) } else { String::new() };
        let names = all.iter().map(|l| l.site.as_str()).collect::<Vec<_>>().join(", ");
        let off = (l.port != port).then(|| format!("{} {}, {} {port}", t("Projenin .env dosyasındaki port", "The port in the project's .env is"), l.port, t("sunucununki", "the server's is")));
        ui.spacing_mut().item_spacing.y = 5.0;
        if kit::fact(ui, ico::LINK, t("Bağlı site", "Linked site"), |ui| go(ui, &s.host, &more, off.as_deref(), &names)) { let u = s.url(&self.app.config); if self.status.pids.contains_key(&self.app.config.web_server) { win::shell_open(u); } else if self.busy.is_none() { self.open_after = Some(u); self.start_all(); } }
        let lara = laravel::is_laravel(&s);
        if kit::fact(ui, ico::LAYERS, t("Bağlı proje", "Linked project"), |ui| go(ui, &s.name, &format!("({})", s.framework), None, if lara { t("Laravel sayfasında aç", "Open on the Laravel page") } else { t("Klasörü aç", "Open folder") })) {
            if lara { self.lara.select(&s.name); self.open_page(Page::Laravel); } else { win::shell_open(&s.dir); }
        }
        ui.spacing_mut().item_spacing.y = 6.0;
    }

    fn query_line(&mut self, ui: &mut egui::Ui, s: &Statement, full: bool) {
        let h = if full { 44.0 } else { 27.0 };
        let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::click());
        let text = plain(&s.text);
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &text));
        if resp.hovered() || resp.has_focus() { ui.painter().rect_filled(r, 6.0, ui.visuals().widgets.inactive.bg_fill.gamma_multiply(0.7)); }
        let y = r.top() + 13.5;
        let (glyph, color) = if s.errors == 0 { (ico::CHECK, GREEN) } else { (ico::WARN, AMBER) };
        ui.painter().circle_filled(pos2(r.left() + 13.0, y), 9.0, color.gamma_multiply(0.18));
        paint_icon(ui.painter(), pos2(r.left() + 13.0, y), glyph, 10.0, kit::readable(ui, color));
        let when = ui.painter().text(pos2(r.right() - 4.0, y), Align2::RIGHT_CENTER, ago(s.seen), FontId::proportional(12.0), tones(ui).dim);
        let w = when.left() - 8.0 - r.left() - 29.0;
        let mut job = egui::text::LayoutJob::simple_singleline(text.clone(), FontId::proportional(13.0), ui.visuals().text_color());
        job.wrap = egui::text::TextWrapping::truncate_at_width(w);
        let g = ui.painter().layout_job(job);
        ui.painter().galley(pos2(r.left() + 29.0, y - g.size().y / 2.0), g, ui.visuals().text_color());
        let ms = format!("{:.1}", s.avg_ms);
        let mut note = format!("{} {} · {} {} ms", s.count, t("kez", "times"), t("ortalama", "average"), if sunucuk::i18n::is_turkish() { ms.replace('.', ",") } else { ms });
        if s.errors > 0 { note += &format!(" · {} {}", s.errors, t("hata", "errors")); }
        if full { ui.painter().text(pos2(r.left() + 29.0, y + 18.0), Align2::LEFT_CENTER, &note, FontId::proportional(12.0), tones(ui).dim); }
        let resp = resp.on_hover_ui(|ui| { ui.set_max_width(460.0); ui.monospace(&text); if !full { dim(ui, &note); } dim(ui, t("Kopyalamak için tıklayın", "Click to copy")); });
        if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() { ui.ctx().copy_text(text); self.toast(t("Sorgu kopyalandı", "Query copied")); }
    }

    fn queries(&mut self, ui: &mut egui::Ui, list: Vec<Statement>) {
        dim(ui, if list.is_empty() { t("Sunucu açıldığından beri bu veritabanında sorgu çalışmadı.", "No query has run in this database since the server started.") }
            else { t("Sunucu açıldığından beri çalışanlar. Değerlerin yerine ? yazılır.", "What ran since the server started. Values are shown as ?.") });
        ui.spacing_mut().item_spacing.y = 3.0;
        for s in &list { self.query_line(ui, s, true); }
    }

    fn server_log(&mut self, ui: &mut egui::Ui, kind: &'static str) {
        self.read_log(kind);
        let Some((_, _, file, text)) = self.database.log.as_ref().filter(|l| l.0 == kind) else { ui.spinner(); return };
        let Some(f) = file.clone() else { dim(ui, t("Bu sunucunun henüz kaydı yok.", "This server has no log yet.")); return };
        let mut all = false;
        row(ui, |ui| { ui.add(egui::Label::new(bold(f.file_name().unwrap_or_default().to_string_lossy())).truncate()); }, |ui| {
            if icon_button(ui, ico::OPEN, t("Dosyayı aç", "Open file"), false, vec2(0.0, 0.0)).clicked() { win::shell_open(&f); }
            all = icon_button(ui, ico::DOC, "", false, vec2(0.0, 0.0)).on_hover_text(t("Kayıtlar sayfası", "Logs page")).clicked();
        });
        let h = (ui.clip_rect().bottom() - ui.cursor().top() - 14.0).max(220.0);
        egui::Frame::new().fill(ui.visuals().extreme_bg_color).stroke(Stroke::new(1.0, tones(ui).line)).corner_radius(8).inner_margin(10).show(ui, |ui| {
            ScrollArea::both().id_salt("dblog").max_height(h - 24.0).auto_shrink(false).stick_to_bottom(true).show(ui, |ui| ui.add(egui::Label::new(RichText::new(text).monospace().size(12.0)).extend().selectable(true)));
        });
        if all { self.form.log_file = Some(f); self.open_page(Page::Logs); }
    }

    // ---- Windows --------------------------------------------------------------------------

    pub fn database_windows(&mut self, ctx: &egui::Context) {
        let Some(mut w) = self.database.window.take() else { return };
        // The page may have been left while a window was open.
        let Some(kind) = self.database.shown.filter(|_| self.page == Page::Database) else { return };
        let close = match &mut w {
            Window::Create { collation } => self.create_window(ctx, kind, collation),
            Window::Drop { db, typed, backup } => self.drop_window(ctx, kind, db, typed, backup),
            Window::Put(p) => self.fill_window(ctx, kind, p),
            Window::Password { show, missed } => self.password_window(ctx, show, missed),
        };
        if !close { self.database.window = Some(w); }
    }

    fn names(&self, kind: &str) -> Vec<String> {
        let mut v: Vec<String> = self.database.info.servers.get(kind).and_then(|s| s.dbs.as_ref().ok()).map(|l| l.iter().map(|d| d.name.clone()).collect()).unwrap_or_default();
        v.sort_by_key(|n| n.to_lowercase());
        v
    }

    fn create_window(&mut self, ctx: &egui::Context, kind: &'static str, collation: &mut String) -> bool {
        let names = self.names(kind);
        let list: Vec<String> = self.database.info.servers.get(kind).map(|s| s.collations.iter().filter(|c| c.1 == "utf8mb4").map(|c| c.0.clone()).collect()).unwrap_or_default();
        let ((go, no), shut) = window(ctx, "dbnew", &format!("{} {}", title_of(kind), t("veritabanı oluştur", "- create database")), 420.0, |ui| {
            ui.label(t("Ad", "Name"));
            let e = ui.add(field(&mut self.form.db_name).hint_text(t("yeni_veritabani", "new_database")).desired_width(f32::INFINITY));
            if self.form.db_name.is_empty() { e.request_focus(); }
            let ok = self.name_note(ui, &names);
            if !list.is_empty() {
                ui.add_space(4.0);
                ui.label(t("Sıralama", "Collation"));
                let auto = t("Sunucunun varsayılanı (utf8mb4)", "Server default (utf8mb4)");
                egui::ComboBox::from_id_salt("dbnewcoll").width(384.0).height(260.0).selected_text(if collation.is_empty() { auto } else { collation.as_str() }).show_ui(ui, |ui| {
                    ui.selectable_value(collation, String::new(), auto);
                    for c in &list { ui.selectable_value(collation, c.clone(), c); }
                });
            }
            ui.add_space(8.0);
            let enter = ok && e.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            ui.horizontal(|ui| (ui.add_enabled(ok && self.busy.is_none(), primary(t("Oluştur", "Create")).min_size(vec2(110.0, 34.0))).clicked() || enter, cancel(ui))).inner
        });
        if go {
            let (n, c) = (std::mem::take(&mut self.form.db_name), Some(collation.clone()).filter(|c| !c.is_empty()));
            self.database.selected.insert(kind, n.clone());
            self.job(Some(t("Oluşturuluyor…", "Creating…")), Some(t("Veritabanı oluşturuldu", "Database created")), move |a, _| db::create_on(&a, server(&a, kind)?, &n, c.as_deref()));
        }
        go || no || shut
    }

    /// Says what is wrong with a new name. True when it can be used.
    fn name_note(&self, ui: &mut egui::Ui, names: &[String]) -> bool {
        let n = &self.form.db_name;
        let taken = names.iter().any(|d| d.eq_ignore_ascii_case(n));
        let ok = db::valid_name(n);
        let c = if taken || (!ok && !n.is_empty()) { kit::readable(ui, AMBER) } else { tones(ui).dim };
        ui.label(RichText::new(if taken { t("Bu adda bir veritabanı var.", "A database with this name exists.") } else { t("Harf, rakam, - ve _ kullanabilirsiniz.", "Letters, digits, - and _ are allowed.") }).size(12.5).color(c));
        ok && !taken
    }

    fn drop_window(&mut self, ctx: &egui::Context, kind: &'static str, d: &Db, typed: &mut String, backup: &mut bool) -> bool {
        let ((go, no), shut) = window(ctx, "dbdrop", t("Veritabanı silinsin mi?", "Drop this database?"), 440.0, |ui| {
            ui.add(egui::Label::new(bold(format!("{} · {} · {}", d.name, title_of(kind), kit::size_text(d.size)))).wrap());
            ui.label(t("İçindeki bütün tablolar ve veriler silinir. Bu işlem geri alınamaz.", "All its tables and data are deleted. This cannot be undone."));
            ui.checkbox(backup, t("Silmeden önce yedeğini al", "Back it up first"));
            ui.add_space(4.0);
            ui.label(t("Onaylamak için veritabanının adını yazın:", "Type the name of the database to confirm:"));
            let e = ui.add(field(typed).hint_text(&d.name).desired_width(f32::INFINITY));
            if typed.is_empty() { e.request_focus(); }
            ui.add_space(8.0);
            ui.horizontal(|ui| (ui.add_enabled(*typed == d.name && self.busy.is_none(), red(t("Sil", "Drop"))).clicked(), cancel(ui))).inner
        });
        if go {
            let (n, backup) = (d.name.clone(), *backup);
            self.job(Some(t("Siliniyor…", "Dropping…")), Some(t("Veritabanı silindi", "Database dropped")), move |a, log| {
                let p = server(&a, kind)?;
                if backup { log(db::backup_on(&a, p, std::slice::from_ref(&n))?.display().to_string()); }
                db::drop_on(&a, p, &n)
            });
        }
        go || no || shut
    }

    fn fill_window(&mut self, ctx: &egui::Context, kind: &'static str, p: &mut Put) -> bool {
        let names = self.names(kind);
        if !p.new && !names.contains(&p.into) { p.into = names.first().cloned().unwrap_or_default(); p.new |= names.is_empty(); }
        if p.ask { return self.overwrite_window(ctx, kind, p); }
        let pg = kind == "postgresql";
        let find = p.find.to_lowercase();
        // MySQL and MariaDB read each other's dumps.
        let files: Vec<(String, PathBuf, i64, u64)> = self.database.info.backups.iter().filter(|b| (b.kind == "postgresql") == pg)
            .flat_map(|b| b.files.iter().map(|f| (f.0.clone(), f.1.clone(), b.when, f.2))).filter(|f| f.0.to_lowercase().contains(&find)).take(300).collect();
        let title = if p.import { t("Dump içe aktar", "Import a dump") } else { t("Yedekten geri yükle", "Restore a backup") };
        let mut browse = false;
        let ((go, no), shut) = window(ctx, "dbfill", title, 540.0, |ui| {
            if p.import {
                row(ui, |ui| { Mark::Icon(ico::DOC, EMBER).show(ui, 16.0); ui.add(egui::Label::new(p.file.as_ref().map_or(String::new(), |f| f.1.display().to_string())).truncate()); }, |ui| browse = ui.button(t("Değiştir…", "Change…")).clicked());
            } else {
                row(ui, |ui| { kit::search(ui, &mut p.find, t("Yedeklerde ara…", "Search backups…"), 250.0); }, |ui| if icon_button(ui, ico::FOLDER, t("Dosyadan seç…", "Choose a file…"), false, vec2(0.0, 32.0)).clicked() { browse = true; });
                // Always the same height: a window that shrinks under the mouse is closed by the next click.
                egui::Frame::new().stroke(Stroke::new(1.0, tones(ui).line)).corner_radius(8).inner_margin(6).show(ui, |ui| ScrollArea::vertical().id_salt("dbbackups").max_height(190.0).auto_shrink([false, false]).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    if let Some(f) = p.file.as_ref().filter(|f| !self.database.info.backups.iter().any(|b| b.files.iter().any(|x| x.1 == f.1))) { backup_line(ui, &f.1.display().to_string(), "", true); }
                    for f in &files {
                        let on = p.file.as_ref().is_some_and(|x| x.1 == f.1);
                        if backup_line(ui, &f.0, &format!("{}   ·   {}", local_time(f.2), kit::size_text(f.3)), on) { p.file = Some((f.0.clone(), f.1.clone())); if p.new { self.form.db_name = suggest(&f.0, &names); } }
                    }
                    if files.is_empty() && p.file.is_none() { dim(ui, if self.database.read.is_none() { t("Yedekler okunuyor…", "Reading the backups…") } else { t("Bu sunucu için yedek bulunamadı.", "No backup was found for this server.") }); }
                }));
            }
            ui.add_space(4.0);
            ui.label(bold(t("Nereye?", "Where to?")));
            ui.horizontal(|ui| {
                if ui.radio(p.new, t("Yeni veritabanı", "A new database")).clicked() { p.new = true; if self.form.db_name.is_empty() && let Some(f) = &p.file { self.form.db_name = suggest(&f.0, &names); } }
                if ui.add_enabled(!names.is_empty(), egui::RadioButton::new(!p.new, t("Var olan veritabanı", "An existing one"))).clicked() { p.new = false; }
            });
            let ok = if p.new {
                ui.add(field(&mut self.form.db_name).hint_text(t("yeni_veritabani", "new_database")).desired_width(f32::INFINITY));
                self.name_note(ui, &names)
            } else {
                egui::ComboBox::from_id_salt("dbinto").width(300.0).selected_text(&p.into).show_ui(ui, |ui| for n in &names { ui.selectable_value(&mut p.into, n.clone(), n); });
                ui.checkbox(&mut p.empty, t("Önce içini boşalt", "Empty it first"));
                ui.label(RichText::new(if p.empty { t("Veritabanı dosyadaki hâline döner, sonradan eklenen tablolar kalmaz.", "The database goes back to what is in the file; tables added later are removed.") }
                    else { t("Dosyadakiler var olanların üzerine eklenir; aynı adlı tablolar değişebilir.", "The file is added to what is already there; tables with the same name may change.") }).size(12.5).color(tones(ui).dim));
                !p.into.is_empty()
            };
            ui.add_space(8.0);
            ui.horizontal(|ui| (ui.add_enabled(ok && p.file.is_some() && self.busy.is_none(), primary(if p.import { t("İçe aktar", "Import") } else { t("Geri yükle", "Restore") }).min_size(vec2(110.0, 34.0))).clicked(), cancel(ui))).inner
        });
        if browse && let Some(f) = pick() { p.file = Some(named(f)); if p.new { self.form.db_name = suggest(p.file.as_ref().map_or("", |f| &f.0), &names); } }
        if go && !p.new { p.ask = true; return false; }
        if go { let n = std::mem::take(&mut self.form.db_name); self.fill(kind, n, p); }
        go || no || shut
    }

    fn overwrite_window(&mut self, ctx: &egui::Context, kind: &'static str, p: &mut Put) -> bool {
        let ((go, no), shut) = window(ctx, "dbover", t("Üzerine yazılsın mı?", "Overwrite it?"), 460.0, |ui| {
            ui.add(egui::Label::new(bold(format!("{} · {}", p.into, title_of(kind)))).wrap());
            ui.label(if p.empty { t("İçindeki bütün veriler silinir ve yerine seçtiğiniz dosyadakiler gelir.", "All its data is deleted and replaced with the contents of the chosen file.") }
                else { t("Seçtiğiniz dosya bu veritabanında çalıştırılır; aynı adlı tablolar değişebilir.", "The chosen file runs in this database; tables with the same name may change.") });
            if let Some(f) = &p.file { ui.add(egui::Label::new(RichText::new(f.1.display().to_string()).size(12.5).color(tones(ui).dim)).wrap()); }
            dim(ui, t("Önce şu anki hâli backup klasörüne yedeklenir. Dosya hata verirse veritabanı eski hâline döner.", "It is backed up to the backup folder first. If the file fails, the database goes back to how it was."));
            ui.add_space(8.0);
            ui.horizontal(|ui| (ui.add_enabled(self.busy.is_none(), red(t("Evet, üzerine yaz", "Yes, overwrite"))).clicked(), ui.add(egui::Button::new(t("Geri", "Back")).min_size(vec2(90.0, 34.0))).clicked())).inner
        });
        if go { self.fill(kind, p.into.clone(), p); }
        if no { p.ask = false; }
        go || shut
    }

    fn fill(&mut self, kind: &'static str, into: String, p: &Put) {
        let Some((_, file)) = p.file.clone() else { return };
        let empty = p.empty;
        self.database.selected.insert(kind, into.clone());
        let (busy, done) = if p.import { (t("İçe aktarılıyor…", "Importing…"), t("İçe aktarıldı", "Imported")) } else { (t("Geri yükleniyor…", "Restoring…"), t("Geri yüklendi", "Restored")) };
        self.job(Some(busy), Some(done), move |a, log| {
            if let Some(old) = db::restore(&a, server(&a, kind)?, &into, &file, empty)? { log(format!("{} {}", t("Önceki hâlinin yedeği:", "Backup of its previous state:"), old.display())); }
            Ok(())
        });
    }

    fn password_window(&mut self, ctx: &egui::Context, show: &mut bool, missed: &[&'static str]) -> bool {
        let ((go, no), shut) = window(ctx, "dbpass", t("Veritabanı parolası", "Database password"), 440.0, |ui| {
            dim(ui, t("Çalışan bütün SQL sunucularında root / postgres kullanıcısının parolası değişir. Yerel geliştirme içindir, sunucuk.toml içinde düz metin saklanır.",
                "Changes the password of root / postgres on every running SQL server. For local development; stored as plain text in sunucuk.toml."));
            ui.horizontal(|ui| {
                let e = ui.add(field(&mut self.form.db_password).password(!*show).hint_text(t("boş = parolasız", "empty = no password")).desired_width(330.0));
                if self.form.db_password.is_empty() { e.request_focus(); }
                if icon_button(ui, if *show { ico::EYE_OFF } else { ico::EYE }, "", false, vec2(0.0, 32.0)).on_hover_text(t("Göster / gizle", "Show / hide")).clicked() { *show = !*show; }
            });
            for k in missed { ui.add(egui::Label::new(RichText::new(format!("{} {}", title_of(k), t("kapalı: parolası eski kalır ve Sunucuk ona bağlanamaz. Önce onu başlatın.", "is off: it keeps its old password and Sunucuk cannot connect to it. Start it first."))).color(kit::readable(ui, AMBER))).wrap()); }
            ui.add_space(8.0);
            ui.horizontal(|ui| (ui.add_enabled(self.busy.is_none(), primary(t("Değiştir", "Change")).min_size(vec2(110.0, 34.0))).clicked(), cancel(ui))).inner
        });
        if go {
            let (p, tx) = (std::mem::take(&mut self.form.db_password), self.tx.clone());
            self.job(Some(t("Değiştiriliyor…", "Changing…")), Some(t("Parola değişti", "Password changed")), move |mut a, _| {
                db::set_password_all(&mut a, &p)?;
                let _ = tx.send(Msg::Password(p));
                Ok(())
            });
        } else if no || shut { self.form.db_password.clear(); }
        go || no || shut
    }
}

fn server<'a>(a: &'a App, kind: &str) -> anyhow::Result<&'a Package> {
    a.active(kind).filter(|_| a.pid(kind).is_some()).ok_or_else(|| anyhow::anyhow!("{}: {}", packages::kind(kind).map_or(kind, |k| k.title), t("sunucu kapalı", "the server is off")))
}

fn state_of(up: bool, d: &Db) -> (&'static str, Color32) {
    if !up { (t("Durduruldu", "Stopped"), Color32::GRAY) } else if d.open { (t("Çevrimiçi", "Online"), GREEN) } else { (t("Bağlantıya kapalı", "Closed"), AMBER) }
}

fn cancel(ui: &mut egui::Ui) -> bool { ui.add(egui::Button::new(t("Vazgeç", "Cancel")).min_size(vec2(90.0, 34.0))).clicked() }

fn pick() -> Option<PathBuf> { rfd::FileDialog::new().add_filter("SQL", &["sql", "gz"]).pick_file() }

/// A dump with the name of the database it seems to hold.
fn named(f: PathBuf) -> (String, PathBuf) {
    let n = f.file_name().unwrap_or_default().to_string_lossy().into_owned();
    (n.trim_end_matches(".gz").trim_end_matches(".sql").into(), f)
}

/// A free name close to the one a dump had.
fn suggest(from: &str, names: &[String]) -> String {
    let base: String = from.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' { c.to_ascii_lowercase() } else { '_' }).take(55).collect();
    let base = base.trim_matches(['_', '-']).to_string();
    let base = if base.is_empty() { t("veritabani", "database").to_string() } else { base };
    let free = |n: &String| !names.iter().any(|d| d.eq_ignore_ascii_case(n));
    std::iter::once(base.clone()).chain((2..).map(|i| format!("{base}_{i}"))).find(free).unwrap_or(base)
}

fn backup_line(ui: &mut egui::Ui, name: &str, note: &str, on: bool) -> bool {
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, name));
    if on { ui.painter().rect(r, 6.0, EMBER.gamma_multiply(0.16), Stroke::new(1.0, EMBER.gamma_multiply(0.9)), StrokeKind::Inside); }
    else if resp.hovered() || resp.has_focus() { ui.painter().rect_filled(r, 6.0, ui.visuals().widgets.inactive.bg_fill); }
    let side = ui.painter().text(pos2(r.right() - 10.0, r.center().y), Align2::RIGHT_CENTER, note, FontId::proportional(12.5), tones(ui).dim);
    ui.painter().with_clip_rect(Rect::from_min_max(r.min, pos2(side.left() - 8.0, r.bottom())).intersect(ui.clip_rect())).text(pos2(r.left() + 10.0, r.center().y), Align2::LEFT_CENTER, name, FontId::proportional(13.5), ui.visuals().text_color());
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suggested_names_are_valid_and_free() {
        let have = ["shop".to_string(), "shop_2".into()];
        assert_eq!(suggest("Shop", &have), "shop_3");
        for n in ["it's", "çiçek dükkanı", "''", "a.b", "-x"] { assert!(db::valid_name(&suggest(n, &have)), "{n}"); }
        assert_eq!(encode("a b/ş"), "a%20b%2F%C5%9F");
    }
}
