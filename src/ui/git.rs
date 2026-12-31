//! Window for one project's Git: the first way to GitHub in three steps, later status, commit, pull, push and branches.
//! The repository is read when the window opens and after each action, never in the background.
use super::{Page, Ui, kit::*, lara_side::{cut, menu_item}, pages::row, theme::*};
use eframe::egui::{self, Align, Color32, FontId, Layout, RichText, ScrollArea, Sense, Stroke, StrokeKind, pos2, vec2};
use std::{collections::BTreeSet, path::PathBuf, sync::{Arc, Mutex, atomic::{AtomicBool, Ordering::Relaxed}}, time::Duration};
use sunucuk::{env, git::{self, Change, Git, Kind, Look, Order, Plan, Refused, Repo, Risk, Target}, i18n::t, win};

const NEW_REPO: &str = "https://github.com/new";

#[derive(Default)]
pub struct State { open: bool, win: Option<Win> }

enum Seen { NoGit, Failed(String), Look(Look) }

struct Win {
    name: String, dir: PathBuf, framework: &'static str,
    seen: Option<Seen>,
    trusted: Vec<String>,
    /// Text of what is running.
    busy: Option<Arc<Mutex<String>>>,
    stop: Arc<AtomicBool>,
    problem: Option<String>,
    /// What just went well, and a page to open.
    good: Option<(String, Option<String>)>,
    /// Changed files the user unticked.
    off: BTreeSet<String>,
    /// Risky files that go along anyway.
    accept: BTreeSet<String>,
    message: String,
    author: (String, String),
    /// The two fields are shown and count.
    own_author: bool,
    repo: String, public: bool, paste: bool, url: String,
    /// Asks once more before a public repository is made.
    sure: bool,
    /// Older commits hold secrets: the tick is shown, and whether it is set.
    warned: bool, known: bool,
    /// GitHub did not let this sign-in create a repository.
    no_rights: bool,
    list: bool,
    branch: Option<String>,
    /// "Send to another address" of a repository that has one.
    moving: bool,
}

type Step = Box<dyn FnOnce(&Git, &dyn Fn(String)) -> anyhow::Result<Done> + Send>;

#[derive(Default)]
struct Done { text: String, page: Option<String>, author: Option<(String, String)>, committed: bool, sent: bool }

fn done(text: &str) -> anyhow::Result<Done> { Ok(Done { text: text.into(), ..Default::default() }) }

impl Win {
    fn author(&self, name: &Option<String>, mail: &Option<String>) -> Option<(String, String)> {
        (self.own_author || name.is_none() || mail.is_none()).then(|| (self.author.0.trim().to_string(), self.author.1.trim().to_string()))
    }
    fn target(&self) -> Target { if self.paste { Target::Url(self.url.trim().into()) } else { Target::GitHub { name: self.repo.trim().into(), public: self.public } } }
    fn target_ok(&self) -> bool { if self.paste { git::check_url(&self.url).is_ok() } else { git::valid_repo(self.repo.trim()) } }
    fn order(&self, risks: &[Risk], author: Option<(String, String)>) -> Order {
        Order { to: self.target(), message: self.message.clone(), author, accepted: self.accept.clone(), seen: risks.iter().map(|r| r.path.clone()).collect(), known: self.known, replace: self.moving }
    }
}

pub(super) fn hint(ui: &mut egui::Ui, text: impl Into<String>) { let c = tones(ui).dim; ui.add(egui::Label::new(RichText::new(text).size(12.5).color(c)).wrap()); }

pub(super) fn field(ui: &mut egui::Ui, text: &mut String, hint: &str, width: f32) -> egui::Response { ui.add(egui::TextEdit::singleline(text).hint_text(hint).desired_width(width).margin(vec2(10.0, 7.0))) }

/// Numbered title of a step.
pub(super) fn step(ui: &mut egui::Ui, n: u32, title: &str) {
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        let (r, _) = ui.allocate_exact_size(vec2(24.0, 24.0), Sense::hover());
        ui.painter().circle(r.center(), 11.5, EMBER.gamma_multiply(0.18), Stroke::new(1.0, EMBER));
        ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, n.to_string(), bold_font(13.0), readable(ui, EMBER));
        ui.label(bold(title).size(15.5));
    });
}

fn kind_text(k: Kind) -> (&'static str, Color32) {
    match k {
        Kind::New => (t("yeni", "new"), GREEN), Kind::Changed => (t("değişti", "changed"), BLUE), Kind::Deleted => (t("silindi", "deleted"), RED),
        Kind::Renamed => (t("taşındı", "moved"), VIOLET), Kind::Conflict => (t("çakışma", "conflict"), RED),
    }
}

