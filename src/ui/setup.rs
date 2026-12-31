//! The installer's and uninstaller's window. `sunucuk.exe --setup` runs from where the setup program unpacked it; `--uninstall` from the installed folder.
use super::{kit, settings::{inset, option}, theme::*};
use anyhow::{Context, Result, bail};
use eframe::egui::{self, Align, Align2, Color32, FontId, Layout, Margin, Rect, RichText, ScrollArea, Sense, Stroke, StrokeKind, ViewportCommand, pos2, vec2};
use std::{os::windows::process::CommandExt, path::{Path, PathBuf}, process::Command, sync::mpsc::{Receiver, Sender, channel}, time::Duration};
use sunucuk::{config::Config, i18n::{self, t}, paths::Paths, selfupdate, setup::{self as core, Also, Look, Report, Survey, Wish}, ssl, win};

const NAME: &str = "Sunucuk Kurulum";
/// Copy of the program that removes the folder it came from.
const COPY: &str = "sunucuk-kaldir-";

/// `args` begins with `--setup` or `--uninstall`. Returns the exit code: 0 done, 1 failed, 2 closed before anything happened.
pub fn run(args: &[String]) -> i32 {
    let silent = args.iter().any(|a| a.eq_ignore_ascii_case("/S"));
    match start(args, silent) {
        Ok(code) => code,
        Err(e) => {
            // Nobody watches a silent run; leave a note where one would look.
            if silent { let _ = std::fs::write(std::env::temp_dir().join("sunucuk-setup.log"), format!("{e:#}\r\n")); }
            else { rfd::MessageDialog::new().set_level(rfd::MessageLevel::Error).set_title(NAME).set_description(format!("{e:#}")).show(); }
            1
        }
    }
}

fn start(args: &[String], silent: bool) -> Result<i32> {
    if cfg!(debug_assertions) && std::env::var_os("SUNUCUK_TEST_PLACES").is_none() { bail!("a debug build only installs into SUNUCUK_TEST_PLACES"); }
    let has = |a: &str| args.iter().any(|x| x.eq_ignore_ascii_case(a));
    let here = selfupdate::program_dir()?;
    let mode = if args[0] == "--setup" {
        // As other installers take it: the last argument, with spaces but without quotes.
        let given = args.iter().position(|a| a.get(..3).is_some_and(|p| p.eq_ignore_ascii_case("/D="))).map(|i| PathBuf::from(args[i..].join(" ")[3..].trim_end_matches('\\')));
        let dir = given.clone().unwrap_or_else(core::suggested);
        language(&dir);
        let had = core::shortcuts(&dir);
        let known = dir.join("sunucuk.exe").is_file();
        let w = Wish { menu: if known { had.0 } else { true } && !has("/NOMENU"), desktop: if known { had.1 } else { true } && !has("/NODESKTOP"), dir };
        if silent { core::install(&here, &w, &|_| ())?; return Ok(0); }
        Mode::Install { files: here, new: selfupdate::CURRENT.into(), text: w.dir.display().to_string(), look: core::look(&w.dir, selfupdate::CURRENT), wish: w }
    } else {
        let Some(root) = args.iter().position(|a| a == "--from").and_then(|i| args.get(i + 1)).map(PathBuf::from) else {
            language(&here);
            // Works from a portable copy as well, but only from a folder with Sunucuk in it.
            if !core::removable(&here) { bail!("{}: {}", here.display(), t("burada kurulu bir Sunucuk yok", "there is no Sunucuk installed here")); }
            return move_out(&here, silent).map(|_| 0);
        };
        language(&root);
        if silent { let r = core::uninstall(&root, Also::default(), &|_| ()); erase_self(); return Ok(i32::from(!r?.problems.is_empty())); }
        Mode::Remove { also: Also::default(), survey: None, root }
    };
    let code = std::sync::Arc::new(std::sync::atomic::AtomicI32::new(2));
    let removing = matches!(mode, Mode::Remove { .. });
    let out = code.clone();
    let r = window(move |cc| Wizard::new(cc, mode, out));
    if removing { erase_self(); }
    r.map(|_| code.load(std::sync::atomic::Ordering::SeqCst))
}

