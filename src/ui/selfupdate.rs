//! Sunucuk's own new version: notice, notes, and the one click that installs it. The work is in `core::selfupdate`.
use super::{Msg, TITLE, Ui, kit, theme::*};
use eframe::egui::{self, RichText, ScrollArea, vec2};
use std::{sync::{Arc, OnceLock, atomic::Ordering::SeqCst}, time::Duration};
use sunucuk::{download::Progress, i18n::t, selfupdate::{self as core, Manifest, Offer, Store}, setup, updates::now};

/// How this process came to be, when an update started it.
pub enum Birth { Updated(String), /// The new version did not start; this is the old one again.
    Failed(String) }
pub static BIRTH: OnceLock<Birth> = OnceLock::new();

#[derive(Default)]
pub struct State {
    store: Store,
    offer: Option<Offer>,
    /// The window with the notes.
    open: bool,
    /// New files are in place; restart as soon as nothing is running.
    ready: bool,
    /// The installer asked for the window to close.
    asked: bool,
    /// Closing without stopping the services.
    pub leaving: bool,
}

impl State {
    fn manifest(&self) -> Option<&Manifest> { match &self.offer { Some(Offer::Ready(m) | Offer::ByHand(m)) => Some(m), _ => None } }
}

impl Ui {
    pub fn start_own(&mut self) {
        self.own.store = Store::load(&self.app.paths);
        match BIRTH.get() {
            Some(Birth::Updated(from)) => {
                self.toast(format!("Sunucuk {from} → {}", core::CURRENT));
                if let Ok(d) = core::program_dir() { setup::note_version(&d, core::CURRENT); }
            }
            Some(Birth::Failed(v)) => {
                self.own.store.failed = v.clone();
                self.own.store.save(&self.app.paths);
                self.error = Some(format!("Sunucuk {v} {}", t("bu bilgisayarda açılmadı. Önceki sürüme dönüldü; projeleriniz ve ayarlarınız yerinde.", "did not start on this computer. The previous version is back; your projects and settings are untouched.")));
            }
            None => {}
        }
        self.own.offer = Some(self.own.store.offer());
        if core::feed().is_none() { return; }
        // Same rhythm as the packages: shortly after the start, then twice a day.
        let (shared, tx, ctx) = (self.shared.clone(), self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let mut due = 3600;
            loop {
                std::thread::sleep(Duration::from_secs(if due == 3600 { 2 } else { 600 }));
                let app = shared.lock().unwrap().clone();
                let old = now().abs_diff(Store::load(&app.paths).checked) > due;
                due = 12 * 3600;
                if !app.config.check_updates || !old { continue; }
                let r = core::feed().map(core::fetch);
                if let Some(Ok(got)) = r && tx.send(Msg::Then(Box::new(move |ui| ui.got_own(got, false)))).is_err() { return; }
                ctx.request_repaint_of(egui::ViewportId::ROOT);
            }
        });
    }

    /// The window is up: whoever started this version can stop watching.
    pub fn own_shown(&self) { if let (Some(Birth::Updated(_)), Ok(d)) = (BIRTH.get(), core::program_dir()) { core::started(&d); } }

    pub fn check_own_now(&mut self) {
        if core::feed().is_none() { return; }
        self.later(|_| core::feed().map(core::fetch), |ui, r| match r { Some(Ok(got)) => ui.got_own(got, true), Some(Err(e)) => ui.error = Some(format!("{e:#}")), None => {} });
    }

    fn got_own(&mut self, (text, m): (String, Manifest), asked: bool) {
        (self.own.store.checked, self.own.store.signed) = (now(), text);
        self.own.offer = Some(core::offer(m, core::CURRENT));
        if let Some(v) = self.own.manifest().map(|m| m.version.clone()) {
            let line = format!("Sunucuk {v} {}", t("çıktı", "is out"));
            if asked { self.toast(line); }
            else if self.own.store.told != v && self.app.config.notify.updates { self.tell(TITLE, &line, "own-update"); }
            self.own.store.told = v;
        }
        self.own.store.save(&self.app.paths);
    }

    pub fn own_waits(&self) -> bool { self.own.manifest().is_some() }
    pub fn open_own(&mut self) { if self.own_waits() { self.own.open = true; } }

    /// Why Sunucuk cannot be closed right now.
    fn own_busy(&self) -> Option<&'static str> {
        if self.own_blocked() { Some(t("Yedekleme ya da taşıma sürüyor; bitince yeniden deneyin", "A backup or a move is running; try again when it is done")) }
        else if self.busy.is_some() || self.download.is_some() || self.form.creating { Some(t("Süren iş bitsin", "Another job is running")) } else { None }
    }

    /// Downloads, checks and swaps in the background. The restart follows by itself.
    fn install_own(&mut self) {
        let Some(Offer::Ready(m)) = self.own.offer.clone() else { return };
        if self.own.ready || self.own_busy().is_some() { return; }
        self.own.open = false;
        let prog = Arc::new(Progress::default());
        self.download = Some((format!("Sunucuk {}", m.version), prog.clone()));
        let tx = self.tx.clone();
        self.job(None, None, move |_, log| {
            let dir = core::program_dir()?;
            log(format!("↓ {}", m.url));
            let l = core::prepare(&dir, &m, &prog)?;
            if let Err(e) = core::swap(&dir, &l, &m.version) { core::clear(l); return Err(e); }
            log(format!("✓ Sunucuk {}", m.version));
            let _ = tx.send(Msg::Then(Box::new(|ui| ui.own.ready = true)));
            Ok(())
        });
    }

    /// `snc self-update` put new files in place.
    pub fn restart_own(&mut self) { if core::program_dir().is_ok_and(|d| core::waiting(&d)) { self.own.ready = true; } }
    pub fn leave_asked(&mut self) { self.own.asked = true; self.own_tick(); }

    /// Restarts for an update or closes for the installer, once nothing is in the way.
    pub fn own_tick(&mut self) {
        if !(self.own.ready || self.own.asked) || self.quitting || self.own_busy().is_some() { return; }
        if self.own.ready {
            let r = core::program_dir().and_then(|d| core::hand_over(&d).inspect_err(|_| if let Ok(l) = core::lock(&d) { if core::revert(&d, &l).is_ok() { core::clear(l); } }));
            if r.is_err() { self.own.ready = false; }
            if self.check(r).is_none() { return; }
        }
        (self.quitting, self.own.leaving) = (true, true);
        self.tunnel = None;
        self.may_close.store(true, SeqCst);
        self.ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::Close);
    }

    /// Notice on the dashboard and in the notifications.
    pub fn own_banner(&mut self, ui: &mut egui::Ui) {
        if self.own.ready {
            banner(ui, EMBER, |ui| ui.horizontal(|ui| { ui.spinner(); ui.label(t("Yeni Sunucuk hazır. Süren iş bitince kendiliğinden yeniden açılacak.", "The new Sunucuk is ready. It reopens by itself when the running job is done.")); }));
            return;
        }
        let Some(m) = self.own.manifest().cloned() else { return };
        if self.download.is_some() { return; }
        let (mut go, mut look) = (false, false);
        banner(ui, EMBER, |ui| super::pages::row(ui, |ui| {
            let (r, _) = ui.allocate_exact_size(vec2(20.0, 24.0), egui::Sense::hover());
            paint_icon(ui.painter(), r.center(), ico::UP, 15.0, EMBER);
            ui.label(bold(format!("Sunucuk {} {}", m.version, t("çıktı", "is out"))));
        }, |ui| {
            if matches!(self.own.offer, Some(Offer::Ready(_))) { go = self.own_button(ui); }
            look = ui.button(t("Yenilikler", "What's new")).clicked();
        }));
        if go { self.install_own(); }
        if look { self.own.open = true; }
    }

    fn own_button(&self, ui: &mut egui::Ui) -> bool {
        let why = self.own_busy();
        ui.add_enabled(why.is_none(), primary(t("Güncelle ve yeniden başlat", "Update and restart")))
            .on_hover_text(t("Pencere kapanıp yeni sürümle açılır. Çalışan servisler, projeleriniz ve ayarlarınız olduğu gibi kalır.", "The window closes and opens again with the new version. Running services, your projects and settings stay as they are."))
            .on_disabled_hover_text(why.unwrap_or_default()).clicked()
    }

    pub fn own_window(&mut self, ctx: &egui::Context) {
        let Some(m) = self.own.manifest().filter(|_| self.own.open).cloned() else { return };
        let (mut close, mut go) = (false, false);
        let screen = ctx.content_rect();
        let r = Self::window(ctx, "ownupdate", (screen.width() - 70.0).min(560.0), |ui| {
            super::pages::row(ui, |ui| { ui.label(bold(format!("Sunucuk {}", m.version)).size(18.0)); }, |ui| close |= icon_button(ui, ico::CLOSE, "", false, vec2(0.0, 0.0)).on_hover_text(t("Kapat", "Close")).clicked());
            dim(ui, format!("{} {} · {}", t("Kurulu sürüm:", "Installed:"), core::CURRENT, kit::size_text(m.size)));
            kit::hairline(ui);
            ScrollArea::vertical().max_height((screen.height() - 300.0).max(120.0)).auto_shrink([false, true]).show(ui, |ui| {
                let n = m.notes().trim();
                if n.is_empty() { dim(ui, t("Bu sürüm için not yazılmamış.", "There are no notes for this version.")); } else { ui.add(egui::Label::new(RichText::new(n).size(14.0)).wrap()); }
            });
            kit::hairline(ui);
            if self.own.store.failed == m.version { ui.label(RichText::new(t("Bu sürüm daha önce burada açılmadı ve önceki sürüme dönüldü. Yeniden deneyebilirsiniz.", "This version did not start here before and the previous one came back. You can try again.")).color(kit::readable(ui, AMBER))); }
            if matches!(self.own.offer, Some(Offer::Ready(_))) {
                dim(ui, t("Paketin imzası ve SHA-256 değeri denetlenir. Yeni sürüm açılmazsa eskisi kendiliğinden geri gelir.", "The signature and SHA-256 of the package are checked. If the new version does not start, the old one comes back by itself."));
                ui.horizontal(|ui| { go = self.own_button(ui); close |= ui.button(t("Sonra", "Later")).clicked(); });
            } else {
                dim(ui, t("Kurulu sürüm bu sürüme kendiliğinden geçemeyecek kadar eski. Yeni kurulum dosyasını indirip aynı klasöre kurun; projeleriniz ve ayarlarınız kalır.", "The installed version is too old to update to this one by itself. Download the new installer and install into the same folder; your projects and settings stay."));
            }
        });
        if close || r.should_close() { self.own.open = false; }
        if go { self.install_own(); }
    }

    /// Line in the settings.
    pub fn own_option(&mut self, ui: &mut egui::Ui) {
        let (sub, new) = match self.own.manifest() {
            Some(m) => (format!("{} {} · {} {}", t("Sürüm", "Version"), core::CURRENT, m.version, t("çıktı", "is out")), true),
            None => (format!("{} {}", t("Sürüm", "Version"), core::CURRENT), false),
        };
        super::settings::option(ui, ico::INFO, TITLE, &sub, if new { 130.0 } else { 0.0 }, |ui| if new && ui.button(t("Yenilikler", "What's new")).clicked() { self.own.open = true; });
    }
}
