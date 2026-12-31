//! Packages page: figures, the installed programs in groups, what can be added, and one program in detail at the side.
use super::{Page, Ui, kit::{self, GAP, Mark, Stat, Table}, pages::row, theme::*};
use eframe::egui::{self, Color32, FontId, RichText, ScrollArea, Sense, Stroke, StrokeKind, pos2, vec2};
use std::{collections::HashMap, path::PathBuf, sync::Arc, time::{Duration, SystemTime}};
use sunucuk::{catalog, download::{self, Progress}, facts::{self, Group}, i18n::t, packages::{self, Kind, Package}, updates::{self, Standing, Update}, webconf, win};

/// A few words for the lists.
fn about(kind: &str) -> &'static str {
    match kind {
        "apache" => t("Web sunucusu • HTTP • .htaccess", "Web server • HTTP • .htaccess"),
        "nginx" => t("Web sunucusu • Ters proxy • Yük dengeleme", "Web server • Reverse proxy • Load balancing"),
        "php" => t("Sitelerinizin PHP sürümleri", "PHP versions for your sites"),
        "mysql" => t("İlişkisel veritabanı • SQL", "Relational database • SQL"),
        "mariadb" => t("İlişkisel veritabanı • SQL", "Relational database • SQL"),
        "postgresql" => t("Gelişmiş veritabanı • SQL • ACID", "Advanced database • SQL • ACID"),
        "mongodb" => t("NoSQL veritabanı • Doküman odaklı", "NoSQL database • Documents"),
        "redis" => t("Bellek içi veri • Önbellek • Kuyruk", "In-memory data • Cache • Queues"),
        "memcached" => t("Bellek içi önbellek", "In-memory cache"),
        "mailpit" => t("E-posta testi • SMTP • Web arayüzü", "Mail testing • SMTP • Web interface"),
        "meilisearch" => t("Arama motoru • Laravel Scout", "Search engine • Laravel Scout"),
        "seaweedfs" => t("Dosya deposu • S3 uyumlu", "File storage • S3 compatible"),
        "bun" => t("Hızlı JavaScript çalışma ortamı", "Fast JavaScript runtime"),
        "deno" => t("JavaScript ve TypeScript çalışma ortamı", "JavaScript and TypeScript runtime"),
        "wpcli" => t("WordPress komut satırı • wp", "WordPress command line • wp"),
        "symfony" => t("Symfony komut satırı", "Symfony command line"),
        "phpmyadmin" => t("MySQL ve MariaDB yönetimi • Tarayıcıda", "MySQL and MariaDB manager • In the browser"),
        "dbgate" => t("SQL, MongoDB ve Redis yönetim programı", "Manager for SQL, MongoDB and Redis"),
        "dbeaver" => t("Kapsamlı veritabanı programı", "Full database program"),
        "compass" => t("MongoDB'nin kendi yönetim programı", "MongoDB's own manager"),
        "redisdesktop" => t("Redis yönetim programı", "Redis manager"),
        "sqlitebrowser" => t("SQLite dosyalarını açar ve düzenler", "Opens and edits SQLite files"),
        "nodejs" => t("JavaScript çalışma ortamı • npm", "JavaScript runtime • npm"),
        "python" => t("Programlama dili", "Programming language"),
        "composer" => t("PHP bağımlılık yöneticisi", "PHP dependency manager"),
        "git" => t("Sürüm kontrolü", "Version control"),
        "heidisql" => t("Veritabanı programı", "Database program"),
        "adminer" => t("Hafif veritabanı yönetim aracı", "Light database manager"),
        "cloudflared" | "ngrok" => t("Siteyi internete açar", "Shares a site online"),
        _ => "",
    }
}

/// A sentence or two for the side panel.
fn story(kind: &str) -> &'static str {
    match kind {
        "apache" => t("Yaygın ve esnek web sunucusu. .htaccess dosyalarını okur, bu yüzden paylaşımlı sunucularda çalışan projeler burada da aynı davranır.", "A popular, flexible web server. It reads .htaccess files, so projects made for shared hosting behave the same here."),
        "nginx" => t("Hızlı ve hafif web sunucusu. Statik dosyaları kendisi sunar, PHP isteklerini FastCGI ile iletir, ters proxy olarak da çalışır.", "A fast, light web server. It serves static files itself, passes PHP requests on over FastCGI and also works as a reverse proxy."),
        "php" => t("Sitelerinizi çalıştıran dil. Birden çok sürüm yan yana durabilir; her site kendi sürümünü kullanabilir.", "The language your sites run on. Several versions can live side by side, and each site can use its own."),
        "mysql" => t("En yaygın ilişkisel veritabanlarından biri; Laravel ve WordPress ile doğrudan çalışır.", "One of the most widely used relational databases; works with Laravel and WordPress out of the box."),
        "mariadb" => t("MySQL'den ayrılan açık kaynak veritabanı. Aynı istemcilerle çalışır.", "An open source database that grew out of MySQL and works with the same clients."),
        "postgresql" => t("Zengin veri türleri, JSON desteği ve güçlü sorgularıyla bilinen ilişkisel veritabanı.", "A relational database known for its rich data types, JSON support and powerful queries."),
        "mongodb" => t("Kayıtları tablo yerine JSON benzeri belgeler olarak saklayan veritabanı.", "A database that keeps records as JSON-like documents instead of tables."),
        "redis" => t("Verileri bellekte tutar. Laravel'de önbellek, oturum ve kuyruk için kullanılır.", "Keeps data in memory. Laravel uses it for cache, sessions and queues."),
        "memcached" => t("Verileri bellekte tutan yalın bir önbellek sunucusu.", "A plain cache server that keeps data in memory."),
        "mailpit" => t("Projelerinizin gönderdiği e-postaları yakalar ve tarayıcıda gösterir. Hiçbir ileti dışarı çıkmaz.", "Catches the mail your projects send and shows it in the browser. No message leaves this computer."),
        "meilisearch" => t("Yazım hatalarına dayanıklı, hızlı bir arama motoru. Laravel Scout ile kullanılabilir.", "A fast search engine that tolerates typos. Works with Laravel Scout."),
        "seaweedfs" => t("Bu bilgisayarda çalışan S3 uyumlu dosya deposu. Laravel'de dosya yüklemeyi bulut hesabı açmadan denersiniz.", "S3 compatible file storage on this computer. Try file uploads in Laravel without a cloud account."),
        "bun" => t("JavaScript ve TypeScript çalıştırır, paketleri kurar ve derler. Node.js ile yan yana durabilir.", "Runs JavaScript and TypeScript, installs packages and bundles them. Can live next to Node.js."),
        "deno" => t("JavaScript ve TypeScript'i ek kurulum istemeden, izinleri sorarak çalıştırır.", "Runs JavaScript and TypeScript without extra setup and asks for permissions."),
        "wpcli" => t("WordPress'i terminalden yönetir: eklenti, tema, kullanıcı ve güncellemeler. Proje klasöründe wp yazmanız yeter.", "Manages WordPress from the terminal: plugins, themes, users and updates. Just type wp in the project folder."),
        "symfony" => t("Symfony projeleri için komut satırı aracı. Terminalde symfony yazarak kullanılır.", "The command line tool for Symfony projects. Type symfony in the terminal."),
        "phpmyadmin" => t("MySQL ve MariaDB için bilinen yönetim sayfası. Tarayıcıda, parola sormadan açılır; yalnızca bu bilgisayardan girilir.", "The well-known manager for MySQL and MariaDB. Opens in the browser without asking for a password, on this computer only."),
        "dbgate" => t("MySQL, MariaDB, PostgreSQL, MongoDB, Redis ve SQLite'ı tek pencerede yönetir.", "Manages MySQL, MariaDB, PostgreSQL, MongoDB, Redis and SQLite in one window."),
        "dbeaver" => t("Pek çok veritabanını destekleyen kapsamlı bir program. Bağlandığınız türün sürücüsünü ilk seferde kendisi indirir.", "A full program for many kinds of databases. It downloads the driver of a kind the first time you connect."),
        "compass" => t("MongoDB veritabanlarına bakmak, sorgu yazmak ve kayıtları düzenlemek için.", "For browsing MongoDB databases, writing queries and editing documents."),
        "redisdesktop" => t("Redis'teki anahtarları listeler, değerlerini gösterir ve düzenler.", "Lists the keys in Redis, shows their values and edits them."),
        "sqlitebrowser" => t("Laravel'in SQLite dosyası gibi tek dosyalık veritabanlarını açar.", "Opens single-file databases such as Laravel's SQLite file."),
        "nodejs" => t("Tarayıcı dışında JavaScript çalıştırır; npm ve Vite için gereklidir.", "Runs JavaScript outside the browser; needed for npm and Vite."),
        "python" => t("Betikler ve araçlar için genel amaçlı programlama dili.", "A general-purpose programming language for scripts and tools."),
        "composer" => t("PHP projelerinin kitaplıklarını kurar ve günceller. Laravel projeleri onunla oluşturulur.", "Installs and updates the libraries of PHP projects. Laravel projects are created with it."),
        "git" => t("Kodunuzun geçmişini tutar. Composer ve hazır projeler depoları onunla indirir.", "Keeps the history of your code. Composer and project templates fetch repositories with it."),
        "heidisql" => t("MySQL, MariaDB ve PostgreSQL için Windows veritabanı programı.", "A Windows program for MySQL, MariaDB and PostgreSQL databases."),
        "adminer" => t("Tek dosyalık veritabanı yönetimi; tarayıcıda açılır.", "Database management in a single file; opens in the browser."),
        "cloudflared" => t("Yerel bir siteyi Cloudflare tüneliyle geçici bir internet adresinden açar.", "Opens a local site at a temporary internet address through a Cloudflare tunnel."),
        "ngrok" => t("Yerel bir siteyi internetten erişilen bir adrese bağlar. ngrok hesabı ister.", "Connects a local site to an address on the internet. Needs an ngrok account."),
        _ => "",
    }
}

