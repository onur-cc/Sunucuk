//! Page for encrypted backups in folders and clouds, its windows, and the scheduled runs.
use super::{Msg, TITLE, Ui, database::{ago, local_time}, git::{field, hint, pick as cards, step}, kit::{self, GAP, Mark, Stat, readable, size_text}, pages::row, settings::pick, sites, theme::*};
use eframe::egui::{self, Align, Button, Color32, Label, Layout, RichText, ScrollArea, vec2};
use std::{path::PathBuf, sync::{Arc, atomic::Ordering::Relaxed}, time::{Duration, Instant}};
use sunucuk::{app::App, backup::{self as core, Item, Live, Memory, Run, Saved, Secrets, Settings, Source, Target}, cloud::{self, Login, Meter, Place, SERVICES}, db, drive, i18n::t, import, seal};

/// What the page shows, read in the background.
#[derive(Default)]
struct Info { s: Settings, password: bool, /// Why the settings or the password cannot be read.
    wrong: Option<String>, m: Memory, items: Vec<Item> }

struct Job { live: Arc<Live>, restore: bool }

#[derive(Default)]
pub struct State {
    info: Info,
    read: Option<Instant>,
    /// Goes up with every change here, so that an answer from before it is dropped.
    turn: u32,
    tab: usize,
    find: String,
    /// Place whose backups are listed.
    place: Option<String>,
    there: Option<(String, Option<Result<Vec<Saved>, String>>)>,
    job: Option<Job>,
    looked: Option<Instant>,
    /// What went wrong in the last scheduled run.
    pub trouble: Option<String>,
    win: Option<Win>,
}

enum Win { Place(PlaceForm), Password(PasswordForm), Restore(Box<RestoreForm>), Forget(Target, /// Also give the permission back to Google.
    bool), Run(Run) }

#[derive(Clone, Copy, PartialEq)]
enum Kind { Folder, S3, Drive }

struct PlaceForm { id: Option<String>, name: String, kind: Kind, path: String, found: Vec<(&'static str, PathBuf)>, service: usize, part: String, address: String, region: String, bucket: String, prefix: String, key: String, secret: String, account: String, /// Fresh from Google, not saved yet.
    google: Option<Login>, /// While the browser is asked.
    asking: Option<Arc<Meter>>, busy: bool, problem: Option<String> }

// A window that is closed no longer waits for the browser.
impl Drop for PlaceForm { fn drop(&mut self) { if let Some(m) = &self.asking { m.stop.store(true, Relaxed); } } }

struct PasswordForm { now: String, show: bool, new: Option<String>, own: bool, kept: bool, problem: Option<String> }

struct RestoreForm { from: Source, title: String, note: String, site: bool, name: String, npm: bool, node: bool, ask: bool, password: String, problem: Option<String>, done: Option<String> }

fn read(app: &App) -> Info {
    let p = &app.paths;
    let (s, x) = (Settings::load(p), Secrets::load(p));
    let wrong = s.as_ref().err().or(x.as_ref().err()).map(|e| format!("{e:#}"));
    Info { s: s.unwrap_or_default(), password: x.is_ok_and(|x| !x.password.is_empty()), wrong, m: Memory::load(p), items: core::items(app) }
}

fn where_to(p: &Place) -> String { match p { Place::Folder { path } => path.display().to_string(), Place::S3 { endpoint, bucket, .. } => format!("{bucket} · {}", endpoint.split("://").last().unwrap_or(endpoint)), Place::Drive { account } => if account.is_empty() { t("Google hesabı", "Google account").into() } else { account.clone() } } }

/// Service of an address and the part of it that differs from account to account.
fn service_of(address: &str) -> (usize, String) {
    SERVICES.iter().enumerate().find_map(|(i, s)| { let (a, b) = s.2.split_once("{}")?; Some((i, address.strip_prefix(a)?.strip_suffix(b)?.to_string())) }).unwrap_or((SERVICES.len(), String::new()))
}

fn red(text: &str) -> Button<'static> { Button::new(bold(text).color(Color32::WHITE)).fill(Color32::from_rgb(180, 52, 52)).min_size(vec2(90.0, 34.0)) }
fn plain(text: &str) -> Button<'_> { Button::new(text).min_size(vec2(90.0, 34.0)) }
fn secret(ui: &mut egui::Ui, text: &mut String, hint: &str) { ui.add(egui::TextEdit::singleline(text).password(true).hint_text(hint).desired_width(f32::INFINITY).margin(vec2(10.0, 7.0))); }
fn failed(ui: &mut egui::Ui, e: &Option<String>) { if let Some(e) = e { ScrollArea::vertical().id_salt("why").max_height(120.0).show(ui, |ui| ui.add(Label::new(RichText::new(e).color(readable(ui, RED))).wrap().selectable(true))); } }
fn small(ui: &mut egui::Ui, icon: &str, tip: &str) -> bool { icon_button(ui, icon, "", false, vec2(0.0, 0.0)).on_hover_text(tip).clicked() }

impl PlaceForm {
    fn new() -> Self {
        Self { id: None, name: String::new(), kind: Kind::Folder, path: String::new(), found: vec![], service: 0, part: SERVICES[0].3.into(), address: String::new(), region: String::new(), bucket: String::new(), prefix: "sunucuk".into(), key: String::new(), secret: String::new(), account: String::new(), google: None, asking: None, busy: false, problem: None }
    }
    fn of(x: &Target) -> Self {
        let mut f = Self::new();
        (f.id, f.name) = (Some(x.id.clone()), x.name.clone());
        match &x.place {
            Place::Folder { path } => f.path = path.display().to_string(),
            Place::S3 { endpoint, region, bucket, prefix } => {
                (f.service, f.part) = service_of(endpoint);
                (f.kind, f.address, f.region, f.bucket, f.prefix) = (Kind::S3, endpoint.clone(), region.clone(), bucket.clone(), prefix.clone());
            }
            Place::Drive { account } => (f.kind, f.account) = (Kind::Drive, account.clone()),
        }
        f
    }
    fn place(&self) -> Place {
        match self.kind { Kind::Folder => return Place::Folder { path: self.path.trim().into() }, Kind::Drive => return Place::Drive { account: self.account.clone() }, Kind::S3 => {} }
        let part = self.part.trim();
        let (endpoint, region) = match SERVICES.get(self.service) {
            Some(s) => (s.2.replace("{}", part), if s.1 == "region" { part } else { "auto" }.to_string()),
            None => (self.address.trim().into(), if self.region.trim().is_empty() { "us-east-1".into() } else { self.region.trim().into() }),
        };
        Place::S3 { endpoint, region, bucket: self.bucket.trim().into(), prefix: self.prefix.trim().trim_matches('/').into() }
    }
    fn title(&self) -> String {
        if self.kind == Kind::Drive { return "Google Drive".into(); }
        if self.kind == Kind::S3 { return SERVICES.get(self.service).map_or_else(|| self.bucket.trim().into(), |s| s.0.into()); }
        let p = PathBuf::from(self.path.trim());
        self.found.iter().find(|f| p.starts_with(&f.1)).map(|f| f.0.to_string()).unwrap_or_else(|| p.file_name().map_or(self.path.trim().into(), |n| n.to_string_lossy().into_owned()))
    }
    fn full(&self) -> bool {
        match self.kind { Kind::Folder => return !self.path.trim().is_empty(), Kind::Drive => return self.google.is_some(), Kind::S3 => {} }
        let keys = !self.key.trim().is_empty() && !self.secret.trim().is_empty() || self.id.is_some() && self.key.trim().is_empty() && self.secret.trim().is_empty();
        keys && !self.bucket.trim().is_empty() && !if self.service < SERVICES.len() { &self.part } else { &self.address }.trim().is_empty()
    }
}

impl Ui {
    pub fn read_backup(&mut self) {
        self.backup.read = Some(Instant::now());
        let turn = self.backup.turn;
        self.later(|a| read(&a), move |ui, i| if ui.backup.turn == turn { ui.backup.info = i; });
    }

    /// Changes the settings on disk, which `snc` may have written meanwhile.
    fn set_backup(&mut self, change: impl FnOnce(&mut Settings)) {
        let r = Settings::load(&self.app.paths).and_then(|mut s| { change(&mut s); s.save(&self.app.paths)?; Ok(s) });
        self.backup.turn += 1;
        if let Some(s) = self.check(r) { self.backup.info.s = s; }
    }