/// Risky files with the reason, and a tick each to add them anyway. Returns the one whose "exclude" was clicked.
fn risk_rows(ui: &mut egui::Ui, list: &[Risk], accept: &mut BTreeSet<String>, exclude: bool) -> Option<String> {
    let mut hit = None;
    ScrollArea::vertical().id_salt("risks").max_height(168.0).auto_shrink([false, true]).show_rows(ui, 40.0, list.len(), |ui, rows| for r in &list[rows] {
        let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::hover());
        let mut right = ui.new_child(egui::UiBuilder::new().id_salt(("risk", &r.path)).max_rect(rect).layout(Layout::right_to_left(Align::Center)));
        let mut on = accept.contains(&r.path);
        right.add_enabled_ui(!r.why.never(), |ui| if ui.checkbox(&mut on, t("Yine de ekle", "Add anyway")).changed() { if on { accept.insert(r.path.clone()); } else { accept.remove(&r.path); } });
        if exclude && right.button(t("Hariç tut", "Exclude")).on_hover_text(t(".gitignore dosyasına yazar. Dosya bilgisayarınızda kalır.", "Writes it to .gitignore. The file stays on this computer.")).clicked() { hit = Some(r.path.clone()); }
        let room = right.min_rect().left() - rect.left() - 36.0;
        paint_icon(ui.painter(), pos2(rect.left() + 11.0, rect.center().y), if r.why.secret() { ico::KEY } else { ico::BOX }, 14.0, readable(ui, if on { RED } else { AMBER }));
        let name = if r.files > 1 { format!("{}  ({} {})", r.path, r.files, t("dosya", "files")) } else { r.path.clone() };
        cut(ui, pos2(rect.left() + 28.0, rect.top() + 12.0), room, &name, bold_font(13.0), ui.visuals().text_color());
        cut(ui, pos2(rect.left() + 28.0, rect.top() + 28.0), room, &r.why.text(), FontId::proportional(12.0), tones(ui).dim);
        resp.on_hover_text(format!("{}\n{}", r.path, r.why.text()));
    });
    hit
}

/// Choices side by side. Returns true when it changed.
pub(super) fn pick<T: Copy + PartialEq, const N: usize>(ui: &mut egui::Ui, on: &mut T, choices: [(T, &str, &str, &str); N]) -> bool {
    let before = *on;
    let w = (ui.available_width() - 8.0 * (N - 1) as f32) / N as f32;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        for (v, icon, name, note) in choices {
            let (r, resp) = ui.allocate_exact_size(vec2(w, 46.0), Sense::click());
            let sel = *on == v;
            resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, ui.is_enabled(), sel, name));
            let edge = if sel { EMBER } else if resp.hovered() || resp.has_focus() { EMBER.gamma_multiply(0.6) } else { tones(ui).line };
            ui.painter().rect(r, 9.0, if sel { EMBER.gamma_multiply(0.16) } else { tones(ui).card }, Stroke::new(1.0, edge), StrokeKind::Inside);
            paint_icon(ui.painter(), pos2(r.left() + 20.0, r.center().y), icon, 16.0, ui.visuals().text_color());
            cut(ui, pos2(r.left() + 40.0, r.top() + 15.0), w - 48.0, name, bold_font(13.5), ui.visuals().text_color());
            cut(ui, pos2(r.left() + 40.0, r.top() + 32.0), w - 48.0, note, FontId::proportional(12.0), tones(ui).dim);
            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() { *on = v; }
        }
    });
    before != *on
}

impl Ui {
    pub fn open_git(&mut self, site: &str) {
        let Some(s) = self.app.sites.iter().find(|s| s.name == site).cloned() else { return };
        self.git.open = true;
        // What was typed before stays, and so does work that is still under way.
        if self.git.win.as_ref().is_none_or(|w| w.name != s.name || w.dir != s.dir) {
            if let Some(w) = &self.git.win && w.busy.is_some() { self.toast(t("Önce süren Git işlemi bitsin.", "Wait for the running Git operation to finish.")); return; }
            self.git.win = Some(Win { repo: git::repo_name(&s.name), name: s.name, dir: s.dir, framework: s.framework, message: String::new(), seen: None, trusted: vec![], busy: None, stop: Default::default(), problem: None, good: None,
                off: Default::default(), accept: Default::default(), author: Default::default(), own_author: false, public: false, paste: false, url: String::new(), sure: false, warned: false, known: false, no_rights: false, list: false, branch: None, moving: false });
        }
        if self.git.win.as_ref().is_some_and(|w| w.busy.is_none()) { self.git_run(t("Projeye bakılıyor…", "Looking at the project…"), Box::new(|_, _| Ok(Done::default()))); }
    }