fn language(root: &Path) { i18n::set_language(&Config::load(&Paths { root: root.into() }).map_or("auto".into(), |c| c.language)); }

/// A running program cannot delete itself, so a copy in the temporary folder does the work.
fn move_out(root: &Path, silent: bool) -> Result<()> {
    let dir = std::env::temp_dir().join(format!("{COPY}{}", std::process::id()));
    std::fs::create_dir(&dir).with_context(|| dir.display().to_string())?;
    let exe = dir.join("sunucuk.exe");
    std::fs::copy(std::env::current_exe()?, &exe)?;
    let mut c = Command::new(exe);
    c.args(["--uninstall", "--from"]).arg(root).current_dir(std::env::temp_dir());
    if silent { c.arg("/S"); }
    c.spawn()?;
    Ok(())
}

/// Has the copy deleted once it has ended. Only ever our own folder with a single file in it.
fn erase_self() {
    let Ok(dir) = selfupdate::program_dir() else { return };
    let Some(name) = dir.file_name().map(|n| n.to_string_lossy().into_owned()).filter(|n| n.starts_with(COPY)) else { return };
    let _ = std::env::set_current_dir(std::env::temp_dir());
    let _ = Command::new(sunucuk::env::comspec()).raw_arg(format!("/D /C ping -n 3 127.0.0.1 >nul & del /Q \"{name}\\sunucuk.exe\" & rd \"{name}\"")).current_dir(dir.parent().unwrap_or(&dir)).creation_flags(win::NO_WINDOW).spawn();
}