    // ---- Running --------------------------------------------------------------------------

    /// Called every second or two; looks at the schedule once a minute.
    pub fn backup_tick(&mut self) {
        let s = &mut self.backup;
        // The first look comes a quarter of a minute after the start.
        let first = || { let now = Instant::now(); now.checked_sub(Duration::from_secs(45)).unwrap_or(now) };
        if s.looked.get_or_insert_with(first).elapsed() < Duration::from_secs(60) || s.job.is_some() || self.busy.is_some() || self.download.is_some() || self.quitting { return; }
        s.looked = Some(Instant::now());
        self.later(|a| {
            let now = time::OffsetDateTime::now_local().unwrap_or_else(|_| time::OffsetDateTime::now_utc());
            let (s, m) = (Settings::load(&a.paths).unwrap_or_default(), Memory::load(&a.paths));
            let on = s.every != "off" && !s.targets.is_empty();
            (on && core::due(&s, &m, now), m.runs.iter().find(|r| !r.stopped).filter(|_| on).and_then(|r| r.problems.first().cloned()))
        }, |ui, (due, trouble)| { ui.backup.trouble = trouble; if due && ui.busy.is_none() { ui.start_backup(None, true); } });
    }

    pub fn start_backup(&mut self, only: Option<Vec<String>>, scheduled: bool) {
        if self.backup.job.is_some() || self.quitting { return; }
        let live = Arc::new(Live::default());
        self.backup.job = Some(Job { live: live.clone(), restore: false });
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        self.later(move |a| {
            let say = |l: String| { let _ = tx.send(Msg::Log(format!("[backup] {l}"))); ctx.request_repaint_of(egui::ViewportId::ROOT); };
            let before = Memory::load(&a.paths).runs.into_iter().next().map(|r| r.problems).unwrap_or_default();
            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| core::run(&a, only.as_deref(), &live, &say)))
                .unwrap_or_else(|_| Err(anyhow::anyhow!("{}", t("Beklenmeyen hata", "Unexpected error"))));
            (r, before)
        }, move |ui, (r, before)| {
            ui.backup.job = None;
            ui.backup.there = None;
            ui.read_backup();
            // The next look comes with the news.
            ui.backup.looked = Instant::now().checked_sub(Duration::from_secs(55));
            match r {
                Ok(r) if r.stopped => ui.toast(t("Yedekleme durduruldu", "The backup was stopped")),
                // The same trouble every hour is told once.
                Ok(r) if !r.problems.is_empty() => {
                    if scheduled { if r.problems != before { ui.tell(TITLE, &format!("{} {}", t("Yedekleme sorunlu bitti:", "The backup had problems:"), r.problems[0].lines().next().unwrap_or("")), "page:backup"); } }
                    else { ui.backup.win = Some(Win::Run(r)); }
                }
                Ok(r) => if !scheduled { ui.toast(if r.saved == 0 { t("Değişen bir şey yok, yedekler güncel", "Nothing has changed, the backups are up to date").to_string() } else { format!("{} {}", r.saved, t("yedek alındı", if r.saved == 1 { "backup made" } else { "backups made" })) }); },
                Err(e) => if scheduled { ui.handle(Msg::Log(format!("[backup] × {e:#}"))); } else { ui.error = Some(format!("{e:#}")); },
            }
        });
    }

    /// A backup, a restore or a move from Laragon is under way.
    pub fn own_blocked(&self) -> bool { self.backup.job.is_some() || self.moving() }

    /// Asks a running backup or restore to end, and tells when it has.
    pub fn stop_backup(&self) -> Option<Arc<Live>> { self.backup.job.as_ref().map(|j| { j.live.meter.stop.store(true, Relaxed); j.live.clone() }) }

    fn restore_backup(&mut self) {
        let Some(Win::Restore(f)) = &mut self.backup.win else { return };
        if self.busy.is_some() || self.backup.job.is_some() { return; }
        f.problem = None;
        let (from, name, password, npm) = (f.from.clone(), f.name.trim().to_string(), f.ask.then(|| f.password.clone()), f.npm);
        let live = Arc::new(Live::default());
        self.backup.job = Some(Job { live: live.clone(), restore: true });
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        self.job(Some(t("Yedek geri yükleniyor…", "Restoring a backup…")), None, move |mut a, _| {
            let log = |l: String| { let _ = tx.send(Msg::Log(l)); ctx.request_repaint_of(egui::ViewportId::ROOT); };
            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| core::restore(&mut a, &from, &name, password.as_deref(), npm, &live, &log))).unwrap_or_else(|_| Err(anyhow::anyhow!("{}", t("Beklenmeyen hata", "Unexpected error"))));
            let _ = tx.send(Msg::Then(Box::new(move |ui| ui.restored(r))));
            Ok(())
        });
    }

    fn restored(&mut self, r: anyhow::Result<String>) {
        self.backup.job = None;
        (self.form.dbs, self.dbs_asked) = (None, false);
        self.read_backup();
        match (&mut self.backup.win, r) {
            (Some(Win::Restore(f)), Ok(n)) => f.done = Some(n),
            (Some(Win::Restore(f)), Err(e)) => { f.ask |= e.is::<seal::WrongPassword>(); f.problem = Some(format!("{e:#}")); }
            (_, Ok(n)) => self.toast(format!("{n}: {}", t("geri yüklendi", "restored"))),
            (_, Err(e)) => self.error = Some(format!("{e:#}")),
        }
    }

    /// The backup as an ordinary zip, for opening it without Sunucuk.
    fn backup_as_zip(&mut self) {
        let Some(Win::Restore(f)) = &mut self.backup.win else { return };
        if self.backup.job.is_some() { return; }
        let Some(to) = rfd::FileDialog::new().add_filter("zip", &["zip"]).set_file_name(format!("{}.zip", if f.name.is_empty() { "yedek" } else { &f.name })).save_file() else { return };
        // The dialog has asked about replacing it.
        if to.exists() && let Err(e) = std::fs::remove_file(&to) { f.problem = Some(e.to_string()); return; }
        f.problem = None;
        let (from, password, live) = (f.from.clone(), f.ask.then(|| f.password.clone()), Arc::new(Live::default()));
        self.backup.job = Some(Job { live: live.clone(), restore: true });
        self.later(move |a| core::unlock(&a.paths, &from, &to, password.as_deref(), &live).map(|_| to), |ui, r| {
            ui.backup.job = None;
            match (&mut ui.backup.win, r) {
                (_, Ok(to)) => ui.toast(format!("{} {}", to.display(), t("kaydedildi, artık şifresiz", "saved, no longer encrypted"))),
                (Some(Win::Restore(f)), Err(e)) => { f.ask |= e.is::<seal::WrongPassword>(); f.problem = Some(format!("{e:#}")); }
                (_, Err(e)) => ui.error = Some(format!("{e:#}")),
            }
        });
    }

    // ---- Page -----------------------------------------------------------------------------

    pub fn backup_page(&mut self, ui: &mut egui::Ui) {
        if self.backup.read.is_none_or(|r| r.elapsed() > Duration::from_secs(10)) { self.read_backup(); }
        ui.ctx().request_repaint_after(Duration::from_secs(10));
        let (ready, some) = { let i = &self.backup.info; (i.password && !i.s.targets.is_empty(), i.items.iter().any(|x| !i.s.skip.contains(&x.id))) };
        let (mut go, mut file) = (false, false);
        kit::header(ui, Mark::Icon(ico::SHIELD, EMBER), t("Yedekleme", "Backup"), t("Projeleriniz ve veritabanlarınız, bu bilgisayardan çıkmadan şifrelenir.", "Your projects and databases, encrypted before they leave this computer."), |ui| {
            go = ui.add_enabled_ui(ready && some && self.backup.job.is_none(), |ui| icon_button(ui, ico::UPLOAD, t("Şimdi yedekle", "Back up now"), true, vec2(0.0, 34.0)).on_disabled_hover_text(t("Önce bir yer ekleyip şifre belirleyin.", "First add a place and set a password.")).clicked()).inner;
            file = icon_button(ui, ico::HISTORY, t("Dosyadan dön…", "Restore from a file…"), false, vec2(0.0, 34.0)).on_hover_text(t("Elinizdeki bir .sncb yedeğini açar.", "Opens a .sncb backup you have.")).clicked();
        });
        if go { self.start_backup(None, false); }
        if file && let Some(f) = rfd::FileDialog::new().add_filter("Sunucuk", &["sncb"]).pick_file() { self.open_backup_file(f); }
        self.backup_progress(ui);
        if let Some(e) = self.backup.info.wrong.clone() {
            banner(ui, RED, |ui| row(ui, |ui| { ui.add(Label::new(e.as_str()).wrap()); }, |_| ()));
            ui.add_space(6.0);
        }
        if ready { self.backup_stats(ui); } else if self.backup.read.is_some() { self.backup_steps(ui); }
        let (main, side) = kit::split(ui, 330.0, 430.0, 590.0);
        panel_at(ui, main, "backupmain", |ui| {
            let list = [(Some(Mark::Icon(ico::LAYERS, EMBER)), t("Yedeklenecekler", "What to back up").to_string()), (Some(Mark::Icon(ico::HISTORY, EMBER)), t("Alınmış yedekler", "Backups made").to_string())];
            kit::tabs(ui, &list, &mut self.backup.tab);
            ui.add_space(6.0);
            if self.backup.tab == 0 { self.backup_items(ui); } else { self.backup_list(ui); }
        });
        panel_at(ui, side, "backupside", |ui| ScrollArea::vertical().id_salt("backupside").auto_shrink(false).show(ui, |ui| self.backup_side(ui)));
    }

    fn backup_progress(&mut self, ui: &mut egui::Ui) {
        let Some(j) = self.backup.job.as_ref().filter(|j| !j.restore) else { return };
        let live = j.live.clone();
        let stopping = live.meter.stop.load(Relaxed);
        let (at, of, done, total) = (live.at.load(Relaxed), live.of.load(Relaxed), live.meter.done.load(Relaxed), live.meter.total.load(Relaxed));
        banner(ui, EMBER, |ui| row(ui, |ui| { ui.spinner(); }, |ui| {
            if ui.add_enabled(!stopping, Button::new(t("Durdur", "Stop"))).clicked() { live.meter.stop.store(true, Relaxed); }
            if total > 0 { ui.add(egui::ProgressBar::new((done as f32 / total as f32).min(1.0)).desired_width(150.0).fill(EMBER).text(format!("{} / {}", size_text(done.min(total)), size_text(total)))); }
            let text = if stopping { t("Durduruluyor…", "Stopping…").into() } else { live.text.lock().unwrap().clone() };
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| ui.add(Label::new(if of > 0 { format!("{at} / {of}   {text}") } else { text }).truncate()));
        }));
        ui.ctx().request_repaint_after(Duration::from_millis(200));
        ui.add_space(6.0);
    }

    fn backup_steps(&mut self, ui: &mut egui::Ui) {
        let (place, password) = (self.backup.info.s.targets.first().map(|x| x.name.clone()), self.backup.info.password);
        let (mut add, mut set) = (false, false);
        card(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(bold(t("İki adımda hazır", "Ready in two steps")).size(16.0));
            row(ui, |ui| step(ui, 1, t("Yedeklerin gideceği yer", "Where the backups go")), |ui| match &place {
                Some(n) => { kit::state(ui, n, GREEN); }
                None => add = ui.add(primary(t("Yer ekle…", "Add a place…"))).clicked(),
            });
            hint(ui, t("Google Drive, OneDrive ya da Dropbox klasörünüz, harici bir disk, ağdaki bir klasör veya S3 uyumlu bir depo olabilir.", "Your Google Drive, OneDrive or Dropbox folder, an external drive, a network folder or S3-compatible storage."));
            row(ui, |ui| step(ui, 2, t("Yedek şifresi", "Backup password")), |ui| if password { kit::state(ui, t("Belirlendi", "Set"), GREEN); } else { set = ui.add(if place.is_some() { primary(t("Şifre belirle…", "Set a password…")) } else { Button::new(t("Şifre belirle…", "Set a password…")) }).clicked(); });
            hint(ui, t("Yedekler bu şifreyle kilitlenir. Dosyaları koyduğunuz hizmet içini göremez.", "It locks the backups. The service that keeps the files cannot look inside."));
        });
        ui.add_space(GAP - ui.spacing().item_spacing.y);
        if add { self.open_place(None); }
        if set { self.open_password(); }
    }

    fn backup_stats(&mut self, ui: &mut egui::Ui) {
        let i = &self.backup.info;
        let last = i.m.runs.iter().find(|r| !r.stopped);
        let now = time::OffsetDateTime::now_local().unwrap_or_else(|_| time::OffsetDateTime::now_utc());
        let next = core::next(&i.s, now).map(|n| { let d = (n.date() - now.date()).whole_days(); format!("{} {:02}:{:02}", match d { 0 => t("bugün", "today").to_string(), 1 => t("yarın", "tomorrow").into(), _ => format!("{:02}.{:02}", n.day(), n.month() as u8) }, n.hour(), n.minute()) });
        let on = i.items.iter().filter(|x| !i.s.skip.contains(&x.id)).count();
        let color = match last { Some(r) if r.problems.is_empty() => GREEN, Some(_) => RED, None => AMBER };
        let list = [
            Stat { icon: if color == RED { ico::WARN } else { ico::CHECK }, color, name: t("Son yedekleme", "Last backup"), value: last.map_or(t("henüz yok", "none yet").into(), |r| ago(r.at)), note: last.filter(|r| !r.problems.is_empty()).map(|_| (t("sorunlu", "problems").into(), RED)), meter: None },
            Stat { icon: ico::CLOCK, color: if next.is_some() { BLUE } else { AMBER }, name: t("Sıradaki", "Next"), value: next.unwrap_or(t("elle", "by hand").into()), note: None, meter: None },
            Stat { icon: ico::LAYERS, color: EMBER, name: t("Yedeklenen", "Backed up"), value: format!("{on} / {}", i.items.len()), note: None, meter: None },
            Stat { icon: ico::SHARE, color: VIOLET, name: t("Yer", "Places"), value: i.s.targets.len().to_string(), note: None, meter: None },
        ];
        let run = last.cloned();
        match kit::stats(ui, &list) {
            Some(0) => if let Some(r) = run { self.backup.win = Some(Win::Run(r)); },
            Some(2) => self.backup.tab = 0,
            Some(3) => self.backup.tab = 1,
            _ => {}
        }
    }

    fn backup_items(&mut self, ui: &mut egui::Ui) {
        let i = &self.backup.info;
        if i.items.is_empty() {
            if self.backup.read.is_some() { dim(ui, t("Henüz bir proje yok.", "There are no projects yet.")); }
            return;
        }
        let can = i.password && !i.s.targets.is_empty() && self.backup.job.is_none();
        let foot = 26.0;
        let table = kit::Table::new(ui, &[24.0, -2.0, -1.3, 118.0, 72.0]);
        table.header(ui, &["", t("Proje ya da veritabanı", "Project or database"), t("Veritabanı", "Database"), t("Son yedek", "Last backup"), ""]);
        let (mut flip, mut one, mut past) = (None, None, None);
        ui.spacing_mut().item_spacing.y = 0.0;
        let h = ui.available_height() - foot;
        ScrollArea::vertical().id_salt("backupitems").max_height(h).min_scrolled_height(h).auto_shrink(false).show_rows(ui, 46.0, i.items.len(), |ui, range| for x in &i.items[range] {
            let on = !i.s.skip.contains(&x.id);
            let r = table.row(ui, &x.name, 46.0, false);
            r.cell(ui, 0, |ui| { let mut v = on; let c = ui.checkbox(&mut v, ""); c.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, v, &x.name)); if c.changed() { flip = Some(x.id.clone()); } });
            let site = self.app.sites.iter().find(|s| x.site && s.name == x.name);
            r.cell(ui, 1, |ui| {
                if !on { ui.set_opacity(0.5); }
                match site.and_then(|s| sites::logo(s.framework)) { Some(l) => Mark::Logo(l), None if x.site => Mark::Icon(ico::FOLDER, EMBER), None => Mark::Icon(ico::DB, BLUE) }.show(ui, 18.0);
                ui.add(Label::new(bold(&x.name).size(14.0)).truncate().selectable(false));
            });
            r.cell(ui, 2, |ui| {
                if !on { ui.set_opacity(0.5); }
                let text = x.db.as_ref().map_or("–".into(), |d| if x.site { d.1.clone() } else { sunucuk::packages::kind(d.0).map_or(d.0, |k| k.title).into() });
                ui.add(Label::new(RichText::new(text).size(13.0)).truncate().selectable(false));
            });
            let last = i.m.last(&x.id);
            r.cell(ui, 3, |ui| match last {
                Some(at) => ui.add(Label::new(RichText::new(ago(at)).size(13.0)).truncate().selectable(false)).on_hover_text(format!("{}\n{}", local_time(at), t("Sonrasında değişmediyse yenisi alınmaz.", "No new one is made if nothing has changed."))),
                None => ui.add(Label::new(RichText::new(if on { t("yok", "none") } else { t("dışarıda", "left out") }).size(13.0).color(if on { readable(ui, AMBER) } else { tones(ui).dim })).selectable(false)),
            });
            r.cell_right(ui, 4, |ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                if ui.add_enabled_ui(can, |ui| small(ui, ico::UPLOAD, t("Yalnız bunu yedekle", "Back up only this"))).inner { one = Some(x.id.clone()); }
                if last.is_some() && small(ui, ico::HISTORY, t("Yedeklerini göster", "Show its backups")) { past = Some(x.name.clone()); }
            });
            if r.resp.clicked() { flip = Some(x.id.clone()); }
        });
        ui.add_space(6.0);
        let off = db::SQL_KINDS.iter().any(|k| self.app.active(k).is_some()) && !db::SQL_KINDS.iter().any(|k| self.status.pids.contains_key(*k));
        let text = if off { t("Veritabanı sunucusu kapalı: hiçbir projeye bağlı olmayan veritabanları burada görünmez ama yedeklenir.", "The database server is off: databases that belong to no project are not shown here but are backed up.") }
            else { t("vendor, node_modules ve önbellekler alınmaz; geri yüklerken yeniden kurulur. .env alınır.", "vendor, node_modules and caches stay out and are installed again on restore. .env is included.") };
        ui.add(Label::new(RichText::new(text).color(tones(ui).dim)).truncate());
        if let Some(id) = flip { self.set_backup(|s| if !s.skip.remove(&id) { s.skip.insert(id); }); }
        if let Some(id) = one { self.start_backup(Some(vec![id]), false); }
        if let Some(n) = past { self.backup.tab = 1; self.backup.find = n; }
    }

    fn backup_list(&mut self, ui: &mut egui::Ui) {
        let targets = self.backup.info.s.targets.clone();
        if targets.is_empty() { dim(ui, t("Önce yedeklerin gideceği bir yer ekleyin.", "First add a place for the backups.")); return; }
        let mut id = self.backup.place.clone().filter(|p| targets.iter().any(|x| x.id == *p)).unwrap_or_else(|| targets[0].id.clone());
        let mut again = false;
        row(ui, |ui| {
            if targets.len() > 1 { let l: Vec<(&str, &str)> = targets.iter().map(|x| (x.id.as_str(), x.name.as_str())).collect(); pick(ui, "backupplace", &mut id, &l, 170.0); }
            let w = (ui.available_width() - 50.0).clamp(80.0, 260.0);
            kit::search(ui, &mut self.backup.find, t("Ara…", "Search…"), w);
        }, |ui| again = small(ui, ico::REFRESH, t("Yeniden bak", "Look again")));
        if again || self.backup.there.as_ref().is_none_or(|x| x.0 != id) {
            self.backup.there = Some((id.clone(), None));
            let of = id.clone();
            self.later(move |a| core::list(&a.paths, &of).map_err(|e| format!("{e:#}")), { let of = id.clone(); move |ui, r| if let Some(x) = ui.backup.there.as_mut().filter(|x| x.0 == of) { x.1 = Some(r); } });
        }
        self.backup.place = Some(id.clone());
        let all = match self.backup.there.as_ref().and_then(|x| x.1.as_ref()) {
            None => { ui.horizontal(|ui| { ui.spinner(); ui.label(t("Bakılıyor…", "Looking…")); }); return; }
            Some(Err(e)) => { ui.add(Label::new(RichText::new(e).color(readable(ui, RED))).wrap().selectable(true)); return; }
            Some(Ok(v)) => v,
        };
        let q = super::commands::fold(self.backup.find.trim());
        let rows: Vec<&Saved> = all.iter().filter(|x| q.is_empty() || super::commands::fold(&x.name).contains(&q)).collect();
        if rows.is_empty() { dim(ui, if all.is_empty() { t("Burada henüz yedek yok.", "There are no backups here yet.") } else { t("Aramaya uyan yedek yok.", "No backup matches.") }); return; }
        let many = all.iter().any(|x| x.pc != self.backup.info.s.pc);
        let cols: &[f32] = if many { &[-2.0, 130.0, 74.0, -1.0, 104.0] } else { &[-2.0, 130.0, 74.0, 104.0] };
        let table = kit::Table::new(ui, cols);
        let mut names = vec![t("Ad", "Name"), t("Tarih", "Date"), t("Boyut", "Size")];
        if many { names.push(t("Bilgisayar", "Computer")); }
        table.header(ui, &names);
        let mut open = None;
        ui.spacing_mut().item_spacing.y = 0.0;
        ScrollArea::vertical().id_salt("backuplist").auto_shrink(false).show_rows(ui, 42.0, rows.len(), |ui, range| for x in &rows[range] {
            let r = table.row(ui, &format!("{} {}", x.name, local_time(x.at)), 42.0, false);
            r.cell(ui, 0, |ui| { Mark::Icon(if x.site { ico::FOLDER } else { ico::DB }, if x.site { EMBER } else { BLUE }).show(ui, 16.0); ui.add(Label::new(bold(&x.name).size(13.5)).truncate().selectable(false)); });
            r.cell(ui, 1, |ui| ui.add(Label::new(RichText::new(local_time(x.at)).size(13.0)).selectable(false)).on_hover_text(ago(x.at)));
            r.cell(ui, 2, |ui| ui.add(Label::new(RichText::new(size_text(x.size)).size(13.0)).selectable(false)));
            if many { r.cell(ui, 3, |ui| ui.add(Label::new(RichText::new(&x.pc).size(13.0)).truncate().selectable(false))); }
            r.cell_right(ui, cols.len() - 1, |ui| if ui.button(t("Geri yükle…", "Restore…")).clicked() { open = Some((*x).clone()); });
            if r.resp.double_clicked() { open = Some((*x).clone()); }
        });
        if let Some(x) = open { self.open_restore(id, x); }
    }

    fn backup_side(&mut self, ui: &mut egui::Ui) {
        ui.spacing_mut().item_spacing.y = 6.0;
        ui.set_width(ui.available_width() - 4.0);
        let s = self.backup.info.s.clone();
        let mut add = false;
        kit::head(ui, Mark::Icon(ico::SHARE, EMBER), t("Yerler", "Places"), |ui| add = small(ui, ico::ADD, t("Yer ekle", "Add a place")));
        if s.targets.is_empty() { dim(ui, t("Henüz yer eklenmedi.", "No place yet.")); }
        let (mut edit, mut drop) = (None, None);
        for x in &s.targets {
            row(ui, |ui| {
                Mark::Icon(match x.place { Place::Folder { .. } => ico::FOLDER, Place::S3 { .. } => ico::GLOBE, Place::Drive { .. } => ico::CLOUD }, EMBER).show(ui, 17.0);
                let w = (ui.available_width() - 76.0).max(60.0);
                ui.allocate_ui(vec2(w, 36.0), |ui| ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    ui.add(Label::new(bold(&x.name).size(13.5)).truncate());
                    let place = where_to(&x.place);
                    ui.add(Label::new(RichText::new(&place).size(12.0).color(tones(ui).dim)).truncate()).on_hover_text(place);
                }));
            }, |ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                if small(ui, ico::TRASH, t("Listeden çıkar", "Remove from the list")) { drop = Some(x.clone()); }
                if small(ui, ico::EDIT, t("Düzenle", "Edit")) { edit = Some(x.clone()); }
            });
        }
        if add { self.open_place(None); }
        if edit.is_some() { self.open_place(edit); }
        if let Some(x) = drop { self.backup.win = Some(Win::Forget(x, true)); }

        ui.add_space(8.0);
        kit::head(ui, Mark::Icon(ico::CLOCK, EMBER), t("Zamanlama", "Schedule"), |_| ());
        let mut n = s.clone();
        let days = [t("Pazartesi", "Monday"), t("Salı", "Tuesday"), t("Çarşamba", "Wednesday"), t("Perşembe", "Thursday"), t("Cuma", "Friday"), t("Cumartesi", "Saturday"), t("Pazar", "Sunday")];
        kit::fact(ui, ico::REFRESH, t("Ne sıklıkla", "How often"), |ui| pick(ui, "every", &mut n.every, &[("off", t("Elle", "By hand")), ("day", t("Her gün", "Every day")), ("week", t("Her hafta", "Every week"))], 150.0));
        if n.every == "week" {
            let (mut d, ids) = (n.weekday.to_string(), ["0", "1", "2", "3", "4", "5", "6"]);
            let list: Vec<(&str, &str)> = ids.into_iter().zip(days).collect();
            kit::fact(ui, ico::CALENDAR, t("Gün", "Day"), |ui| pick(ui, "weekday", &mut d, &list, 150.0));
            n.weekday = d.parse().unwrap_or(0);
        }
        if n.every != "off" {
            let mut hours: Vec<String> = (0..48).map(|i| format!("{:02}:{:02}", i / 2, i % 2 * 30)).collect();
            // A time set by hand in the file or with `snc`.
            if !hours.contains(&n.at) { hours.insert(0, n.at.clone()); }
            let list: Vec<(&str, &str)> = hours.iter().map(|h| (h.as_str(), h.as_str())).collect();
            kit::fact(ui, ico::CLOCK, t("Saat", "Time"), |ui| pick(ui, "attime", &mut n.at, &list, 150.0));
        }
        kit::fact(ui, ico::LAYERS, t("Saklanan yedek", "Copies kept"), |ui| ui.add(egui::DragValue::new(&mut n.keep).range(1..=365))).on_hover_text(t("Her proje için. Yenisi güvenle yerine ulaşmadan eskisi silinmez.", "For each project. An old one is deleted only after the new one has safely arrived."));
        if n.every != "off" { hint(ui, t("Sunucuk açıkken çalışır, simge durumunda da. Bilgisayar kapalıyken kaçan yedek, açılınca alınır.", "Runs while Sunucuk is open, also in the tray. A backup missed while the computer was off is made when Sunucuk opens.")); }
        if n != s {
            let timed = (&n.every, &n.at, n.weekday) != (&s.every, &s.at, s.weekday);
            self.set_backup(|x| { (x.every, x.at, x.weekday, x.keep) = (n.every, n.at, n.weekday, n.keep); if timed { x.since = db::now(); } });
        }

        ui.add_space(8.0);
        kit::head(ui, Mark::Icon(ico::KEY, EMBER), t("Yedek şifresi", "Backup password"), |_| ());
        let set = self.backup.info.password;
        let mut open = false;
        row(ui, |ui| { kit::state(ui, if set { t("Belirlendi", "Set") } else { t("Belirlenmedi", "Not set") }, if set { GREEN } else { AMBER }); }, |ui| open = ui.button(if set { t("Göster ya da değiştir…", "Show or change…") } else { t("Belirle…", "Set…") }).clicked());
        if open { self.open_password(); }

        if !self.backup.info.m.runs.is_empty() {
            ui.add_space(8.0);
            kit::head(ui, Mark::Icon(ico::HISTORY, EMBER), t("Son çalışmalar", "Recent runs"), |_| ());
            let mut show = None;
            for r in self.backup.info.m.runs.iter().take(6) {
                let (icon, c) = if r.stopped { (ico::STOP, AMBER) } else if r.problems.is_empty() { (ico::CHECK, GREEN) } else { (ico::WARN, RED) };
                let what = if r.stopped { t("durduruldu", "stopped").into() } else if r.saved == 0 && r.problems.is_empty() { t("değişiklik yok", "no changes").into() } else { format!("{} {}", r.saved, t("yedek", if r.saved == 1 { "backup" } else { "backups" })) };
                if kit::link(ui, Mark::Icon(icon, c), &format!("{}  ·  {what}", ago(r.at)), false).clicked() { show = Some(r.clone()); }
            }
            if let Some(r) = show { self.backup.win = Some(Win::Run(r)); }
        }
    }

    // ---- Windows --------------------------------------------------------------------------

    fn open_place(&mut self, of: Option<Target>) {
        self.backup.win = Some(Win::Place(of.as_ref().map_or_else(PlaceForm::new, PlaceForm::of)));
        self.later(|_| cloud::folders(), |ui, f| if let Some(Win::Place(w)) = &mut ui.backup.win { w.found = f; });
    }

    fn open_password(&mut self) {
        let r = Secrets::load(&self.app.paths);
        // Unreadable here means another Windows account; a new password is then the way on.
        let now = r.map(|s| s.password).unwrap_or_default();
        let new = if now.is_empty() { self.check(seal::new_password()) } else { None };
        self.backup.win = Some(Win::Password(PasswordForm { now, show: false, new, own: false, kept: false, problem: None }));
    }

    fn open_restore(&mut self, target: String, x: Saved) {
        let node = import::has_node(&self.app);
        let f = RestoreForm { from: Source::Place { target, key: x.key.clone() }, title: x.name.clone(), note: format!("{} · {}", local_time(x.at), size_text(x.size)), site: x.site, name: String::new(), npm: node, node, ask: false, password: String::new(), problem: None, done: None };
        self.backup.win = Some(Win::Restore(Box::new(f)));
        let key = x.key.clone();
        self.later(move |a| core::free_name(&a, &x), move |ui, n| if let Some(Win::Restore(f)) = &mut ui.backup.win && f.name.is_empty() && matches!(&f.from, Source::Place { key: k, .. } if *k == key) { f.name = n; });
    }

    pub fn open_backup_file(&mut self, f: PathBuf) {
        let node = import::has_node(&self.app);
        // Files taken out of a place still lie in the folder that names them.
        let dir = f.parent().and_then(|d| d.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let name = dir.strip_prefix("project-").map(sunucuk::sites::slug).unwrap_or_default();
        self.backup.win = Some(Win::Restore(Box::new(RestoreForm { title: f.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(), note: f.metadata().map(|m| size_text(m.len())).unwrap_or_default(), from: Source::File(f), site: !dir.starts_with("db-"), name, npm: node, node, ask: false, password: String::new(), problem: None, done: None })));
    }

    pub fn backup_windows(&mut self, ctx: &egui::Context) {
        let Some(mut w) = self.backup.win.take() else { return };
        let keep;
        match &mut w {
            Win::Place(f) => keep = self.place_window(ctx, f),
            Win::Password(f) => keep = self.backup_password_window(ctx, f),
            Win::Restore(_) => {
                self.backup.win = Some(w);
                self.restore_window(ctx);
                return;
            }
            Win::Forget(x, out) => {
                let (mut yes, mut no) = (false, false);
                let m = Self::window(ctx, "forgetplace", 440.0, |ui| {
                    ui.label(bold(format!("{} {}", x.name, t("listeden çıkarılsın mı?", "- remove it from the list?"))).size(18.0));
                    ui.add(Label::new(t("Buraya artık yedek alınmaz. İçindeki yedekler olduğu yerde kalır, silinmez.", "No more backups go there. The ones in it stay where they are and are not deleted.")).wrap());
                    if matches!(x.place, Place::Drive { .. }) {
                        ui.checkbox(out, t("Sunucuk'un Google'daki iznini de kaldır", "Also take Sunucuk's permission at Google away"));
                        hint(ui, t("İzin hesabın tamamı için kalkar: aynı hesaba yedek alan başka bilgisayarlarınız varsa onlarda yeniden bağlanmanız gerekir.", "This counts for the whole account: other computers of yours that back up to it have to connect again."));
                    }
                    ui.add_space(8.0);
                    ui.horizontal(|ui| { yes = ui.add(red(t("Listeden çıkar", "Remove"))).clicked(); no = ui.add(plain(t("Vazgeç", "Cancel"))).clicked(); });
                });
                if yes { self.forget_place(x.clone(), *out); }
                keep = !(yes || no || m.should_close());
            }
            Win::Run(r) => {
                let mut close = false;
                let m = Self::window(ctx, "backuprun", 560.0, |ui| {
                    ui.label(bold(if r.stopped { t("Yedekleme durduruldu", "The backup was stopped") } else if r.problems.is_empty() { t("Yedekleme tamam", "Backup complete") } else { t("Yedekleme sorunlu bitti", "The backup had problems") }).size(18.0));
                    ui.add_space(4.0);
                    kit::fact_text(ui, ico::CLOCK, t("Başlangıç", "Started"), &format!("{}  ({} {})", local_time(r.at), r.seconds, t("sn sürdü", "s")));
                    kit::fact_text(ui, ico::UPLOAD, t("Yedek alınan", "Backed up"), &format!("{}  ({})", r.saved, size_text(r.bytes)));
                    kit::fact_text(ui, ico::CHECK, t("Değişmemiş", "Unchanged"), &r.same.to_string());
                    if !r.problems.is_empty() {
                        ui.add_space(4.0);
                        ScrollArea::vertical().max_height(220.0).show(ui, |ui| for p in &r.problems { ui.add(Label::new(RichText::new(format!("• {p}")).color(readable(ui, RED))).wrap().selectable(true)); });
                        hint(ui, t("Bundan önceki yedekler yerinde duruyor.", "Earlier backups are still in place."));
                    }
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        close = ui.add(primary(t("Tamam", "OK")).min_size(vec2(90.0, 34.0))).clicked();
                        if !r.problems.is_empty() && ui.add(plain(t("Kopyala", "Copy"))).clicked() { ui.ctx().copy_text(r.problems.join("\n")); }
                    });
                });
                keep = !(close || m.should_close());
            }
        }
        // A click above may have opened another one.
        if keep && self.backup.win.is_none() { self.backup.win = Some(w); }
    }

    fn forget_place(&mut self, x: Target, out: bool) {
        self.backup.turn += 1;
        self.later(move |a| { let left = if out { core::sign_out(&a.paths, &x) } else { Ok(()) }; (core::remove_target(&a.paths, &x.id), left) }, |ui, (r, left)| {
            ui.backup.turn += 1;
            ui.read_backup();
            if ui.check(r).is_some() && let Err(e) = left { ui.error = Some(format!("{}\n{e:#}", t("Yer listeden çıkarıldı ama Google'daki izin kaldırılamadı. Google hesabınızın güvenlik sayfasından kaldırabilirsiniz.", "The place is off the list, but the permission at Google is still there. You can remove it on the security page of your Google account."))); }
        });
    }

    /// Opens the sign-in in the browser and waits for its answer.
    fn ask_google(&mut self, f: &mut PlaceForm) {
        f.problem = None;
        let Some(door) = self.check(drive::app().ok_or_else(|| anyhow::anyhow!("Google Drive")).and_then(drive::SignIn::new)) else { return };
        door.open();
        let m = Arc::new(Meter::default());
        f.asking = Some(m.clone());
        self.later({ let m = m.clone(); move |_| door.wait(&m).map_err(|e| format!("{e:#}")) }, move |ui, r| {
            // Only for the window that asked.
            let Some(Win::Place(f)) = &mut ui.backup.win else { return };
            if !f.asking.as_ref().is_some_and(|x| Arc::ptr_eq(x, &m)) { return; }
            f.asking = None;
            match r { Ok((login, account)) => { (f.google, f.account) = (Some(login), account); } Err(e) => f.problem = Some(e) }
        });
    }

    fn place_window(&mut self, ctx: &egui::Context, f: &mut PlaceForm) -> bool {
        let (mut save, mut close, mut google) = (false, false, false);
        let m = Self::window(ctx, "backupplace", 540.0, |ui| {
            ui.spacing_mut().item_spacing.y = 7.0;
            ui.label(bold(if f.id.is_some() { t("Yeri düzenle", "Edit the place") } else { t("Yedekler nereye gitsin?", "Where should the backups go?") }).size(18.0));
            let room = (ctx.content_rect().height() - 220.0).max(200.0);
            ScrollArea::vertical().id_salt("placebody").max_height(room).auto_shrink([false, true]).show(ui, |ui| ui.add_enabled_ui(!f.busy, |ui| {
                ui.set_width(ui.available_width() - 6.0);
                if f.id.is_none() && f.asking.is_none() {
                    let s3 = (Kind::S3, ico::GLOBE, t("S3 uyumlu depo", "S3-compatible storage"), "Amazon, R2, B2, Wasabi, MinIO");
                    if drive::offered() { cards(ui, &mut f.kind, [(Kind::Folder, ico::FOLDER, t("Klasör", "Folder"), t("Harici disk, OneDrive…", "A drive, OneDrive…")), (Kind::Drive, ico::CLOUD, "Google Drive", t("Hesabınızla bağlanın", "With your account")), (s3.0, s3.1, "S3", s3.3)]); }
                    else { cards(ui, &mut f.kind, [(Kind::Folder, ico::FOLDER, t("Klasör", "Folder"), t("Google Drive, OneDrive, harici disk…", "Google Drive, OneDrive, a drive…")), s3]); }
                }
                match f.kind { Kind::S3 => s3_fields(ui, f), Kind::Folder => folder_fields(ui, f), Kind::Drive => google = drive_fields(ui, f) }
            }));
            failed(ui, &f.problem);
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                save = ui.add_enabled(!f.busy && f.full(), primary(t("Dene ve kaydet", "Test and save")).min_size(vec2(0.0, 34.0))).clicked();
                close = ui.add(plain(t("Vazgeç", "Cancel"))).clicked();
                if f.busy { ui.spinner(); ui.label(t("Küçük bir dosya yazılıp geri okunuyor…", "Writing a small file and reading it back…")); }
            });
        });
        if google { self.ask_google(f); }
        if save {
            (f.busy, f.problem) = (true, None);
            let place = f.place();
            let same = |x: &Target| std::mem::discriminant(&x.place) == std::mem::discriminant(&place);
            let base = f.title();
            let taken = |n: &str| self.backup.info.s.targets.iter().any(|x| x.name == n && Some(&x.id) != f.id.as_ref());
            let kept = self.backup.info.s.targets.iter().find(|x| Some(&x.id) == f.id.as_ref()).filter(|x| same(x)).map(|_| f.name.clone());
            let name = kept.unwrap_or_else(|| (1..).map(|i| if i == 1 { base.clone() } else { format!("{base} {i}") }).find(|n| !taken(n)).unwrap_or(base));
            let login = if f.kind == Kind::Drive { f.google.clone() } else { (f.kind == Kind::S3 && !f.key.trim().is_empty()).then(|| Login { key: f.key.trim().into(), secret: f.secret.trim().into() }) };
            let id = f.id.clone();
            self.later(move |a| (|| core::set_target(&a, &Target { id: match id { Some(i) => i, None => seal::token()? }, name, place }, login))().map_err(|e: anyhow::Error| format!("{e:#}")), |ui, r| {
                ui.backup.turn += 1;
                ui.backup.there = None;
                ui.read_backup();
                match r {
                    Ok(all) => {
                        if matches!(ui.backup.win, Some(Win::Place(_))) { ui.backup.win = None; }
                        ui.toast(t("Yer denendi ve kaydedildi", "The place was tested and saved"));
                        if !all { ui.error = Some(t("Bu anahtar yazıp okuyabiliyor ama silemiyor. Yedekler alınır, eskileri kendiniz temizlemeniz gerekir.", "This key can write and read but not delete. Backups work, but you will have to delete old ones yourself.").into()); }
                    }
                    Err(e) => match &mut ui.backup.win { Some(Win::Place(f)) => (f.busy, f.problem) = (false, Some(e)), _ => ui.error = Some(e) },
                }
            });
        }
        !(close || (m.should_close() && !f.busy))
    }

    fn backup_password_window(&mut self, ctx: &egui::Context, f: &mut PasswordForm) -> bool {
        let (mut save, mut close, mut fresh) = (false, false, false);
        let m = Self::window(ctx, "backuppassword", 500.0, |ui| {
            ui.spacing_mut().item_spacing.y = 8.0;
            ui.label(bold(t("Yedek şifresi", "Backup password")).size(18.0));
            let Some(new) = &mut f.new else {
                hint(ui, t("Yedeklerinizi başka bir bilgisayarda açmak için bu şifre gerekir.", "You need this password to open your backups on another computer."));
                if f.show { password_box(ui, &f.now); } else { password_box(ui, "•••••-•••••-•••••"); }
                ui.horizontal(|ui| {
                    if ui.button(if f.show { t("Gizle", "Hide") } else { t("Göster", "Show") }).clicked() { f.show = !f.show; }
                    if ui.button(t("Kopyala", "Copy")).clicked() { ui.ctx().copy_text(f.now.clone()); }
                    if ui.button(t("Dosyaya kaydet…", "Save to a file…")).clicked() { f.problem = save_password(&f.now); }
                });
                failed(ui, &f.problem);
                ui.add_space(4.0);
                ui.horizontal(|ui| { close = ui.add(primary(t("Kapat", "Close")).min_size(vec2(90.0, 34.0))).clicked(); fresh = ui.add(plain(t("Yeni şifre belirle…", "Set a new one…"))).clicked(); });
                return;
            };
            banner(ui, AMBER, |ui| {
                ui.label(bold(t("Bu şifre kaybolursa yedekler açılamaz", "Without this password the backups cannot be opened")));
                ui.add(Label::new(t("Kimse kurtaramaz, Sunucuk da. Şifreyi bu bilgisayarın dışında bir yere yazın: telefonunuza, şifre yöneticinize ya da kâğıda.", "Nobody can recover it, not even Sunucuk. Keep it somewhere outside this computer: on your phone, in a password manager or on paper.")).wrap());
            });
            if f.own { field(ui, new, t("En az 12 karakter", "At least 12 characters"), f32::INFINITY); } else { password_box(ui, new); }
            ui.horizontal(|ui| {
                if ui.button(t("Kopyala", "Copy")).clicked() { ui.ctx().copy_text(new.clone()); }
                if ui.button(t("Dosyaya kaydet…", "Save to a file…")).clicked() { f.problem = save_password(new); }
                if ui.button(if f.own { t("Benim için üret", "Make one for me") } else { t("Kendim yazayım", "Type my own") }).clicked() { f.own = !f.own; f.kept = false; *new = if f.own { String::new() } else { seal::new_password().unwrap_or_default() }; }
            });
            let weak = seal::weak(new);
            if f.own && !new.is_empty() && let Some(why) = weak { ui.colored_label(readable(ui, RED), why); }
            if !f.now.is_empty() { hint(ui, t("Eski yedekler eski şifreyle açılmaya devam eder, onu da saklayın. Bir sonraki yedeklemede her şey yeni şifreyle yeniden alınır.", "Older backups still need the old password, so keep that too. The next run backs everything up again with the new one.")); }
            ui.checkbox(&mut f.kept, t("Şifreyi bilgisayarımın dışında bir yere kaydettim", "I have kept the password somewhere outside this computer"));
            failed(ui, &f.problem);
            ui.add_space(4.0);
            ui.horizontal(|ui| { save = ui.add_enabled(f.kept && weak.is_none(), primary(t("Kaydet", "Save")).min_size(vec2(90.0, 34.0))).clicked(); close = ui.add(plain(t("Vazgeç", "Cancel"))).clicked(); });
        });
        if fresh { (f.new, f.own, f.kept, f.show) = (seal::new_password().ok(), false, false, false); }
        if save && let Some(new) = &f.new {
            match core::set_password(&self.app.paths, new) {
                Ok(()) => { self.backup.turn += 1; self.read_backup(); self.toast(t("Yedek şifresi kaydedildi", "The backup password was saved")); close = true; }
                Err(e) => f.problem = Some(format!("{e:#}")),
            }
        }
        !(close || m.should_close())
    }

    fn restore_window(&mut self, ctx: &egui::Context) {
        let live = self.backup.job.as_ref().filter(|j| j.restore).map(|j| j.live.clone());
        let (free, log) = (self.busy.is_none() && self.backup.job.is_none(), self.log[self.log.len().saturating_sub(7)..].to_vec());
        let Some(Win::Restore(f)) = &mut self.backup.win else { return };
        let (mut go, mut zip, mut close, mut open) = (false, false, false, None);
        let taken = f.site && f.done.is_none() && live.is_none() && self.app.sites.iter().any(|s| s.name == f.name.trim());
        let m = Self::window(ctx, "backuprestore", 520.0, |ui| {
            ui.spacing_mut().item_spacing.y = 7.0;
            ui.label(bold(if f.done.is_some() { t("Geri yüklendi", "Restored") } else { t("Yedeği geri yükle", "Restore a backup") }).size(18.0));
            ui.add(Label::new(RichText::new(format!("{}  ·  {}", f.title, f.note)).color(tones(ui).dim)).truncate());
            if let Some(n) = &f.done {
                ui.add(Label::new(format!("{n} {}", if f.site { t("projesi, dosyaları ve veritabanıyla hazır.", "is ready with its files and database.") } else { t("veritabanı hazır.", "is ready.") })).wrap());
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    if f.site && ui.add(primary(t("Siteyi aç", "Open the site")).min_size(vec2(0.0, 34.0))).clicked() { open = Some(n.clone()); close = true; }
                    close |= ui.add(plain(t("Kapat", "Close"))).clicked();
                });
                return;
            }
            if let Some(l) = &live {
                let (done, total, stopping) = (l.meter.done.load(Relaxed), l.meter.total.load(Relaxed), l.meter.stop.load(Relaxed));
                row(ui, |ui| { ui.spinner(); ui.add(Label::new(if stopping { t("Durduruluyor…", "Stopping…").to_string() } else { l.text.lock().unwrap().clone() }).truncate()); }, |ui| if ui.add_enabled(!stopping, Button::new(t("Durdur", "Stop"))).clicked() { l.meter.stop.store(true, Relaxed); });
                if total > 0 { ui.add(egui::ProgressBar::new((done as f32 / total as f32).min(1.0)).fill(EMBER)); }
                egui::Frame::new().fill(tones(ui).card).corner_radius(8).inner_margin(10).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.set_min_height(126.0);
                    ui.spacing_mut().item_spacing.y = 3.0;
                    for l in &log { ui.add(Label::new(RichText::new(l.lines().next().unwrap_or("")).monospace().small().color(tones(ui).dim)).truncate()); }
                });
                ui.ctx().request_repaint_after(Duration::from_millis(200));
                return;
            }
            ui.label(if f.site { t("Yeni projenin adı", "Name of the new project") } else { t("Yeni veritabanının adı", "Name of the new database") });
            field(ui, &mut f.name, "", f32::INFINITY);
            if taken { ui.colored_label(readable(ui, RED), t("Bu adda bir proje var. Başka bir ad yazın.", "A project with this name already exists. Choose another name.")); }
            hint(ui, t("Var olan hiçbir şeyin üstüne yazılmaz; yedek, bu adla ayrı olarak kurulur.", "Nothing that exists is overwritten; the backup is set up separately under this name."));
            if f.site && f.node { ui.checkbox(&mut f.npm, t("Gerekirse npm paketlerini kur ve derle", "Install npm packages and build where needed")); }
            if f.ask {
                ui.label(t("Bu yedeğin şifresi", "Password of this backup"));
                secret(ui, &mut f.password, "");
            }
            failed(ui, &f.problem);
            ui.add_space(4.0);
            row(ui, |ui| {
                go = ui.add_enabled(free && !taken && !f.name.trim().is_empty() && !(f.ask && f.password.is_empty()), primary(t("Geri yükle", "Restore")).min_size(vec2(110.0, 34.0))).clicked();
                close = ui.add(plain(t("Vazgeç", "Cancel"))).clicked();
            }, |ui| zip = ui.add_enabled(free && !(f.ask && f.password.is_empty()), plain(t("Zip olarak kaydet…", "Save as zip…"))).on_hover_text(t("İçindekileri şifresiz, sıradan bir zip dosyası olarak verir.", "Gives you the contents as an ordinary, unencrypted zip file.")).clicked());
        });
        if live.is_none() && (close || m.should_close()) { self.backup.win = None; }
        if go { self.restore_backup(); }
        if zip { self.backup_as_zip(); }
        if let Some(n) = open { self.run(&format!("site:{n}")); }
    }
}

