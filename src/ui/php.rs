//! The PHP page: versions side by side, which sites use them, php.ini and extensions.
use super::{Page, Ui, kit::{self, Mark, Stat, Table}, pages::row, theme::*};
use eframe::egui::{self, Align, Align2, Color32, FontId, Layout, Rect, Response, RichText, ScrollArea, Sense, Stroke, StrokeKind, pos2, vec2};
use std::{collections::{BTreeSet, HashMap}, sync::Arc, time::{Duration, Instant, SystemTime}};
use sunucuk::{download::Progress, i18n::t, packages::{Package, version_key}, php, phpext, sites::Site, webconf, win};

#[derive(Default)]
pub struct State {
    /// What was read of each version's php.ini and extension folders, and when it was last looked at.
    infos: HashMap<String, (Instant, Arc<Info>)>,
    /// Versions whose php.ini is being created.
    making: BTreeSet<String>,
    window: Option<Window>,
    was_busy: bool,
    /// Length of the memory chart; 0 lets it grow with what has been measured.
    minutes: u64,
}

struct Info { stamp: [Option<SystemTime>; 3], ini: String, on: Vec<String>, have: Vec<String> }

enum Window {
    /// Sites ticked for this version.
    Assign(Package, BTreeSet<String>),
    /// Extensions ticked for this version, and the search text.
    Extensions(Package, BTreeSet<String>, String),
    /// Asks what the sites that follow the default should do.
    Default(Package),
    About(Package, Option<Result<Vec<(String, String)>, String>>),
}

/// Directive, icon and what PHP itself takes when the line is missing.
const LIMITS: &[(&str, &str, &str)] = &[("upload_max_filesize", ico::SLIDERS, "2M"), ("post_max_size", ico::SLIDERS, "8M"), ("max_execution_time", ico::CLOCK, "30"),
    ("memory_limit", ico::RAM, "128M"), ("display_errors", ico::BUG, "1"), ("date.timezone", ico::GLOBE, "UTC")];

/// Shown first as tiles, as far as this PHP has them.
const FIRST: &[&str] = &["xdebug", "imagick", "intl", "redis", "mongodb", "apcu", "gd", "opcache", "curl", "mbstring", "pdo_mysql", "zip", "sodium", "fileinfo", "soap", "pdo_pgsql", "pdo_sqlite", "memcached", "pcov", "pdo_sqlsrv", "sqlsrv"];

fn about(ext: &str) -> (&'static str, &'static str) {
    match ext {
        "xdebug" => (ico::BUG, t("Hata ayıklama ve profil", "Debugging and profiling")),
        "imagick" => (ico::PICTURE, t("Görüntü işleme (ImageMagick)", "Image processing (ImageMagick)")),
        "gd" => (ico::PICTURE, t("Görüntü işleme (GD)", "Image processing (GD)")),
        "exif" => (ico::PICTURE, t("Fotoğraf bilgileri", "Photo metadata")),
        "intl" => (ico::GLOBE, t("Uluslararasılaştırma (ICU)", "Internationalisation (ICU)")),
        "gettext" => (ico::GLOBE, t("Çeviri dosyaları", "Translation files")),
        "redis" => (ico::LAYERS, t("Redis desteği", "Redis client")),
        "mongodb" => (ico::DB, t("MongoDB sürücüsü", "MongoDB driver")),
        "apcu" => (ico::BOLT, t("Bellekte veri önbelleği", "Data cache in memory")),
        "memcached" => (ico::LAYERS, t("Memcached desteği", "Memcached client")),
        "pcov" => (ico::BUG, t("Test kapsamı ölçümü", "Test coverage")),
        "pdo_sqlsrv" => (ico::DB, t("PDO ile SQL Server", "SQL Server through PDO")),
        "sqlsrv" => (ico::DB, t("SQL Server sürücüsü", "SQL Server driver")),
        "opcache" => (ico::BOLT, t("Performans önbelleği", "Bytecode cache")),
        "curl" => (ico::LINK, t("HTTP istekleri", "HTTP requests")),
        "mbstring" => (ico::TAG, t("Çok baytlı metin (UTF-8)", "Multibyte text (UTF-8)")),
        "pdo_mysql" => (ico::DB, t("PDO ile MySQL, MariaDB", "MySQL, MariaDB through PDO")),
        "pdo_pgsql" => (ico::DB, t("PDO ile PostgreSQL", "PostgreSQL through PDO")),
        "pdo_sqlite" => (ico::DB, t("PDO ile SQLite", "SQLite through PDO")),
        "pdo_odbc" => (ico::DB, t("PDO ile ODBC", "ODBC through PDO")),
        "pdo_firebird" => (ico::DB, t("PDO ile Firebird", "Firebird through PDO")),
        "mysqli" => (ico::DB, t("MySQL sürücüsü", "MySQL driver")),
        "pgsql" => (ico::DB, t("PostgreSQL sürücüsü", "PostgreSQL driver")),
        "sqlite3" => (ico::DB, t("SQLite sürücüsü", "SQLite driver")),
        "odbc" => (ico::DB, t("ODBC sürücüsü", "ODBC driver")),
        "dba" => (ico::DB, t("Dosya tabanlı veritabanları", "File-based databases")),
        "zip" => (ico::BOX, t("Zip arşivleri", "Zip archives")),
        "bz2" => (ico::BOX, t("Bzip2 sıkıştırma", "Bzip2 compression")),
        "sodium" => (ico::LOCK, t("Modern şifreleme", "Modern cryptography")),
        "openssl" => (ico::LOCK, t("TLS ve sertifikalar", "TLS and certificates")),
        "fileinfo" => (ico::DOC, t("Dosya türü tanıma", "File type detection")),
        "soap" => (ico::CODE, t("SOAP web servisleri", "SOAP web services")),
        "xsl" => (ico::CODE, t("XSLT dönüşümleri", "XSLT transformations")),
        "tidy" => (ico::CODE, t("HTML düzeltme", "HTML clean-up")),
        "ffi" => (ico::CODE, t("C kitaplıklarını çağırma", "Calling C libraries")),
        "com_dotnet" => (ico::CODE, t("Windows COM ve .NET", "Windows COM and .NET")),
        "ftp" => (ico::UPLOAD, t("FTP bağlantıları", "FTP connections")),
        "sockets" => (ico::NETWORK, t("Düşük düzey ağ soketleri", "Low-level network sockets")),
        "ldap" => (ico::USER, t("Dizin sunucuları (LDAP)", "Directory servers (LDAP)")),
        "snmp" => (ico::NETWORK, t("Ağ cihazı izleme (SNMP)", "Network monitoring (SNMP)")),
        "gmp" => (ico::PLUG, t("Büyük tam sayılar", "Large integers")),
        "enchant" => (ico::BOOK, t("Yazım denetimi", "Spell checking")),
        "shmop" | "sysvshm" => (ico::RAM, t("Paylaşılan bellek", "Shared memory")),
        "dl_test" | "zend_test" => (ico::PLUG, t("PHP'nin kendi testleri için", "For PHP's own tests")),
        _ => (ico::PLUG, ""),
    }
}

/// OPcache is part of PHP itself since 8.5; there only its own switch is left.
fn builtin(p: &Package, have: &[String], ext: &str) -> bool { ext == "opcache" && !have.iter().any(|h| h == ext) && version_key(&p.version()) >= vec![8, 5] }

fn ext_on(p: &Package, i: &Info, ext: &str) -> bool {
    if builtin(p, &i.have, ext) { php::directive(&i.ini, "opcache.enable").is_none_or(|v| truthy(&v)) } else { i.on.iter().any(|e| e == ext) }
}

fn truthy(v: &str) -> bool { !matches!(v.to_lowercase().as_str(), "" | "0" | "off" | "no" | "false" | "none") }

