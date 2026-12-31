//! Debug builds only: with SUNUCUK_SHOTS=<folder> the app starts its services, saves a picture of every page and quits.
use super::{Page, Ui};
use eframe::egui;
use std::{sync::{Arc, Mutex}, time::{Duration, Instant}};

pub struct Shots { dir: std::path::PathBuf, step: usize, since: Instant, asked: bool, got: Arc<Mutex<Option<Arc<egui::ColorImage>>>> }

impl Shots {
    pub fn from_env() -> Option<Self> {
        Some(Self { dir: std::env::var_os("SUNUCUK_SHOTS")?.into(), step: 0, since: Instant::now(), asked: false, got: Default::default() })
    }
}

const PAGES: [(Page, &str); 12] = [(Page::Dash, "stopped"), (Page::Dash, "dash"), (Page::Home, "home"), (Page::Sites, "sites"), (Page::Laravel, "laravel"), (Page::Watch, "watch"), (Page::Packages, "packages"), (Page::Php, "php"),
    (Page::Database, "database"), (Page::Logs, "logs"), (Page::Backup, "backup"), (Page::Settings, "settings")];

impl Ui {
    pub fn shots(&mut self, ctx: &egui::Context) {
        let Some(mut s) = self.shots.take() else { return };
        ctx.request_repaint_after(Duration::from_millis(100));
        let ready = s.got.lock().unwrap().take();
        if let Some(img) = ready {
            save_bmp(s.dir.join(format!("{}-{}.bmp", s.step, PAGES[s.step].1)), &img);
            if s.step == 0 { self.start_all(); }
            s.step += 1;
            (s.since, s.asked) = (Instant::now(), false);
            if s.step == PAGES.len() { self.quit(); return; }
            self.open_page(PAGES[s.step].0);
        } else if !s.asked && self.busy.is_none() && s.since.elapsed() > Duration::from_millis(2500) {
            s.asked = true;
            let got = s.got.clone();
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::ScreenshotCallback::new(move |i| *got.lock().unwrap() = Some(i))));
        }
        self.shots = Some(s);
    }
}

/// Debug builds only: SUNUCUK_CLICKS="click 100 200;text blog;key Enter;info;shot name;wait 3000" drives the real UI from inside.
pub struct Clicks { steps: std::collections::VecDeque<String>, next: Instant, got: Arc<Mutex<Option<(String, Arc<egui::ColorImage>)>>> }

impl Clicks {
    pub fn from_env() -> Option<Self> {
        let s = std::env::var("SUNUCUK_CLICKS").ok()?;
        let steps = s.split(';').flat_map(|s| match s.trim().strip_prefix("click ") { Some(p) => vec![format!("move {p}"), format!("down {p}"), format!("up {p}")], None => vec![s.trim().to_string()] }).collect();
        Some(Self { steps, next: Instant::now() + Duration::from_secs(3), got: Default::default() })
    }
}

pub fn save_bmp(path: std::path::PathBuf, img: &egui::ColorImage) {
    let (w, h) = (img.resolution()[0] as u32, img.resolution()[1] as u32);
    let mut b = b"BM".to_vec();
    for v in [54 + w * h * 4, 0, 54, 40, w, h.wrapping_neg(), 1 | 32 << 16, 0, w * h * 4, 2835, 2835, 0, 0] { b.extend(v.to_le_bytes()); }
    for p in img.pixels() { b.extend([p.b(), p.g(), p.r(), 255]); }
    let _ = std::fs::write(path, b);
}

