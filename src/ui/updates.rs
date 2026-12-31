//! Update check: asks in the background, tells the user, and installs on request.
use super::{Msg, Page, TITLE, Ui, theme::*};
use eframe::egui;
use std::{sync::{Arc, atomic::Ordering}, time::Duration};
use sunucuk::{catalog, download::{self, Progress}, i18n::t, packages, updates::{self, Update}};

/// Starting Sunucuk again within this time uses what the last check found.
const FRESH: u64 = 3600;
const AGAIN: u64 = 12 * 3600;

impl Ui {
    /// Checks shortly after launch and then twice a day, from a thread of its own.
    pub fn watch_updates(&self) {
        let (shared, tx, ctx) = (self.shared.clone(), self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let mut due = FRESH;
            loop {
                std::thread::sleep(Duration::from_secs(if due == FRESH { 2 } else { 600 }));
                let app = shared.lock().unwrap().clone();
                let kinds = updates::kinds(&app.packages);
                if !app.config.check_updates || kinds.is_empty() || !updates::Store::load(&app.paths).older_than(due) { due = AGAIN; continue; }
                due = AGAIN;
                if tx.send(Msg::Updates(updates::fetch(kinds))).is_err() { return; }
                ctx.request_repaint_of(egui::ViewportId::ROOT);
            }
        });
    }

    pub fn check_updates_now(&mut self) {
        self.check_own_now();
        let (kinds, tx, ctx) = (updates::kinds(&self.app.packages), self.tx.clone(), self.ctx.clone());
        // Nobody to ask is not the same as nobody answering.
        if self.checking || kinds.is_empty() { return; }
        self.checking = true;
        std::thread::spawn(move || { let _ = tx.send(Msg::Updates(updates::fetch(kinds))); ctx.request_repaint_of(egui::ViewportId::ROOT); });
    }

    pub fn got_updates(&mut self, latest: std::collections::BTreeMap<String, Vec<String>>) {
        let asked = std::mem::take(&mut self.checking);
        if latest.is_empty() {
            // Offline. The next round tries again.
            if asked { self.error = Some(t("Güncellemeler kontrol edilemedi. İnternet bağlantınızı kontrol edin.", "Could not check for updates. Check your internet connection.").into()); }
            return;
        }
        self.updates_store.latest.extend(latest);
        self.updates_store.checked = updates::now();
        self.refresh_updates();
        let new: Vec<Update> = self.updates.iter().filter(|u| !self.updates_store.told.contains(&u.id())).cloned().collect();
        self.updates_store.told.extend(new.iter().map(Update::id));
        self.updates_store.save(&self.app.paths);
        for u in &new { let line = format!("↑ {}", describe(u)); self.handle(Msg::Log(line)); }
        if asked { self.toast(if self.updates.is_empty() { t("Her şey güncel", "Everything is up to date") } else { t("Güncelleme bulundu", "Updates found") }); }
        else if !new.is_empty() && self.app.config.notify.updates {
            // New series first: they are the bigger news and the text may be cut off.
            let mut lines: Vec<&Update> = new.iter().collect();
            lines.sort_by_key(|u| !u.new_series);
            let text = lines.iter().map(|u| describe(u)).collect::<Vec<_>>().join("\n");
            self.tell(&format!("{TITLE}: {}", t("güncelleme var", "updates available")), &text, "page:packages");
        }
    }

    pub fn refresh_updates(&mut self) {
        self.updates = self.updates_store.news(&self.app.packages);
    }

    /// Stops telling about newer versions of an installed one, or starts again.
    pub fn toggle_pin(&mut self, kind: &str, version: &str) {
        self.updates_store.toggle_pin(kind, version);
        self.updates_store.save(&self.app.paths);
        self.refresh_updates();
    }

    /// Hides or shows the notice about one new series.
    pub fn toggle_series(&mut self, id: String) {
        if !self.updates_store.hidden.remove(&id) { self.updates_store.hidden.insert(id); }
        self.updates_store.save(&self.app.paths);
        self.refresh_updates();
    }

    fn hide_series(&mut self) {
        let ids: Vec<String> = self.updates.iter().filter(|u| u.new_series).map(Update::id).collect();
        self.updates_store.hidden.extend(ids);
        self.updates_store.save(&self.app.paths);
        self.refresh_updates();
    }

    /// Downloads the versions. Updates replace the old version in the settings; a new series is only put next to it.
    pub fn install_updates(&mut self, list: Vec<Update>) {
        if self.download.is_some() || list.is_empty() { return; }
        for u in &list { self.app.pin(u.kind); }
        self.save();
        let prog = Arc::new(Progress::default());
        self.download = Some((list.iter().map(|u| format!("{} {}", u.title(), u.to)).collect::<Vec<_>>().join(", "), prog.clone()));
        let tx = self.tx.clone();
        self.job(None, Some(t("Kurulum tamam", "Installed")), move |mut a, log| {
            let (mut errors, mut done) = (vec![], vec![]);
            for u in list {
                if prog.cancel.load(Ordering::Relaxed) { break; }
                let r = (|| {
                    let l = catalog::fetch(u.kind)?;
                    let r = l.iter().find(|r| r.version == u.to).ok_or_else(|| anyhow::anyhow!("{}", t("bu sürüm artık sunulmuyor", "this version is no longer offered")))?;
                    log(format!("↓ {}", r.url));
                    download::install(&a.paths, r, &prog)?;
                    let old: Vec<_> = a.packages.iter().filter(|p| p.kind == u.kind).cloned().collect();
                    a.refresh();
                    if u.kind == "php" && !u.new_series && let Some(new) = a.packages.iter().find(|p| p.kind == "php" && p.name == r.name) {
                        if let Some(o) = old.iter().find(|p| p.version() == u.from) { updates::carry_php(&a.paths, o, new)?; }
                    }
                    log(format!("✓ {}", r.name));
                    anyhow::Ok(r.name.clone())
                })();
                match r { Ok(name) => done.push((u, name)), Err(e) => errors.push(format!("{} {}: {e:#}", u.title(), u.to)) }
            }
            for (u, _) in &done { if let Err(e) = a.installed(u.kind, log) { errors.push(format!("{e:#}")); } }
            let _ = tx.send(Msg::Updated(done));
            anyhow::ensure!(errors.is_empty(), "{}", errors.join("\n"));
            Ok(())
        });
    }

    /// Moves the default and every site from the old version to the new one of the same series.
    pub fn updated(&mut self, done: Vec<(Update, String)>) {
        self.publish();
        let mut c = self.app.config.clone();
        for (u, name) in done.iter().filter(|d| !d.0.new_series) {
            let same = |n: &str| packages::version_in(n).is_some_and(|v| updates::series(u.kind, &v) == updates::series(u.kind, &u.to));
            if let Some(v) = c.versions.get_mut(u.kind).filter(|v| same(v)) { *v = name.clone(); }
            if u.kind == "php" { for s in c.sites.values_mut() { if let Some(p) = s.php.as_mut().filter(|p| same(p)) { *p = name.clone(); } } }
        }
        if c == self.app.config { return; }
        if self.busy.is_some() { self.toast(t("Yeni sürümler bir sonraki başlatmada kullanılacak", "The new versions take effect at the next start")); }
        self.apply_config(c);
    }

    /// Lines on the dashboard.
    pub fn update_banner(&mut self, ui: &mut egui::Ui) {
        let (series, fixes): (Vec<Update>, Vec<Update>) = self.updates.iter().cloned().partition(|u| u.new_series);
        if self.download.is_some() { return; }
        let line = |ui: &mut egui::Ui, icon, title: &str, text: String, buttons: &mut dyn FnMut(&mut egui::Ui)| banner(ui, EMBER, |ui| ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(egui::vec2(20.0, 24.0), egui::Sense::hover());
            paint_icon(ui.painter(), r.center(), icon, 15.0, EMBER);
            ui.label(bold(title));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                buttons(ui);
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| ui.add(egui::Label::new(&text).truncate()).on_hover_text(text.replace(", ", "\n")));
            });
        }));
        let (mut go, mut all, mut hide) = (false, false, false);
        if !fixes.is_empty() {
            line(ui, ico::UP, t("Güncelleme var:", "Updates:"), fixes.iter().map(|u| format!("{} {} → {}", u.title(), u.from, u.to)).collect::<Vec<_>>().join(", "), &mut |ui| {
                all = ui.add(primary(t("Güncelle", "Update"))).on_hover_text(t("İndirir, ayarlarınızı ve sitelerinizi yeni sürüme taşır, çalışan servisleri yeniden başlatır. Eski sürüm silinmez.", "Downloads, moves your settings and sites to the new version and restarts running services. The old version is not deleted.")).clicked();
                go |= ui.button(t("Ayrıntılar", "Details")).clicked();
            });
        }
        if !series.is_empty() {
            line(ui, ico::BOX, t("Yeni üst sürüm:", "New major version:"), series.iter().map(|u| format!("{} {}", u.title(), u.to)).collect::<Vec<_>>().join(", "), &mut |ui| {
                go |= ui.button(t("Ayrıntılar", "Details")).clicked();
                hide = ui.button(t("Gizle", "Hide")).on_hover_text(t("Bir sonraki yeni sürüme kadar gösterilmez", "Not shown until the next new version")).clicked();
            });
        }
        if go { self.open_page(Page::Packages); }
        if hide { self.hide_series(); }
        if all { self.install_updates(fixes); }
    }

    /// Updates with their buttons: all of them in the notifications, those of one kind on the packages page.
    pub fn update_rows(&mut self, ui: &mut egui::Ui, kind: Option<&str>) {
        for u in self.updates.clone().into_iter().filter(|u| kind.is_none_or(|k| k == u.kind)) {
            let mut yes = false;
            banner(ui, EMBER, |ui| super::pages::row(ui, |ui| {
                ui.label(describe(&u));
                if u.new_series && matches!(u.kind, "mysql" | "mariadb" | "postgresql" | "mongodb") { dim(ui, t("verileriniz eski sürümde kalır", "your data stays with the old version")).on_hover_text(t("Yeni sürüm boş bir veritabanıyla başlar. Önce yedek alıp yeni sürüme içe aktarın.", "The new version starts with an empty database. Back up first, then import into the new one.")); }
            }, |ui| {
                let b = egui::Button::new(if u.new_series { t("Yanına kur", "Install alongside") } else { t("Güncelle", "Update") });
                yes = ui.add_enabled(self.download.is_none(), b).on_hover_text(if u.new_series { t("Hiçbir site kendiliğinden bu sürüme geçmez", "No site switches to it on its own") } else { t("Ayarlarınız ve siteleriniz yeni sürüme taşınır", "Your settings and sites move to the new version") }).clicked();
            }));
            if yes { self.install_updates(vec![u]); }
        }
    }

    /// When the version lists were last read.
    pub fn checked_when(&self) -> String {
        let ago = updates::now().saturating_sub(self.updates_store.checked) / 60;
        if self.updates_store.checked == 0 { t("Henüz kontrol edilmedi", "Not checked yet").to_string() }
        else if ago < 1 { t("Az önce kontrol edildi", "Checked just now").into() }
        else if ago < 60 { format!("{ago} {}", t("dakika önce kontrol edildi", "minutes ago")) }
        else { format!("{} {}", ago / 60, t("saat önce kontrol edildi", "hours ago")) }
    }

    pub fn update_status(&mut self, ui: &mut egui::Ui) {
        let when = self.checked_when();
        if self.checking { ui.spinner(); }
        else if icon_button(ui, ico::REFRESH, "", false, egui::vec2(0.0, 0.0)).on_hover_text(format!("{}\n{when}", t("Güncellemeleri kontrol et", "Check for updates"))).clicked() { self.check_updates_now(); }
    }
}

fn describe(u: &Update) -> String {
    if u.new_series { format!("{} {} {}", u.title(), u.to, t("çıktı", "is out")) } else { format!("{} {} → {}", u.title(), u.from, u.to) }
}