/// "8.4.29" → "8.4"
fn series(p: &Package) -> String { p.version().split('.').take(2).collect::<Vec<_>>().join(".") }

/// Longest end of `text` that fits, so a path keeps its file name.
fn path_end(ui: &egui::Ui, text: &str, width: f32) -> String {
    let wide = |s: &str| ui.painter().layout_no_wrap(s.into(), FontId::proportional(13.0), Color32::WHITE).size().x;
    if wide(text) <= width { return text.into(); }
    let at: Vec<usize> = text.char_indices().map(|c| c.0).collect();
    let n = at.partition_point(|i| wide(&format!("…{}", &text[*i..])) > width);
    at.get(n).map_or(String::new(), |i| format!("…{}", &text[*i..]))
}

/// Card title with a line of explanation below it and buttons at the right.
fn head(ui: &mut egui::Ui, mark: Mark, title: &str, sub: &str, right: impl FnOnce(&mut egui::Ui)) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 42.0), Sense::hover());
    let mut c = ui.new_child(egui::UiBuilder::new().id_salt(title).max_rect(r).layout(Layout::right_to_left(Align::Center)));
    right(&mut c);
    let width = c.min_rect().left() - r.left() - 46.0;
    mark.paint(ui, pos2(r.left() + 14.0, r.center().y), 21.0);
    let (ink, soft) = (ui.visuals().text_color(), tones(ui).dim);
    line(ui, r.left_top() + vec2(36.0, 1.0), title, kit::bold_font(16.0), ink, width);
    line(ui, r.left_top() + vec2(36.0, 23.0), sub, FontId::proportional(12.5), soft, width);
    ui.add_space(2.0);
    kit::hairline(ui);
    ui.add_space(4.0);
}

/// One line of text, ending in … where it does not fit. `at` is its left top. Returns where it ends.
fn line(ui: &egui::Ui, at: egui::Pos2, text: &str, font: FontId, color: Color32, width: f32) -> f32 {
    if width < 8.0 { return at.x; }
    let mut j = egui::text::LayoutJob::simple_singleline(text.into(), font, color);
    j.wrap = egui::text::TextWrapping::truncate_at_width(width);
    let g = ui.painter().layout_job(j);
    let end = at.x + g.size().x;
    ui.painter().galley(at, g, color);
    end
}

fn item(ui: &mut egui::Ui, glyph: &str, text: &str, on: bool) -> bool {
    ui.add_enabled_ui(on, |ui| {
        let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::click());
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, on, text));
        if on && (resp.hovered() || resp.has_focus()) { ui.painter().rect_filled(r, 6.0, ui.visuals().widgets.hovered.weak_bg_fill); }
        let ink = ui.visuals().text_color().gamma_multiply(if on { 1.0 } else { 0.4 });
        paint_icon(ui.painter(), pos2(r.left() + 16.0, r.center().y), glyph, 14.0, ink);
        ui.painter().text(pos2(r.left() + 34.0, r.center().y), Align2::LEFT_CENTER, text, FontId::proportional(13.5), ink);
        resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
    }).inner
}

fn menu(button: &Response, id: &str, add: impl FnOnce(&mut egui::Ui)) {
    egui::Popup::menu(button).id(egui::Id::unique(("phpmenu", id))).width(250.0).show(|ui| { ui.set_width(250.0); ui.spacing_mut().item_spacing.y = 1.0; add(ui); });
}

fn more(ui: &mut egui::Ui) -> Response { icon_button(ui, ico::MORE, "", false, vec2(0.0, 0.0)).on_hover_text(t("Diğer işlemler", "More actions")) }

fn radio(ui: &mut egui::Ui, on: bool, name: &str) -> Response {
    let (r, resp) = ui.allocate_exact_size(vec2(22.0, 26.0), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, ui.is_enabled(), on, name));
    let c = if on || resp.hovered() || resp.has_focus() { EMBER } else { tones(ui).dim };
    ui.painter().circle_stroke(r.center(), 8.0, Stroke::new(1.5, c));
    if on { ui.painter().circle_filled(r.center(), 4.5, EMBER); }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn tile_box(ui: &mut egui::Ui, r: Rect, glyph: &str) {
    ui.painter().rect_filled(r, 8.0, EMBER.gamma_multiply(0.14));
    paint_icon(ui.painter(), r.center(), glyph, r.height() * 0.5, kit::readable(ui, EMBER));
}

fn window(ctx: &egui::Context, width: f32, mark: Mark, title: &str, sub: &str, add: impl FnOnce(&mut egui::Ui)) -> bool {
    let mut close = false;
    let m = egui::Modal::new(egui::Id::unique("phpwindow")).frame(egui::Frame::popup(&ctx.global_style()).inner_margin(18).corner_radius(12)).show(ctx, |ui| {
        ui.set_width(width);
        head(ui, mark, title, sub, |ui| close = icon_button(ui, ico::CLOSE, "", false, vec2(0.0, 0.0)).on_hover_text(t("Kapat", "Close")).clicked());
        // Empty check boxes would hardly show on the dark window.
        ui.visuals_mut().widgets.inactive.bg_fill = ui.visuals().widgets.inactive.bg_fill.lerp_to_gamma(tones(ui).dim, 0.25);
        add(ui);
    });
    close || m.should_close()
}

impl Ui {
    pub fn php(&mut self, ui: &mut egui::Ui) {
        let list: Vec<Package> = self.app.packages.iter().filter(|p| p.kind == "php").cloned().collect();
        let default = self.app.active("php").cloned();
        let sel = self.form.php.clone().and_then(|n| list.iter().find(|p| p.name == n).cloned()).or(default.clone());
        kit::header(ui, Mark::Logo("php"), "PHP", t("Sürüm yöneticisi ve yapılandırma", "Version manager and configuration"), |ui| {
            if let Some(p) = &sel && icon_button(ui, ico::HELP, t("PHP hakkında", "About PHP"), false, vec2(0.0, 34.0)).clicked() { self.php_about(p); }
        });
        let (Some(default), Some(sel)) = (default, sel) else { return self.php_none(ui) };
        // A finished job may have changed the files just now.
        if std::mem::replace(&mut self.php.was_busy, self.busy.is_some()) && self.busy.is_none() { self.php_stale(); }
        let (base, info) = (self.php_info(&default), self.php_info(&sel));
        if self.form.php_loaded.as_ref() != Some(&sel.name) {
            self.form.php_values = LIMITS.iter().map(|(k, ..)| (*k, php::directive(&info.ini, k).unwrap_or_default())).collect();
            self.form.php_loaded = Some(sel.name.clone());
        }
        self.php_notices(ui);

        let sites: Vec<Site> = self.app.sites.iter().filter(|s| s.enabled && s.proxy.is_none()).cloned().collect();
        let uses: Vec<(String, usize)> = list.iter().map(|p| (self.php_label(p), sites.iter().filter(|s| webconf::site_php(&self.app, Some(s)) == Some(p)).count())).filter(|u| u.1 > 0).collect();
        let up = self.status.pids.contains_key(&format!("php:{}", default.name));
        let enabled = info.have.iter().filter(|e| info.on.contains(e)).count();
        let hit = kit::stats(ui, &[
            Stat { icon: ico::PROMPT, color: EMBER, name: t("Varsayılan CLI sürümü", "Default CLI version"), value: format!("PHP {}", self.php_label(&default)), meter: None,
                note: Some(if up { (t("Çalışıyor", "Running").into(), GREEN) } else { (t("Kapalı", "Stopped").into(), tones(ui).dim) }) },
            Stat { icon: ico::GLOBE, color: GREEN, name: t("Aktif site sürümleri", "Versions of active sites"), value: format!("{} site", sites.len()), meter: None,
                // More than two do not fit; the table has the count of each.
                note: (!uses.is_empty()).then(|| (if uses.len() > 2 { format!("{} {}", uses.len(), t("sürüm", "versions")) } else { uses.iter().map(|(v, n)| format!("{v} ({n})")).collect::<Vec<_>>().join(" · ") }, GREEN)) },
            Stat { icon: ico::PLUG, color: VIOLET, name: &format!("{} ({})", t("Etkin eklentiler", "Enabled extensions"), self.php_label(&sel)), value: format!("{enabled} / {}", info.have.len()), note: None, meter: None },
            Stat { icon: ico::RAM, color: BLUE, name: t("Bellek limiti (varsayılan)", "Memory limit (default)"), value: php::directive(&base.ini, "memory_limit").unwrap_or("128M".into()), note: None, meter: None },
        ]);
        match hit {
            Some(0 | 3) => self.php_select(&default),
            Some(1) => self.open_page(Page::Sites),
            Some(2) => self.php_all_extensions(&sel, &info),
            _ => {}
        }

        let rows = 76.0 + 34.0 + 24.0 + list.len() as f32 * (ROW + 4.0);
        let tiles = 76.0 + 24.0 + 2.0 * (TILE + 10.0);
        let (main, side) = kit::split(ui, 384.0, rows.min(400.0) + kit::GAP + tiles, 660.0);
        let top = rows.min(main.height() - kit::GAP - tiles);
        panel_at(ui, Rect::from_min_size(main.min, vec2(main.width(), top)), "phpversions", |ui| self.php_versions(ui, &list, &default, &sel));
        panel_at(ui, Rect::from_min_max(pos2(main.left(), main.top() + top + kit::GAP), main.max), "phpext", |ui| self.php_extensions(ui, &list, &sel, &info));
        panel_at(ui, side, "phpside", |ui| self.php_side(ui, &sel, &info));
        self.php_window(&ui.ctx().clone());
    }