impl Ui {
    pub fn clicks(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        let Some(c) = &mut self.clicks else { return };
        // The real mouse must not interfere.
        raw.events.retain(|e| !matches!(e, egui::Event::PointerMoved(_) | egui::Event::PointerGone | egui::Event::PointerButton { .. }));
        if let Some((name, img)) = c.got.lock().unwrap().take() { save_bmp(name.into(), &img); }
        if Instant::now() < c.next { return; }
        let Some(s) = c.steps.pop_front() else { self.clicks = None; self.quit(); return };
        c.next = Instant::now() + Duration::from_millis(120);
        let (cmd, arg) = s.split_once(' ').unwrap_or((&s, ""));
        let pos = || { let mut n = arg.split(' ').filter_map(|n| n.parse::<f32>().ok()); egui::pos2(n.next().unwrap_or(0.0), n.next().unwrap_or(0.0)) };
        let button = |pressed| egui::Event::PointerButton { pos: pos(), button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        if std::env::var_os("SUNUCUK_TRACE").is_some() {
            let i = ctx.input(|i| (i.time, i.focused, i.pointer.interact_pos(), i.pointer.primary_down(), i.pointer.could_any_button_be_click()));
            eprintln!("  {s}: {i:?} raw={:?}", raw.events);
        }
        match cmd {
            "move" => raw.events.push(egui::Event::PointerMoved(pos())),
            "down" => raw.events.push(button(true)),
            "up" => { raw.events.push(button(false)); c.next += Duration::from_millis(400); }
            "text" => raw.events.push(egui::Event::Text(arg.into())),
            "key" => if let Some(key) = egui::Key::from_name(arg.rsplit('+').next().unwrap_or(arg)) {
                let modifiers = egui::Modifiers { ctrl: arg.contains("ctrl+"), alt: arg.contains("alt+"), shift: arg.contains("shift+"), command: arg.contains("ctrl+"), mac_cmd: false };
                for pressed in [true, false] { raw.events.push(egui::Event::Key { key, physical_key: None, pressed, repeat: false, modifiers }); } },
            "scroll" => raw.events.push(egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: egui::vec2(0.0, -pos().x), phase: egui::TouchPhase::Move, source: egui::MouseWheelSource::Wheel, modifiers: Default::default() }),
            "wait" => c.next += Duration::from_millis(arg.parse().unwrap_or(0)),
            "shot" => {
                let (got, name) = (c.got.clone(), arg.to_string());
                ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::ScreenshotCallback::new(move |i| *got.lock().unwrap() = Some((name.clone(), i)))));
                c.next += Duration::from_millis(500);
            }
            "icons" => for h in [super::tray::Health::Off, super::tray::Health::Busy, super::tray::Health::On, super::tray::Health::Problem] {
                for n in [16, 20, 24, 32] { let (n, px) = super::tray::picture(h, n); save_bmp(format!("{arg}{h:?}-{n}.bmp").into(), &egui::ColorImage::from_rgba_unmultiplied([n as usize; 2], &px)); }
            },
            // A real key press, only while the shortcut is ours, so it cannot reach another program.
            "press" => if matches!(self.hotkey, Ok(Some(_))) && let Some((_, vk)) = sunucuk::shell::parse_hotkey(&self.app.config.hotkey) {
                use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
                let keys = [("ctrl", VK_CONTROL), ("alt", VK_MENU), ("shift", VK_SHIFT)].iter().filter(|k| self.app.config.hotkey.contains(k.0)).map(|k| k.1 as u8).chain([vk as u8]).collect::<Vec<_>>();
                for k in &keys { unsafe { keybd_event(*k, 0, 0, 0) }; }
                for k in keys.iter().rev() { unsafe { keybd_event(*k, 0, KEYEVENTF_KEYUP, 0) }; }
            },
            "updated" => {
                let v: Vec<String> = arg.split(' ').map(String::from).collect();
                self.updated(vec![(sunucuk::updates::Update { kind: "php", from: v[0].clone(), to: v[1].clone(), new_series: false }, v[2].clone())]);
            }
            "notify" => if let Some(tray) = &self.tray { eprintln!("notify {}", sunucuk::shell::notify(tray.window_handle(), "Sunucuk", "PHP 8.6.1 çıktı")); },
            "ulist" => eprintln!("{arg}: {:?} told={:?} hidden={:?}", self.updates.iter().map(|u| format!("{}{} {}>{}", if u.new_series { "YENI " } else { "" }, u.kind, u.from, u.to)).collect::<Vec<_>>(), self.updates_store.told.len(), self.updates_store.hidden),
            "menu" => eprintln!("menu: {}", self.menu_text()),
            "run" => { let id = arg.to_string(); self.run(&id); }
            "backup" => { self.form.new_open = true; self.form.from_backup = true; self.look_into(arg.into()); }
            "laragon" => self.open_laragon(Some(arg.into())),
            "dump" => self.put_file(Some(arg.into()), ""),
            "report" => self.save_report(Some(arg.into())),
            "panic" => { if arg.is_empty() { panic!("a crash for a test"); } let what = arg.to_string(); self.job(None, None, move |_, _| panic!("{what}")); }
            "error" => self.error = Some(arg.replace('|', "\n")),
            "lang" => sunucuk::i18n::set_language(arg),
            "light" => { self.app.config.theme = "light".into(); self.apply_theme(); }
            "size" => if let Some((w, h)) = arg.split_once(' ') { ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(w.parse().unwrap_or(900.0), h.parse().unwrap_or(600.0)))); },
            "hide" => { self.hidden = true; ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false)); }
            "pshot" => {
                let (got, name) = (c.got.clone(), arg.to_string());
                ctx.send_viewport_cmd_to(super::popup::viewport(), egui::ViewportCommand::Screenshot(egui::ScreenshotCallback::new(move |i| *got.lock().unwrap() = Some((name.clone(), i)))));
                c.next += Duration::from_millis(500);
            }
            // The rest goes through real window messages, like Windows would send them.
            "pclick" | "pkeys" | "tray" => {
                use windows_sys::Win32::UI::WindowsAndMessaging::*;
                let post = |h, m, w: usize, l: isize| unsafe { PostMessageW(h, m, w, l); };
                let popup = [super::popup::Kind::Panel, super::popup::Kind::Palette].map(|k| sunucuk::shell::own_window(super::popup::window_title(k))).into_iter().find(|h| !h.is_null()).unwrap_or(std::ptr::null_mut());
                match cmd {
                    "tray" => if let Some(tray) = &self.tray { let (w, l) = (tray.window_handle(), match arg { "left" => WM_LBUTTONUP, "right" => WM_RBUTTONUP, "balloon" => 0x405, _ => WM_LBUTTONDBLCLK }); post(w as _, 6002, 0, l as isize); },
                    "pkeys" => {
                        use windows_sys::Win32::UI::Input::KeyboardAndMouse::{MAPVK_VK_TO_VSC, MapVirtualKeyW};
                        let keys: Vec<(u32, isize)> = arg.split(' ').map(|k| match k { "enter" => (13, 0), "down" => (0x28, 1 << 24), "up" => (0x26, 1 << 24), "esc" => (27, 0), "space" => (32, 0), k => (k.as_bytes()[0].to_ascii_uppercase() as u32, 0) }).collect();
                        c.next += Duration::from_millis(80 * keys.len() as u64);
                        // With pauses, so the characters arrive between the keys as they do from a keyboard.
                        std::thread::spawn({ let h = popup as usize; move || for (vk, ext) in keys { unsafe {
                            let l = 1 | (MapVirtualKeyW(vk, MAPVK_VK_TO_VSC) as isize) << 16 | ext;
                            PostMessageW(h as _, WM_KEYDOWN, vk as usize, l);
                            std::thread::sleep(Duration::from_millis(30));
                            PostMessageW(h as _, WM_KEYUP, vk as usize, l | 0xC0000000u32 as i32 as isize);
                            std::thread::sleep(Duration::from_millis(30));
                        } } });
                    }
                    _ => {
                        let l = pos().x as isize | (pos().y as isize) << 16;
                        std::thread::spawn({ let h = popup as usize; move || for m in [WM_MOUSEMOVE, WM_LBUTTONDOWN, WM_LBUTTONUP] { unsafe { PostMessageW(h as _, m, usize::from(m == WM_LBUTTONDOWN), l); } } });
                        c.next += Duration::from_millis(600);
                    }
                }
                c.next += Duration::from_millis(400);
            }
            _ => {
                let v = ctx.input(|i| (i.viewport().maximized, i.viewport().minimized));
                let mut up: Vec<_> = self.status.pids.keys().cloned().collect();
                up.sort();
                eprintln!("{arg}: page={} site={:?} max={:?} min={:?} up={up:?} error={:?} hidden={} popup={} health={:?} hotkey={:?} shown={} front={} badge={}", self.page as usize, self.dash.site(), v.0, v.1, self.error, self.hidden, self.popup.is_some(), self.health(), self.hotkey.as_ref().map(|h| h.is_some()),
                    unsafe { windows_sys::Win32::UI::WindowsAndMessaging::IsWindowVisible(sunucuk::shell::own_window(super::TITLE)) != 0 },
                    { let f = unsafe { windows_sys::Win32::UI::WindowsAndMessaging::GetForegroundWindow() }; if f == sunucuk::shell::own_window(super::TITLE) { "main" } else if !f.is_null() && [super::popup::Kind::Panel, super::popup::Kind::Palette].iter().any(|k| f == sunucuk::shell::own_window(super::popup::window_title(*k))) { "popup" } else { "other" } }, self.badge_tries);
            }
        }
    }
}