    /// Does one thing off the UI thread, then looks at the repository again.
    fn git_run(&mut self, label: &str, work: Step) {
        let Some(w) = self.git.win.as_mut().filter(|w| w.busy.is_none()) else { return };
        let say = Arc::new(Mutex::new(label.to_string()));
        w.stop = Default::default();
        (w.busy, w.problem, w.good) = (Some(say.clone()), None, None);
        let (dir, framework, trusted, stop) = (w.dir.clone(), w.framework, w.trusted.clone(), w.stop.clone());
        self.later(move |app| {
            let Some(mut g) = Git::new(&app, &dir) else { return (Ok(Done::default()), Seen::NoGit) };
            g.stop = stop;
            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| work(&g, &|l| *say.lock().unwrap() = l))).unwrap_or_else(|_| Err(anyhow::anyhow!("{}", t("Beklenmeyen hata", "Unexpected error"))));
            // Also after "stop": the window shows how far it got.
            g.stop = Default::default();
            let seen = match g.look(framework, &trusted) { Ok(l) => Seen::Look(l), Err(e) => Seen::Failed(format!("{e:#}")) };
            (r, seen)
        }, |ui, (r, seen)| ui.git_done(r, seen));
    }

    fn git_done(&mut self, r: anyhow::Result<Done>, seen: Seen) {
        let open = self.git.open;
        let Some(w) = &mut self.git.win else { return };
        w.busy = None;
        w.seen = Some(seen);
        let news = match r {
            Ok(d) => {
                if let Some(a) = d.author { w.author = a; w.own_author = true; }
                if d.committed { w.message.clear(); w.accept.clear(); w.off.clear(); w.own_author = false; }
                if d.sent { (w.warned, w.known, w.moving, w.paste, w.own_author) = (false, false, false, false, false); }
                if !d.text.is_empty() { w.good = Some((d.text.clone(), d.page)); }
                (d.text, false)
            }
            Err(e) => {
                // Agreed to for one try only.
                (w.warned, w.known, w.no_rights) = (false, false, false);
                match e.downcast_ref::<Refused>() {
                    Some(Refused::History { public, .. }) => w.warned = !public,
                    Some(Refused::NoRights) => (w.paste, w.no_rights) = (true, true),
                    _ => {}
                }
                let text = format!("{e:#}");
                w.problem = Some(text.clone());
                (text, true)
            }
        };
        // Whoever closed the window meanwhile still hears of it.
        if !open && !news.0.is_empty() { if news.1 { self.error = Some(news.0); } else { self.toast(news.0); } }
    }

    pub fn git_window(&mut self, ctx: &egui::Context) {
        if !self.git.open { return; }
        // Taken out for the time of drawing, so that the page's own functions can be used.
        let Some(mut w) = self.git.win.take() else { self.git.open = false; return };
        let mut act: Option<(String, Step)> = None;
        let screen = ctx.content_rect().size();
        let mut close = false;
        let m = Self::window(ctx, "git", (screen.x - 80.0).min(660.0), |ui| {
            row(ui, |ui| {
                Mark::Logo("git").show(ui, 19.0);
                ui.label(bold(t("Git ve GitHub", "Git and GitHub")).size(18.0));
                let c = tones(ui).dim;
                ui.add(egui::Label::new(RichText::new(&w.name).color(c)).truncate());
            }, |ui| close |= icon_button(ui, ico::CLOSE, "", false, vec2(0.0, 0.0)).on_hover_text(t("Kapat", "Close")).clicked());
            ui.add_space(2.0);
            hairline(ui);
            self.git_messages(ui, &mut w);
            let seen = w.seen.take();
            // Room for the title, the messages above and the buttons below.
            let used = ui.min_rect().height() + 150.0;
            ScrollArea::vertical().id_salt("gitbody").max_height((screen.y - used).max(140.0)).auto_shrink([false, true]).show(ui, |ui| ui.add_enabled_ui(w.busy.is_none(), |ui| {
                ui.set_width(ui.available_width() - 6.0);
                match &seen {
                    None => { ui.add_space(30.0); }
                    Some(Seen::NoGit) => hint(ui, t("Git bu bilgisayarda bulunamadı. Paketler sayfasından tek tıkla kurabilirsiniz.", "Git was not found on this computer. You can install it from the Packages page with one click.")),
                    Some(Seen::Failed(e)) => { ui.colored_label(readable(ui, RED), t("Depo açılamadı", "The repository could not be opened")); ui.add(egui::Label::new(e).wrap()); }
                    Some(Seen::Look(Look::Ask(odd))) => git_ask(ui, odd),
                    Some(Seen::Look(Look::New(p))) => self.git_new(ui, &mut w, p, &mut act),
                    Some(Seen::Look(Look::Repo(r))) => self.git_repo(ui, &mut w, r, &mut act),
                }
            }));
            ui.add_space(4.0);
            if let Some(say) = &w.busy {
                row(ui, |ui| { ui.spinner(); ui.add(egui::Label::new(say.lock().unwrap().clone()).truncate()); }, |ui| if ui.button(t("Durdur", "Stop")).clicked() { w.stop.store(true, Relaxed); });
                ui.ctx().request_repaint_after(Duration::from_millis(150));
            } else {
                match &seen {
                    Some(Seen::NoGit) => if ui.add_sized(vec2(130.0, 34.0), primary(t("Git'i kur", "Install Git"))).clicked() { close = true; self.open_page(Page::Packages); self.manage("git"); },
                    Some(Seen::Failed(_)) => if ui.button(t("Yeniden dene", "Try again")).clicked() { act = Some((t("Bakılıyor…", "Looking…").into(), Box::new(|_, _| Ok(Done::default())))); },
                    Some(Seen::Look(Look::Ask(odd))) => { ui.horizontal(|ui| {
                        if ui.add(egui::Button::new(t("Bu projeye güveniyorum, devam et", "I trust this project, continue")).min_size(vec2(0.0, 34.0))).clicked() { w.trusted = odd.clone(); act = Some((t("Bakılıyor…", "Looking…").into(), Box::new(|_, _| Ok(Done::default())))); }
                        close |= ui.add(primary(t("Kapat", "Close")).min_size(vec2(90.0, 34.0))).clicked();
                    }); }
                    Some(Seen::Look(Look::New(p))) => git_send_button(ui, &mut w, &p.risks, p.name.is_some() && p.mail.is_some(), true, &mut act),
                    Some(Seen::Look(Look::Repo(r))) if r.remote.is_none() || w.moving => git_send_button(ui, &mut w, &[], true, false, &mut act),
                    _ => {}
                }
            }
            w.seen = seen;
        });
        if w.sure { self.git_sure(ctx, &mut w, &mut act); }
        if (close || m.should_close()) && !w.sure { self.git.open = false; }
        self.git.win = Some(w);
        if let Some((label, work)) = act { self.git_run(&label, work); }
    }

    fn git_messages(&mut self, ui: &mut egui::Ui, w: &mut Win) {
        if let Some(e) = w.problem.clone() {
            let mut gone = false;
            banner(ui, RED, |ui| {
                ScrollArea::vertical().id_salt("giterror").max_height(130.0).show(ui, |ui| { ui.set_width(ui.available_width()); ui.add(egui::Label::new(RichText::new(&e).size(13.0)).wrap().selectable(true)); });
                if w.warned { ui.checkbox(&mut w.known, t("Anladım, bu anahtarları yenileyeceğim. Depo herkese açık değil, yine de gönder.", "I understand and will replace these keys. The repository is not public; send it anyway.")); }
                ui.horizontal(|ui| {
                    gone = ui.button(t("Tamam", "OK")).clicked();
                    if ui.button(t("Kopyala", "Copy")).clicked() { ui.ctx().copy_text(e.clone()); }
                    if w.no_rights && ui.button(t("github.com/new sayfasını aç", "Open github.com/new")).clicked() { win::shell_open(NEW_REPO); }
                });
            });
            // The tick above belongs to the message.
            if gone { w.problem = None; w.warned = false; w.known = false; }
        }
        if let Some((text, page)) = w.good.clone() {
            banner(ui, GREEN, |ui| row(ui, |ui| { ui.add(egui::Label::new(text).truncate()); }, |ui| if let Some(p) = page && ui.button(t("Sayfasını aç", "Open its page")).clicked() { win::shell_open(p); }));
        }
    }

    // ---- First time ------------------------------------------------------------------------

    fn git_new(&mut self, ui: &mut egui::Ui, w: &mut Win, p: &Plan, act: &mut Option<(String, Step)>) {
        step(ui, 1, t("Neler gidecek", "What will be sent"));
        let left: usize = p.risks.iter().filter(|r| !w.accept.contains(&r.path)).map(|r| r.files).sum();
        row(ui, |ui| { ui.label(format!("{} {}", p.files.len().saturating_sub(left), t("dosya gidecek.", if p.files.len().saturating_sub(left) == 1 { "file will be sent." } else { "files will be sent." }))); }, |ui| if ui.button(if w.list { t("Listeyi gizle", "Hide list") } else { t("Listeyi göster", "Show list") }).clicked() { w.list = !w.list; });
        if w.list {
            let shown: Vec<&String> = p.files.iter().filter(|f| !p.risks.iter().any(|r| !w.accept.contains(&r.path) && git::covers(&r.path, f))).collect();
            egui::Frame::new().stroke(Stroke::new(1.0, tones(ui).line)).corner_radius(8).inner_margin(6).show(ui, |ui| ScrollArea::vertical().id_salt("gitfiles").max_height(130.0).auto_shrink(false).show_rows(ui, 18.0, shown.len(), |ui, rows| for f in &shown[rows] {
                ui.add(egui::Label::new(RichText::new(*f).size(12.5)).truncate());
            }));
        }
        if !p.risks.is_empty() {
            banner(ui, AMBER, |ui| {
                ui.label(bold(t("Hariç tutulacaklar", "To be excluded")));
                hint(ui, t("Bilgisayarınızda kalır, gönderilmez. Kodun içindeki bir anahtarı .env dosyasına taşırsanız o dosya da gidebilir.", "They stay on this computer and are not sent. Move a key from the code to .env, and that file can go along too."));
                risk_rows(ui, &p.risks, &mut w.accept, false);
            });
        }
        if !p.ignore.is_empty() {
            let c = tones(ui).dim;
            let all = p.ignore.iter().filter(|l| !l.starts_with('!')).cloned().collect::<Vec<_>>();
            ui.add(egui::Label::new(RichText::new(format!("{} {}", t(".gitignore ile dışarıda kalanlar:", "Left out by .gitignore:"), all.join("  "))).size(12.5).color(c)).truncate()).on_hover_text(all.join("\n"));
        }
        if let Some(o) = &p.outer { hint(ui, format!("{} {}", t("Bu klasör başka bir deponun içinde. Projeye kendi deposu açılır, dıştakine dokunulmaz:", "This folder is inside another repository. The project gets one of its own and the outer one is not touched:"), o.display())); }

        step(ui, 2, t("Kayıt (commit)", "Commit"));
        if w.message.is_empty() && !ui.memory(|m| m.focused().is_some()) { w.message = t("İlk kayıt", "First commit").into(); }
        field(ui, &mut w.message, t("Kısa bir açıklama", "A short message"), f32::INFINITY);
        self.git_author(ui, w, &p.name, &p.mail, act);
        git_hooks(ui, &p.hooks);

        step(ui, 3, t("Nereye", "Where to"));
        git_target(ui, w);
    }

    /// Who the commits are from, with fields where Git does not know it.
    fn git_author(&mut self, ui: &mut egui::Ui, w: &mut Win, name: &Option<String>, mail: &Option<String>, act: &mut Option<(String, Step)>) {
        let known = name.is_some() && mail.is_some();
        if known && !w.own_author {
            row(ui, |ui| hint(ui, format!("{} {} <{}>", t("Kaydeden:", "Author:"), name.as_deref().unwrap_or_default(), mail.as_deref().unwrap_or_default())), |ui| {
                if ui.button(t("Değiştir", "Change")).clicked() { w.own_author = true; w.author = (name.clone().unwrap_or_default(), mail.clone().unwrap_or_default()); }
            });
            return;
        }
        if w.author.0.is_empty() && let Some(n) = name && !w.own_author { w.author.0 = n.clone(); }
        let half = (ui.available_width() - 8.0) / 2.0;
        ui.horizontal(|ui| { field(ui, &mut w.author.0, t("Adınız", "Your name"), half); field(ui, &mut w.author.1, t("E-postanız", "Your e-mail"), half); });
        hint(ui, t("Yalnızca bu proje için saklanır. Depoyu görebilen herkes adınızı ve e-postanızı görür.", "Kept for this project only. Everybody who can see the repository sees your name and e-mail."));
        ui.horizontal(|ui| {
            if ui.button(t("E-postamı gizle", "Hide my e-mail")).on_hover_text(t("GitHub'da oturum açar ve GitHub'ın size verdiği gizli adresi yazar. Oturumunuz yoksa tarayıcıda bir pencere açılır.", "Signs in to GitHub and fills in the private address GitHub gives you. A browser window opens if you are not signed in.")).clicked() {
                *act = Some((t("GitHub oturumu bekleniyor…", "Waiting for the GitHub sign-in…").into(), Box::new(|g, _| Ok(Done { author: Some(g.account()?), ..Default::default() }))));
            }
            if known && ui.button(t("Vazgeç", "Cancel")).clicked() { w.own_author = false; }
        });
    }

    /// Making something anybody can read needs a second yes.
    fn git_sure(&mut self, ctx: &egui::Context, w: &mut Win, act: &mut Option<(String, Step)>) {
        let (mut yes, mut no) = (false, false);
        let m = Self::window(ctx, "gitpublic", 440.0, |ui| {
            ui.label(bold(t("Kod herkese açık olacak", "The code will be public")).size(18.0));
            ui.label(format!("{} {}", w.repo.trim(), t("deposunu internetteki herkes görebilir, indirebilir ve kopyalayabilir. Sonradan gizleseniz de alınmış kopyalar kalır.", "can be seen, downloaded and copied by anybody on the internet. Hiding it later does not take back copies already made.")));
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                yes = ui.add(egui::Button::new(bold(t("Evet, herkese açık gönder", "Yes, make it public")).color(Color32::WHITE)).fill(Color32::from_rgb(180, 52, 52)).min_size(vec2(0.0, 34.0))).clicked();
                no = ui.add(egui::Button::new(t("Vazgeç", "Cancel")).min_size(vec2(90.0, 34.0))).clicked();
            });
        });
        if yes { git_publish(w, act); }
        if yes || no || m.should_close() { w.sure = false; }
    }

    // ---- Everyday --------------------------------------------------------------------------

    fn git_repo(&mut self, ui: &mut egui::Ui, w: &mut Win, r: &Repo, act: &mut Option<(String, Step)>) {
        let s = &r.status;
        self.git_bar(ui, w, r, act);
        if let Some(h) = r.halfway { banner(ui, AMBER, |ui| ui.add(egui::Label::new(format!("{h}: {}", t("yarım kalmış. Projeyi editörünüzde ya da terminalde açıp bitirin, sonra buradan devam edin.", "was started but not finished. Finish it in your editor or a terminal, then continue here."))).wrap())); }
        if s.branch.is_none() { banner(ui, AMBER, |ui| ui.add(egui::Label::new(t("Şu an bir dalda değilsiniz, eski bir kayda bakıyorsunuz. Buradan devam etmek için \"…\" menüsünden yeni bir dal oluşturun.", "You are not on a branch but looking at an older commit. To go on from here, create a new branch from the \"…\" menu.")).wrap())); }

        let risky = |c: &Change| r.risks.iter().find(|x| git::covers(&x.path, &c.path));
        if !r.risks.is_empty() {
            banner(ui, AMBER, |ui| {
                row(ui, |ui| { ui.label(bold(t("Kayda alınmayacaklar", "Not to be committed"))); }, |ui| if r.risks.len() > 1 && ui.button(t("Hepsini hariç tut", "Exclude all")).clicked() { let l = r.risks.iter().filter(|x| !w.accept.contains(&x.path)).map(|x| x.path.clone()).collect(); git_exclude(l, act); });
                hint(ui, t("Hariç tutulan dosya bilgisayarınızda kalır. Daha önce gönderildiyse eski kayıtlarda durur, içindeki anahtarları yenileyin.", "An excluded file stays on this computer. If it was sent before, it remains in older commits: replace the keys in it."));
                if let Some(p) = risk_rows(ui, &r.risks, &mut w.accept, true) { git_exclude(vec![p], act); }
            });
        }
        let plain: Vec<&Change> = s.changes.iter().filter(|c| risky(c).is_none()).collect();
        if s.changes.is_empty() { ui.add_space(6.0); hint(ui, t("Kaydedilmemiş değişiklik yok.", "Nothing to commit.")); }
        if !plain.is_empty() {
            let off = plain.iter().filter(|c| w.off.contains(&c.path)).count();
            let mut all = off == 0;
            row(ui, |ui| if ui.checkbox(&mut all, bold(format!("{} {}", plain.len(), t("değişiklik", if plain.len() == 1 { "change" } else { "changes" })))).changed() { if all { w.off.clear(); } else { w.off.extend(plain.iter().map(|c| c.path.clone())); } }, |_| {});
            let h = (plain.len() as f32 * 26.0).min(if r.risks.is_empty() { 234.0 } else { 156.0 });
            egui::Frame::new().stroke(Stroke::new(1.0, tones(ui).line)).corner_radius(8).inner_margin(6).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                ScrollArea::vertical().id_salt("changes").max_height(h).min_scrolled_height(h).auto_shrink(false).show_rows(ui, 26.0, plain.len(), |ui, rows| for c in &plain[rows] {
                    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::hover());
                    let mut u = ui.new_child(egui::UiBuilder::new().id_salt(("change", &c.path)).max_rect(rect).layout(Layout::left_to_right(Align::Center)));
                    let mut on = !w.off.contains(&c.path);
                    if u.checkbox(&mut on, "").changed() { if on { w.off.remove(&c.path); } else { w.off.insert(c.path.clone()); } }
                    let (text, color) = kind_text(c.kind);
                    u.allocate_ui_with_layout(vec2(66.0, 24.0), Layout::left_to_right(Align::Center), |ui| { ui.set_width(66.0); chip(ui, text, color); });
                    let l = u.add(egui::Label::new(RichText::new(&c.path).size(13.0)).truncate());
                    if let Some(f) = &c.from { l.on_hover_text(format!("{f} → {}", c.path)); }
                });
            });
        }
        if !s.changes.is_empty() {
            ui.add_space(2.0);
            ui.add(egui::TextEdit::multiline(&mut w.message).hint_text(t("Ne değişti? Örneğin: Sepet sayfası eklendi", "What changed? For example: Add the cart page")).desired_rows(2).desired_width(f32::INFINITY).margin(vec2(10.0, 7.0)));
            self.git_author(ui, w, &r.name, &r.mail, act);
            git_hooks(ui, &r.hooks);
            let chosen: BTreeSet<String> = s.changes.iter().filter(|c| match risky(c) { Some(x) => !x.why.never() && w.accept.contains(&x.path), None => !w.off.contains(&c.path) }).map(|c| c.path.clone()).collect();
            let author = w.author(&r.name, &r.mail);
            let who = author.as_ref().is_none_or(|a| !a.0.is_empty() && a.1.contains('@'));
            let ok = !chosen.is_empty() && !w.message.trim().is_empty() && who && r.halfway.is_none();
            ui.horizontal(|ui| {
                let label = t("{n} dosyayı kaydet", "Commit files: {n}").replace("{n}", &chosen.len().to_string());
                if ui.add_enabled(ok, primary(&label).min_size(vec2(150.0, 34.0))).on_disabled_hover_text(t("Dosya seçin ve kısa bir açıklama yazın.", "Choose files and write a short message.")).clicked() {
                    let (message, accept) = (w.message.clone(), w.accept.clone());
                    *act = Some((t("Kaydediliyor…", "Committing…").into(), Box::new(move |g, _| {
                        if let Some((n, m)) = author { g.set_author(&n, &m)?; }
                        g.commit(&chosen, &message, &accept)?;
                        Ok(Done { committed: true, ..done(t("Değişiklikler kaydedildi.", "Changes committed."))? })
                    })));
                }
                hint(ui, t("Kayıt (commit) bilgisayarınızda kalır, \"Gönder\" ile uzak depoya gider.", "A commit stays on this computer until you push it."));
            });
        }
        if r.remote.is_none() || w.moving {
            ui.add_space(4.0);
            hairline(ui);
            ui.add_space(4.0);
            ui.label(bold(t("Nereye gönderilsin?", "Where should it go?")).size(15.5));
            if w.moving && let Some(o) = &r.remote { hint(ui, format!("{} {}. {}", t("Şu anki adres:", "Current address:"), o, t("Yerine yenisi geçer, eskisi \"upstream\" adıyla saklanır. Oradaki depoya dokunulmaz.", "The new one takes its place and the old one is kept as \"upstream\". The repository there is not touched."))); }
            if !s.changes.is_empty() { hint(ui, t("Yalnızca kaydettikleriniz gider. Yukarıdaki değişiklikler için önce kaydedin.", "Only commits are sent. Commit the changes above first if they should go along.")); }
            git_target(ui, w);
        }
    }

    /// Branch, pull and push, and the way to the remote.
    fn git_bar(&mut self, ui: &mut egui::Ui, w: &mut Win, r: &Repo, act: &mut Option<(String, Step)>) {
        let s = &r.status;
        ui.add_space(2.0);
        ui.horizontal(|ui| {
            ui.label(t("Dal", "Branch"));
            let mut go = None;
            egui::ComboBox::from_id_salt("gitbranch").width(190.0).truncate().selected_text(s.branch.as_deref().unwrap_or("—")).show_ui(ui, |ui| {
                for b in &r.branches { if ui.selectable_label(s.branch.as_ref() == Some(b), b).clicked() && s.branch.as_ref() != Some(b) { go = Some((b.clone(), false)); } }
                if !r.away.is_empty() { ui.separator(); hint(ui, t("Yalnızca uzak depoda", "Only on the remote")); }
                for b in &r.away { if ui.selectable_label(false, b).clicked() { go = Some((b.clone(), true)); } }
            });
            if let Some((b, away)) = go { *act = Some((format!("{b}…"), Box::new(move |g, _| { g.switch(&b, away)?; done(&format!("{} {b}", t("Şu anki dal:", "Now on branch"))) }))); }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let more = icon_button(ui, ico::MORE, "", false, vec2(0.0, 32.0)).on_hover_text(t("Diğer işlemler", "More actions"));
                egui::Popup::menu(&more).id(egui::Id::unique("gitmenu")).width(230.0).show(|ui| {
                    ui.set_width(230.0);
                    ui.spacing_mut().item_spacing.y = 1.0;
                    if menu_item(ui, ico::ADD, t("Yeni dal…", "New branch…")) { w.branch = Some(String::new()); }
                    if menu_item(ui, ico::REFRESH, t("Yeniden bak", "Look again")) { *act = Some((t("Bakılıyor…", "Looking…").into(), Box::new(|_, _| Ok(Done::default())))); }
                    if r.remote.is_some() && menu_item(ui, ico::SYNC, t("Uzak depoda yenilik var mı?", "Anything new on the remote?")) { *act = Some((t("Uzak depoya bakılıyor…", "Asking the remote…").into(), Box::new(|g, log| { g.fetch(log)?; done(t("Uzak depoya bakıldı.", "The remote was checked.")) }))); }
                    if r.remote.is_some() && menu_item(ui, ico::SWAP, t("Başka adrese gönder…", "Send to another address…")) { w.moving = true; }
                    if menu_item(ui, ico::PROMPT, "Terminal") { let r = env::open_terminal(&self.app, &w.dir, ""); self.check(r); }
                });
                if r.remote.is_none() || w.moving { return; }
                let count = |n: u32| if n > 0 { format!(" ({n})") } else { String::new() };
                let can = s.branch.is_some() && (s.ahead > 0 || s.upstream.is_none());
                ui.add_enabled_ui(can, |ui| if icon_button(ui, ico::UPLOAD, &format!("{}{}", t("Gönder", "Push"), count(s.ahead)), can && s.behind == 0, vec2(0.0, 32.0)).on_hover_text(t("Kayıtlarınızı uzak depoya gönderir (git push). Oturumunuz yoksa oturum açma penceresi açılır.", "Sends your commits to the remote (git push). A sign-in window opens if you are not signed in.")).on_disabled_hover_text(t("Gönderilecek yeni kayıt yok.", "No new commits to push.")).clicked() {
                    let (known, page) = (w.known, r.remote.as_deref().and_then(git::web_url));
                    *act = Some((t("Gönderiliyor…", "Sending…").into(), Box::new(move |g, log| { g.push(known, log)?; Ok(Done { sent: true, page, ..done(t("Gönderildi.", "Sent."))? }) })));
                });
                ui.add_enabled_ui(s.upstream.is_some(), |ui| if icon_button(ui, ico::DOWNLOAD, &format!("{}{}", t("Al", "Pull"), count(s.behind)), false, vec2(0.0, 32.0)).on_hover_text(t("Uzak depodaki yeni kayıtları alır (git pull). İki taraf ayrıldıysa bir şey değiştirmeden söyler.", "Gets new commits from the remote (git pull). If the two sides have diverged, it says so and changes nothing.")).on_disabled_hover_text(t("Bu dal henüz uzak depoda değil.", "This branch is not on the remote yet.")).clicked() {
                    *act = Some((t("Alınıyor…", "Pulling…").into(), Box::new(|g, log| { g.pull(log)?; done(t("Projeniz güncel.", "Your project is up to date.")) })));
                });
            });
        });
        if let Some(name) = &mut w.branch {
            let (mut make, mut no) = (false, false);
            ui.horizontal(|ui| {
                let f = field(ui, name, t("yeni-ozellik", "new-feature"), 230.0);
                let enter = f.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if !enter && ui.memory(|m| m.focused().is_none()) { f.request_focus(); }
                make = ui.add_enabled(!name.trim().is_empty(), primary(t("Dalı oluştur", "Create branch"))).clicked() || enter && !name.trim().is_empty();
                no = ui.button(t("Vazgeç", "Cancel")).clicked();
            });
            if make { let n = name.trim().to_string(); *act = Some((format!("{n}…"), Box::new(move |g, _| { g.new_branch(&n)?; done(&format!("{} {n}", t("Yeni dal:", "New branch:"))) }))); }
            if make || no { w.branch = None; }
        }
        if let Some(u) = &r.remote {
            let page = git::web_url(u);
            ui.horizontal(|ui| {
                let c = tones(ui).dim;
                let (i, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
                paint_icon(ui.painter(), i.center(), ico::LINK, 13.0, c);
                match page {
                    Some(p) => { if ui.link(p.trim_start_matches("https://")).on_hover_text(u).clicked() { win::shell_open(p); } }
                    None => { ui.add(egui::Label::new(RichText::new(u).size(13.0).color(c)).truncate()); }
                }
                hint(ui, if s.upstream.is_none() { t("Bu dal henüz gönderilmedi.", "This branch has not been sent yet.").into() } else { match (s.ahead, s.behind) {
                    (0, 0) => t("Son bakışta uzak depoyla aynı.", "Same as the remote when last checked.").to_string(),
                    (a, 0) => format!("{a} {}", t("kayıt gönderilmeyi bekliyor.", if a == 1 { "commit to push." } else { "commits to push." })),
                    (0, b) => format!("{b} {}", t("yeni kayıt uzak depoda.", if b == 1 { "new commit on the remote." } else { "new commits on the remote." })),
                    (a, b) => format!("{a} / {b}: {}", t("iki tarafta da yeni kayıt var.", "both sides have new commits.")),
                } });
            });
        }
        hairline(ui);
    }
}