    fn php_none(&mut self, ui: &mut egui::Ui) {
        card(ui, |ui| {
            ui.label(bold(t("PHP kurulu değil", "PHP is not installed")).size(18.0));
            dim(ui, t("Bir sürüm kurun ya da bilgisayarınızdaki bir bin klasörünü bağlayın. Birden çok sürüm yan yana çalışır, her site kendi sürümünü seçebilir.",
                "Install a version, or link a bin folder you already have. Several versions run side by side and every site can pick its own."));
            ui.horizontal(|ui| {
                if icon_button(ui, ico::ADD, t("PHP sürümü kur", "Install a PHP version"), true, vec2(0.0, 34.0)).clicked() { self.manage("php"); }
                if icon_button(ui, ico::FOLDER, t("Var olan klasörü bağla…", "Link an existing folder…"), false, vec2(0.0, 34.0)).clicked() { self.link_folder(); }
            });
        });
    }

    /// "8.4", or the full version where two of a series are installed.
    fn php_label(&self, p: &Package) -> String {
        let s = series(p);
        if self.app.packages.iter().filter(|q| q.kind == "php" && series(q) == s).count() > 1 { p.version() } else { s }
    }

    fn php_select(&mut self, p: &Package) {
        if self.form.php.as_ref() != Some(&p.name) { self.form.php_loaded = None; }
        self.form.php = Some(p.name.clone());
    }

    fn php_stale(&mut self) { for i in self.php.infos.values_mut() { i.0 -= Duration::from_secs(1); } }

    /// php.ini and extensions of a version, read again when one of the files changed.
    fn php_info(&mut self, p: &Package) -> Arc<Info> {
        let old = self.php.infos.get(&p.name);
        if let Some((at, i)) = old && at.elapsed() < Duration::from_millis(500) { return i.clone(); }
        let old = old.map(|o| o.1.clone());
        let path = php::ini_path(&self.app.paths, p);
        // A version that has never been started has none yet.
        if !path.is_file() && self.php.making.insert(p.name.clone()) {
            let q = p.clone();
            self.later(move |a| php::ensure_ini(&a.paths, &a.config, &q), |ui, r| { ui.check(r); ui.php_stale(); });
        }
        let stamp = [path.clone(), p.dir.join("ext"), php::addon_dir(&self.app.paths, p)].map(|f| std::fs::metadata(f).and_then(|m| m.modified()).ok());
        let new = old.clone().filter(|o| o.stamp == stamp).unwrap_or_else(|| {
            let ini = std::fs::read_to_string(&path).unwrap_or_default();
            Arc::new(Info { stamp, on: php::enabled_extensions(&ini), have: php::available_extensions(&self.app.paths, p), ini })
        });
        // Values changed outside show up; the ones being typed stay.
        if let Some(o) = old && self.form.php_loaded.as_ref() == Some(&p.name) {
            for (k, v) in &mut self.form.php_values { if php::directive(&o.ini, k).unwrap_or_default() == *v { *v = php::directive(&new.ini, k).unwrap_or_default(); } }
        }
        self.php.infos.insert(p.name.clone(), (Instant::now(), new.clone()));
        new
    }

    /// Writes php.ini and restarts this PHP if it runs, so that sites see the change at once.
    fn php_save(&mut self, p: &Package, ini: String, done: &str) {
        let (p, id) = (p.clone(), format!("php:{}", p.name));
        let up = self.status.pids.contains_key(&id);
        let done = if up { format!("{done} · PHP {} {}", self.php_label(&p), t("yeniden başladı", "restarted")) } else { done.into() };
        self.job(Some(if up { t("PHP yenileniyor…", "Restarting PHP…") } else { t("Kaydediliyor…", "Saving…") }), Some(&done), move |a, log| {
            php::save_ini(&a.paths, &p, &ini)?;
            if a.stop(&id) { a.start(&id)?; log(a.started_line(&id)); }
            Ok(())
        });
    }

    fn php_with(&self, p: &Package, i: &Info, ini: &str, ext: &str, on: bool) -> String {
        if builtin(p, &i.have, ext) { php::set_directive(ini, "opcache.enable", if on { "1" } else { "0" }) }
        else { php::toggle_extension(ini, ext, &php::extension_value(&self.app.paths, p, ext), on) }
    }

    fn php_restart(&mut self, p: &Package) {
        let id = format!("php:{}", p.name);
        let done = format!("PHP {} {}", self.php_label(p), t("yeniden başladı", "restarted"));
        self.job(Some(t("PHP yenileniyor…", "Restarting PHP…")), Some(&done), move |a, log| { a.stop(&id); a.start(&id)?; log(a.started_line(&id)); Ok(()) });
    }

    /// Sites without a choice of their own; these move along when the default changes.
    fn php_followers(&self) -> Vec<Site> {
        self.app.sites.iter().filter(|s| s.proxy.is_none() && s.php.as_deref().and_then(|w| webconf::find_php(&self.app.packages, w)).is_none()).cloned().collect()
    }

    fn php_default(&mut self, p: &Package) {
        if self.busy.is_some() || self.app.active("php") == Some(p) { return; }
        if self.php_followers().is_empty() { self.php_set_default(p, false); } else { self.php.window = Some(Window::Default(p.clone())); }
    }

    fn php_set_default(&mut self, p: &Package, keep: bool) {
        let mut c = self.app.config.clone();
        if keep && let Some(old) = self.app.active("php") { for s in self.php_followers() { c.sites.entry(s.name).or_default().php = Some(old.name.clone()); } }
        c.versions.insert("php".into(), p.name.clone());
        self.apply_config(c);
        self.php_select(p);
    }

    fn php_ini_open(&mut self, p: &Package) {
        let r = php::ensure_ini(&self.app.paths, &self.app.config, p);
        if let Some(f) = self.check(r) { win::shell_open(f); }
    }

