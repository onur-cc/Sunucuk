//! Tray icon: left click does what the settings say, right click opens the menu, double click the window. Its dot shows the state.
use super::{Msg, Ui, commands::list_title, kit::Mark, popup::Kind, theme::{self, ico}};
use eframe::egui;
use std::sync::mpsc::Sender;
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent, menu::{self, CheckMenuItem, IconMenuItem, IsMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu}};
use sunucuk::{config::Menus, i18n::t, laravel, shell::{self, Jump}};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Health { Off, Busy, On, Problem }

impl Health {
    pub fn color(self) -> Option<[u8; 3]> {
        match self { Health::Off => None, Health::Busy => Some([240, 180, 50]), Health::On => Some([64, 200, 92]), Health::Problem => Some([236, 72, 64]) }
    }
}

/// The mascot, grey while everything is off, with a coloured dot otherwise. Returns its side and pixels.
pub fn picture(h: Health, size: u32) -> (u32, Vec<u8>) {
    let (n, _, px) = crate::brand::tray(size);
    let (mut px, k) = (px.to_vec(), n as f32 / 32.0);
    for (i, p) in px.chunks_mut(4).enumerate() {
        let Some(c) = h.color() else {
            let g = (p[0] as u32 * 3 + p[1] as u32 * 6 + p[2] as u32) / 10;
            for v in &mut p[..3] { *v = g as u8; }
            continue;
        };
        let d = ((i as u32 % n) as f32 + 0.5 - 24.0 * k).hypot((i as u32 / n) as f32 + 0.5 - 24.0 * k);
        let (fill, ring) = ((6.5 * k + 0.5 - d).clamp(0.0, 1.0), (8.5 * k + 0.5 - d).clamp(0.0, 1.0));
        for (v, c) in p[..3].iter_mut().zip(c) { *v = ((*v as f32 * (1.0 - ring) + 14.0 * ring) * (1.0 - fill) + c as f32 * fill) as u8; }
        p[3] = p[3].max((ring * 255.0) as u8);
    }
    (n, px)
}

fn icon(h: Health) -> Option<Icon> { let (n, px) = picture(h, sunucuk::win::tray_icon_size()); Icon::from_rgba(px, n, n).ok() }

/// `None` if Windows refuses the icon; the window then behaves like a normal one.
pub fn create(tx: Sender<Msg>, ctx: egui::Context) -> Option<TrayIcon> {
    let send = move |m| { let _ = tx.send(m); ctx.request_repaint_of(egui::ViewportId::ROOT); };
    let click = send.clone();
    MenuEvent::set_event_handler(Some(std::sync::Arc::new(move |e: MenuEvent| send(Msg::Run(e.id.0)))));
    TrayIconEvent::set_event_handler(Some(move |e| match e {
        TrayIconEvent::DoubleClick { button: MouseButton::Left, .. } => click(Msg::TrayDouble),
        TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, rect, .. } => click(Msg::TrayLeft(rect.position.x as i32 + rect.size.width as i32 / 2, rect.position.y as i32)),
        TrayIconEvent::Click { button: MouseButton::Right, button_state: MouseButtonState::Up, .. } => click(Msg::TrayRight),
        _ => {}
    }));
    TrayIconBuilder::new().with_menu_on_left_click(false).with_menu_on_right_click(false).with_tooltip(super::TITLE)
        .with_icon(icon(Health::Off)?).build().ok()
}

/// "&" would underline the next letter.
fn plain(s: &str) -> String { s.replace('&', "&&") }

/// Menu icons are 16 pixels; Windows' own menus take no other size from the library.
const ICON: i32 = 16;