fn password_box(ui: &mut egui::Ui, text: &str) {
    egui::Frame::new().fill(ui.visuals().extreme_bg_color).stroke(egui::Stroke::new(1.0, tones(ui).line)).corner_radius(8).inner_margin(12).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.vertical_centered(|ui| ui.add(Label::new(RichText::new(text).monospace().size(16.0)).selectable(true)));
    });
}

/// Says what went wrong.
fn save_password(p: &str) -> Option<String> {
    let f = rfd::FileDialog::new().add_filter("txt", &["txt"]).set_file_name(t("sunucuk-yedek-sifresi.txt", "sunucuk-backup-password.txt")).save_file()?;
    std::fs::write(f, format!("{}\r\n\r\n{p}\r\n", t("Sunucuk yedek şifresi. Yedeklerle aynı yerde saklamayın.", "Sunucuk backup password. Do not keep it next to the backups."))).err().map(|e| e.to_string())
}

fn folder_fields(ui: &mut egui::Ui, f: &mut PlaceForm) {
    if !f.found.is_empty() {
        ui.label(t("Bu bilgisayarda bulunanlar", "Found on this computer"));
        ui.horizontal_wrapped(|ui| for (n, p) in &f.found { if ui.add(Button::selectable(PathBuf::from(&f.path) == *p, *n).frame_when_inactive(true).min_size(vec2(0.0, 30.0))).on_hover_text(p.display().to_string()).clicked() { f.path = p.display().to_string(); } });
    }
    ui.label(t("Klasör", "Folder"));
    ui.horizontal(|ui| {
        let w = ui.available_width() - 88.0;
        field(ui, &mut f.path, "", w);
        if ui.add(Button::new(t("Seç…", "Choose…")).min_size(vec2(80.0, 32.0))).clicked() && let Some(p) = rfd::FileDialog::new().pick_folder() { f.path = p.display().to_string(); }
    });
    hint(ui, t("İçinde Sunucuk adında bir klasör açılır. Eşitleme programının klasörünü seçerseniz yedekler buluta kendiliğinden çıkar.", "A folder named Sunucuk is made inside. If you choose the folder of a sync program, the backups reach the cloud on their own."));
}

