//! Two windows of a project: its project file with what is still missing here, and step debugging.
use super::{Msg, Ui, kit::{self, Mark}, pages::row, sites::{logo, mark}, theme::*};
use eframe::egui::{self, RichText, ScrollArea, vec2};
use std::sync::Arc;
use sunucuk::{download::Progress, i18n::t, project::{self, Project}, sites::Site, win, xdebug};

#[derive(Clone)]
struct Look { file: Option<String>, project: Project, plan: project::Plan }

#[derive(Default)]
pub struct State {
    file: Option<String>,
    look: Option<Result<Look, String>>,
    debug: Option<String>,
    state: Option<Result<xdebug::State, String>>,
    /// Goes up with every question, so a late answer about another project is dropped.
    turn: u32,
    /// A run of ours is on.
    working: bool,
    /// Something changed; look again once nothing runs.
    stale: bool,
    /// First log line of that run.
    from: usize,
}

impl Ui {
    pub fn open_project_file(&mut self, name: &str) { self.project.file = Some(name.into()); self.look_at_project(); }
    pub fn open_xdebug(&mut self, name: &str) { self.project.debug = Some(name.into()); self.look_at_xdebug(); }

    fn look_at_project(&mut self) {
        let Some(s) = self.project.file.as_ref().and_then(|n| self.app.sites.iter().find(|s| s.name == *n)).cloned() else { return };
        self.project.turn += 1;
        self.project.look = None;
        let turn = self.project.turn;
        self.later(move |app| {
            let file = std::fs::read_to_string(s.dir.join(project::FILE)).ok();
            project::wanted(&app, &s).map(|(p, notes)| {
                let mut plan = project::plan(&app, &s, &p);
                plan.notes.splice(0..0, notes);
                // Without a file the window shows the one it would write.
                Look { project: if file.is_some() { p } else { project::describe(&app, &s) }, file, plan }
            }).map_err(|e| format!("{e:#}"))
        }, move |ui, r| if ui.project.turn == turn { ui.project.look = Some(r); });
    }

    fn look_at_xdebug(&mut self) {
        let Some(s) = self.project.debug.as_ref().and_then(|n| self.app.sites.iter().find(|s| s.name == *n)).cloned() else { return };
        self.project.turn += 1;
        self.project.state = None;
        let turn = self.project.turn;
        self.later(move |app| xdebug::state(&app, &s).map_err(|e| format!("{e:#}")), move |ui, r| if ui.project.turn == turn { ui.project.state = Some(r); });
    }

    pub fn project_windows(&mut self, ctx: &egui::Context) {
        if self.project.stale && self.busy.is_none() { self.project.stale = false; self.look_at_project(); self.look_at_xdebug(); }
        if let Some(n) = self.project.file.clone() { match self.app.sites.iter().find(|s| s.name == n).cloned() { Some(s) => self.file_window(ctx, &s), None => self.project.file = None } }
        if let Some(n) = self.project.debug.clone() { match self.app.sites.iter().find(|s| s.name == n).cloned() { Some(s) => self.debug_window(ctx, &s), None => self.project.debug = None } }
    }

    /// Work of these windows; when it ends the window looks again.
    fn project_job(&mut self, label: &str, ok: &'static str, download: bool, work: impl FnOnce(&mut sunucuk::app::App, &Arc<Progress>, sunucuk::laravel::Log) -> anyhow::Result<()> + Send + 'static) {
        if self.busy.is_some() || (download && self.download.is_some()) { return; }
        let prog = Arc::new(Progress::default());
        if download { self.download = Some((label.into(), prog.clone())); }
        self.project.working = true;
        self.project.from = self.log.len();
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        self.job(Some(label), Some(ok), move |mut a, _| {
            let m = std::sync::Mutex::new(tx.clone());
            let r = work(&mut a, &prog, &|l| { let _ = m.lock().unwrap().send(Msg::Log(l)); ctx.request_repaint(); });
            let _ = tx.send(Msg::Then(Box::new(move |ui| {
                (ui.project.working, ui.project.stale, ui.project.look, ui.project.state) = (false, true, None, None);
                if download { ui.download = None; }
                ui.sites.forget();
            })));
            r
        });
    }

    fn window_head(ui: &mut egui::Ui, s: &Site, title: &str) -> bool {
        let mut close = false;
        row(ui, |ui| { mark(ui, logo(s.framework)); ui.label(bold(title).size(18.0)); dim(ui, &s.host); }, |ui| close = icon_button(ui, ico::CLOSE, "", false, vec2(0.0, 0.0)).on_hover_text(t("Kapat", "Close")).clicked());
        ui.add_space(6.0);
        close
    }