fn window(make: impl FnOnce(&eframe::CreationContext<'_>) -> Wizard + 'static) -> Result<()> {
    let icon = egui::IconData { rgba: crate::brand::ICON.2.to_vec(), width: crate::brand::ICON.0, height: crate::brand::ICON.1 };
    let v = egui::ViewportBuilder::default().with_title(NAME).with_inner_size([760.0, 520.0]).with_resizable(false).with_decorations(false).with_icon(icon);
    #[cfg(debug_assertions)]
    let v = if std::env::var_os("SUNUCUK_OFFSCREEN").is_some() { v.with_position([-6000.0, 0.0]).with_active(false).with_taskbar(false) } else { v };
    let options = eframe::NativeOptions { viewport: v, centered: std::env::var_os("SUNUCUK_OFFSCREEN").is_none() || !cfg!(debug_assertions), ..Default::default() };
    eframe::run_native(NAME, options, Box::new(move |cc| Ok(Box::new(make(cc))))).map_err(|e| anyhow::anyhow!("{e}"))
}

enum Mode {
    Install { files: PathBuf, new: String, text: String, look: Look, wish: Wish },
    Remove { root: PathBuf, also: Also, survey: Option<Survey> },
}

enum Phase { Choose, Work(String), Failed(String), Done(Report) }

enum News { Step(String), Picked(PathBuf), Survey(Survey), Installed(Result<()>), Removed(Result<Report>), Untrusted(Result<()>) }

struct Wizard {
    mode: Mode,
    phase: Phase,
    tx: Sender<News>,
    rx: Receiver<News>,
    code: std::sync::Arc<std::sync::atomic::AtomicI32>,
    mascot: egui::TextureHandle,
    ribbons: egui::TextureHandle,
    picking: bool,
    /// Removing the certificate: under way, or what came of it.
    cert: Option<Result<(), String>>,
    cert_busy: bool,
    #[cfg(debug_assertions)]
    test: Test,
}

impl Wizard {
    fn new(cc: &eframe::CreationContext<'_>, mode: Mode, code: std::sync::Arc<std::sync::atomic::AtomicI32>) -> Self {
        install(&cc.egui_ctx);
        cc.egui_ctx.set_theme(egui::ThemePreference::Dark);
        let (tx, rx) = channel();
        let me = Self { mode, phase: Phase::Choose, tx, rx, code, mascot: picture(&cc.egui_ctx, "mascot", crate::brand::MASCOT), ribbons: cc.egui_ctx.load_texture("ribbons", ribbons(), egui::TextureOptions::LINEAR), picking: false, cert: None, cert_busy: false,
            #[cfg(debug_assertions)]
            test: Test::new() };
        if let Mode::Remove { root, .. } = &me.mode { let root = root.clone(); me.work(&cc.egui_ctx, move |_| News::Survey(core::survey(&root))); }
        me
    }

    fn work(&self, ctx: &egui::Context, f: impl FnOnce(&dyn Fn(&str)) -> News + Send + 'static) {
        let (tx, ctx) = (self.tx.clone(), ctx.clone());
        std::thread::spawn(move || {
            let r = f(&|s| { let _ = tx.send(News::Step(s.into())); ctx.request_repaint(); });
            let _ = tx.send(r);
            ctx.request_repaint();
        });
    }

    fn news(&mut self) {
        while let Ok(n) = self.rx.try_recv() {
            match n {
                News::Step(s) => self.phase = Phase::Work(s),
                News::Picked(p) => { self.picking = false; if let Mode::Install { text, wish, look, new, .. } = &mut self.mode && !p.as_os_str().is_empty() { wish.dir = core::within(&p); *text = wish.dir.display().to_string(); *look = core::look(&wish.dir, new); } }
                News::Survey(s) => if let Mode::Remove { survey, .. } = &mut self.mode { *survey = Some(s); },
                News::Installed(r) => self.end(r.map(|_| Report::default())),
                News::Removed(r) => self.end(r),
                News::Untrusted(r) => { self.cert_busy = false; self.cert = Some(r.map_err(|e| format!("{e:#}"))); }
            }
        }
    }

    fn end(&mut self, r: Result<Report>) {
        self.code.store(i32::from(r.is_err()), std::sync::atomic::Ordering::SeqCst);
        self.phase = match r { Ok(r) => Phase::Done(r), Err(e) => Phase::Failed(format!("{e:#}")) };
    }

    // ---- Drawing --------------------------------------------------------------------------

    fn side(&self, ui: &mut egui::Ui, r: Rect) {
        let c = tones(ui);
        ui.painter().rect_filled(r, 0.0, c.nav);
        let whole = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        ui.painter().image(self.ribbons.id(), Rect::from_min_max(pos2(r.left(), r.bottom() - 300.0), r.max), whole, Color32::WHITE);
        ui.painter().vline(r.right(), r.y_range(), Stroke::new(1.0, c.line));
        let m = Rect::from_center_size(pos2(r.center().x, r.top() + 118.0), vec2(116.0, 116.0));
        ui.painter().image(self.mascot.id(), m, whole, Color32::WHITE);
        ui.painter().text(pos2(r.center().x, m.bottom() + 26.0), Align2::CENTER_CENTER, "Sunucuk", kit::bold_font(24.0), ui.visuals().text_color());
        ui.painter().text(pos2(r.center().x, m.bottom() + 50.0), Align2::CENTER_CENTER, t("Yerel geliştirme ortamı", "Local development environment"), FontId::proportional(12.0), c.dim);
        if let Mode::Install { new, .. } = &self.mode { ui.painter().text(pos2(r.center().x, r.bottom() - 22.0), Align2::CENTER_CENTER, format!("{} {new} · MIT", t("Sürüm", "Version")), FontId::proportional(12.0), c.dim); }
    }

    fn title(ui: &mut egui::Ui, title: &str, sub: &str) {
        ui.label(bold(title).size(22.0));
        dim(ui, sub);
        ui.add_space(6.0);
    }

    fn install_page(&mut self, ui: &mut egui::Ui) {
        let Mode::Install { files, new, text, look, wish } = &mut self.mode else { return };
        let have = look.have.clone();
        let update = have.as_ref().is_some_and(|v| !v.is_empty());
        let (title, sub) = match &have {
            Some(v) if v == new => (t("Yeniden kur", "Install again"), format!("Sunucuk {v} {}", t("bu klasörde kurulu. Program dosyaları yenilenir; projeleriniz, veritabanlarınız ve ayarlarınız kalır.", "is installed in this folder. The program files are renewed; your projects, databases and settings stay."))),
            Some(v) if !v.is_empty() => (t("Sunucuk'u güncelle", "Update Sunucuk"), format!("{v} → {new}. {}", t("Projeleriniz, veritabanlarınız ve ayarlarınız kalır.", "Your projects, databases and settings stay."))),
            Some(_) => (t("Sunucuk'u kur", "Install Sunucuk"), t("Bu klasörde önceki kurulumdan kalan projeler ve ayarlar var; olduğu gibi kullanılacak.", "This folder holds projects and settings of an earlier install; they are used as they are.").to_string()),
            None => (t("Sunucuk'u kur", "Install Sunucuk"), t("Yalnızca sizin hesabınıza kurulur, yönetici izni gerekmez.", "Installed for your account only; no administrator rights needed.").to_string()),
        };
        Self::title(ui, title, &sub);
        ui.label(bold(t("Klasör", "Folder")));
        let mut pick = false;
        ui.horizontal(|ui| {
            let w = ui.available_width() - 92.0;
            if ui.add(egui::TextEdit::singleline(text).desired_width(w - 16.0).margin(vec2(8.0, 7.0))).changed() {
                wish.dir = PathBuf::from(text.trim().trim_matches('"').replace('/', "\\").trim_end_matches('\\'));
                *look = core::look(&wish.dir, new);
            }
            pick = ui.add_enabled(!self.picking, egui::Button::new(t("Seç…", "Choose…")).min_size(vec2(84.0, 31.0))).clicked();
        });
        let line = |ui: &mut egui::Ui, icon: &str, s: &str, c: Color32| { ui.horizontal(|ui| { let (r, _) = ui.allocate_exact_size(vec2(16.0, 18.0), Sense::hover()); paint_icon(ui.painter(), r.center(), icon, 13.0, c); ui.add(egui::Label::new(RichText::new(s).size(13.0).color(c)).wrap()); }); };
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            if let Some(s) = &look.stop { line(ui, ico::WARN, s, RED); }
            else if look.warn.is_empty() { dim(ui, t("Projeleriniz de bu klasörde, www içinde durur. Kısa ve boşluksuz bir yol en az sorun çıkarır.", "Your projects live in this folder too, in www. A short path without spaces causes the least trouble.")); }
            for s in look.warn.iter().filter(|_| look.stop.is_none()) { line(ui, ico::INFO, s, AMBER); }
            if look.running && look.stop.is_none() { line(ui, ico::INFO, t("Sunucuk şu an açık; kurulum onu kapatır. Çalışan servisler durmaz.", "Sunucuk is open; the installer closes it. Running services do not stop."), AMBER); }
        });
        ui.add_space(8.0);
        for (on, s) in [(&mut wish.menu, t("Başlat menüsüne ekle", "Add to the Start menu")), (&mut wish.desktop, t("Masaüstüne kısayol koy", "Put a shortcut on the desktop"))] { tick(ui, on, s); }
        let (mut go, mut close) = (false, false);
        foot(ui, |ui| {
            go = ui.add_enabled(look.stop.is_none(), primary(if have.as_ref() == Some(new) { t("Yeniden kur", "Install again") } else if update { t("Güncelle", "Update") } else { t("Kur", "Install") }).min_size(vec2(120.0, 36.0))).clicked();
            close = ui.add(egui::Button::new(t("Vazgeç", "Cancel")).min_size(vec2(90.0, 36.0))).clicked();
        });
        let (files, wish, ctx) = (files.clone(), wish.clone(), ui.ctx().clone());
        if close { ctx.send_viewport_cmd(ViewportCommand::Close); }
        if pick {
            self.picking = true;
            let from = wish.dir.ancestors().find(|a| a.is_dir()).map(Path::to_path_buf);
            self.work(&ctx, move |_| { let mut d = rfd::FileDialog::new(); if let Some(f) = from { d = d.set_directory(f); } News::Picked(d.pick_folder().unwrap_or_default()) });
        }
        if go {
            self.phase = Phase::Work(String::new());
            self.work(&ctx, move |step| News::Installed(core::install(&files, &wish, step)));
        }
    }

    fn remove_page(&mut self, ui: &mut egui::Ui) {
        let Mode::Remove { root, also, survey } = &mut self.mode else { return };
        Self::title(ui, t("Sunucuk'u kaldır", "Remove Sunucuk"), &format!("{}. {}", root.display(), t("İşaretlemediğiniz her şey klasörde kalır.", "Everything you do not tick stays in the folder.")));
        let mut any = false;
        ScrollArea::vertical().max_height(ui.available_height() - 96.0).auto_shrink([false, true]).show(ui, |ui| match survey {
            None => { ui.horizontal(|ui| { ui.spinner(); dim(ui, t("Klasöre bakılıyor…", "Looking at the folder…")); }); }
            Some(s) => {
                let things = |n: usize, tr: &str, en: &str| format!("{n} {}", t(tr, en));
                let rows = [
                    (&mut also.packages, s.packages, ico::BOX, t("İndirilen paketler", "Downloaded packages"), things(s.packages.count, "paket (PHP, MySQL…); yeniden indirilebilir", "packages (PHP, MySQL…); can be downloaded again"), false),
                    (&mut also.projects, s.projects, ico::FOLDER, t("Projeler", "Projects"), things(s.projects.count, "proje, www klasörü", "projects, the www folder"), true),
                    (&mut also.data, s.data, ico::DB, t("Veritabanları", "Databases"), t("Bütün sunucuların verileri, data klasörü", "Data of all servers, the data folder").into(), true),
                    (&mut also.backups, s.backups, ico::SAVE, t("Yedekler", "Backups"), t("Veritabanı ve .env yedekleri, backup klasörü", "Backups of databases and .env, the backup folder").into(), true),
                    (&mut also.settings, s.settings, ico::GEAR, t("Ayarlar", "Settings"), t("Yedekleme şifresi ve sertifika anahtarı da bunların içinde", "Includes the backup password and the certificate key").into(), true),
                ];
                if rows.iter().all(|r| r.1.count == 0) { dim(ui, t("Klasörde programdan başka bir şey yok.", "There is nothing but the program in the folder.")); return; }
                inset(ui, |ui| for (on, share, icon, name, sub, yours) in rows {
                    if share.count == 0 { continue; }
                    any |= *on && yours;
                    option(ui, icon, &format!("{name} · {}", kit::size_text(share.bytes)), &sub, 44.0, |ui| if switch(ui, *on, name) { *on = !*on; });
                });
            }
        });
        ui.add_space(4.0);
        if any { ui.add(egui::Label::new(RichText::new(t("İşaretlediğiniz projeler, veritabanları, yedekler ve ayarlar Geri Dönüşüm Kutusu'na taşınır.", "The projects, databases, backups and settings you ticked go to the Recycle Bin.")).size(13.0).color(AMBER)).wrap()); }
        let (mut go, mut close) = (false, false);
        foot(ui, |ui| {
            go = ui.add_enabled(survey.is_some(), egui::Button::new(bold(t("Kaldır", "Remove")).color(Color32::WHITE)).fill(Color32::from_rgb(180, 52, 52)).min_size(vec2(120.0, 36.0))).clicked();
            close = ui.add(egui::Button::new(t("Vazgeç", "Cancel")).min_size(vec2(90.0, 36.0))).clicked();
        });
        let (root, also, ctx) = (root.clone(), *also, ui.ctx().clone());
        if close { ctx.send_viewport_cmd(ViewportCommand::Close); }
        if go {
            self.phase = Phase::Work(String::new());
            self.work(&ctx, move |step| News::Removed(core::uninstall(&root, also, step)));
        }
    }

    fn done_page(&mut self, ui: &mut egui::Ui) {
        let Phase::Done(r) = &self.phase else { return };
        let (mut close, mut open, mut untrust) = (false, false, false);
        match &self.mode {
            Mode::Install { wish, .. } => {
                ui.add_space(40.0);
                Self::title(ui, t("Sunucuk hazır", "Sunucuk is ready"), &wish.dir.display().to_string());
                dim(ui, t("İlk açılışta PHP, MySQL ve web sunucusunu tek tıkla indirebilirsiniz. Kaldırmak isterseniz Windows Ayarları > Uygulamalar'da.", "On first start you can download PHP, MySQL and a web server with one click. To remove it, look in Windows Settings > Apps."));
                foot(ui, |ui| {
                    open = ui.add(primary(t("Sunucuk'u aç", "Open Sunucuk")).min_size(vec2(140.0, 36.0))).clicked();
                    close = ui.add(egui::Button::new(t("Kapat", "Close")).min_size(vec2(90.0, 36.0))).clicked();
                });
            }
            Mode::Remove { root, .. } => {
                let still = format!("{} {}", root.display(), t("içinde şunlar duruyor:", "still holds:"));
                Self::title(ui, t("Sunucuk kaldırıldı", "Sunucuk was removed"), if r.left.is_empty() && r.certificate.is_none() { t("Geride bir şey kalmadı.", "Nothing is left behind.") } else { &still });
                ScrollArea::vertical().max_height(ui.available_height() - 52.0).auto_shrink([false, true]).show(ui, |ui| {
                    if !r.problems.is_empty() { banner(ui, RED, |ui| { ui.label(bold(t("Bunlar geri alınamadı", "These could not be undone"))); for p in &r.problems { ui.add(egui::Label::new(p).wrap().selectable(true)); } }); }
                    if r.certificate.is_some() {
                        let done = matches!(self.cert, Some(Ok(())));
                        let sub = match &self.cert { Some(Ok(())) => t("Windows artık bu sertifikaya güvenmiyor.", "Windows no longer trusts this certificate.").to_string(), Some(Err(e)) => e.clone(), None => t("Windows, Sunucuk'un yerel HTTPS sertifikasına hâlâ güveniyor. Kaldırırken Windows onay ister.", "Windows still trusts Sunucuk's local HTTPS certificate. Windows asks for confirmation when you remove it.").into() };
                        inset(ui, |ui| option(ui, ico::SHIELD, t("HTTPS sertifikası", "HTTPS certificate"), &sub, if done { 0.0 } else { 150.0 }, |ui| if !done { untrust = ui.add_enabled(!self.cert_busy, egui::Button::new(t("Sertifikayı kaldır", "Remove certificate"))).clicked(); }));
                    }
                    if !r.left.is_empty() { inset(ui, |ui| for (what, why) in &r.left { option(ui, ico::FOLDER, Path::new(what).strip_prefix(root).map_or(what.as_str(), |n| n.to_str().unwrap_or(what)), why, 0.0, |_| ()); }); }
                });
                let there = root.is_dir();
                foot(ui, |ui| {
                    close = ui.add(primary(t("Bitti", "Done")).min_size(vec2(120.0, 36.0))).clicked();
                    if there && ui.add(egui::Button::new(t("Klasörü aç", "Open folder")).min_size(vec2(110.0, 36.0))).clicked() { win::shell_open(root); }
                });
            }
        }
        if untrust && let Some(pem) = r.certificate.clone() { self.cert_busy = true; self.work(ui.ctx(), move |_| News::Untrusted(ssl::untrust(&pem))); }
        if open && let Mode::Install { wish, .. } = &self.mode && let Err(e) = Command::new(wish.dir.join("sunucuk.exe")).current_dir(&wish.dir).spawn() { self.phase = Phase::Failed(format!("sunucuk.exe: {e}")); return; }
        if open || close { ui.ctx().send_viewport_cmd(ViewportCommand::Close); }
    }

    fn failed_page(&mut self, ui: &mut egui::Ui) {
        let Phase::Failed(e) = &self.phase else { return };
        Self::title(ui, t("Tamamlanamadı", "Could not finish"), t("Projelerinize ve verilerinize dokunulmadı.", "Your projects and data were not touched."));
        banner(ui, RED, |ui| ScrollArea::vertical().max_height(220.0).show(ui, |ui| ui.add(egui::Label::new(e).wrap().selectable(true))));
        let (mut again, mut close) = (false, false);
        foot(ui, |ui| {
            again = ui.add(primary(t("Geri", "Back")).min_size(vec2(120.0, 36.0))).clicked();
            close = ui.add(egui::Button::new(t("Kapat", "Close")).min_size(vec2(90.0, 36.0))).clicked();
        });
        if close { ui.ctx().send_viewport_cmd(ViewportCommand::Close); }
        if again {
            if let Mode::Install { wish, look, new, .. } = &mut self.mode { *look = core::look(&wish.dir, new); }
            self.phase = Phase::Choose;
        }
    }
}