fn group_name(g: Group) -> &'static str {
    match g {
        Group::Web => t("Web sunucusu", "Web server"),
        Group::Database => t("Veritabanı", "Database"),
        Group::Runtime => t("Çalışma ortamı", "Runtime"),
        Group::Tool => t("Araç", "Tool"),
    }
}

/// Tools that are a page of the local web server.
const WEB: [&str; 2] = ["phpmyadmin", "adminer"];

fn opens(kind: &str) -> bool { packages::has_window(kind) || WEB.contains(&kind) }

/// Tabs after "All", in order.
const GROUPS: [Group; 4] = [Group::Web, Group::Database, Group::Runtime, Group::Tool];
const WEEK: Duration = Duration::from_secs(7 * 24 * 3600);

/// What a package folder takes and when it was put there.
#[derive(Clone, Copy)]
struct Disk { bytes: u64, since: Option<SystemTime> }

#[derive(Default)]
pub struct State {
    /// 0 is everything, then `GROUPS`.
    tab: usize,
    search: String,
    sel: Option<&'static str>,
    disk: HashMap<PathBuf, Disk>,
    measuring: bool,
    updates_open: bool,
}

/// One program with everything the page says about it.
struct Line {
    kind: &'static Kind,
    have: Vec<Package>,
    active: Option<Package>,
    /// Version of the active package; empty when its folder name has none.
    version: String,
    newest: Option<String>,
    fixes: Vec<Update>,
    /// New series, also when its notice is hidden.
    series: Option<Update>,
    hidden: bool,
    pinned: bool,
    standing: Standing,
}

impl Line {
    fn id(&self) -> &'static str { self.kind.id }
    fn direct(&self) -> bool { catalog::DOWNLOADABLE.contains(&self.kind.id) }
    /// The new series, unless the user does not want to hear about it.
    fn news(&self) -> Option<&Update> { self.series.as_ref().filter(|_| !self.hidden && !self.pinned) }
    /// Every installed version is in a linked folder.
    fn linked(&self) -> bool { !self.have.is_empty() && self.have.iter().all(|p| p.external) }
}

fn v(version: &str) -> String { if version.is_empty() { "–".into() } else { format!("v{version}") } }

/// One line of text from its left middle, shortened with "…" where it does not fit.
fn text(ui: &egui::Ui, at: egui::Pos2, s: &str, font: FontId, color: Color32, width: f32) {
    let mut job = egui::text::LayoutJob::simple_singleline(s.into(), font, color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(width.max(0.0));
    let g = ui.painter().layout_job(job);
    ui.painter().galley(pos2(at.x, at.y - g.size().y / 2.0), g, color);
}

/// Label with an icon instead of a dot.
fn mark(ui: &mut egui::Ui, icon: &str, s: &str, color: Color32) -> egui::Response {
    let ink = kit::readable(ui, color);
    let g = ui.painter().layout_no_wrap(s.into(), FontId::proportional(12.0), ink);
    let (r, resp) = ui.allocate_exact_size(vec2(g.size().x + 32.0, 25.0), Sense::hover());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, s));
    ui.painter().rect_filled(r, 8.0, color.gamma_multiply(0.16));
    paint_icon(ui.painter(), pos2(r.left() + 14.0, r.center().y), icon, 11.0, ink);
    ui.painter().galley(pos2(r.left() + 24.0, r.center().y - g.size().y / 2.0), g, ink);
    resp
}

/// Entry of a small menu.
fn item(ui: &mut egui::Ui, icon: &str, s: &str) -> bool {
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), s));
    if resp.hovered() || resp.has_focus() { ui.painter().rect_filled(r, 6.0, ui.visuals().widgets.hovered.bg_fill); }
    let ink = ui.visuals().text_color().gamma_multiply(if ui.is_enabled() { 1.0 } else { 0.4 });
    paint_icon(ui.painter(), pos2(r.left() + 16.0, r.center().y), icon, 13.0, ink);
    text(ui, pos2(r.left() + 34.0, r.center().y), s, FontId::proportional(13.5), ink, r.width() - 40.0);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

fn menu(b: &egui::Response, width: f32, add: impl FnOnce(&mut egui::Ui)) {
    egui::Popup::from_toggle_button_response(b).width(width).close_behavior(egui::PopupCloseBehavior::CloseOnClick).show(|ui| {
        ui.set_width(width);
        ui.spacing_mut().item_spacing.y = 2.0;
        add(ui);
    });
}

impl Ui {
    fn line(&self, k: &'static Kind) -> Line {
        let have: Vec<Package> = self.app.packages.iter().filter(|p| p.kind == k.id).cloned().collect();
        let active = self.app.active(k.id).cloned();
        let version = active.as_ref().and_then(|p| packages::version_in(&p.name)).unwrap_or_default();
        let offered = self.updates_store.latest.get(k.id).map(Vec::as_slice).unwrap_or_default();
        let series = updates::find(&have, &self.updates_store.latest).into_iter().find(|u| u.new_series);
        Line {
            kind: k, newest: updates::newest(k.id, &version, offered).filter(|_| !have.is_empty()).map(String::from), standing: updates::standing(k.id, &version, offered),
            fixes: self.updates.iter().filter(|u| u.kind == k.id && !u.new_series).cloned().collect(),
            hidden: series.as_ref().is_some_and(|u| self.updates_store.hidden.contains(&u.id())), pinned: self.updates_store.is_pinned(k.id, &version), have, active, version, series,
        }
    }