/// Settings of the project that would start programs.
fn git_ask(ui: &mut egui::Ui, odd: &[String]) {
    ui.add_space(4.0);
    ui.label(bold(t("Bu projenin Git ayarları program çalıştırabilir", "The Git settings of this project can run programs")).size(15.5));
    ui.add(egui::Label::new(t("Aşağıdaki ayarlar projenin .git/config dosyasından geliyor. Projeyi başkasından ya da bir yedekten aldıysanız ve bunları tanımıyorsanız devam etmeyin. Şimdiye kadar hiçbiri çalıştırılmadı.",
        "These settings come from the project's .git/config. If you got the project from somebody else or from a backup and do not recognise them, do not continue. None of them has been run so far.")).wrap());
    for o in odd { ui.add(egui::Label::new(RichText::new(o).monospace().size(12.5)).wrap()); }
}

/// The user should know that a commit runs scripts of the project.
fn git_hooks(ui: &mut egui::Ui, hooks: &[String]) {
    if !hooks.is_empty() { hint(ui, format!("{} {}", t("Projenin kendi denetimleri (Git hook) çalışacak:", "The project's own checks (Git hooks) will run:"), hooks.join(", "))); }
}

fn git_exclude(list: Vec<String>, act: &mut Option<(String, Step)>) {
    *act = Some((t("Hariç tutuluyor…", "Excluding…").into(), Box::new(move |g, _| { g.exclude(&list)?; done(t(".gitignore güncellendi. Değişikliği kaydetmeyi unutmayın.", ".gitignore updated. Remember to commit the change.")) })));
}