/// The buttons at the lower edge, from the right.
fn foot(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    let r = ui.max_rect();
    ui.scope_builder(egui::UiBuilder::new().max_rect(Rect::from_min_max(pos2(r.left(), r.bottom() - 36.0), r.max)).layout(Layout::right_to_left(Align::Center)), add);
}

fn tick(ui: &mut egui::Ui, on: &mut bool, text: &str) {
    let g = ui.painter().layout_no_wrap(text.into(), FontId::proportional(14.0), ui.visuals().text_color());
    let (r, resp) = ui.allocate_exact_size(vec2(g.size().x + 28.0, 26.0), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, *on, text));
    let b = Rect::from_center_size(pos2(r.left() + 9.0, r.center().y), vec2(18.0, 18.0));
    ui.painter().rect(b, 5.0, if *on { EMBER } else { tones(ui).card }, Stroke::new(1.0, if *on || resp.hovered() || resp.has_focus() { EMBER } else { tones(ui).dim }), StrokeKind::Inside);
    if *on { paint_icon(ui.painter(), b.center(), ico::CHECK, 11.0, Color32::from_rgb(34, 18, 4)); }
    ui.painter().galley(pos2(r.left() + 28.0, r.center().y - g.size().y / 2.0), g, ui.visuals().text_color());
    if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() { *on = !*on; }
}