/// True when the browser should be opened.
fn drive_fields(ui: &mut egui::Ui, f: &mut PlaceForm) -> bool {
    let mut go = false;
    if let Some(m) = f.asking.clone() {
        ui.add_space(4.0);
        row(ui, |ui| { ui.spinner(); ui.add(Label::new(t("Tarayıcıda Google'a giriş yapıp izin vermeniz bekleniyor…", "Waiting for you to sign in and agree in the browser…")).truncate()); }, |ui| if ui.button(t("Bağlanmaktan vazgeç", "Stop waiting")).clicked() { m.stop.store(true, Relaxed); f.asking = None; });
        hint(ui, t("Tarayıcı açılmadıysa vazgeçip yeniden deneyin.", "If the browser did not open, stop and try again."));
        return false;
    }
    let on = f.google.is_some() || f.id.is_some();
    ui.add_space(4.0);
    row(ui, |ui| {
        Mark::Icon(ico::CLOUD, EMBER).show(ui, 18.0);
        let text = if !on { t("Henüz bağlı değil", "Not connected yet") } else if f.account.is_empty() { t("Google hesabı bağlı", "Google account connected") } else { &f.account };
        ui.add(Label::new(bold(text).size(14.0)).truncate());
    }, |ui| {
        go = if on { ui.button(t("Yeniden bağlan", "Connect again")).clicked() } else { ui.add(primary(t("Google ile bağlan", "Connect with Google")).min_size(vec2(0.0, 32.0))).clicked() };
    });
    if f.google.is_some() { ui.colored_label(readable(ui, GREEN), t("Bağlandı. Şimdi deneyip kaydedin.", "Connected. Now try and save.")); }
    hint(ui, t("Giriş kendi tarayıcınızda yapılır; Sunucuk Google parolanızı görmez. Yalnız kendi yüklediği dosyalara erişebilir, Drive'ınızdaki başka hiçbir şeyi göremez. Yedekler Sunucuk adlı bir klasöre gider.",
        "You sign in in your own browser; Sunucuk never sees your Google password. It can only use the files it uploaded itself and nothing else in your Drive. The backups go to a folder named Sunucuk."));
    go
}