/// How much of each pixel a line icon covers.
fn glyph(g: &str) -> Option<Vec<u8>> {
    if g == ico::DB {
        // The same cylinder as `paint_icon`: a full ellipse, two half ones and the sides.
        return Some((0..ICON * ICON).map(|i| {
            let (x, y) = ((i % ICON) as f32 + 0.5 - 8.0, (i / ICON) as f32 + 0.5 - 8.0);
            let arc = |cy: f32, whole: bool| {
                let (dy, (a, b)) = (y - cy, (5.5f32, 2.2f32));
                let d = (x / a).hypot(dy / b).max(0.01);
                // Distance to the line: how far the ellipse is missed, by how fast that changes here.
                if !whole && dy < 0.0 { f32::MAX } else { (d - 1.0).abs() * d / (x / (a * a)).hypot(dy / (b * b)).max(0.05) }
            };
            let side = if y.abs() < 4.6 { (x.abs() - 5.5).abs() } else { f32::MAX };
            ((1.3 - arc(-4.6, true).min(arc(0.2, false)).min(arc(4.6, false)).min(side)).clamp(0.0, 1.0) * 255.0) as u8
        }).collect());
    }
    use windows_sys::Win32::Graphics::Gdi::*;
    let (text, face) = (sunucuk::win::wide(g), ["Segoe Fluent Icons", "Segoe MDL2 Assets"]);
    unsafe {
        let dc = CreateCompatibleDC(std::ptr::null_mut());
        let mut info: BITMAPINFO = std::mem::zeroed();
        info.bmiHeader = BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: ICON, biHeight: -ICON, biPlanes: 1, biBitCount: 32, ..std::mem::zeroed() };
        let mut bits = std::ptr::null_mut();
        let bmp = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, std::ptr::null_mut(), 0);
        if bmp.is_null() { DeleteDC(dc); return None; }
        let before = SelectObject(dc, bmp);
        // White on black, so any channel is the coverage.
        SetTextColor(dc, 0xFFFFFF);
        SetBkMode(dc, TRANSPARENT as i32);
        let mut out = None;
        for f in face {
            let font = CreateFontW(-ICON, 0, 0, 0, 400, 0, 0, 0, DEFAULT_CHARSET as u32, 0, 0, ANTIALIASED_QUALITY as u32, 0, sunucuk::win::wide(f).as_ptr());
            let old = SelectObject(dc, font);
            // Windows puts another font in the place of a missing one.
            let mut name = [0u16; 64];
            let n = GetTextFaceW(dc, 64, name.as_mut_ptr()).max(1) as usize - 1;
            let found = String::from_utf16_lossy(&name[..n]) == f;
            if found { TextOutW(dc, 0, 0, text.as_ptr(), 1); GdiFlush(); }
            SelectObject(dc, old);
            DeleteObject(font);
            if found { out = Some(std::slice::from_raw_parts(bits as *const u8, (ICON * ICON * 4) as usize).chunks(4).map(|p| p[0]).collect()); break; }
        }
        SelectObject(dc, before);
        DeleteObject(bmp);
        DeleteDC(dc);
        out
    }
}

/// Straight RGBA of a menu icon. Lines are ember because the menu may be light or dark, whatever Windows uses.
fn menu_picture(mark: &Mark) -> Option<Vec<u8>> {
    match mark {
        Mark::Icon(g, _) => {
            let [r, g2, b, _] = theme::EMBER.lerp_to_gamma(egui::Color32::BLACK, 0.08).to_array();
            Some(glyph(g)?.into_iter().flat_map(|a| [r, g2, b, a]).collect())
        }
        Mark::Logo(k) => {
            let (_, px) = theme::LOGOS.iter().find(|l| l.0 == *k)?;
            let (n, step) = (ICON as usize, 96 / ICON as usize);
            Some((0..n * n).flat_map(|i| {
                let mut sum = [0u32; 4];
                for y in 0..step { for x in 0..step { let at = ((i / n * step + y) * 96 + i % n * step + x) * 4; for (s, v) in sum.iter_mut().zip(&px[at..at + 4]) { *s += *v as u32; } } }
                let a = sum[3].max(1);
                [(sum[0] * 255 / a) as u8, (sum[1] * 255 / a) as u8, (sum[2] * 255 / a) as u8, (sum[3] / (step * step) as u32) as u8]
            }).collect())
        }
    }
}

fn menu_icon(mark: &Mark) -> Option<menu::Icon> { menu::Icon::from_rgba(menu_picture(mark)?, ICON as u32, ICON as u32).ok() }

impl Ui {
    pub fn health(&self) -> Health {
        if self.busy.is_some() { Health::Busy }
        else if self.trouble || !self.crashed.is_empty() { Health::Problem }
        else if self.status.pids.is_empty() { Health::Off }
        else { Health::On }
    }