impl eframe::App for Wizard {
    #[cfg(debug_assertions)]
    fn raw_input_hook(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) { self.test.step(ctx, raw); }

    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        self.news();
        // Half an install is worse than waiting a second.
        let busy = matches!(self.phase, Phase::Work(_)) || self.cert_busy;
        if busy && ui.input(|i| i.viewport().close_requested()) { ui.ctx().send_viewport_cmd(ViewportCommand::CancelClose); }
        egui::CentralPanel::default().frame(egui::Frame::new().fill(ui.visuals().panel_fill)).show(ui, |ui| {
            let r = ui.max_rect();
            let drag = ui.interact(r, egui::Id::unique("drag"), Sense::click_and_drag());
            if drag.drag_started_by(egui::PointerButton::Primary) { ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag); }
            let left = Rect::from_min_size(r.min, vec2(210.0, r.height()));
            self.side(ui, left);
            let main = Rect::from_min_max(pos2(left.right(), r.top()), r.max);
            // Languages and the close button.
            let top = Rect::from_min_max(pos2(main.left(), r.top() + 8.0), pos2(r.right() - 10.0, r.top() + 40.0));
            let mut bar = ui.new_child(egui::UiBuilder::new().id_salt("top").max_rect(top).layout(Layout::right_to_left(Align::Center)));
            if !busy {
                if icon_button(&mut bar, ico::CLOSE, "", false, vec2(0.0, 0.0)).on_hover_text(t("Kapat", "Close")).clicked() { bar.ctx().send_viewport_cmd(ViewportCommand::Close); }
                bar.add_space(4.0);
                for (id, name, on) in [("en", "English", !i18n::is_turkish()), ("tr", "Türkçe", i18n::is_turkish())] { if bar.selectable_label(on, name).clicked() { i18n::set_language(id); if let Mode::Install { wish, look, new, .. } = &mut self.mode { *look = core::look(&wish.dir, new); } } }
            }
            let frame = egui::Frame::new().inner_margin(Margin { left: 28, right: 28, top: 50, bottom: 22 });
            ui.scope_builder(egui::UiBuilder::new().id_salt("main").max_rect(main), |ui| frame.show(ui, |ui| {
                ui.set_min_size(ui.available_size());
                match &self.phase {
                    Phase::Choose => if matches!(self.mode, Mode::Install { .. }) { self.install_page(ui) } else { self.remove_page(ui) },
                    Phase::Work(s) => {
                        ui.add_space(ui.available_height() / 2.0 - 50.0);
                        ui.vertical_centered(|ui| { ui.add(egui::Spinner::new().size(34.0).color(EMBER)); ui.add_space(8.0); ui.label(s); });
                    }
                    Phase::Failed(_) => self.failed_page(ui),
                    Phase::Done(_) => self.done_page(ui),
                }
            }));
            ui.painter().rect_stroke(r, 0.0, Stroke::new(1.0, tones(ui).line), StrokeKind::Inside);
        });
        #[cfg(debug_assertions)]
        if self.test.on() { ui.ctx().request_repaint_after(Duration::from_millis(30)); }
        if busy || self.picking { ui.ctx().request_repaint_after(Duration::from_millis(200)); }
    }
}