    fn working_lines(&self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| { ui.spinner(); ui.label(bold(self.busy.clone().unwrap_or(t("Bitiyor…", "Finishing…").into()))); });
        dim(ui, t("Pencereyi kapatırsanız arkada devam eder.", "It goes on in the background if you close this window."));
        ui.add_space(4.0);
        for l in self.log.iter().skip(self.project.from.min(self.log.len().saturating_sub(10))).rev().take(10).collect::<Vec<_>>().into_iter().rev() { ui.add(egui::Label::new(RichText::new(l).monospace().small().color(tones(ui).dim)).truncate()); }
    }

    fn file_window(&mut self, ctx: &egui::Context, s: &Site) {
        let mut close = false;
        let look = self.project.look.clone();
        let m = Self::window(ctx, "projectfile", 560.0, |ui| {
            close |= Self::window_head(ui, s, t("Proje dosyası", "Project file"));
            if self.project.working { self.working_lines(ui); return; }
            let Some(look) = look else { ui.horizontal(|ui| { ui.spinner(); ui.label(t("Projeye bakılıyor…", "Looking at the project…")); }); return };
            let l = match look { Ok(l) => l, Err(e) => {
                ui.colored_label(RED, e);
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.button(t("Dosyayı aç", "Open the file")).clicked() { self.edit_file(&s.dir.join(project::FILE)); }
                    if ui.button(t("Yeniden bak", "Look again")).clicked() { self.look_at_project(); }
                });
                return;
            } };
            dim(ui, if l.file.is_some() { t("snc.toml projenin neye ihtiyacı olduğunu söyler. Projeyi alan kişi bu klasörde \"snc up\" yazar.", "snc.toml says what the project needs. Whoever gets the project runs \"snc up\" in its folder.") }
                else { t("Projeyi başka bilgisayarda tek komutla açmak için kodun yanına küçük bir dosya konur. Parola içermez.", "A small file next to the code lets another computer open the project with one command. It holds no passwords.") });
            ui.add_space(6.0);
            egui::Frame::new().fill(ui.visuals().extreme_bg_color).corner_radius(8).inner_margin(10).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ScrollArea::vertical().id_salt("snctoml").max_height(170.0).show(ui, |ui| ui.add(egui::Label::new(RichText::new(l.file.clone().unwrap_or_else(|| l.project.text()).trim_end()).monospace().size(12.5)).wrap()));
            });
            ui.add_space(6.0);
            for n in &l.plan.notes { ui.horizontal_wrapped(|ui| { ui.colored_label(AMBER, n); }); }
            if l.plan.steps.is_empty() { ui.colored_label(GREEN, t("Bu bilgisayarda her şey hazır, proje çalışıyor.", "Everything is ready here, the project is running.")); }
            else {
                ui.label(bold(t("Bu bilgisayarda yapılacaklar", "To do on this computer")));
                ScrollArea::vertical().id_salt("steps").max_height(150.0).show(ui, |ui| for x in &l.plan.steps {
                    ui.horizontal(|ui| {
                        let (r, _) = ui.allocate_exact_size(vec2(18.0, 18.0), egui::Sense::hover());
                        paint_icon(ui.painter(), r.center(), if x.downloads() { ico::DOWNLOAD } else { ico::RIGHT }, 12.0, if x.downloads() { EMBER } else { tones(ui).dim });
                        ui.add(egui::Label::new(x.text()).wrap());
                    });
                });
            }
            ui.add_space(8.0);
            let free = self.busy.is_none() && self.download.is_none();
            let downloads = l.plan.steps.iter().any(project::Step::downloads);
            ui.horizontal(|ui| {
                if !l.plan.steps.is_empty() {
                    let text = if downloads { t("Kur ve başlat", "Install and start") } else { t("Hazırla ve başlat", "Prepare and start") };
                    if ui.add_enabled(free, primary(text).min_size(vec2(150.0, 34.0))).clicked() {
                        let name = s.name.clone();
                        self.project_job(t("Proje hazırlanıyor…", "Preparing the project…"), t("Proje hazır", "The project is ready"), downloads, move |a, prog, log| {
                            // Read again: the file may have changed since the window opened.
                            let site = a.sites.iter().find(|x| x.name == name).cloned().ok_or_else(|| anyhow::anyhow!("{name}"))?;
                            let (p, _) = project::wanted(a, &site)?;
                            project::up(a, &name, &p, prog, log)
                        });
                    }
                } else if ui.add(primary(t("Siteyi aç", "Open the site")).min_size(vec2(130.0, 34.0))).clicked() { self.run(&format!("site:{}", s.name)); }
                if l.file.is_some() {
                    if ui.add(egui::Button::new(t("Dosyayı düzenle", "Edit the file")).min_size(vec2(120.0, 34.0))).clicked() { self.edit_file(&s.dir.join(project::FILE)); }
                    if ui.add(egui::Button::new(t("Yeniden bak", "Look again")).min_size(vec2(100.0, 34.0))).clicked() { self.look_at_project(); }
                } else if ui.add(egui::Button::new(t("Bu dosyayı projeye yaz", "Write this file into the project")).min_size(vec2(180.0, 34.0))).clicked() {
                    let r = project::write(&self.app, s, false);
                    if self.check(r).is_some() { self.toast(t("snc.toml yazıldı. Kodla birlikte paylaşın.", "snc.toml written. Share it with the code.")); self.look_at_project(); }
                }
            });
        });
        if close || m.should_close() { self.project.file = None; }
    }

    fn debug_window(&mut self, ctx: &egui::Context, s: &Site) {
        let mut close = false;
        let state = self.project.state.clone();
        let m = Self::window(ctx, "xdebug", 540.0, |ui| {
            close |= Self::window_head(ui, s, t("Adım adım hata ayıklama", "Step debugging"));
            if self.project.working { self.working_lines(ui); return; }
            let Some(state) = state else { ui.horizontal(|ui| { ui.spinner(); ui.label(t("Bakılıyor…", "Looking…")); }); return };
            let st = match state { Ok(s) => s, Err(e) => { ui.colored_label(RED, e); return; } };
            let free = self.busy.is_none() && self.download.is_none();
            let ink = ui.visuals().text_color();
            let line = |ui: &mut egui::Ui, ok: bool, name: &str, note: &str| kit::fact(ui, if ok { ico::CHECK } else { ico::RIGHT }, name, |ui| { ui.label(RichText::new(note).color(if ok { kit::readable(ui, GREEN) } else { tones(ui).dim })); });
            line(ui, st.installed && st.on, &format!("Xdebug · PHP {}", st.php), if !st.installed { t("Kurulu değil, indirilecek", "Not installed, will be downloaded") } else if st.on { t("Açık", "On") } else { t("Kurulu ama kapalı", "Installed but off") });
            if let Some((name, there)) = st.code {
                line(ui, st.launch, &format!("{name} (launch.json)"), if st.launch { t("Hazır", "Ready") } else { t("Eklenecek", "Will be added") });
                line(ui, there, &format!("{name} · PHP Debug"), if there { t("Eklenti kurulu", "Extension installed") } else { t("Eklenti kurulu değil", "Extension not installed") });
            }
            if st.storm { line(ui, true, "PhpStorm", t("Ayar gerekmez", "Needs no settings")); }
            ui.add_space(8.0);
            let ready = st.installed && st.on && (st.launch || st.code.is_none());
            if ready {
                ui.label(bold(t("Nasıl kullanılır", "How to use it")));
                if let Some((name, _)) = st.code { ui.label(format!("{name}: {}", t("kodda bir satırın soluna tıklayıp durak koyun, F5'e basın.", "click left of a line to set a breakpoint, then press F5."))); }
                if st.storm || st.code.is_none() { ui.label(t("PhpStorm: durak koyun, üstteki telefon simgesine (Start Listening) basın.", "PhpStorm: set a breakpoint and press the phone icon (Start Listening).")); }
                ui.label(t("Sonra siteyi aşağıdan açın. \"Bitir\" diyene kadar her sayfada duraklarınızda bekler.", "Then open the site below. Every page stops at your breakpoints until you press \"End\"."));
                dim(ui, format!("{} {}", t("Editörünüzün dinlediği port:", "Port your editor listens on:"), st.port));
            } else { dim(ui, t("Tek tıkla kurulur ve editörünüz ayarlanır. Yalnızca siz isteyince devreye girer.", "One click installs it and sets up your editor. It only starts when you ask for it.")); }
            ui.add_space(8.0);
            let url = s.url(&self.app.config);
            ui.horizontal(|ui| {
                if !ready {
                    if ui.add_enabled(free, primary(t("Kur ve ayarla", "Install and set up")).min_size(vec2(150.0, 34.0))).clicked() {
                        let site = s.clone();
                        self.project_job(t("Xdebug hazırlanıyor…", "Preparing Xdebug…"), t("Hata ayıklama hazır", "Debugging is ready"), !st.installed, move |a, prog, log| xdebug::setup(a, &site, prog, log));
                    }
                    return;
                }
                let up = self.status.pids.contains_key(&self.app.config.web_server) && s.enabled;
                if ui.add_enabled(up, primary(t("Hata ayıklayarak aç", "Open and debug")).min_size(vec2(160.0, 34.0))).on_disabled_hover_text(t("Önce web sunucusunu başlatın.", "Start the web server first.")).clicked() { win::shell_open(xdebug::debug_url(&url)); }
                if ui.add_enabled(up, egui::Button::new(t("Bitir", "End")).min_size(vec2(80.0, 34.0))).on_hover_text(t("Tarayıcıdaki hata ayıklama çerezini siler.", "Removes the debugging cookie from the browser.")).clicked() { win::shell_open(xdebug::stop_url(&url)); }
                if ui.add_enabled(free, egui::Button::new(t("Xdebug'ı kapat", "Turn Xdebug off")).min_size(vec2(120.0, 34.0))).clicked() {
                    let site = s.clone();
                    self.project_job(t("Xdebug kapatılıyor…", "Turning Xdebug off…"), t("Xdebug kapatıldı", "Xdebug is off"), false, move |a, _, _| xdebug::set_on(a, &site, false));
                }
            });
            if let Some((name, false)) = st.code && kit::link(ui, Mark::Icon(ico::DOWNLOAD, ink), &format!("{name}: {}", t("PHP Debug eklentisini kur", "install the PHP Debug extension")), false).clicked() && free {
                self.project_job(t("Eklenti kuruluyor…", "Installing the extension…"), t("Eklenti kuruldu", "Extension installed"), false, |_, _, log| xdebug::install_extension(log));
            }
        });
        if close || m.should_close() { self.project.debug = None; }
    }
}