    /// Label, colour, icon and explanation of how a program stands.
    fn standing(&self, l: &Line) -> (&'static str, Color32, &'static str, String) {
        let dim = Color32::from_rgb(150, 145, 142);
        if !l.fixes.is_empty() { return (t("Güncelleme var", "Update available"), EMBER, ico::CLOCK, l.fixes.iter().map(|u| format!("{} → {}", u.from, u.to)).collect::<Vec<_>>().join("\n")); }
        if l.pinned { return (t("Sabitlendi", "Pinned"), BLUE, ico::PIN, t("Bu sürüm için güncelleme bildirilmez.", "No updates are announced for this version.").into()); }
        if let Some(u) = l.news() { return (t("Üst sürüm çıktı", "New series"), VIOLET, ico::UP, format!("{} {}\n{}", l.kind.title, u.to, t("Yanına kurulur; hiçbir şey kendiliğinden ona geçmez.", "Installed next to yours; nothing switches to it on its own."))); }
        match l.standing {
            Standing::Current => (t("Güncel", "Up to date"), GREEN, ico::CHECK, l.series.as_ref().map_or(self.checked_when(), |u| format!("{} {}", t("Kendi serisinin en yenisi. Üst sürüm:", "The newest of its series. Newer series:"), u.to))),
            Standing::Old => (t("Eski seri", "Older series"), dim, ico::HISTORY, t("Bu seri indirme listesinde artık yok.", "This series is no longer in the download list.").into()),
            Standing::Unknown if self.checking && !updates::kinds(&l.have).is_empty() => (t("Bakılıyor…", "Checking…"), dim, ico::SYNC, String::new()),
            Standing::Unknown if !updates::kinds(&l.have).is_empty() && l.newest.is_none() => (t("Bakılmadı", "Not checked"), dim, ico::HELP, self.checked_when()),
            Standing::Unknown => (t("Bilinmiyor", "Unknown"), dim, ico::HELP, if updates::kinds(&l.have).is_empty() { t("Bu programın sürüm listesi yok.", "This program has no version list.") } else { t("Karşılaştırılacak bir sürüm numarası yok.", "There is no version number to compare.") }.into()),
        }
    }

    /// Measures package folders not seen yet, off the UI thread.
    fn measure(&mut self) {
        let all = &self.app.packages;
        if self.store.disk.len() > all.len() { self.store.disk.retain(|d, _| all.iter().any(|p| &p.dir == d)); }
        let new: Vec<PathBuf> = all.iter().filter(|p| !self.store.disk.contains_key(&p.dir)).map(|p| p.dir.clone()).collect();
        if self.store.measuring || new.is_empty() { return; }
        self.store.measuring = true;
        self.later(move |_| new.into_iter().map(|d| { let i = Disk { bytes: packages::dir_size(&d), since: std::fs::metadata(&d).and_then(|m| m.created()).ok() }; (d, i) }).collect::<Vec<_>>(),
            |ui, r| { ui.store.disk.extend(r); ui.store.measuring = false; });
    }

    pub fn packages(&mut self, ui: &mut egui::Ui) {
        self.measure();
        let lines: Vec<Line> = packages::KINDS.iter().map(|k| self.line(k)).collect();
        let (mut again, checking, when) = (false, self.checking, self.checked_when());
        kit::header(ui, Mark::Icon(ico::BOX, EMBER), t("Paketler", "Packages"), t("Geliştirme araçlarını ve çalışma ortamlarını yönetin, kurun ve güncelleyin.", "Manage, install and update development tools and runtimes."), |ui| {
            let b = icon_button(ui, ico::GEAR, t("Ayarlar", "Settings"), false, vec2(0.0, 34.0));
            egui::Popup::from_toggle_button_response(&b).width(400.0).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| self.package_settings(ui));
            let name = if checking { t("Denetleniyor…", "Checking…") } else { t("Paket dizinini yenile", "Refresh package list") };
            again = ui.add_enabled_ui(!checking, |ui| icon_button(ui, ico::REFRESH, name, false, vec2(0.0, 34.0))).inner.on_hover_text(format!("{}\n{when}", t("Yeni sürümleri projelerin kendi sitelerinden sorar", "Asks the projects' own sites for new versions"))).clicked();
        });
        if again {
            self.store.disk.clear();
            self.publish();
            self.check_updates_now();
            if !self.checking { self.toast(t("Klasörler yeniden okundu", "Folders reloaded")); }
        }
        self.package_stats(ui, &lines);