fn git_target(ui: &mut egui::Ui, w: &mut Win) {
    pick(ui, &mut w.paste, [(false, ico::ADD, t("GitHub'da yeni depo", "New repository on GitHub"), t("Depoyu Sunucuk açar", "Sunucuk creates it")), (true, ico::LINK, t("Başka adres", "Another address"), t("GitLab, Bitbucket, kendi sunucunuz", "GitLab, Bitbucket, your own server"))]);
    if w.paste {
        field(ui, &mut w.url, "https://gitlab.com/…/….git", f32::INFINITY);
        if !w.url.trim().is_empty() && let Err(e) = git::check_url(&w.url) { ui.colored_label(readable(ui, RED), e.to_string()); }
        else { hint(ui, t("Boş bir deponun adresi. Depo herkese açıksa kodunuzu herkes görür.", "Address of an empty repository. If it is public, everybody can see your code.")); }
        return;
    }
    field(ui, &mut w.repo, t("depo-adi", "repository-name"), f32::INFINITY);
    if !w.repo.is_empty() && !git::valid_repo(w.repo.trim()) { ui.colored_label(readable(ui, RED), t("Yalnızca harf, rakam, nokta, - ve _ olabilir.", "Only letters, digits, dots, - and _ are allowed.")); }
    pick(ui, &mut w.public, [(false, ico::LOCK, t("Gizli", "Private"), t("Yalnızca siz ve izin verdikleriniz görür", "Only you and people you allow")), (true, ico::GLOBE, t("Herkese açık", "Public"), t("İnternetteki herkes görür", "Everybody on the internet"))]);
}

