//! Window that moves projects and databases over from Laragon, and the notice on the dashboard that leads to it.
use super::{Msg, Ui, kit::{chip, hairline, readable, size_text}, pages::row, sites::{logo, mark}, theme::*};
use eframe::egui::{self, Align, Button, Checkbox, Label, Layout, Rect, RichText, ScrollArea, Sense, TextEdit, vec2};
use std::{collections::{BTreeMap, BTreeSet}, path::PathBuf, sync::{Arc, atomic::{AtomicBool, Ordering::SeqCst}}, time::{Duration, Instant}};
use sunucuk::{i18n::t, import, laragon::{self, Laragon, Link, Outcome, Pick}, quickapp, win};

/// A project in the list: taken along, with its database, under this name.
struct Line { on: bool, db: bool, name: String }

/// What the drive and Laragon's servers say about a choice, asked in the background.
#[derive(Default)]
struct Look { problem: Option<String>, free: u64 }

#[derive(Default)]
pub struct State {
    /// The Laragon on this computer; None until it was looked for.
    found: Option<Option<PathBuf>>,
    asked: bool,
    open: bool,
    path: Option<PathBuf>,
    /// Goes up with every folder, so an answer about an earlier one is dropped.
    turn: u32,
    data: Option<Result<Arc<Laragon>, String>>,
    lines: Vec<Line>,
    /// Ticks of `Laragon::databases` that belong to no project.
    dbs: Vec<bool>,
    /// Ticks the user changed; without one a higher limit is taken over and a lower one is not.
    php: BTreeMap<&'static str, bool>,
    npm: bool,
    node: bool,
    /// Folders in the projects folder, in small letters.
    here: BTreeSet<String>,
    look: Look,
    looked: Option<(Pick, Instant)>,
    /// Set to stop the move; None when there is none.
    stop: Option<Arc<AtomicBool>>,
    result: Option<Result<Vec<Outcome>, String>>,
}

/// Quiet text on one line, whole in the tooltip.
fn small(ui: &mut egui::Ui, s: &str, color: egui::Color32) -> egui::Response { ui.add(Label::new(RichText::new(s).size(12.5).color(color)).truncate()) }

/// Draws into a part of a line that was allocated before.
fn cell(ui: &mut egui::Ui, id: impl std::hash::Hash + std::fmt::Debug, r: Rect, add: impl FnOnce(&mut egui::Ui)) {
    let mut u = ui.new_child(egui::UiBuilder::new().id_salt(id).max_rect(r).layout(Layout::left_to_right(Align::Center)));
    u.shrink_clip_rect(r.expand(2.0));
    add(&mut u);
}

fn db_size(n: u64) -> String { if n == 0 { t("boş", "empty").into() } else { size_text(n) } }

/// Tick box with a name that is cut when it is long, and a size after it.
fn tick(ui: &mut egui::Ui, on: &mut bool, can: bool, name: &str, size: &str) -> egui::Response {
    let side = ui.painter().layout_no_wrap(size.into(), egui::FontId::proportional(12.5), tones(ui).dim).size().x + 12.0;
    let resp = ui.allocate_ui(vec2((ui.available_width() - side).max(40.0), 24.0), |ui| {
        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
        ui.add_enabled(can, Checkbox::new(on, name))
    }).inner;
    small(ui, size, tones(ui).dim);
    resp
}