/// Drives the window from SUNUCUK_CLICKS, a small part of what `shots.rs` does for the main one.
#[cfg(debug_assertions)]
struct Test { steps: std::collections::VecDeque<String>, active: bool, next: std::time::Instant, got: std::sync::Arc<std::sync::Mutex<Option<(String, std::sync::Arc<egui::ColorImage>)>>> }

#[cfg(debug_assertions)]
impl Test {
    fn new() -> Self {
        let s = std::env::var("SUNUCUK_CLICKS").unwrap_or_default();
        Self { active: !s.is_empty(), steps: s.split(';').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect(), next: std::time::Instant::now() + Duration::from_secs(2), got: Default::default() }
    }
    fn on(&self) -> bool { self.active }
    fn step(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        if !self.active { return; }
        raw.events.retain(|e| !matches!(e, egui::Event::PointerMoved(_) | egui::Event::PointerGone | egui::Event::PointerButton { .. }));
        if let Some((name, img)) = self.got.lock().unwrap().take() { super::shots::save_bmp(name.into(), &img); }
        if std::time::Instant::now() < self.next { return; }
        let Some(s) = self.steps.pop_front() else { self.active = false; ctx.send_viewport_cmd(ViewportCommand::Close); return };
        self.next = std::time::Instant::now() + Duration::from_millis(150);
        let (cmd, arg) = s.split_once(' ').unwrap_or((&s, ""));
        let pos = || { let mut n = arg.split(' ').filter_map(|n| n.parse().ok()); pos2(n.next().unwrap_or(0.0), n.next().unwrap_or(0.0)) };
        let press = |pressed| egui::Event::PointerButton { pos: pos(), button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        match cmd {
            "click" => { for p in ["up", "down", "move"] { self.steps.push_front(format!("{p} {arg}")); } }
            "move" => raw.events.push(egui::Event::PointerMoved(pos())),
            "down" => raw.events.push(press(true)),
            "up" => raw.events.push(press(false)),
            "text" => raw.events.push(egui::Event::Text(arg.into())),
            "all" => for pressed in [true, false] { raw.events.push(egui::Event::Key { key: egui::Key::A, physical_key: None, pressed, repeat: false, modifiers: egui::Modifiers::COMMAND }); },
            "wait" => self.next += Duration::from_millis(arg.parse().unwrap_or(0)),
            "light" => ctx.set_theme(egui::ThemePreference::Light),
            "shot" => {
                let (got, name) = (self.got.clone(), arg.to_string());
                ctx.send_viewport_cmd(ViewportCommand::Screenshot(egui::ScreenshotCallback::new(move |i| *got.lock().unwrap() = Some((name.clone(), i)))));
                self.next += Duration::from_millis(500);
            }
            _ => eprintln!("? {s}"),
        }
    }
}