    pub fn health_text(&self) -> String {
        let up = self.status.pids.len();
        match self.health() {
            Health::Busy => self.busy.clone().unwrap_or_default(),
            Health::Problem => match self.crashed.first() { Some(i) => format!("{} {}", self.service_name(i), t("kendiliğinden durdu", "stopped on its own")), None => t("Bir sorun var", "Something needs attention").into() },
            Health::Off => t("Kapalı", "Off").into(),
            Health::On => format!("{up} {}", t("servis çalışıyor", if up == 1 { "service running" } else { "services running" })),
        }
    }

    /// Follows the state with the tray icon, its tooltip and the taskbar badge.
    pub fn refresh_shell(&mut self) {
        let now = (self.health(), self.health_text());
        if self.shell_state.as_ref() != Some(&now) {
            if let Some(tray) = &self.tray {
                let _ = tray.set_icon(icon(now.0));
                let _ = tray.set_tooltip(Some(format!("{} · {}", super::TITLE, now.1)));
            }
            self.shell_state = Some(now);
            self.badge_tries = 1;
        }
        self.refresh_jump_list();
    }

    /// Windows creates the taskbar button a moment after the window appears, so this repeats a few times after showing it.
    pub fn refresh_badge(&mut self) {
        if self.badge_tries == 0 || self.hidden { return; }
        self.badge_tries -= 1;
        shell::taskbar_badge(super::TITLE, self.health().color(), &self.health_text());
    }

    fn refresh_jump_list(&mut self) {
        if self.jump_job.as_ref().is_some_and(|j| !j.is_finished()) { return; }
        let list: Vec<&str> = Menus::shown(&self.app.config.menus.taskbar).collect();
        let mut tasks: Vec<Jump> = vec![];
        for &id in &list {
            if id == "-" { if !matches!(tasks.last(), None | Some(Jump::Separator)) { tasks.push(Jump::Separator); } continue; }
            // Fixed wording: a "Start: Redis" written now would be wrong once it runs.
            if let Some(e) = self.entry(id) { tasks.push(Jump::Task(match id.strip_prefix("svc:") { Some(s) => format!("{}: {}", t("Aç/kapat", "Toggle"), self.service_name(s)), None => e.title }, e.id)); }
        }
        if tasks.last() == Some(&Jump::Separator) { tasks.pop(); }
        let sites = if list.contains(&"@projects") { self.app.sites.iter().filter(|s| s.enabled).map(|s| (s.host.clone(), format!("site:{}", s.name))).collect() } else { vec![] };
        let now = (sites, tasks);
        if self.jump.as_ref() == Some(&now) { return; }
        self.jump_job = Some(shell::jump_list(t("Projeler", "Projects").into(), now.0.clone(), now.1.clone()));
        self.jump = Some(now);
    }

    /// Built fresh for every click, so its check marks are always right.
    pub fn tray_menu(&mut self) {
        let menu = self.build_menu();
        let Some(tray) = &self.tray else { return };
        tray.set_menu(Some(Box::new(menu)));
        tray.show_menu();
    }

    fn build_menu(&self) -> Menu {
        let (menu, m) = (Menu::new(), &self.app.config.menus);
        if m.summary {
            let (services, projects) = self.summary();
            let _ = menu.append(&MenuItem::new(services, false, None));
            let sub = Submenu::new(projects, true);
            for s in self.app.sites.iter().filter(|s| s.enabled) { let _ = sub.append(&MenuItem::with_id(format!("site:{}", s.name), plain(&s.host), true, None)); }
            if sub.items().is_empty() { sub.set_enabled(false); }
            let _ = menu.append(&sub);
            let _ = menu.append(&PredefinedMenuItem::separator());
        }
        // Hiding entries can leave two lines next to each other.
        let mut last = "-";
        for id in Menus::shown(&m.tray) { if (id, last) != ("-", "-") { let _ = menu.append(self.menu_item(id).as_ref()); } last = id; }
        menu
    }

    /// The two lines at the top of the right-click menu.
    pub fn summary(&self) -> (String, String) {
        let (all, projects) = (self.service_ids(), self.app.sites.iter().filter(|s| s.enabled).count());
        let up = all.iter().filter(|i| self.status.pids.contains_key(*i)).count();
        (format!("{up} / {} {}", all.len(), t("servis açık", if all.len() == 1 { "service running" } else { "services running" })), format!("{projects} {}", t("aktif proje", if projects == 1 { "active project" } else { "active projects" })))
    }