impl Ui {
    /// Offers the move to people who have a Laragon and next to nothing here.
    pub fn laragon_notice(&mut self, ui: &mut egui::Ui) {
        if self.app.config.laragon_hidden || self.app.sites.len() > 2 { return; }
        if !std::mem::replace(&mut self.move_in.asked, true) { self.later(|_| laragon::find().into_iter().next(), |ui, f| ui.move_in.found = Some(f)); }
        let Some(Some(path)) = self.move_in.found.clone() else { return };
        let (mut go, mut hide) = (false, false);
        banner(ui, EMBER, |ui| row(ui, |ui| {
            let (r, _) = ui.allocate_exact_size(vec2(20.0, 24.0), Sense::hover());
            paint_icon(ui.painter(), r.center(), ico::DOWNLOAD, 15.0, EMBER);
            ui.label(bold(t("Laragon bulundu", "Laragon found"))).on_hover_text(path.display().to_string());
        }, |ui| {
            hide = icon_button(ui, ico::CLOSE, "", false, vec2(0.0, 0.0)).on_hover_text(t("Bir daha gösterme", "Do not show again")).clicked();
            go = ui.add(primary(t("Taşı…", "Move…"))).clicked();
            let text = t("Projelerinizi ve veritabanlarınızı buraya kopyalayabilirsiniz.", "You can copy your projects and databases over.");
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| ui.add(Label::new(text).truncate()));
        }));
        if go { self.open_laragon(Some(path)); }
        if hide { self.app.config.laragon_hidden = true; self.save(); self.toast(t("Yeni proje penceresinden yine açabilirsiniz", "You can still open it from the new project window")); }
    }

    /// Opens the window; without a folder it looks for a Laragon itself. A move under way or its result stays.
    pub fn open_laragon(&mut self, path: Option<PathBuf>) {
        self.move_in.open = true;
        if self.move_in.stop.is_some() || (path.is_none() && self.move_in.result.is_some()) { return; }
        match path.or_else(|| self.move_in.path.clone()).or_else(|| self.move_in.found.clone().flatten()) {
            Some(p) => self.inspect_laragon(p),
            None => self.later(|_| laragon::find().into_iter().next(), |ui, f| {
                ui.move_in.found = Some(f.clone());
                if ui.move_in.path.is_none() && let Some(p) = f { ui.inspect_laragon(p); }
            }),
        }
    }

    fn inspect_laragon(&mut self, path: PathBuf) {
        let s = &mut self.move_in;
        s.turn += 1;
        (s.path, s.data, s.result, s.looked, s.look) = (Some(path.clone()), None, None, None, Look::default());
        let turn = s.turn;
        self.later(move |app| {
            let here = std::fs::read_dir(app.config.www(&app.paths)).into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().to_lowercase()).collect();
            (laragon::inspect(&app, &path).map(Arc::new).map_err(|e| format!("{e:#}")), here, import::has_node(&app))
        }, move |ui, (r, here, node)| {
            let s = &mut ui.move_in;
            if s.turn != turn { return; }
            if let Ok(l) = &r {
                let readable = |p: &laragon::Project| !matches!(p.link, Link::At(d) if !l.databases[d].readable);
                s.lines = l.projects.iter().map(|p| Line { on: !p.taken && p.part().is_none(), db: matches!(p.link, Link::At(_)) && readable(p), name: p.target.clone() }).collect();
                s.dbs = vec![false; l.databases.len()];
                s.php.clear();
                s.path = Some(l.root.clone());
            }
            (s.here, s.node, s.npm, s.data) = (here, node, node, Some(r));
        });
    }

    pub fn moving(&self) -> bool { self.move_in.stop.is_some() }

    /// Asks a running move to end, and tells when it has.
    pub fn stop_laragon(&self) -> Option<Arc<AtomicBool>> { self.move_in.stop.clone().inspect(|s| s.store(true, SeqCst)) }

    pub fn laragon_window(&mut self, ctx: &egui::Context) {
        if !self.move_in.open { return; }
        let screen = ctx.content_rect();
        let width = (screen.width() - 70.0).min(820.0);
        let mut close = false;
        let m = Self::window(ctx, "laragon", width, |ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            let moving = self.move_in.stop.is_some();
            row(ui, |ui| { ui.label(bold(t("Laragon'dan taşı", "Move from Laragon")).size(18.0)); }, |ui| if !moving { close |= icon_button(ui, ico::CLOSE, "", false, vec2(0.0, 0.0)).on_hover_text(t("Kapat", "Close")).clicked(); });
            // What is left for the list between the fixed parts.
            let room = screen.height() - 84.0;
            if moving { self.laragon_progress(ui, room); }
            else if self.move_in.result.is_some() { close |= self.laragon_result(ui, room); }
            else { self.laragon_choice(ui, room); }
        });
        if (close || m.should_close()) && self.move_in.stop.is_none() {
            self.move_in.open = false;
            self.move_in.result = None;
        }
    }

    fn laragon_choice(&mut self, ui: &mut egui::Ui, room: f32) {
        let top = ui.cursor().top();
        dim(ui, t("Her şey kopyalanır. Laragon'daki dosyalar ve veritabanları olduğu gibi kalır.", "Everything is copied. The files and databases in Laragon stay as they are."));
        let (mut pick, mut again) = (None, false);
        row(ui, |ui| {
            let (r, _) = ui.allocate_exact_size(vec2(20.0, 24.0), Sense::hover());
            paint_icon(ui.painter(), r.center(), ico::FOLDER, 15.0, EMBER);
            let w = ui.available_width() - 230.0;
            ui.allocate_ui(vec2(w.max(80.0), 24.0), |ui| ui.add(Label::new(RichText::new(self.move_in.path.as_ref().map_or(t("Laragon klasörü", "Laragon folder").into(), |p| p.display().to_string())).monospace().size(12.5)).truncate()));
        }, |ui| {
            again = ui.add_enabled_ui(self.move_in.path.is_some(), |ui| icon_button(ui, ico::REFRESH, "", false, vec2(0.0, 0.0)).on_hover_text(t("Yeniden bak", "Look again")).clicked()).inner;
            if ui.button(t("Klasör seç…", "Choose folder…")).clicked() { pick = rfd::FileDialog::new().pick_folder(); }
        });
        if again { pick = self.move_in.path.clone(); }
        if let Some(p) = pick { self.inspect_laragon(p); }
        if self.move_in.path.is_none() {
            if matches!(self.move_in.found, Some(None)) { ui.label(t("Bu bilgisayarda Laragon bulunamadı. İçinde laragon.exe olan klasörü seçin.", "No Laragon was found on this computer. Choose the folder that has laragon.exe in it.")); } else { ui.spinner(); }
            return;
        }
        let l = match &self.move_in.data {
            None => { ui.horizontal(|ui| { ui.spinner(); ui.label(t("İnceleniyor…", "Looking inside…")); }); return; }
            Some(Err(e)) => { ui.colored_label(RED, e); return; }
            Some(Ok(l)) => l.clone(),
        };
        if l.projects.is_empty() && l.databases.is_empty() { ui.label(t("Bu Laragon'da proje ya da veritabanı yok.", "This Laragon has no projects or databases.")); return; }
        let chosen: Vec<usize> = self.move_in.lines.iter().enumerate().filter(|(_, x)| x.on).map(|(i, _)| i).collect();
        let changes = l.php_changes(&self.app, &chosen);
        let used = ui.cursor().top() - top;
        ScrollArea::vertical().auto_shrink([false, true]).max_height((room - used - 172.0).max(110.0)).show(ui, |ui| {
            ui.set_width(ui.available_width() - 14.0);
            self.laragon_projects(ui, &l);
            let free: Vec<usize> = (0..l.databases.len()).filter(|i| l.databases[*i].projects.is_empty()).collect();
            if !free.is_empty() {
                ui.add_space(6.0);
                let can: Vec<usize> = free.iter().copied().filter(|i| l.databases[*i].readable).collect();
                let all = can.iter().all(|i| self.move_in.dbs[*i]);
                row(ui, |ui| { ui.label(bold(t("Diğer veritabanları", "Other databases"))); }, |ui| if ui.add_enabled(!can.is_empty(), Button::new(if all { t("Hiçbiri", "None") } else { t("Hepsi", "All") }).small()).clicked() { for i in &can { self.move_in.dbs[*i] = !all; } });
                hairline(ui);
                let w = (ui.available_width() - 16.0) / 3.0;
                for three in free.chunks(3) {
                    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::hover());
                    for (n, i) in three.iter().enumerate() {
                        let d = &l.databases[*i];
                        cell(ui, ("db", i), Rect::from_min_size(r.min + vec2(n as f32 * (w + 8.0), 0.0), vec2(w, r.height())), |ui| {
                            tick(ui, &mut self.move_in.dbs[*i], d.readable, &d.name, &db_size(d.size)).on_hover_text(&d.name).on_disabled_hover_text(laragon::unreadable());
                        });
                    }
                }
            }
            if let Some(p) = l.php.as_ref().filter(|_| !changes.is_empty()) {
                ui.add_space(6.0);
                ui.label(bold(format!("{} (PHP {})", t("PHP ayarları", "PHP settings"), p.version))).on_hover_text(t("Taşınan projelerin kullandığı PHP sürümlerine yazılır.", "Written to the PHP versions the moved projects use."));
                hairline(ui);
                for c in &changes {
                    let mut on = self.move_in.php.get(c.key).copied().unwrap_or(c.higher);
                    ui.horizontal(|ui| {
                        if ui.checkbox(&mut on, format!("{} = {}", c.key, c.theirs)).changed() { self.move_in.php.insert(c.key, on); }
                        dim(ui, format!("{} {}", t("şu an burada", "here:"), c.ours));
                    });
                }
            }
            if !l.others.is_empty() { ui.add_space(4.0); small(ui, &format!("{} {}", t("Boş klasörler alınmaz:", "Empty folders are left out:"), l.others.join(", ")), tones(ui).dim).on_hover_text(l.others.join("\n")); }
        });
        hairline(ui);

        let s = &mut self.move_in;
        let mut pick = Pick { projects: s.lines.iter().enumerate().filter(|(_, x)| x.on).map(|(i, x)| (i, x.name.clone(), x.db)).collect(), databases: (0..s.dbs.len()).filter(|i| s.dbs[*i]).collect(), ..Default::default() };
        pick.php = changes.iter().filter(|c| s.php.get(c.key).copied().unwrap_or(c.higher)).map(|c| c.key).collect();
        let build = pick.projects.iter().any(|p| { let p = &l.projects[p.0].plan; p.framework == "Laravel" && p.npm && !p.built });
        if build && s.node { ui.checkbox(&mut s.npm, t("npm paketlerini kur ve ön yüzü derle", "Install npm packages and build the front end")); }
        pick.npm = s.npm;
        if s.looked.as_ref().is_none_or(|(p, at)| *p != pick || at.elapsed() > Duration::from_secs(2)) {
            s.looked = Some((pick.clone(), Instant::now()));
            let (l, pick, turn) = (l.clone(), pick.clone(), s.turn);
            self.later(move |app| Look { problem: l.problem(&pick).or_else(|| laragon::check_room(&app, &l, &pick).err().map(|e| e.to_string())), free: win::disk(&app.paths.root).map_or(0, |d| d.0) }, move |ui, look| if ui.move_in.turn == turn { ui.move_in.look = look; });
        }
        ui.ctx().request_repaint_after(Duration::from_millis(2100));

        let (stays, peak) = l.room(&pick);
        let nothing = pick.projects.is_empty() && pick.databases.is_empty();
        let count = |n: usize, one: &str, many: &str| format!("{n} {}", if n == 1 { one } else { many });
        let what = format!("{}, {}", count(pick.projects.len(), t("proje", "project"), t("proje", "projects")), count(l.picked(&pick).len(), t("veritabanı", "database"), t("veritabanı", "databases")));
        // The full copy of the data is there for a moment only, which has to be said before it fills a drive.
        let room = format!("{} {} · {} {} · {} {}", t("Kaplayacağı yer:", "Takes up:"), size_text(stays), t("Taşırken gereken:", "Needed while moving:"), size_text(peak), t("Boş alan:", "Free:"), if self.move_in.look.free == 0 { "…".into() } else { size_text(self.move_in.look.free) });
        let mut notes = vec![];
        if !l.picked(&pick).is_empty() && !self.sql_up() { notes.push(t("Sunucuk'un veritabanı sunucusu başlatılır ve açık kalır.", "Sunucuk's database server is started and stays on.").to_string()); }
        let missing: BTreeSet<String> = pick.projects.iter().filter(|p| l.projects[p.0].plan.need.installed(&self.app).is_none()).map(|p| l.projects[p.0].plan.need.label()).collect();
        if !missing.is_empty() { notes.push(format!("{} {}", missing.into_iter().collect::<Vec<_>>().join(", "), t("indirilir.", "will be downloaded."))); }
        if build && !(pick.npm && self.move_in.node) { notes.push(import::no_front_end().into()); }
        if notes.is_empty() { notes.push(t("Çalışan projeleriniz etkilenmez.", "Your running projects are not affected.").into()); }
        let notes = notes.join(" ");
        ui.horizontal(|ui| { ui.label(bold(what)); small(ui, &room, tones(ui).dim).on_hover_text(&room); });
        // One line each, so the window keeps its height while things are ticked.
        match self.move_in.look.problem.clone().filter(|_| !nothing) {
            Some(why) => { ui.add(Label::new(RichText::new(&why).color(readable(ui, AMBER))).wrap()).on_hover_text(&why); }
            None => { small(ui, &notes, tones(ui).dim).on_hover_text(&notes); }
        }
        let names_ok = self.move_in.lines.iter().filter(|x| x.on).all(|x| self.laragon_name(x).is_none());
        let ok = !nothing && names_ok && self.move_in.look.problem.is_none() && self.busy.is_none() && self.download.is_none();
        let r = ui.add_enabled_ui(ok, |ui| ui.add_sized(vec2(ui.available_width(), 36.0), primary(t("Kopyala", "Copy")))).inner;
        let r = r.on_disabled_hover_text(if nothing { t("Önce proje ya da veritabanı seçin", "Tick a project or a database first") } else if !names_ok { t("Kırmızı adları düzeltin", "Correct the names in red") } else if self.busy.is_some() { t("Süren iş bitsin", "Another job is running") } else { t("Önce yukarıdaki sorunu giderin", "Fix the problem above first") });
        if r.clicked() { self.move_laragon(l, pick); }
    }

    /// Why a name cannot be used.
    fn laragon_name(&self, x: &Line) -> Option<&'static str> {
        if !quickapp::valid_name(&x.name) { return Some(t("Yalnızca a-z, 0-9 ve - olabilir.", "Only a-z, 0-9 and - are allowed.")); }
        if self.move_in.here.contains(&x.name) { return Some(t("Bu adda bir klasör zaten var.", "A folder with this name already exists.")); }
        (self.move_in.lines.iter().filter(|o| o.on && o.name == x.name).count() > 1).then(|| t("Bu ad iki kez kullanılmış.", "This name is used twice."))
    }

    fn laragon_projects(&mut self, ui: &mut egui::Ui, l: &Laragon) {
        if l.projects.is_empty() { return; }
        let w = ui.available_width();
        let (name, db) = ((w * 0.40).round(), (w * 0.32).round());
        let all = self.move_in.lines.iter().all(|x| x.on);
        let (r, _) = ui.allocate_exact_size(vec2(w, 24.0), Sense::hover());
        let part = |r: Rect, x: f32, w: f32| Rect::from_min_size(r.min + vec2(x, 0.0), vec2(w, r.height()));
        cell(ui, "h1", part(r, 0.0, name - 8.0), |ui| {
            let mut on = all;
            if ui.checkbox(&mut on, bold(format!("{} ({})", t("Projeler", "Projects"), l.projects.len()))).on_hover_text(t("Hepsini seç ya da bırak", "Tick or untick all")).changed() { for x in &mut self.move_in.lines { x.on = on; } }
        });
        cell(ui, "h2", part(r, name, db - 8.0), |ui| { small(ui, t("Veritabanı", "Database"), tones(ui).dim); });
        cell(ui, "h3", part(r, name + db, w - name - db), |ui| { small(ui, t("Buradaki adı", "Its name here"), tones(ui).dim); });
        hairline(ui);
        for (i, p) in l.projects.iter().enumerate() {
            let wrong = Some(&self.move_in.lines[i]).filter(|x| x.on).and_then(|x| self.laragon_name(x));
            let (r, _) = ui.allocate_exact_size(vec2(w, 44.0), Sense::hover());
            cell(ui, ("p", i), part(r, 0.0, name - 8.0), |ui| {
                let c = ui.checkbox(&mut self.move_in.lines[i].on, "");
                c.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, self.move_in.lines[i].on, &p.name));
                mark(ui, logo(p.plan.framework));
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 1.0;
                    ui.add_space(4.0);
                    ui.add(Label::new(bold(&p.name)).truncate()).on_hover_text(p.dir.display().to_string());
                    let kind = if p.unknown { t("Klasör", "Folder").to_string() } else { format!("{} {}", p.plan.framework, p.plan.version.as_deref().unwrap_or("")).trim_end().to_string() };
                    let mut facts = vec![kind];
                    if !p.unknown && p.plan.framework != "PHP" { facts.push(p.plan.need.label()); }
                    facts.push(size_text(p.size));
                    let facts = facts.join(" · ");
                    let note = if p.taken { Some(t("Bu adda bir proje burada zaten var; seçerseniz yeni adıyla yanına kopyalanır.", "A project with this name is already here. If you tick it, it is copied alongside under the new name.").to_string()) }
                        else { p.part().map(|s| format!("{} {s}", t("Yalnızca projenin bulunduğu alt klasör alınır:", "Only the subfolder that holds the project is copied:"))) };
                    match note {
                        Some(n) => { small(ui, &format!("{} · {facts}", if p.taken { t("burada var", "already here") } else { t("alt klasör", "subfolder") }), readable(ui, AMBER)).on_hover_text(n); }
                        None => { small(ui, &facts, tones(ui).dim).on_hover_text(&facts); }
                    }
                });
            });
            cell(ui, ("d", i), part(r, name, db - 8.0), |ui| match &p.link {
                Link::None => { small(ui, "–", tones(ui).dim); }
                Link::Sqlite => { small(ui, t("SQLite, projeyle gelir", "SQLite, comes with the project"), tones(ui).dim); }
                Link::At(d) => {
                    let (d, on) = (&l.databases[*d], self.move_in.lines[i].on);
                    let why = if p.guess { t("Projenin ayar dosyası bulunamadı; veritabanı, adı klasörle aynı olduğu için önerildi.", "No settings file was found; this database is offered because it has the folder's name.") } else { t("Projenin ayar dosyasında bu veritabanı yazıyor.", "The project's settings name this database.") };
                    tick(ui, &mut self.move_in.lines[i].db, on && d.readable, &d.name, &db_size(d.size)).on_hover_text(format!("{}\n{why}", d.name)).on_disabled_hover_text(if d.readable { &d.name } else { laragon::unreadable() });
                }
                Link::Missing(n) => { small(ui, &format!("{n}: {}", t("Laragon'da yok", "not in Laragon")), readable(ui, AMBER)).on_hover_text(t("Projenin ayarında bu veritabanı yazıyor ama Laragon'da böyle bir veritabanı yok.", "The project's settings name this database, but Laragon has no such database.")); }
                Link::Elsewhere(n) => { small(ui, &format!("{n}: {}", t("başka sunucuda", "another server")), readable(ui, AMBER)).on_hover_text(t("Bu veritabanı Laragon'ın MySQL'inde değil, taşınmaz. Projenin ayarı yeni kopyada kontrol edilmeli.", "This database is not in Laragon's MySQL and is not moved. Check the settings of the new copy.")); }
            });
            cell(ui, ("n", i), part(r, name + db, w - name - db), |ui| {
                let x = &mut self.move_in.lines[i];
                let mut edit = TextEdit::singleline(&mut x.name).desired_width(ui.available_width() - 20.0).margin(vec2(8.0, 6.0));
                if wrong.is_some() { edit = edit.text_color(readable(ui, RED)); }
                let resp = ui.add_enabled(x.on, edit);
                match wrong { Some(why) => resp.on_hover_text(why), None => resp };
            });
            if let Some(why) = wrong { ui.colored_label(readable(ui, RED), format!("{}: {why}", p.name)); }
            hairline(ui);
        }
    }

    fn move_laragon(&mut self, l: Arc<Laragon>, pick: Pick) {
        if self.busy.is_some() { return; }
        let stop = Arc::new(AtomicBool::new(false));
        self.move_in.stop = Some(stop.clone());
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        self.job(Some(t("Laragon'dan taşınıyor…", "Moving from Laragon…")), None, move |mut a, _| {
            let m = std::sync::Mutex::new(tx.clone());
            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| laragon::run(&mut a, &l, &pick, &stop, &|s| { let _ = m.lock().unwrap().send(Msg::Log(s)); ctx.request_repaint_of(egui::ViewportId::ROOT); })))
                .unwrap_or_else(|_| Err(anyhow::anyhow!("{}", t("Beklenmeyen hata", "Unexpected error")))).map_err(|e| format!("{e:#}"));
            let _ = tx.send(Msg::Then(Box::new(move |ui| { ui.move_in.stop = None; ui.move_in.result = Some(r); ui.form.dbs = None; ui.dbs_asked = false; if !ui.move_in.open { ui.toast(t("Laragon'dan taşıma bitti", "The move from Laragon has ended")); } })));
            Ok(())
        });
    }

    fn laragon_progress(&mut self, ui: &mut egui::Ui, room: f32) {
        let stopping = self.move_in.stop.as_ref().is_some_and(|s| s.load(SeqCst));
        row(ui, |ui| { ui.spinner(); ui.label(bold(if stopping { t("Durduruluyor…", "Stopping…") } else { t("Kopyalanıyor…", "Copying…") })); }, |ui| {
            if ui.add_enabled(!stopping, Button::new(t("Durdur", "Stop"))).on_hover_text(t("Sıradaki proje biter, kalanlar alınmaz. Taşınanlar yerinde kalır.", "The current project is finished and the rest is left out. What has been moved stays.")).clicked() { self.stop_laragon(); }
        });
        dim(ui, t("Büyük projeler ve veritabanları birkaç dakika sürebilir.", "Large projects and databases can take a few minutes."));
        let n = ((room - 110.0) / 18.0).clamp(6.0, 16.0) as usize;
        let from = self.log.len().saturating_sub(n);
        egui::Frame::new().fill(tones(ui).card).corner_radius(8).inner_margin(10).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.set_min_height(n as f32 * 18.0);
            ui.spacing_mut().item_spacing.y = 3.0;
            for l in &self.log[from..] { ui.add(Label::new(RichText::new(l.lines().next().unwrap_or("")).monospace().small().color(tones(ui).dim)).truncate()); }
        });
    }

    /// True once the window can go.
    fn laragon_result(&mut self, ui: &mut egui::Ui, room: f32) -> bool {
        let (mut open, mut again, mut close) = (None, false, false);
        match &self.move_in.result {
            Some(Err(e)) => { banner(ui, RED, |ui| ui.add(Label::new(e).wrap())); dim(ui, t("Hiçbir şey taşınmadı.", "Nothing was moved.")); }
            Some(Ok(list)) => {
                let failed = list.iter().filter(|o| o.state == laragon::State::Failed).count();
                ui.label(bold(match failed { 0 => t("Taşıma bitti.", "The move is done.").to_string(), n if n == list.len() => t("Hiçbiri taşınamadı.", "None of it could be moved.").into(), n => format!("{} {n} {}", t("Taşıma bitti,", "The move is done,"), t("tanesi taşınamadı.", "could not be moved.")) }).size(15.0));
                ScrollArea::vertical().max_height((room - 190.0).max(140.0)).show(ui, |ui| for o in list {
                    let (text, color) = match o.state { laragon::State::Ok => (t("Tamam", "Done"), GREEN), laragon::State::Partly => (t("Eksik var", "Incomplete"), AMBER), laragon::State::Failed => (t("Taşınamadı", "Failed"), RED) };
                    row(ui, |ui| {
                        chip(ui, text, color);
                        let w = ui.available_width() - 90.0;
                        ui.allocate_ui(vec2(w, 24.0), |ui| ui.add(Label::new(bold(o.site.as_ref().filter(|s| **s != o.name).map_or(o.name.clone(), |s| format!("{} → {s}", o.name)))).truncate()));
                    }, |ui| if let Some(s) = &o.site && ui.add_enabled(self.busy.is_none(), Button::new(t("Aç", "Open"))).clicked() { open = Some(s.clone()); });
                    if !o.note.is_empty() { dim(ui, &o.note); }
                    hairline(ui);
                });
                dim(ui, t("Laragon olduğu gibi duruyor. Kaldırmadan önce projelerinizi burada deneyin.", "Laragon is unchanged. Try your projects here before you remove it."));
            }
            None => {}
        }
        if !self.status.hosts_ok && matches!(self.move_in.result, Some(Ok(_))) {
            let mut hosts = false;
            banner(ui, AMBER, |ui| row(ui, |ui| { ui.add(Label::new(t("Yeni adreslerin açılması için hosts dosyası güncellenmeli.", "The hosts file has to be updated for the new addresses.")).truncate()); }, |ui| hosts = ui.add_enabled(self.busy.is_none(), Button::new(t("Güncelle", "Update"))).clicked()));
            if hosts { self.apply_hosts(); }
        }
        ui.horizontal(|ui| {
            close = ui.add(primary(t("Kapat", "Close")).min_size(vec2(110.0, 34.0))).clicked();
            again = ui.add(Button::new(t("Listeye dön", "Back to the list")).min_size(vec2(120.0, 34.0))).clicked();
        });
        if let Some(s) = open { self.run(&format!("site:{s}")); }
        if again && let Some(p) = self.move_in.path.clone() { self.inspect_laragon(p); }
        close
    }
}