fn git_send_button(ui: &mut egui::Ui, w: &mut Win, risks: &[Risk], known: bool, fresh: bool, act: &mut Option<(String, Step)>) {
    let who = !fresh || known && !w.own_author || !w.author.0.trim().is_empty() && w.author.1.contains('@');
    let ok = w.target_ok() && (!fresh || !w.message.trim().is_empty()) && who;
    if !w.paste { hint(ui, t("GitHub oturumunuz yoksa Git'in oturum açma penceresi ve tarayıcınız açılır. Sunucuk parolanızı ve oturumunuzu saklamaz.", "If you are not signed in, Git's sign-in window and your browser open. Sunucuk keeps neither your password nor your sign-in.")); }
    ui.horizontal(|ui| {
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if w.moving && ui.add(egui::Button::new(t("Vazgeç", "Cancel")).min_size(vec2(90.0, 36.0))).clicked() { w.moving = false; }
            let text = if w.paste { t("Gönder", "Send") } else { t("GitHub'a gönder", "Send to GitHub") };
            let hit = ui.add_enabled_ui(ok, |ui| ui.add_sized(vec2(ui.available_width(), 36.0), primary(text)).on_disabled_hover_text(t("Açıklamayı, adınızı, e-postanızı ve depo adını doldurun.", "Fill in the message, your name, e-mail and the repository name.")).clicked()).inner;
            if hit { if w.public && !w.paste { w.sure = true; } else { git_publish_with(w, risks, fresh && !known || w.own_author, act); } }
        });
    });
}

fn git_publish(w: &Win, act: &mut Option<(String, Step)>) {
    let (risks, own) = match &w.seen { Some(Seen::Look(Look::New(p))) => (p.risks.clone(), p.name.is_none() || p.mail.is_none() || w.own_author), _ => (vec![], false) };
    git_publish_with(w, &risks, own, act);
}

fn git_publish_with(w: &Win, risks: &[Risk], own: bool, act: &mut Option<(String, Step)>) {
    let (order, framework) = (w.order(risks, own.then(|| (w.author.0.trim().into(), w.author.1.trim().into()))), w.framework);
    *act = Some((t("Hazırlanıyor…", "Preparing…").into(), Box::new(move |g, log| {
        let page = g.publish(framework, &order, log)?;
        Ok(Done { sent: true, committed: true, page: page.starts_with("https://").then_some(page), ..done(t("Projeniz gönderildi.", "Your project was sent."))? })
    })));
}