    /// Whether the icon next to the clock is there, so that a hidden window can be reached again.
    pub fn in_tray(&self) -> bool { self.tray.is_some() && self.app.config.menus.icon }

    /// Windows notification from our tray icon; a click on it runs the command `target`.
    pub fn tell(&mut self, title: &str, text: &str, target: &str) -> bool {
        let Some(tray) = self.tray.as_ref().filter(|_| self.app.config.menus.icon) else { return false };
        self.set.note = target.into();
        shell::notify(tray.window_handle(), title, text)
    }

    fn menu_item(&self, id: &str) -> Box<dyn IsMenuItem> {
        let idle = self.busy.is_none();
        if id == "-" { return Box::new(PredefinedMenuItem::separator()); }
        if let Some((_, title)) = list_title(id) {
            let sub = Submenu::new(title, true);
            sub.set_icon(menu_icon(&self.mark(id)));
            match id {
                "@services" => for s in self.service_ids() { let _ = sub.append(self.menu_item(&format!("svc:{s}")).as_ref()); },
                "@php" => {
                    let active = self.app.active("php").map(|p| p.name.clone());
                    for p in self.app.packages.iter().filter(|p| p.kind == "php") {
                        let _ = sub.append(&CheckMenuItem::with_id(format!("php:{}", p.name), p.version(), idle, active.as_ref() == Some(&p.name), None));
                    }
                }
                _ => for s in &self.app.sites {
                    let one = Submenu::new(plain(&s.host), true);
                    let add = |k: &str, text: &str| { let _ = one.append(&MenuItem::with_id(format!("{k}:{}", s.name), plain(text), true, None)); };
                    add("site", t("Siteyi aç", "Open site"));
                    add("folder", t("Klasörü aç", "Open folder"));
                    add("term", "Terminal");
                    if let Some(e) = self.editors.first() { add("edit", e.0); }
                    if laravel::is_laravel(s) { add("lara", t("Laravel araçları", "Laravel tools")); }
                    let _ = sub.append(&one);
                },
            }
            if sub.items().is_empty() { sub.set_enabled(false); }
            return Box::new(sub);
        }
        if let Some(s) = id.strip_prefix("svc:") && self.entry(id).is_some() {
            return Box::new(CheckMenuItem::with_id(id, plain(&self.service_name(s)), idle, self.status.pids.contains_key(s), None));
        }
        match self.entry(id) {
            Some(e) => {
                let text = if id == "palette" && !e.hint.is_empty() { format!("{}\t{}", e.title, e.hint) } else { e.title };
                Box::new(IconMenuItem::with_id(id, plain(&text), idle || !matches!(id, "start" | "stop" | "reload"), menu_icon(&self.mark(id)), None))
            }
            // A project or package that is gone keeps its place, greyed out, until the user removes it in Settings.
            None => Box::new(MenuItem::new(plain(id.split_once(':').map_or(id, |x| x.1)), false, None)),
        }
    }

    pub fn tray_left(&mut self, x: i32, y: i32) {
        match self.app.config.menus.left_click() {
            "panel" => self.open_popup(Kind::Panel, Some((x, y))),
            "menu" => { self.popup = None; self.tray_menu(); }
            _ => self.show(),
        }
    }

    /// Debug builds only: the menu as text, because a real one would open on the user's screen.
    #[cfg(debug_assertions)]
    pub fn menu_text(&self) -> String {
        self.build_menu().items().iter().map(|i| match i {
            menu::MenuItemKind::MenuItem(m) => format!("{} (plain)", m.text()), menu::MenuItemKind::Submenu(m) => format!("{} > {}", m.text(), m.items().len()),
            menu::MenuItemKind::Check(m) => format!("{} [{}]", m.text(), m.is_checked()), menu::MenuItemKind::Icon(m) => m.text(), _ => "---".into(),
        }).collect::<Vec<_>>().join(" | ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_icons_have_ink() {
        for m in [Mark::Icon(ico::PLAY, egui::Color32::WHITE), Mark::Icon(ico::DB, egui::Color32::WHITE), Mark::Logo("laravel"), Mark::Logo("vscode")] {
            let px = menu_picture(&m).unwrap();
            let ink = px.chunks(4).filter(|p| p[3] > 100).count();
            assert_eq!(px.len(), 1024);
            assert!((12..200).contains(&ink), "{ink}");
        }
    }
}