fn s3_fields(ui: &mut egui::Ui, f: &mut PlaceForm) {
    ui.label(t("Hizmet", "Service"));
    ui.horizontal_wrapped(|ui| for i in 0..=SERVICES.len() {
        let name = SERVICES.get(i).map_or(t("Diğer", "Other"), |s| s.0);
        if ui.add(Button::selectable(f.service == i, name).frame_when_inactive(true).min_size(vec2(0.0, 30.0))).clicked() && f.service != i { f.service = i; f.part = SERVICES.get(i).map_or("", |s| s.3).into(); }
    });
    if let Some(s) = SERVICES.get(f.service) {
        ui.label(if s.1 == "region" { t("Bölge", "Region") } else { t("Hesap kimliği (Account ID)", "Account ID") });
        field(ui, &mut f.part, s.3, f32::INFINITY);
    } else {
        ui.label(t("Adres", "Address"));
        field(ui, &mut f.address, "https://s3.example.com", f32::INFINITY);
        ui.label(t("Bölge (bilmiyorsanız boş bırakın)", "Region (leave empty if unsure)"));
        field(ui, &mut f.region, "us-east-1", f32::INFINITY);
    }
    ui.spacing_mut().item_spacing.x = 8.0;
    let half = (ui.available_width() - 8.0) / 2.0;
    ui.horizontal(|ui| {
        ui.vertical(|ui| { ui.set_width(half); ui.label(t("Kova (bucket)", "Bucket")); field(ui, &mut f.bucket, "", half); });
        ui.vertical(|ui| { ui.set_width(half); ui.label(t("Kova içindeki klasör", "Folder in the bucket")); field(ui, &mut f.prefix, t("isteğe bağlı", "optional"), half); });
    });
    ui.label(t("Erişim anahtarı (Access key ID)", "Access key ID"));
    let kept = if f.id.is_some() { t("boş bırakırsanız eskisi kalır", "leave empty to keep the old one") } else { "" };
    field(ui, &mut f.key, kept, f32::INFINITY);
    ui.label(t("Gizli anahtar (Secret access key)", "Secret access key"));
    secret(ui, &mut f.secret, kept);
    hint(ui, t("Yalnız bu kovaya yetkili bir anahtar açın. Anahtar, Windows hesabınıza kilitlenerek saklanır; hiçbir ayar dosyasına düz yazılmaz.", "Create a key that can use only this bucket. It is kept locked to your Windows account and never written as plain text."));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_go_back_into_the_form() {
        for (i, s) in SERVICES.iter().enumerate() {
            let mut f = PlaceForm::new();
            (f.kind, f.service, f.part, f.bucket) = (Kind::S3, i, "abc-1".into(), "kova".into());
            let place = f.place();
            let back = PlaceForm::of(&Target { id: "x".into(), name: s.0.into(), place: place.clone() });
            assert_eq!((back.service, back.part.as_str(), back.place()), (i, "abc-1", place));
        }
        let own = Place::S3 { endpoint: "https://minio.ev:9000".into(), region: "tr-1".into(), bucket: "kova".into(), prefix: String::new() };
        let back = PlaceForm::of(&Target { id: "x".into(), name: "kova".into(), place: own.clone() });
        assert_eq!((back.service, back.place()), (SERVICES.len(), own));
        let google = Place::Drive { account: "a@example.com".into() };
        let back = PlaceForm::of(&Target { id: "x".into(), name: "Google Drive".into(), place: google.clone() });
        assert_eq!((back.place(), back.full()), (google, false), "nothing to save before connecting again");
    }
}