    fn php_about(&mut self, p: &Package) {
        self.php.window = Some(Window::About(p.clone(), None));
        let q = p.clone();
        self.later(move |a| (php::build_facts(&a.paths, &q).map_err(|e| format!("{e:#}")), q), |ui, (r, q)| if let Some(Window::About(p, slot)) = &mut ui.php.window && *p == q { *slot = Some(r); });
    }

    fn php_all_extensions(&mut self, p: &Package, i: &Info) {
        let on = i.have.iter().map(String::as_str).chain(["opcache"]).filter(|e| ext_on(p, i, e)).map(String::from).collect();
        self.php.window = Some(Window::Extensions(p.clone(), on, String::new()));
    }

    fn php_assign(&mut self, p: &Package) {
        let picks = self.app.sites.iter().filter(|s| s.php.as_deref().and_then(|w| webconf::find_php(&self.app.packages, w)) == Some(p)).map(|s| s.name.clone()).collect();
        self.php.window = Some(Window::Assign(p.clone(), picks));
    }

    fn php_menu(&mut self, ui: &mut egui::Ui, p: &Package) {
        let (idle, up) = (self.busy.is_none(), self.status.pids.contains_key(&format!("php:{}", p.name)));
        if item(ui, ico::PROMPT, t("Varsayılan yap (komut satırı)", "Make default (command line)"), idle && self.app.active("php") != Some(p)) { self.php_default(p); }
        if item(ui, ico::REFRESH, t("Yeniden başlat", "Restart"), idle && up) { self.php_restart(p); }
        if item(ui, ico::INFO, "phpinfo()", true) { self.php_info_page(p); }
        ui.separator();
        if item(ui, ico::DOC, t("php.ini'yi aç", "Open php.ini"), true) { self.php_ini_open(p); }
        if item(ui, ico::FOLDER, t("Program klasörünü aç", "Open program folder"), true) { win::shell_open(&p.dir); }
        if item(ui, ico::PLUG, t("Eklenti klasörünü aç", "Open extension folder"), true) { win::shell_open(p.dir.join("ext")); }
        // Linked folders belong to someone else.
        if !p.external { ui.separator(); if item(ui, ico::TRASH, t("Kaldır…", "Remove…"), idle) { self.form.remove = Some(p.clone()); } }
    }

    fn php_info_page(&mut self, p: &Package) {
        let p = p.clone();
        self.later(move |a| php::info_page(&a.paths, &p), |ui, r| if let Some(f) = ui.check(r) { win::shell_open(f); });
    }

    // ---- Versions -------------------------------------------------------------------------