        let sel = self.store.sel.or_else(|| lines.iter().find(|l| !l.have.is_empty()).map(Line::id)).unwrap_or(packages::KINDS[0].id);
        let (main, side) = kit::split(ui, 304.0, 430.0, 640.0);
        panel_at(ui, main, "pkglist", |ui| self.package_list(ui, &lines, sel));
        if let Some(l) = lines.iter().find(|l| l.id() == sel) {
            panel_at(ui, side, "pkgside", |ui| ScrollArea::vertical().id_salt(sel).auto_shrink(false).show(ui, |ui| self.package_side(ui, l)));
        }
    }

    fn package_stats(&mut self, ui: &mut egui::Ui, lines: &[Line]) {
        let mine = lines.iter().filter(|l| !l.have.is_empty()).count();
        let week = SystemTime::now() - WEEK;
        let fresh = lines.iter().filter(|l| l.have.iter().any(|p| !p.external && self.store.disk.get(&p.dir).and_then(|d| d.since).is_some_and(|s| s > week))).count();
        let (fixes, series) = (self.updates.iter().filter(|u| !u.new_series).count(), self.updates.iter().filter(|u| u.new_series).count());
        let runtimes: Vec<&Line> = lines.iter().filter(|l| facts::group(l.id()) == Group::Runtime && !l.have.is_empty()).collect();
        let sum = self.app.packages.iter().filter_map(|p| self.store.disk.get(&p.dir)).map(|d| d.bytes).sum::<u64>();
        let known = self.app.packages.iter().all(|p| self.store.disk.contains_key(&p.dir));
        // What lies in a linked folder was not downloaded by Sunucuk.
        let size = if self.app.packages.iter().any(|p| p.external) { t("Araçların boyutu", "Size of the tools") } else { t("İndirilen araçlar", "Downloaded tools") };
        let gray = tones(ui).dim;
        let name = |long: &'static str, short: &'static str| if ui.available_width() < 760.0 { short } else { long };
        let list = [
            Stat { icon: ico::BOX, color: EMBER, name: name(t("Yüklü paketler", "Installed packages"), t("Yüklü", "Installed")), value: mine.to_string(), note: (fresh > 0).then(|| (format!("+{fresh} {}", t("bu hafta", "this week")), GREEN)), meter: None },
            Stat { icon: ico::SYNC, color: GREEN, name: name(t("Kullanılabilir güncelleme", "Available updates"), t("Güncelleme", "Updates")), value: if self.updates_store.checked == 0 { "–".into() } else { fixes.to_string() },
                note: if fixes > 0 { Some((t("Güncelle", "Update").into(), GREEN)) } else if series > 0 { Some((format!("{series} {}", t("üst sürüm", "new series")), VIOLET)) } else { None }, meter: None },
            Stat { icon: ico::LAYERS, color: VIOLET, name: name(t("Çalışma ortamları", "Runtimes"), t("Ortamlar", "Runtimes")), value: runtimes.iter().map(|l| l.have.len()).sum::<usize>().to_string(),
                note: (!runtimes.is_empty()).then(|| (runtimes.iter().map(|l| l.kind.title).collect::<Vec<_>>().join(" • "), gray)), meter: None },
            Stat { icon: ico::DOWNLOAD, color: BLUE, name: name(size, t("Boyut", "Size")), value: if known { kit::size_text(sum) } else { "…".into() }, note: known.then(|| (t("Toplam", "Total").into(), gray)), meter: None },
        ];
        match kit::stats(ui, &list) {
            Some(0) => { self.store.tab = 0; self.store.search.clear(); }
            Some(1) => if self.updates.is_empty() { self.check_updates_now(); } else { self.store.updates_open = true; },
            Some(2) => self.store.tab = 1 + GROUPS.iter().position(|g| *g == Group::Runtime).unwrap_or(0),
            Some(3) => win::shell_open(self.app.paths.bin()),
            _ => {}
        }
    }

    fn package_settings(&mut self, ui: &mut egui::Ui) {
        ui.set_width(400.0);
        row(ui, |ui| { ui.label(t("Yeni sürümleri kendiliğinden denetle", "Check for new versions automatically")); }, |ui| if switch(ui, self.app.config.check_updates, t("Yeni sürümleri denetle", "Check for new versions")) {
            self.app.config.check_updates = !self.app.config.check_updates;
            self.save();
        });
        let when = self.checked_when();
        row(ui, |ui| { dim(ui, when); }, |ui| self.update_status(ui));
        ui.separator();
        ui.label(bold(t("Bağlı klasörler", "Linked folders")));
        dim(ui, t("Laragon gibi başka bir kurulumun bin klasörünü salt okunur kullanır.", "Uses the bin folder of another install, such as Laragon, read-only."));
        for d in self.app.config.external_bins.clone() {
            ui.horizontal(|ui| ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.add_enabled(self.status.pids.is_empty(), egui::Button::new(t("Ayır", "Unlink"))).on_disabled_hover_text(t("Önce servisleri durdurun", "Stop the services first")).clicked() {
                    self.app.config.external_bins.retain(|x| x != &d);
                    self.save();
                }
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| { let s = d.display().to_string(); ui.add(egui::Label::new(RichText::new(&s).monospace()).truncate()).on_hover_text(s); });
            }));
        }
        ui.horizontal(|ui| {
            if ui.button(t("Klasör bağla…", "Link folder…")).clicked() { self.link_folder(); }
            if ui.button(t("Tüm ayarlar", "All settings")).clicked() { self.open_page(Page::Settings); }
        });
    }

    // ---- List -----------------------------------------------------------------------------

    fn package_list(&mut self, ui: &mut egui::Ui, lines: &[Line], sel: &'static str) {
        let count = |g: Option<Group>| lines.iter().filter(|l| !l.have.is_empty() && g.is_none_or(|g| facts::group(l.id()) == g)).count();
        let names = [t("Tümü", "All"), t("Web Sunucuları", "Web servers"), t("Veritabanları", "Databases"), t("Çalışma Ortamları", "Runtimes"), t("Araçlar", "Tools")];
        let icons = [ico::GRID, ico::GLOBE, ico::DB, ico::CODE, ico::TOOLS];
        let label = |i: usize, short: bool| format!("{} ({})", if short && i == 1 { "Web" } else { names[i] }, count(i.checked_sub(1).map(|i| GROUPS[i])));
        let wide = |short: bool| (0..5).map(|i| ui.painter().layout_no_wrap(label(i, short), kit::bold_font(13.5), Color32::WHITE).size().x + 58.0).sum::<f32>();
        // Where the search box does not fit next to the tabs, one name gets shorter; then the box moves to its own line.
        let (w, long) = (ui.available_width(), wide(false));
        let short = long + 130.0 > w;
        let used = if short { wide(true) } else { long };
        let beside = used + 118.0 <= w;
        let tabs: Vec<(Option<Mark>, String)> = (0..5).map(|i| ((beside || long <= w).then_some(Mark::Icon(icons[i], EMBER)), label(i, short && beside))).collect();
        ui.horizontal(|ui| {
            ui.set_min_height(34.0);
            ui.scope(|ui| { ui.set_max_width(if beside { used } else { w }); kit::tabs(ui, &tabs, &mut self.store.tab); });
            if beside { ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| { let w = ui.available_width().min(220.0); kit::search(ui, &mut self.store.search, t("Paketlerde ara…", "Search packages…"), w); }); }
        });
        if !beside { kit::search(ui, &mut self.store.search, t("Paketlerde ara…", "Search packages…"), w); }
        kit::hairline(ui);

        let q = self.store.search.trim().to_lowercase();
        let group = self.store.tab.checked_sub(1).map(|i| GROUPS[i]);
        let (mine, rest): (Vec<&Line>, Vec<&Line>) = lines.iter().filter(|l| group.is_none_or(|g| facts::group(l.id()) == g))
            .filter(|l| q.is_empty() || l.kind.title.to_lowercase().contains(&q) || l.id().contains(&q) || about(l.id()).to_lowercase().contains(&q)).partition(|l| !l.have.is_empty());
        ScrollArea::vertical().id_salt("pkgrows").auto_shrink(false).show(ui, |ui| {
            ui.set_max_width(ui.available_width() - 8.0);
            ui.spacing_mut().item_spacing.y = 1.0;
            if self.app.packages.is_empty() && q.is_empty() { self.no_packages(ui); }
            for l in &mine { self.package_row(ui, l, l.id() == sel); }
            if !rest.is_empty() {
                ui.add_space(12.0);
                ui.label(bold(format!("{} ({})", t("Eklenebilir", "Available"), rest.len())).size(14.5));
                ui.add_space(4.0);
                for l in &rest { self.available_row(ui, l, l.id() == sel); }
            }
            if mine.is_empty() && rest.is_empty() { ui.add_space(20.0); ui.vertical_centered(|ui| dim(ui, t("Aramanızla eşleşen paket yok.", "No package matches your search."))); }
        });
    }

    fn no_packages(&mut self, ui: &mut egui::Ui) {
        ui.add_space(8.0);
        ui.label(bold(t("Henüz kurulu paket yok", "No packages installed yet")).size(15.0));
        dim(ui, t("Başlangıç paketi Apache, PHP, MySQL, Mailpit, Composer ve Adminer'i kurar (yaklaşık 350 MB). Aşağıdan tek tek de kurabilirsiniz.", "The starter bundle installs Apache, PHP, MySQL, Mailpit, Composer and Adminer (about 350 MB). You can also install them one by one below."));
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if ui.add_enabled(self.download.is_none(), primary(t("Başlangıç paketini kur", "Install starter bundle"))).clicked() { self.install_starter(); }
            if ui.button(t("Var olan bin klasörünü bağla…", "Link an existing bin folder…")).clicked() { self.link_folder(); }
        });
    }

    fn package_row(&mut self, ui: &mut egui::Ui, l: &Line, selected: bool) {
        let compact = ui.available_width() < 700.0;
        let table = Table::new(ui, &if compact { [34.0, -1.0, 70.0, 70.0, 116.0, 152.0] } else { [34.0, -1.0, 70.0, 70.0, 116.0, 246.0] });
        let r = table.row(ui, l.kind.title, 54.0, selected);
        r.cell(ui, 0, |ui| logo(ui, ui.max_rect().center(), 30.0, l.id()));
        r.cell(ui, 1, |ui| {
            let c = ui.max_rect();
            text(ui, pos2(c.left(), c.center().y - 9.0), l.kind.title, kit::bold_font(14.5), ui.visuals().text_color(), c.width());
            text(ui, pos2(c.left(), c.center().y + 10.0), about(l.id()), FontId::proportional(11.5), tones(ui).dim, c.width());
        });
        let more = if l.have.len() > 1 { format!(" +{}", l.have.len() - 1) } else { String::new() };
        for (i, name, value, extra) in [(2, t("Yüklü sürüm", "Installed"), v(&l.version), more.as_str()), (3, t("Mevcut sürüm", "Available"), v(l.newest.as_deref().unwrap_or("")), "")] {
            r.cell(ui, i, |ui| {
                let (c, soft) = (ui.max_rect(), tones(ui).dim);
                text(ui, pos2(c.left(), c.center().y - 9.0), name, FontId::proportional(11.0), soft, c.width() + 6.0);
                let used = ui.painter().layout_no_wrap(value.clone(), FontId::proportional(14.0), soft).size().x;
                text(ui, pos2(c.left(), c.center().y + 10.0), &value, FontId::proportional(14.0), ui.visuals().text_color(), c.width());
                if !extra.is_empty() { text(ui, pos2(c.left() + used, c.center().y + 10.0), extra, FontId::proportional(11.5), soft, c.width() - used + 2.0); }
            });
        }
        let (name, color, icon, tip) = self.standing(l);
        r.cell(ui, 4, |ui| { let m = mark(ui, icon, name, color); if !tip.is_empty() { m.on_hover_text(tip); } });
        r.cell_right(ui, 5, |ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            // The buttons fade by themselves when they are off.
            ui.visuals_mut().disabled_alpha = 1.0;
            let b = icon_button(ui, ico::MORE, "", false, vec2(32.0, 0.0)).on_hover_text(t("Diğer işlemler", "More actions"));
            menu(&b, 250.0, |ui| self.package_menu(ui, l));
            if !compact { self.trash_button(ui, l, "", vec2(32.0, 0.0)); }
            self.update_button(ui, l);
            if !compact { self.pin_button(ui, l); }
        });
        if r.resp.clicked() { self.store.sel = Some(l.id()); }
    }

    fn available_row(&mut self, ui: &mut egui::Ui, l: &Line, selected: bool) {
        let r = Table::new(ui, &[34.0, -1.0, 124.0]).row(ui, l.kind.title, 46.0, selected);
        r.cell(ui, 0, |ui| badge(ui, l.id()));
        r.title(ui, 1, l.kind.title, about(l.id()));
        r.cell_right(ui, 2, |ui| { ui.spacing_mut().item_spacing.x = 6.0; self.add_buttons(ui, l, 0.0); });
        if r.resp.clicked() { self.store.sel = Some(l.id()); }
    }

    /// "Install" with a choice of versions, laid out from the right; from a zip where there is no download.
    fn add_buttons(&mut self, ui: &mut egui::Ui, l: &Line, width: f32) {
        let free = self.download.is_none();
        if !l.direct() {
            if ui.add_enabled_ui(free, |ui| icon_button(ui, ico::FOLDER, t("Zip'ten…", "From zip…"), false, vec2(width, 0.0))).inner.on_hover_text(t("Bu program için hazır indirme yok; elinizdeki zip'ten kurulur", "There is no download for this program; install it from a zip you have")).clicked() { self.install_zip(l.id()); }
            return;
        }
        let h = if width > 0.0 { 36.0 } else { 0.0 };
        if icon_button(ui, ico::DOWN, "", false, vec2(32.0, h)).on_hover_text(t("Sürüm seç", "Choose a version")).clicked() { self.manage(l.id()); }
        if ui.add_enabled_ui(free, |ui| icon_button(ui, ico::DOWNLOAD, t("Kur", "Install"), width > 0.0, vec2((width - 40.0).max(0.0), h))).inner.clicked() { self.install_kind(l.id()); }
    }

    // ---- Actions --------------------------------------------------------------------------

    fn update_button(&mut self, ui: &mut egui::Ui, l: &Line) {
        let size = vec2(112.0, 0.0);
        let news = l.news().filter(|_| l.fixes.is_empty());
        let on = self.download.is_none() && (!l.fixes.is_empty() || news.is_some());
        let b = ui.add_enabled_ui(on, |ui| if news.is_some() { icon_button(ui, ico::ADD, t("Yanına kur", "Add it"), false, size) } else { icon_button(ui, ico::SYNC, t("Güncelle", "Update"), !l.fixes.is_empty(), size) }).inner;
        let (_, _, _, tip) = self.standing(l);
        let b = b.on_hover_text(&tip).on_disabled_hover_text(if self.download.is_some() { t("Başka bir kurulum sürüyor", "Another install is running").to_string() } else { tip });
        if b.clicked() { self.install_updates(if l.fixes.is_empty() { news.cloned().into_iter().collect() } else { l.fixes.clone() }); }
    }

    /// Pin with a list, because each installed version can be kept on its own.
    fn pin_button(&mut self, ui: &mut egui::Ui, l: &Line) {
        let any = l.have.iter().any(|p| packages::version_in(&p.name).is_some_and(|v| self.updates_store.is_pinned(l.id(), &v)));
        let (r, resp) = ui.allocate_exact_size(vec2(50.0, 30.0), Sense::click());
        resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, any, t("Sürüm sabitle", "Pin version")));
        ui.painter().rect(r, 7.0, ui.style().interact(&resp).weak_bg_fill, Stroke::new(1.0, if resp.hovered() || resp.has_focus() { EMBER.gamma_multiply(0.8) } else { tones(ui).line }), StrokeKind::Inside);
        paint_icon(ui.painter(), pos2(r.left() + 17.0, r.center().y), ico::PIN, 13.0, if any { kit::readable(ui, BLUE) } else { ui.visuals().text_color() });
        paint_icon(ui.painter(), pos2(r.right() - 14.0, r.center().y), ico::DOWN, 8.0, tones(ui).dim);
        let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(t("Sürüm sabitle", "Pin version"));
        menu(&resp, 270.0, |ui| {
            for p in &l.have {
                let Some(v) = packages::version_in(&p.name) else { continue };
                let on = self.updates_store.is_pinned(l.id(), &v);
                if item(ui, if on { ico::UNPIN } else { ico::PIN }, &format!("{v} {}", if on { t("sürümünü serbest bırak", "- unpin") } else { t("sürümünde kal", "- stay on it") })) { self.pin_version(l, &v); }
            }
            dim(ui, t("Sabitlenen sürüm için güncelleme bildirilmez.", "No updates are announced for a pinned version."));
        });
    }

    fn pin_version(&mut self, l: &Line, version: &str) {
        self.toggle_pin(l.id(), version);
        let on = self.updates_store.is_pinned(l.id(), version);
        self.toast(format!("{} {version} {}", l.kind.title, if on { t("sabitlendi", "pinned") } else { t("serbest", "unpinned") }));
    }

    fn trash_button(&mut self, ui: &mut egui::Ui, l: &Line, name: &str, size: egui::Vec2) {
        let b = ui.add_enabled_ui(!l.linked(), |ui| icon_button(ui, ico::TRASH, name, false, size)).inner.on_hover_text(t("Kaldır", "Remove"))
            .on_disabled_hover_text(t("Bağlı klasördeki paketler buradan kaldırılamaz", "Packages in a linked folder cannot be removed here"));
        if b.clicked() { self.remove_package(l); }
    }

    /// Asks first; with several versions the window lets the user pick one.
    fn remove_package(&mut self, l: &Line) {
        match l.have.as_slice() { [p] => self.form.remove = Some(p.clone()), _ => self.manage(l.id()) }
    }

    fn package_menu(&mut self, ui: &mut egui::Ui, l: &Line) {
        if item(ui, ico::LIST, t("Sürümleri yönet…", "Manage versions…")) { self.manage(l.id()); }
        if let Some(p) = &l.active {
            if !l.version.is_empty() && item(ui, if l.pinned { ico::UNPIN } else { ico::PIN }, &format!("{} {}", l.version, if l.pinned { t("sürümünü serbest bırak", "- unpin") } else { t("sürümünde kal", "- stay on it") })) { self.pin_version(l, &l.version); }
            if let Some(u) = &l.series && item(ui, if l.hidden { ico::EYE } else { ico::EYE_OFF }, &format!("{} {}", u.to, if l.hidden { t("bildirimini göster", "- show its notice") } else { t("bildirimini gizle", "- hide its notice") })) { self.toggle_series(u.id()); }
            if opens(l.id()) && item(ui, ico::OPEN, t("Aç", "Open")) { self.open_program(l.id()); }
            if item(ui, ico::FOLDER, t("Klasörü aç", "Open folder")) { win::shell_open(&p.dir); }
        }
        if item(ui, ico::DOC, t("Sürüm notları", "Release notes")) { win::shell_open(facts::notes(l.id(), l.newest.as_deref().unwrap_or(&l.version))); }
        if item(ui, ico::GLOBE, t("Ana sayfası", "Home page")) { win::shell_open(facts::home(l.id())); }
        if item(ui, ico::BOX, t("Elinizdeki zip'ten kur…", "Install from a zip you have…")) { self.install_zip(l.id()); }
        if l.have.is_empty() { return; }
        ui.separator();
        if l.linked() { dim(ui, t("Bağlı klasörde; buradan kaldırılamaz.", "In a linked folder; cannot be removed here.")); }
        else if item(ui, ico::TRASH, if l.have.len() > 1 { t("Bir sürümü kaldır…", "Remove a version…") } else { t("Kaldır…", "Remove…") }) { self.remove_package(l); }
    }

    // ---- Side panel -----------------------------------------------------------------------

    fn package_side(&mut self, ui: &mut egui::Ui, l: &Line) {
        ui.set_max_width(ui.available_width() - 4.0);
        let w = ui.available_width();
        let (r, _) = ui.allocate_exact_size(vec2(w, 46.0), Sense::hover());
        logo(ui, pos2(r.left() + 20.0, r.center().y), 38.0, l.id());
        let sub = if l.linked() { format!("{} • {}", group_name(facts::group(l.id())), t("Bağlı klasör", "Linked folder")) } else { group_name(facts::group(l.id())).to_string() };
        text(ui, pos2(r.left() + 52.0, r.center().y - 10.0), l.kind.title, kit::bold_font(18.0), ui.visuals().text_color(), w - 150.0);
        text(ui, pos2(r.left() + 52.0, r.center().y + 12.0), &sub, FontId::proportional(12.5), tones(ui).dim, w - 52.0);
        let mut top = ui.new_child(egui::UiBuilder::new().max_rect(egui::Rect::from_min_max(r.min, pos2(r.right(), r.top() + 26.0))).layout(egui::Layout::right_to_left(egui::Align::Center)));
        if l.have.is_empty() { mark(&mut top, ico::BOX, t("Yüklü değil", "Not installed"), Color32::from_rgb(150, 145, 142)); } else { mark(&mut top, ico::CHECK, t("Yüklü", "Installed"), GREEN); }
        ui.add(egui::Label::new(RichText::new(story(l.id())).size(13.5)).wrap());
        ui.add_space(2.0);

        ui.spacing_mut().item_spacing.y = 2.0;
        if let Some(p) = &l.active {
            kit::fact_text(ui, ico::BOX, t("Yüklü sürüm", "Installed"), &v(&l.version));
            kit::fact_text(ui, ico::TAG, t("Mevcut sürüm", "Available"), &v(l.newest.as_deref().unwrap_or("")));
            kit::fact_text(ui, ico::DISK, t("Boyut", "Size"), &self.store.disk.get(&p.dir).map_or("…".into(), |d| kit::size_text(d.bytes)));
        }
        if let Some(s) = facts::license(l.id(), &l.version) { kit::fact_text(ui, ico::SHIELD, t("Lisans", "Licence"), s); }
        let home = facts::home(l.id());
        kit::fact(ui, ico::LINK, t("Kaynak", "Home page"), |ui| {
            let s = home.trim_start_matches("https://").trim_start_matches("www.");
            let c = ui.visuals().hyperlink_color;
            if ui.add(egui::Label::new(RichText::new(s).color(c)).truncate().sense(Sense::click())).on_hover_text(home).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() { win::shell_open(home); }
        });
        if let Some(p) = &l.active {
            ui.add_space(4.0);
            ui.label(RichText::new(t("Kurulum yolu", "Folder")).size(13.0).color(tones(ui).dim));
            kit::copy_field(ui, ico::FOLDER, &p.dir.display().to_string());
        }
        ui.add_space(8.0);
        ui.spacing_mut().item_spacing.y = 8.0;
        if l.have.is_empty() { ui.allocate_ui_with_layout(vec2(w, 36.0), egui::Layout::right_to_left(egui::Align::Center), |ui| self.add_buttons(ui, l, w)); } else { self.side_actions(ui, l, w); }
        self.side_notes(ui, l);
        self.side_versions(ui, l);
    }

    fn side_actions(&mut self, ui: &mut egui::Ui, l: &Line, w: f32) {
        let news = l.news().filter(|_| l.fixes.is_empty());
        let (name, list) = match (l.fixes.as_slice(), news) {
            ([], None) => (t("Güncelle", "Update").to_string(), vec![]),
            ([], Some(u)) => (t("v{} sürümünü yanına kur", "Install v{} alongside").replace("{}", &u.to), vec![u.clone()]),
            ([u], _) => (t("v{} sürümüne güncelle", "Update to v{}").replace("{}", &u.to), vec![u.clone()]),
            (all, _) => (format!("{} {}", all.len(), t("sürümü güncelle", "versions to update")), all.to_vec()),
        };
        let tip = self.standing(l).3;
        ui.visuals_mut().disabled_alpha = 1.0;
        if opens(l.id()) && icon_button(ui, ico::OPEN, &format!("{} · {}", l.kind.title, t("Aç", "Open")), list.is_empty(), vec2(w, 36.0)).clicked() { self.open_program(l.id()); }
        ui.horizontal(|ui| {
            let b = ui.add_enabled_ui(!list.is_empty() && self.download.is_none(), |ui| icon_button(ui, if news.is_some() { ico::ADD } else { ico::SYNC }, &name, !list.is_empty(), vec2(w - 44.0, 36.0))).inner;
            let b = b.on_hover_text(list.iter().map(|u| format!("{} → {}", u.from, u.to)).collect::<Vec<_>>().join("\n")).on_disabled_hover_text(if self.download.is_some() { t("Başka bir kurulum sürüyor", "Another install is running").into() } else { tip });
            if b.clicked() { self.install_updates(list); }
            let m = icon_button(ui, ico::DOWN, "", false, vec2(36.0, 36.0)).on_hover_text(t("Sürüm seç", "Choose a version"));
            menu(&m, 260.0, |ui| {
                ui.add_enabled_ui(self.download.is_none(), |ui| for u in l.fixes.iter().chain(&l.series) {
                    let s = if u.new_series { t("v{} sürümünü yanına kur", "Install v{} alongside") } else { t("v{} sürümüne güncelle", "Update to v{}") };
                    if item(ui, if u.new_series { ico::ADD } else { ico::SYNC }, &s.replace("{}", &u.to)) { self.install_updates(vec![u.clone()]); }
                });
                if l.direct() && item(ui, ico::LIST, t("Başka sürüm ekle…", "Add another version…")) { self.manage(l.id()); }
                if item(ui, ico::BOX, t("Elinizdeki zip'ten kur…", "Install from a zip you have…")) { self.install_zip(l.id()); }
            });
        });
        if news.is_some() && matches!(l.id(), "mysql" | "mariadb" | "postgresql" | "mongodb") {
            dim(ui, t("Yeni sürüm boş bir veritabanıyla başlar; verileriniz eskisinde kalır.", "The new version starts with an empty database; your data stays with the old one."));
        }
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let trash = t("Kaldır", "Remove");
            let bin = if sunucuk::i18n::is_turkish() { 88.0 } else { 100.0 };
            if ui.add_enabled_ui(!l.version.is_empty(), |ui| icon_button(ui, if l.pinned { ico::UNPIN } else { ico::PIN }, if l.pinned { t("Serbest bırak", "Unpin") } else { t("Sürüm sabitle", "Pin version") }, false, vec2(w - 48.0 - bin, 34.0))).inner
                .on_hover_text(t("Sabitlenen sürüm için güncelleme bildirilmez.", "No updates are announced for a pinned version.")).clicked() { self.pin_version(l, &l.version); }
            self.trash_button(ui, l, trash, vec2(bin, 34.0));
            let b = icon_button(ui, ico::MORE, "", false, vec2(36.0, 34.0)).on_hover_text(t("Diğer işlemler", "More actions"));
            menu(&b, 250.0, |ui| self.package_menu(ui, l));
        });
    }

    fn side_notes(&mut self, ui: &mut egui::Ui, l: &Line) {
        ui.add_space(2.0);
        kit::hairline(ui);
        let target = l.fixes.first().or(l.news()).map(|u| u.to.clone());
        row(ui, |ui| { ui.label(bold(t("Sürüm notları", "Release notes")).size(15.0)); }, |ui| if target.is_some() { kit::chip(ui, t("Yeni", "New"), EMBER); });
        let mut seen = vec![];
        for (version, what) in [(target.unwrap_or_default(), t("yenilikler", "what is new")), (l.version.clone(), t("yüklü sürüm", "installed version"))] {
            let url = facts::notes(l.id(), &version);
            if version.is_empty() || seen.contains(&url) { continue; }
            if kit::link(ui, Mark::Icon(ico::DOC, EMBER), &format!("v{version} · {what}"), true).on_hover_text(&url).clicked() { win::shell_open(&url); }
            seen.push(url);
        }
        if seen.is_empty() {
            let url = facts::notes(l.id(), "");
            if kit::link(ui, Mark::Icon(ico::DOC, EMBER), t("Projenin sayfasında oku", "Read on the project's page"), true).on_hover_text(&url).clicked() { win::shell_open(url); }
        }
    }

    fn side_versions(&mut self, ui: &mut egui::Ui, l: &Line) {
        if l.have.len() < 2 { return; }
        kit::hairline(ui);
        row(ui, |ui| { ui.label(bold(format!("{} ({})", t("Kurulu sürümler", "Installed versions"), l.have.len())).size(15.0)); }, |ui| if ui.button(t("Yönet", "Manage")).clicked() { self.manage(l.id()); });
        ui.spacing_mut().item_spacing.y = 4.0;
        for p in &l.have {
            let ver = p.version();
            let mut notes = vec![];
            if l.active.as_ref() == Some(p) { notes.push(t("varsayılan", "default").to_string()); }
            if self.updates_store.is_pinned(l.id(), &ver) { notes.push(t("sabit", "pinned").into()); }
            if p.external && !l.linked() { notes.push(t("bağlı", "linked").into()); }
            row(ui, |ui| { ui.add(egui::Label::new(&ver).truncate()).on_hover_text(&p.name); }, |ui| { dim(ui, notes.join(" · ")); });
        }
    }

    /// Starts a program with its own window, or shows a tool that is a web page.
    fn open_program(&mut self, kind: &'static str) {
        if WEB.contains(&kind) { let on = if self.app.active("mysql").or(self.app.active("mariadb")).is_some() { "mysql" } else { "postgresql" }; return self.open_tool(on, kind, ""); }
        let Some(p) = self.app.active(kind) else { return };
        let r = std::process::Command::new(&p.exe).current_dir(&p.dir).spawn().map(|_| ()).map_err(Into::into);
        self.check(r);
    }

    pub fn manage(&mut self, kind: &'static str) {
        self.form.manage = Some(kind);
        if catalog::DOWNLOADABLE.contains(&kind) && !matches!(self.catalog.get(kind), Some(None) | Some(Some(Ok(_)))) { self.fetch_catalog(kind); }
    }

    /// Everything that can be updated, before it is downloaded.
    fn updates_window(&mut self, ctx: &egui::Context) {
        if !self.store.updates_open { return; }
        let fixes: Vec<Update> = self.updates.iter().filter(|u| !u.new_series).cloned().collect();
        let mut close = self.updates.is_empty();
        let m = egui::Modal::new(egui::Id::unique("updates")).frame(egui::Frame::popup(&ctx.global_style()).inner_margin(18).corner_radius(12)).show(ctx, |ui| {
            ui.set_width(520.0);
            row(ui, |ui| { ui.label(bold(t("Güncellemeler", "Updates")).size(18.0)); }, |ui| close |= icon_button(ui, ico::CLOSE, "", false, vec2(0.0, 0.0)).on_hover_text(t("Kapat", "Close")).clicked());
            ui.add_space(GAP / 2.0);
            ScrollArea::vertical().max_height(320.0).auto_shrink([false, true]).show(ui, |ui| self.update_rows(ui, None));
            if fixes.is_empty() { return; }
            ui.add_space(4.0);
            dim(ui, t("Ayarlarınız ve siteleriniz yeni sürüme taşınır, çalışan servisler yeniden başlar. Eski sürüm silinmez.", "Your settings and sites move to the new version and running services restart. The old version is not deleted."));
            if ui.add_enabled(self.download.is_none(), primary(&format!("{} ({})", t("Tümünü güncelle", "Update all"), fixes.len()))).clicked() { self.install_updates(fixes); close = true; }
        });
        if close || m.should_close() { self.store.updates_open = false; }
    }

    /// Newest sensible version of a program that is not installed yet.
    fn install_kind(&mut self, kind: &'static str) {
        if self.download.is_some() { return; }
        let prog = Arc::new(Progress::default());
        self.download = Some((packages::kind(kind).map_or(kind, |k| k.title).into(), prog.clone()));
        self.job(None, Some(t("Kurulum tamam", "Installed")), move |mut a, log| {
            let list = catalog::fetch(kind)?;
            let r = catalog::starter(kind, &list);
            log(format!("↓ {}", r.url));
            download::install(&a.paths, r, &prog)?;
            log(format!("✓ {}", r.name));
            a.installed(kind, log)
        });
    }

    fn install_zip(&mut self, kind: &'static str) {
        let Some(z) = rfd::FileDialog::new().add_filter("zip", &["zip"]).pick_file() else { return };
        self.app.pin(kind);
        self.save();
        self.job(None, Some(t("Kurulum tamam", "Installed")), move |mut a, log| { download::import_zip(&a.paths, kind, &z)?; a.installed(kind, log) });
    }

    /// Versions of one program: what is installed, what can be added.
    pub fn manage_window(&mut self, ctx: &egui::Context) {
        self.updates_window(ctx);
        let Some(k) = self.form.manage.and_then(packages::kind) else { return };
        let mine: Vec<Package> = self.app.packages.iter().filter(|p| p.kind == k.id).cloned().collect();
        let active = self.app.active(k.id).map(|p| p.name.clone());
        let mut close = false;
        let m = egui::Modal::new(egui::Id::unique("manage")).frame(egui::Frame::popup(&ctx.global_style()).inner_margin(18).corner_radius(12)).show(ctx, |ui| {
            ui.set_width(540.0);
            row(ui, |ui| { badge(ui, k.id); ui.label(bold(k.title).size(18.0)); dim(ui, group_name(facts::group(k.id))); }, |ui| close |= icon_button(ui, ico::CLOSE, "", false, vec2(0.0, 0.0)).on_hover_text(t("Kapat", "Close")).clicked());
            ui.add_space(4.0);
            self.update_rows(ui, Some(k.id));
            if !mine.is_empty() {
                ui.label(RichText::new(t("Kurulu", "Installed")).size(12.5).color(tones(ui).dim));
                for p in &mine {
                    let on = active.as_ref() == Some(&p.name);
                    let sites = if k.id == "php" { self.app.sites.iter().filter(|s| webconf::site_php(&self.app, Some(s)) == Some(p)).count() } else { 0 };
                    let mut pick = false;
                    row(ui, |ui| {
                        let v = packages::version_in(&p.name).unwrap_or(p.name.clone());
                        if mine.len() > 1 { pick = ui.radio(on, &v).on_hover_text(&p.name).clicked() && !on; } else { ui.label(&v).on_hover_text(&p.name); }
                        let mut notes = vec![];
                        if on && mine.len() > 1 { notes.push(t("varsayılan", "default").to_string()); }
                        if sites > 0 { notes.push(format!("{sites} site")); }
                        if p.external { notes.push(t("bağlı klasör", "linked folder").into()); }
                        dim(ui, notes.join(" · "));
                    }, |ui| {
                        if !p.external && icon_button(ui, ico::TRASH, "", false, vec2(0.0, 0.0)).on_hover_text(t("Kaldır", "Remove")).clicked() { self.form.remove = Some(p.clone()); }
                        if icon_button(ui, ico::FOLDER, "", false, vec2(0.0, 0.0)).on_hover_text(t("Klasörü aç", "Open folder")).clicked() { win::shell_open(&p.dir); }
                    });
                    if pick && self.busy.is_none() {
                        let mut c = self.app.config.clone();
                        c.versions.insert(k.id.into(), p.name.clone());
                        self.apply_config(c);
                    }
                }
                ui.separator();
            }
            match self.catalog.get(k.id).cloned() {
                None => {}
                Some(None) => { ui.horizontal(|ui| { ui.spinner(); dim(ui, t("Sürümler alınıyor…", "Fetching versions…")); }); }
                Some(Some(Err(e))) => { ui.colored_label(RED, e); if ui.button(t("Yeniden dene", "Try again")).clicked() { self.fetch_catalog(k.id); } }
                Some(Some(Ok(list))) => {
                    let more: Vec<_> = list.into_iter().filter(|r| !mine.iter().any(|p| p.name == r.name || p.version() == r.version)).collect();
                    ui.label(RichText::new(if more.is_empty() { t("Eklenecek başka sürüm yok", "No other versions to add") } else { t("Eklenebilir sürümler", "Versions to add") }).size(12.5).color(tones(ui).dim));
                    ScrollArea::vertical().max_height(230.0).auto_shrink([false, true]).show(ui, |ui| for r in &more {
                        row(ui, |ui| { ui.label(&r.version).on_hover_text(format!("{}\n{}", r.url, if r.sha256.is_some() { t("SHA-256 doğrulanır", "SHA-256 verified") } else { t("Yalnızca HTTPS (yayıncı özet vermiyor)", "HTTPS only (no published checksum)") })); }, |ui| {
                            ui.add_space(8.0);
                            if ui.add_enabled(self.download.is_none(), egui::Button::new(t("Kur", "Install"))).clicked() { self.install(vec![r.clone()]); }
                        });
                    });
                }
            }
            ui.add_space(4.0);
            if ui.add(egui::Label::new(RichText::new(t("Elinizdeki zip'ten kur…", "Install from a zip you have…")).size(12.5).color(tones(ui).dim).underline()).sense(Sense::click())).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() { self.install_zip(k.id); }
        });
        if close || m.should_close() { self.form.manage = None; }
    }

    /// Laravel sites that cannot run on the PHP they use, with one button that solves it.
    pub fn php_notices(&mut self, ui: &mut egui::Ui) {
        // Many of them would push the page out of sight, so they share one line.
        let fixes: Vec<(String, String)> = self.status.php.iter().filter_map(|(s, _, p)| Some((s.clone(), p.clone()?))).collect();
        let together = fixes.len() > 2;
        if together {
            let names: Vec<&str> = fixes.iter().map(|f| f.0.as_str()).collect();
            let text = format!("{} {}: {}", names.len(), t("proje, kullandığı PHP sürümüyle çalışmaz", "projects cannot run on the PHP version they use"), names.join(", "));
            let why: Vec<&str> = self.status.php.iter().map(|x| x.1.as_str()).collect();
            let mut yes = false;
            banner(ui, RED, |ui| row(ui, |ui| { ui.add(egui::Label::new(&text).truncate()).on_hover_text(why.join("\n")); }, |ui| {
                yes = ui.add_enabled(self.busy.is_none(), primary(t("Hepsine uygun PHP ver", "Give each a suitable PHP"))).clicked();
            }));
            if yes {
                for (site, php) in fixes { self.app.config.sites.entry(site).or_default().php = Some(php); }
                self.status.php.retain(|x| x.2.is_none());
                self.save();
                if self.status.pids.contains_key(&self.app.config.web_server) { self.reload(); }
            }
        }
        for (site, text, fix) in self.status.php.clone() {
            if together && fix.is_some() { continue; }
            let mut yes = false;
            banner(ui, RED, |ui| row(ui, |ui| { ui.add(egui::Label::new(&text).truncate()); }, |ui| {
                match &fix {
                    Some(p) => yes = ui.add_enabled(self.busy.is_none(), primary(&format!("PHP {} {}", packages::version_in(p).unwrap_or_default(), t("kullan", "- use it")))).clicked(),
                    None => if ui.button(t("PHP ekle", "Add PHP")).clicked() { self.open_page(super::Page::Packages); self.manage("php"); },
                }
            }));
            if yes && let Some(p) = fix { self.status.php.retain(|x| x.0 != site); self.run(&format!("sitephp:{site}|{p}")); }
        }
    }
}