    fn php_versions(&mut self, ui: &mut egui::Ui, list: &[Package], default: &Package, sel: &Package) {
        head(ui, Mark::Icon(ico::LAYERS, ui.visuals().text_color()), t("PHP Sürümleri", "PHP Versions"), t("Varsayılan sürümü ve sitelerin sürümlerini belirleyin.", "Pick the default version and the version of each site."), |ui| {
            let b = more(ui);
            menu(&b, "versions", |ui| {
                if item(ui, ico::BOX, t("Sürümleri yönet…", "Manage versions…"), true) { self.manage("php"); }
                if item(ui, ico::LINK, t("Var olan bin klasörünü bağla…", "Link an existing bin folder…"), true) { self.link_folder(); }
                if item(ui, ico::DOC, t("PHP hata kaydı", "PHP error log"), true) { self.form.log_file = Some(self.app.paths.logs().join("php_errors.log")); self.open_page(Page::Logs); }
            });
            if icon_button(ui, ico::ADD, t("PHP sürümü kur", "Install PHP"), true, vec2(0.0, 32.0)).clicked() { self.manage("php"); }
        });
        let wide = ui.available_width() >= 690.0;
        let table = if wide { Table::new(ui, &[22.0, -1.0, 92.0, 74.0, 338.0]) } else { Table::new(ui, &[22.0, -1.0, 92.0, 292.0]) };
        let mut names = vec!["", t("Sürüm", "Version"), t("Durum", "State"), t("Kurulum", "Install"), t("İşlemler", "Actions")];
        if !wide { names.remove(3); }
        table.header(ui, &names);
        let followers = self.php_followers().len();
        let now = time::OffsetDateTime::now_utc().date();
        let today = (now.year(), now.month() as u8, now.day());
        ScrollArea::vertical().id_salt("phprows").auto_shrink(false).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            for p in list {
                let (id, name) = (format!("php:{}", p.name), format!("PHP {}", self.php_label(p)));
                let (up, main) = (self.status.pids.contains_key(&id), p == default);
                let r = table.row(ui, &format!("{name} {}", p.version()), ROW, p == sel);
                if r.resp.clicked() { self.php_select(p); }
                r.cell(ui, 0, |ui| ui.add_enabled_ui(self.busy.is_none(), |ui| {
                    let tip = if main { t("Varsayılan: komut satırı ve kendi seçimi olmayan siteler bunu kullanır", "Default: used by the command line and by sites without a choice of their own").to_string() }
                        else { format!("{} ({followers} {})", t("Varsayılan yap", "Make default"), t("site varsayılanı izliyor", "sites follow the default")) };
                    if radio(ui, main, &name).on_hover_text(tip).clicked() { self.php_default(p); }
                }));
                let count = self.app.sites.iter().filter(|s| s.enabled && s.proxy.is_none() && webconf::site_php(&self.app, Some(s)) == Some(p)).count();
                let old = php::support_ended(&p.version(), today);
                r.cell(ui, 1, |ui| {
                    let (c, ink) = (ui.max_rect(), ui.visuals().text_color());
                    let end = line(ui, pos2(c.left(), c.center().y - 19.0), &name, kit::bold_font(14.5), ink, c.width());
                    if main {
                        let g = ui.painter().layout_no_wrap(t("Varsayılan", "Default").into(), kit::bold_font(11.0), kit::readable(ui, EMBER));
                        let b = Rect::from_min_size(pos2(end + 8.0, c.center().y - 18.0), vec2(g.size().x + 14.0, 19.0));
                        ui.painter().rect(b, 9.5, EMBER.gamma_multiply(0.18), Stroke::new(1.0, EMBER.gamma_multiply(0.6)), StrokeKind::Inside);
                        ui.painter().galley(b.center() - g.size() / 2.0, g, EMBER);
                    }
                    let mut sub = vec![p.version()];
                    if old { sub.push(t("Eski", "Outdated").into()); }
                    if count > 0 { sub.push(format!("{count} site")); }
                    line(ui, pos2(c.left(), c.center().y + 2.0), &sub.join(" · "), FontId::proportional(12.0), if old { kit::readable(ui, AMBER) } else { tones(ui).dim }, c.width());
                });
                if old { r.resp.clone().on_hover_text(t("php.net bu seriye artık güvenlik düzeltmesi vermiyor.", "php.net no longer gives this series security fixes.")); }
                r.cell(ui, 2, |ui| {
                    let clash = self.status.conflicts.iter().find(|c| c.0 == id).filter(|_| !up);
                    let (word, c, tip) = if up { (t("Çalışıyor", "Running"), GREEN, format!("FastCGI · 127.0.0.1:{}", self.app.php_port(&p.name))) }
                        else if let Some((_, port, who)) = clash { (t("Port dolu", "Port in use"), AMBER, format!("{port}: {who}")) }
                        else if self.crashed.contains(&id) { (t("Çöktü", "Crashed"), RED, t("Kendiliğinden durdu. PHP hata kaydına bakın.", "It stopped on its own. See the PHP error log.").into()) }
                        else { (t("Durduruldu", "Stopped"), tones(ui).dim, format!("FastCGI · 127.0.0.1:{}", self.app.php_port(&p.name))) };
                    let (d, _) = ui.allocate_exact_size(vec2(8.0, 18.0), Sense::hover());
                    ui.painter().circle_filled(d.center(), 4.0, c);
                    ui.label(RichText::new(word).size(12.5)).on_hover_text(tip);
                });
                if wide { r.cell(ui, 3, |ui| {
                    ui.spacing_mut().item_spacing.x = 5.0;
                    let (glyph, word) = if p.external { (ico::LINK, t("Bağlı", "Linked")) } else { (ico::CHECK, t("Kurulu", "Installed")) };
                    let (d, _) = ui.allocate_exact_size(vec2(14.0, 18.0), Sense::hover());
                    paint_icon(ui.painter(), d.center(), glyph, 12.0, ui.visuals().text_color());
                    ui.label(RichText::new(word).size(12.5)).on_hover_text(p.dir.display().to_string());
                }); }
                r.cell(ui, if wide { 4 } else { 3 }, |ui| {
                    ui.spacing_mut().item_spacing.x = 7.0;
                    if let Some(f) = ui.style_mut().text_styles.get_mut(&egui::TextStyle::Button) { f.size = 12.5; }
                    let idle = self.busy.is_none();
                    ui.add_enabled_ui(idle, |ui| if icon_button(ui, ico::GLOBE, t("Siteye ata", "Assign"), false, vec2(0.0, 0.0)).on_hover_text(t("Bu sürümü kullanacak siteleri seçin", "Pick the sites that use this version")).clicked() { self.php_assign(p); });
                    if icon_button(ui, ico::DOC, "php.ini", false, vec2(0.0, 0.0)).on_hover_text(t("php.ini'yi aç", "Open php.ini")).clicked() { self.php_ini_open(p); }
                    let b = ui.add_enabled_ui(idle, |ui| if switch(ui, up, &format!("{name} FastCGI")) { self.service(id.clone(), !up); }).response;
                    b.on_hover_text(if up { t("Durdur", "Stop") } else { t("Başlat", "Start") });
                    if wide { ui.label(RichText::new("FastCGI").size(12.0).color(tones(ui).dim)); }
                    let b = more(ui);
                    menu(&b, &p.name, |ui| self.php_menu(ui, p));
                });
            }
        });
    }

    // ---- Extensions -----------------------------------------------------------------------

    fn php_extensions(&mut self, ui: &mut egui::Ui, list: &[Package], sel: &Package, info: &Info) {
        let mut pick = sel.name.clone();
        head(ui, Mark::Icon(ico::PLUG, ui.visuals().text_color()), t("PHP Eklentileri", "PHP Extensions"), &format!("{} (PHP {})", t("Seçili sürümün eklentileri", "Extensions of the selected version"), self.php_label(sel)), |ui| {
            if icon_button(ui, ico::OPEN, t("Tümünü yönet", "Manage all"), false, vec2(0.0, 32.0)).clicked() { self.php_all_extensions(sel, info); }
            egui::ComboBox::from_id_salt("phpextver").width(150.0).selected_text(format!("{} PHP {}", t("Sürüm:", "Version:"), self.php_label(sel))).show_ui(ui, |ui| {
                for p in list { ui.selectable_value(&mut pick, p.name.clone(), format!("PHP {}", p.version())); }
            });
        });
        if pick != sel.name && let Some(p) = list.iter().find(|p| p.name == pick) { self.php_select(p); }
        let per = if ui.available_width() >= 600.0 { 3 } else { 2 };
        let lines = (((ui.max_rect().bottom() - ui.cursor().top() + 10.0) / (TILE + 10.0)) as usize).max(6usize.div_ceil(per));
        let known = |e: &str| info.have.iter().any(|h| h == e) || phpext::ADDONS.iter().any(|a| a.0 == e) || builtin(sel, &info.have, e);
        // Behind the usual ones come the rest that are on.
        let rest = info.on.iter().filter(|e| info.have.contains(e) && !FIRST.contains(&e.as_str())).map(String::as_str);
        let show: Vec<&str> = FIRST.iter().copied().filter(|e| known(e)).chain(rest).take(lines * per).collect();
        ScrollArea::vertical().id_salt("phptiles").auto_shrink(false).show(ui, |ui| {
            let w = (ui.available_width() - 10.0 * (per - 1) as f32) / per as f32;
            ui.spacing_mut().item_spacing = vec2(10.0, 10.0);
            for part in show.chunks(per) { ui.horizontal(|ui| for e in part { self.php_tile(ui, sel, info, e, w); }); }
        });
    }

    fn php_tile(&mut self, ui: &mut egui::Ui, p: &Package, i: &Info, ext: &str, w: f32) {
        let (r, resp) = ui.allocate_exact_size(vec2(w, TILE), Sense::hover());
        let (glyph, text) = about(ext);
        ui.painter().rect(r, 8.0, tones(ui).card.lerp_to_gamma(EMBER, 0.05), Stroke::new(1.0, tones(ui).line), StrokeKind::Inside);
        tile_box(ui, Rect::from_center_size(pos2(r.left() + 30.0, r.center().y), vec2(38.0, 38.0)), glyph);
        let addon = phpext::ADDONS.iter().find(|a| a.0 == ext && !i.have.iter().any(|h| h == ext)).copied();
        let mut c = ui.new_child(egui::UiBuilder::new().id_salt(("ext", ext)).max_rect(r.shrink2(vec2(12.0, 0.0))).layout(Layout::right_to_left(Align::Center)));
        c.add_enabled_ui(self.busy.is_none() && !i.ini.is_empty() && (addon.is_none() || self.download.is_none()), |ui| match addon {
            Some((id, name)) => if icon_button(ui, ico::DOWNLOAD, t("Kur", "Install"), false, vec2(0.0, 0.0)).clicked() { self.php_install(p, id, name); },
            None => {
                let on = ext_on(p, i, ext);
                if switch(ui, on, ext) { let ini = self.php_with(p, i, &i.ini, ext, !on); self.php_save(p, ini, &format!("{ext} {}", if on { t("kapatıldı", "off") } else { t("açıldı", "on") })); }
            }
        });
        let width = c.min_rect().left() - r.left() - 64.0;
        let (ink, soft) = (ui.visuals().text_color(), tones(ui).dim);
        line(ui, pos2(r.left() + 58.0, r.center().y - 19.0), ext, kit::bold_font(14.0), ink, width);
        line(ui, pos2(r.left() + 58.0, r.center().y + 2.0), text, FontId::proportional(12.0), soft, width);
        let tip = match ext {
            "xdebug" => t("Adım adım hata ayıklama; yalnızca IDE istediğinde devreye girer (port 9003)", "Step debugging; only starts when your IDE asks (port 9003)"),
            "redis" => t("phpredis: Laravel'in varsayılan Redis istemcisi", "phpredis: Laravel's default Redis client"),
            "pdo_sqlsrv" | "sqlsrv" => t("Microsoft'un ODBC Driver for SQL Server programı da kurulu olmalı", "Also needs Microsoft's ODBC Driver for SQL Server"),
            "pcov" => t("PHPUnit ve Pest ile test kapsamı; Xdebug'dan hızlıdır", "Test coverage with PHPUnit and Pest; faster than Xdebug"),
            _ if builtin(p, &i.have, ext) => t("PHP 8.5'ten beri PHP'nin içinde; anahtar opcache.enable ayarını değiştirir", "Part of PHP itself since 8.5; the switch changes opcache.enable"),
            _ => text,
        };
        if !tip.is_empty() { resp.on_hover_text(tip); }
    }

    fn php_install(&mut self, p: &Package, id: &'static str, name: &str) {
        let (prog, p, name) = (Arc::new(Progress::default()), p.clone(), name.to_string());
        self.download = Some((format!("{name} · PHP {}", p.version()), prog.clone()));
        self.job(None, Some(t("Kurulum tamam", "Installed")), move |a, log| {
            log(format!("✓ {name} {}", phpext::install(&a.paths, &a.config, &p, id, &prog)?));
            let pool = format!("php:{}", p.name);
            if a.stop(&pool) { a.start(&pool)?; }
            Ok(())
        });
    }

    // ---- Side panel -----------------------------------------------------------------------

    fn php_side(&mut self, ui: &mut egui::Ui, p: &Package, info: &Info) {
        let (name, bottom) = (format!("PHP {}", self.php_label(p)), ui.max_rect().bottom());
        ScrollArea::vertical().id_salt("phpside").auto_shrink(false).show(ui, |ui| {
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 42.0), Sense::hover());
            logo(ui, pos2(r.left() + 22.0, r.center().y), 40.0, "php");
            let (ink, soft) = (ui.visuals().text_color(), tones(ui).dim);
            let end = line(ui, r.min + vec2(54.0, 0.0), &name, kit::bold_font(17.0), ink, 150.0);
            let word = if p.external { t("Bağlı klasör", "Linked folder") } else { t("Kurulu", "Installed") };
            kit::chip(&mut ui.new_child(egui::UiBuilder::new().id_salt("sidechip").max_rect(Rect::from_min_size(pos2(end + 12.0, r.top() + 1.0), vec2(120.0, 21.0)))), word, GREEN).on_hover_text(p.dir.display().to_string());
            line(ui, r.min + vec2(54.0, 24.0), &format!("PHP {} {}", p.version(), t("yapılandırması ve kullanımı", "configuration and usage")), FontId::proportional(12.5), soft, r.width() - 92.0);
            let mut c = ui.new_child(egui::UiBuilder::new().id_salt("sidemenu").max_rect(r).layout(Layout::right_to_left(Align::Min)));
            menu(&more(&mut c), "side", |ui| self.php_menu(ui, p));
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.add_space(4.0);
            kit::hairline(ui);
            ui.add_space(2.0);
            self.php_config(ui, p, info);
            ui.add_space(2.0);
            self.php_usage(ui, p, bottom);
        });
    }

    fn php_config(&mut self, ui: &mut egui::Ui, p: &Package, info: &Info) {
        let value = |k: &str| php::directive(&info.ini, k).unwrap_or_default();
        let changed: Vec<(&'static str, String)> = self.form.php_values.iter().filter(|(k, v)| value(k) != v.trim()).map(|(k, v)| (*k, v.trim().to_string())).collect();
        let fine = changed.iter().all(|(k, v)| v.is_empty() || php::valid_value(k, v));
        let idle = self.busy.is_none() && !info.ini.is_empty();
        let mut save = false;
        ui.horizontal(|ui| {
            ui.set_min_height(32.0);
            Mark::Icon(ico::GEAR, ui.visuals().text_color()).show(ui, 17.0);
            ui.label(bold(t("Yapılandırma", "Configuration")).size(15.5));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if changed.is_empty() {
                    if icon_button(ui, ico::EDIT, t("php.ini düzenle", "Edit php.ini"), false, vec2(0.0, 0.0)).clicked() { self.php_ini_open(p); }
                } else {
                    ui.add_enabled_ui(idle && fine, |ui| save = icon_button(ui, ico::SAVE, t("Kaydet", "Save"), true, vec2(0.0, 0.0)).clicked());
                    if icon_button(ui, ico::CLOSE, "", false, vec2(0.0, 0.0)).on_hover_text(t("Değişiklikleri geri al", "Undo changes")).clicked() { self.form.php_loaded = None; }
                }
            });
        });
        ui.add_space(2.0);
        let ini = php::ini_path(&self.app.paths, p);
        for (icon, name, path) in [(ico::DOC, t("php.ini yolu", "php.ini path"), ini), (ico::FOLDER, t("Eklenti dizini", "Extension folder"), p.dir.join("ext"))] {
            let full = path.display().to_string();
            kit::fact(ui, icon, name, |ui| ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if icon_button(ui, ico::COPY, "", false, vec2(0.0, 26.0)).on_hover_text(t("Kopyala", "Copy")).clicked() { ui.ctx().copy_text(full.clone()); self.toast(t("Yol kopyalandı", "Path copied")); }
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    let s = path_end(ui, &full, ui.available_width() - 2.0);
                    ui.label(RichText::new(s).size(13.0)).on_hover_text(&full);
                });
            }));
            kit::hairline(ui);
        }
        for (key, icon, default) in LIMITS {
            let v = self.form.php_values.entry(key).or_default();
            kit::fact(ui, icon, key, |ui| {
                if *key == "display_errors" {
                    // Its default is on, so an absent line counts as on too.
                    let on = v.is_empty() || truthy(v);
                    if switch(ui, on, key) { *v = if on { "Off" } else { "On" }.into(); }
                    return;
                }
                let bad = !v.trim().is_empty() && !php::valid_value(key, v.trim());
                let e = ui.add(egui::TextEdit::singleline(v).hint_text(*default).desired_width(ui.available_width() - 14.0).margin(vec2(8.0, 3.0)).text_color_opt(bad.then_some(RED)));
                save |= e.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if bad { e.on_hover_text(match *key { "max_execution_time" => t("Saniye olarak bir sayı, ör. 300", "A number of seconds, e.g. 300"), "date.timezone" => t("Bir saat dilimi adı, ör. Europe/Istanbul", "A time zone name, e.g. Europe/Istanbul"), _ => t("Bir boyut, ör. 256M ya da 1G", "A size, e.g. 256M or 1G") }); }
            });
            kit::hairline(ui);
        }
        if save && idle && fine && !changed.is_empty() {
            let text = changed.iter().fold(info.ini.clone(), |s, (k, v)| if v.is_empty() { php::unset_directive(&s, k) } else { php::set_directive(&s, k, v) });
            self.php_save(p, text, t("Kaydedildi", "Saved"));
        }
    }

    fn php_usage(&mut self, ui: &mut egui::Ui, p: &Package, bottom: f32) {
        let id = format!("php:{}", p.name);
        let age = self.history.get(&id).and_then(|h| h.front()).map_or(0, |x| x.0.elapsed().as_secs() / 60);
        let mins = match self.php.minutes { 0 => [10, 30].into_iter().find(|m| age < *m).unwrap_or(60), m => m };
        let label = |m: u64| format!("{} {m} {}", t("Son", "Last"), t("dakika", "minutes"));
        ui.horizontal(|ui| {
            ui.set_min_height(36.0);
            Mark::Icon(ico::CHART, ui.visuals().text_color()).show(ui, 17.0);
            ui.label(bold(t("Kullanım", "Usage")).size(15.5));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| egui::ComboBox::from_id_salt("phpmins").width(120.0).selected_text(label(mins)).show_ui(ui, |ui| {
                for m in [60, 30, 10] { if ui.selectable_label(m == mins, label(m)).clicked() { self.php.minutes = m; } }
            }));
        });
        let now = self.status.usage.get(&id).copied();
        let span = Duration::from_secs(mins * 60);
        let mut points: Vec<(f32, f32)> = self.history.get(&id).into_iter().flatten().map(|(at, u)| (at.elapsed(), u.mem)).filter(|x| x.0 <= span)
            .map(|(age, mem)| (1.0 - age.as_secs_f32() / span.as_secs_f32(), mem as f32 / 1048576.0)).collect();
        if let Some(u) = now { points.push((1.0, u.mem as f32 / 1048576.0)); }
        const TILES: f32 = 80.0;
        let h = (bottom - ui.cursor().top() - TILES - 10.0).clamp(112.0, 230.0);
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::hover());
        let (edge, fill, soft) = (Stroke::new(1.0, tones(ui).line), ui.visuals().widgets.inactive.bg_fill.gamma_multiply(0.35), tones(ui).dim);
        ui.painter().rect(r, 8.0, fill, edge, StrokeKind::Inside);
        let title = format!("PHP {} {}", self.php_label(p), t("bellek kullanımı", "memory use"));
        ui.painter().text(r.min + vec2(12.0, 16.0), Align2::LEFT_CENTER, title, kit::bold_font(12.5), ui.visuals().text_color());
        if points.len() > 1 {
            let avg = points.iter().map(|p| p.1).sum::<f32>() / points.len() as f32;
            ui.painter().text(pos2(r.right() - 12.0, r.top() + 16.0), Align2::RIGHT_CENTER, format!("{} {avg:.0} MB", t("Ort.", "Avg")), FontId::proportional(12.5), soft);
            let top = points.iter().map(|p| p.1).fold(0.0, f32::max);
            let max = (4..).map(|n| (1u32 << n) as f32).find(|m| *m >= top * 1.1).unwrap_or(top);
            let mut c = ui.new_child(egui::UiBuilder::new().id_salt("phpchart").max_rect(Rect::from_min_max(r.min + vec2(8.0, 28.0), r.max - vec2(8.0, 4.0))));
            kit::chart(&mut c, r.height() - 34.0, &points, max, EMBER, |v| format!("{v:.0} MB"));
        } else {
            ui.painter().text(r.center() + vec2(0.0, 10.0), Align2::CENTER_CENTER, t("Bu sürüm çalışınca burada görünür.", "Shows up here while this version runs."), FontId::proportional(12.5), soft);
        }
        ui.add_space(10.0);
        let (all, _) = ui.allocate_exact_size(vec2(ui.available_width(), TILES - 4.0), Sense::hover());
        let split = all.left() + all.width() * 0.42;
        let percent = |v: f32| { let s = format!("{v:.1}"); if sunucuk::i18n::is_turkish() { format!("%{}", s.replace('.', ",")) } else { format!("{s}%") } };
        let total = self.status.machine.mem_total.max(1) as f32;
        let share = now.map(|u| u.mem as f32 / total);
        for (r, glyph, name, value) in [(Rect::from_min_max(all.min, pos2(split - 5.0, all.bottom())), ico::CPU, t("CPU kullanımı", "CPU use"), now.map(|u| percent(u.cpu))),
            (Rect::from_min_max(pos2(split + 5.0, all.top()), all.max), ico::RAM, t("Bellek kullanımı", "Memory use"), now.map(|u| kit::size_text(u.mem)))] {
            ui.painter().rect(r, 8.0, fill, edge, StrokeKind::Inside);
            tile_box(ui, Rect::from_center_size(pos2(r.left() + 28.0, r.top() + 28.0), vec2(34.0, 34.0)), glyph);
            line(ui, r.min + vec2(53.0, 9.0), name, FontId::proportional(12.0), ui.visuals().text_color(), r.width() - 58.0);
            line(ui, r.min + vec2(53.0, 25.0), &value.unwrap_or("–".into()), kit::bold_font(17.0), ui.visuals().text_color(), r.width() - 58.0);
            if glyph != ico::RAM { line(ui, r.min + vec2(12.0, 54.0), t("tüm çekirdekler", "all cores"), FontId::proportional(11.5), soft, r.width() - 20.0); continue; }
            // Of the computer's memory; memory_limit counts for one request and says nothing about this.
            let bar = Rect::from_min_max(pos2(r.left() + 12.0, r.bottom() - 17.0), pos2(r.right() - 78.0, r.bottom() - 11.0));
            ui.painter().rect_filled(bar, 3.0, tones(ui).line);
            if let Some(s) = share { ui.painter().rect_filled(Rect::from_min_size(bar.min, vec2((bar.width() * s).max(3.0), bar.height())), 3.0, EMBER); }
            ui.painter().text(pos2(r.right() - 10.0, bar.center().y), Align2::RIGHT_CENTER, share.map_or("RAM".into(), |s| format!("RAM {}", percent(s * 100.0))), FontId::proportional(11.5), soft);
        }
    }

    // ---- Windows --------------------------------------------------------------------------

    fn php_window(&mut self, ctx: &egui::Context) {
        let Some(w) = self.php.window.take() else { return };
        let keep = match w {
            Window::Assign(p, picks) => self.php_assign_window(ctx, p, picks),
            Window::Extensions(p, on, find) => self.php_extensions_window(ctx, p, on, find),
            Window::Default(p) => self.php_default_window(ctx, p),
            Window::About(p, facts) => self.php_about_window(ctx, p, facts),
        };
        if self.php.window.is_none() { self.php.window = keep; }
    }

    fn php_assign_window(&mut self, ctx: &egui::Context, p: Package, mut picks: BTreeSet<String>) -> Option<Window> {
        let name = format!("PHP {}", self.php_label(&p));
        let chosen = |me: &Self, s: &Site| s.php.as_deref().and_then(|w| webconf::find_php(&me.app.packages, w)).cloned();
        let sites: Vec<Site> = self.app.sites.clone();
        let changed: Vec<Site> = sites.iter().filter(|s| (chosen(self, s).as_ref() == Some(&p)) != picks.contains(&s.name)).cloned().collect();
        let default = self.app.active("php").map(|d| self.php_label(d)).unwrap_or_default();
        let (mut ok, mut no) = (false, false);
        let close = window(ctx, 480.0, Mark::Logo("php"), &format!("{name}: {}", t("siteye ata", "assign to sites")), t("İşaretlediğiniz siteler bu sürümde kalır.", "The sites you tick stay on this version."), |ui| {
            if sites.is_empty() { dim(ui, t("Henüz site yok. Siteler sayfasından ekleyin.", "No sites yet. Add one on the Sites page.")); }
            ScrollArea::vertical().max_height(300.0).auto_shrink([false, true]).show(ui, |ui| for s in &sites {
                row(ui, |ui| {
                    let mut v = picks.contains(&s.name);
                    if ui.add_enabled(s.proxy.is_none(), egui::Checkbox::new(&mut v, &s.host)).changed() { if v { picks.insert(s.name.clone()); } else { picks.remove(&s.name); } }
                }, |ui| {
                    ui.add_space(8.0);
                    let now = webconf::site_php(&self.app, Some(s)).map(|p| self.php_label(p)).unwrap_or_default();
                    let text = if s.proxy.is_some() { t("yönlendirme", "proxy").to_string() } else if chosen(self, s).is_none() { format!("PHP {now} · {}", t("varsayılan", "default")) } else { format!("PHP {now}") };
                    ui.label(RichText::new(text).size(12.5).color(tones(ui).dim));
                });
            });
            ui.add_space(4.0);
            dim(ui, format!("{} (PHP {default}).", t("İşareti kaldırılan site varsayılan sürüme döner", "A site you untick goes back to the default version")));
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                let n = if changed.is_empty() { String::new() } else { format!(" ({})", changed.len()) };
                ok = ui.add_enabled(self.busy.is_none() && !changed.is_empty(), primary(&format!("{}{n}", t("Uygula", "Apply"))).min_size(vec2(110.0, 34.0))).clicked();
                no = ui.add(egui::Button::new(t("Vazgeç", "Cancel")).min_size(vec2(90.0, 34.0))).clicked();
            });
        });
        if ok {
            for s in &changed {
                let c = self.app.config.sites.entry(s.name.clone()).or_default();
                c.php = picks.contains(&s.name).then(|| p.name.clone());
                if *c == Default::default() { self.app.config.sites.remove(&s.name); }
            }
            self.save();
            self.toast(match &changed[..] { [s] => format!("{}: PHP {}", s.host, if picks.contains(&s.name) { self.php_label(&p) } else { default }), l => format!("{} {}", l.len(), t("sitenin PHP sürümü değişti", "sites changed their PHP version")) });
            // One reload for all of them; it also starts a version that is needed now.
            if self.status.pids.contains_key(&self.app.config.web_server) { self.reload(); }
        }
        (!(ok || no || close)).then_some(Window::Assign(p, picks))
    }

    fn php_extensions_window(&mut self, ctx: &egui::Context, p: Package, mut on: BTreeSet<String>, mut find: String) -> Option<Window> {
        let info = self.php_info(&p);
        let mut all: Vec<&str> = info.have.iter().map(String::as_str).collect();
        if builtin(&p, &info.have, "opcache") { all.push("opcache"); all.sort(); }
        let changed: Vec<&str> = all.iter().copied().filter(|e| ext_on(&p, &info, e) != on.contains(*e)).collect();
        let (mut ok, mut no) = (false, false);
        let sub = format!("{} {} / {}", t("Açık:", "On:"), all.iter().filter(|e| on.contains(**e)).count(), all.len());
        let close = window(ctx, 640.0, Mark::Icon(ico::PLUG, EMBER), &format!("PHP {} {}", self.php_label(&p), t("eklentileri", "extensions")), &sub, |ui| {
            kit::search(ui, &mut find, t("Eklenti ara…", "Search extensions…"), ui.available_width());
            let q = find.trim().to_lowercase();
            let hits: Vec<&str> = all.iter().copied().filter(|e| e.contains(&q) || about(e).1.to_lowercase().contains(&q)).collect();
            // As high as before while searching, so the window stays where it is.
            ScrollArea::vertical().max_height((ctx.content_rect().height() - 330.0).clamp(160.0, 440.0)).auto_shrink(false).show(ui, |ui| if hits.is_empty() { dim(ui, t("Sonuç yok", "No results")); } else { for pair in hits.chunks(2) {
                ui.columns(2, |cols| for (ui, e) in cols.iter_mut().zip(pair) {
                    ui.horizontal(|ui| {
                        let mut v = on.contains(*e);
                        if ui.checkbox(&mut v, bold(*e)).changed() { if v { on.insert(e.to_string()); } else { on.remove(*e); } }
                        ui.add(egui::Label::new(RichText::new(about(e).1).size(12.0).color(tones(ui).dim)).truncate());
                    });
                });
            } });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                let n = if changed.is_empty() { String::new() } else { format!(" ({})", changed.len()) };
                ok = ui.add_enabled(self.busy.is_none() && !info.ini.is_empty() && !changed.is_empty(), primary(&format!("{}{n}", t("Uygula", "Apply"))).min_size(vec2(110.0, 34.0))).clicked();
                no = ui.add(egui::Button::new(t("Vazgeç", "Cancel")).min_size(vec2(90.0, 34.0))).clicked();
                if icon_button(ui, ico::FOLDER, t("Eklenti klasörü", "Extension folder"), false, vec2(0.0, 34.0)).clicked() { win::shell_open(p.dir.join("ext")); }
            });
        });
        if ok {
            let ini = changed.iter().fold(info.ini.clone(), |s, e| self.php_with(&p, &info, &s, e, on.contains(*e)));
            self.php_save(&p, ini, t("Eklentiler kaydedildi", "Extensions saved"));
        }
        (!(ok || no || close)).then_some(Window::Extensions(p, on, find))
    }

    fn php_default_window(&mut self, ctx: &egui::Context, p: Package) -> Option<Window> {
        let (new, old) = (self.php_label(&p), self.app.active("php").map(|d| self.php_label(d)).unwrap_or_default());
        let names: Vec<String> = self.php_followers().into_iter().map(|s| s.host).collect();
        let (mut all, mut keep, mut no) = (false, false, false);
        let close = window(ctx, 500.0, Mark::Logo("php"), &format!("{} PHP {new}", t("Yeni varsayılan:", "New default:")), &format!("{} PHP {old}", t("Şu anki varsayılan:", "Default now:")), |ui| {
            ui.label(format!("{} PHP {new} {}", t("Komut satırı ve localhost", "The command line and localhost will use"), t("kullanacak. Kendi sürümü seçilmemiş siteler:", "from now on. Sites without a version of their own:")));
            ui.add(egui::Label::new(bold(if names.len() > 8 { format!("{} +{}", names[..8].join(", "), names.len() - 8) } else { names.join(", ") })).wrap());
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                ui.add_enabled_ui(self.busy.is_none(), |ui| {
                    all = ui.add(primary(&format!("{} PHP {new} {}", t("Siteler de", "Move the sites to"), t("olsun", "too"))).min_size(vec2(0.0, 34.0))).clicked();
                    keep = ui.add(egui::Button::new(t("Siteler şimdiki sürümde kalsın", "Keep the sites where they are")).min_size(vec2(0.0, 34.0))).clicked();
                });
                no = ui.add(egui::Button::new(t("Vazgeç", "Cancel")).min_size(vec2(90.0, 34.0))).clicked();
            });
        });
        if all || keep { self.php_set_default(&p, keep); }
        (!(all || keep || no || close)).then_some(Window::Default(p))
    }

    fn php_about_window(&mut self, ctx: &egui::Context, p: Package, facts: Option<Result<Vec<(String, String)>, String>>) -> Option<Window> {
        let v = p.version();
        let close = window(ctx, 480.0, Mark::Logo("php"), &format!("PHP {v}"), &p.name, |ui| {
            match &facts {
                None => { ui.horizontal(|ui| { ui.spinner(); dim(ui, t("PHP'ye soruluyor…", "Asking PHP…")); }); }
                Some(Err(e)) => { ui.colored_label(RED, e); }
                Some(Ok(l)) => {
                    ui.spacing_mut().item_spacing.y = 1.0;
                    for (k, v) in l {
                        let (icon, name, value) = match k.as_str() {
                            "Build Date" => (ico::CALENDAR, t("Derleme tarihi", "Build date"), v.clone()),
                            "Compiler" => (ico::CODE, t("Derleyici", "Compiler"), v.clone()),
                            "Architecture" => (ico::CPU, t("Mimari", "Architecture"), v.clone()),
                            "Thread Safety" => (ico::LAYERS, t("İş parçacığı güvenliği", "Thread safety"), if v == "enabled" { t("Var (TS)", "Yes (TS)") } else { t("Yok (NTS)", "No (NTS)") }.into()),
                            "Loaded Configuration File" => (ico::DOC, t("Okunan php.ini", "php.ini in use"), v.clone()),
                            _ => (ico::TAG, t("Sürüm", "Version"), v.clone()),
                        };
                        kit::fact(ui, icon, name, |ui| { let s = if icon == ico::DOC { path_end(ui, &value, ui.available_width() - 4.0) } else { value.clone() }; ui.add(egui::Label::new(RichText::new(s).size(13.0)).truncate()).on_hover_text(&value); });
                        kit::hairline(ui);
                    }
                }
            }
            ui.add_space(6.0);
            let ink = ui.visuals().text_color();
            if kit::link(ui, Mark::Icon(ico::INFO, ink), t("phpinfo() sayfasını aç", "Open the phpinfo() page"), true).clicked() { self.php_info_page(&p); }
            if kit::link(ui, Mark::Icon(ico::HISTORY, ink), t("Bu sürümdeki değişiklikler (php.net)", "Changes in this version (php.net)"), true).clicked() { win::shell_open(format!("https://www.php.net/ChangeLog-{}.php#{v}", v.split('.').next().unwrap_or("8"))); }
            if kit::link(ui, Mark::Icon(ico::SHIELD, ink), t("Desteklenen sürümler (php.net)", "Supported versions (php.net)"), true).clicked() { win::shell_open("https://www.php.net/supported-versions.php"); }
        });
        (!close).then_some(Window::About(p, facts))
    }
}

const ROW: f32 = 50.0;
const TILE: f32 = 60.0;
