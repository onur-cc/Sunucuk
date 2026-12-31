//! Window that shows the problem report line by line before the user saves it, and the question after a crash.
use super::{Ui, git::hint, kit::{self, GAP}, pages::row, theme::*};
use eframe::egui::{self, Align, Color32, FontId, Layout, RichText, ScrollArea, TextFormat, text::LayoutJob, vec2};
use std::{path::PathBuf, sync::Arc, time::{Duration, Instant}};
use sunucuk::{app::App, i18n::t, redact::Keep, report::{self as core, Raw, Shown}, win};

pub struct State {
    /// Something went wrong last time and the user has not been asked yet.
    ask: bool,
    win: Option<Win>,
    /// Goes up with every window and every change, so that an old answer is dropped.
    turn: u32,
}

struct Win {
    raw: Option<Arc<Raw>>,
    shown: Shown,
    keep: Keep,
    words: String,
    /// Changed since `shown` was made; saving waits for it.
    stale: Option<Instant>,
    working: bool,
    /// What the file will hold, line by line.
    lines: Vec<String>,
    /// The same lines broken to the width of the window: line, first and last byte. Made again when the width changes.
    rows: Vec<(usize, usize, usize)>,
    cols: usize,
    /// Line to scroll to.
    go: Option<usize>,
    saved: Option<PathBuf>,
    problem: Option<String>,
}

const LINE: f32 = 17.0;

impl State {
    pub fn new(app: &App) -> Self { Self { ask: core::has_news(&app.paths), win: None, turn: 0 } }
}

impl Win {
    fn compose(&mut self) { self.lines = core::compose(&self.shown.parts).lines().map(String::from).collect(); self.cols = 0; }
    fn ready(&self) -> bool { self.stale.is_none() && !self.working && self.raw.is_some() }
}

impl Ui {
    /// `problem` is the text of the error window the user came from.
    pub fn open_report(&mut self, problem: Option<String>) {
        self.report.turn += 1;
        let turn = self.report.turn;
        self.report.win = Some(Win { raw: None, shown: Shown::default(), keep: Keep::default(), words: String::new(), stale: None, working: true, lines: vec![], rows: vec![], cols: 0, go: None, saved: None, problem: None });
        let own = self.log.clone();
        self.later(move |app| { let r = core::collect(&app, &own, problem.as_deref()); let s = r.parts(Keep::default(), ""); (Arc::new(r), s) }, move |ui, (raw, shown)| {
            if ui.report.turn != turn { return; }
            let Some(w) = &mut ui.report.win else { return };
            (w.raw, w.shown, w.working) = (Some(raw), shown, false);
            w.compose();
        });
    }

    /// Makes the shown text again after a change, off the UI thread.
    fn remake_report(&mut self) {
        let Some(w) = &mut self.report.win else { return };
        let Some(raw) = w.raw.clone().filter(|_| !w.working && w.stale.is_some_and(|s| s.elapsed() > Duration::from_millis(300))) else { return };
        (w.working, w.stale) = (true, None);
        self.report.turn += 1;
        let (keep, words, turn) = (w.keep, w.words.clone(), self.report.turn);
        self.later(move |_| raw.parts(keep, &words), move |ui, mut shown| {
            if ui.report.turn != turn { return; }
            let Some(w) = &mut ui.report.win else { return };
            for p in &mut shown.parts { if let Some(old) = w.shown.parts.iter().find(|o| o.id == p.id) { p.on = old.on; } }
            (w.shown, w.working) = (shown, false);
            w.compose();
        });
    }

    pub fn save_report(&mut self, to: Option<PathBuf>) {
        let Some(w) = self.report.win.as_mut().filter(|w| w.ready()) else { return };
        let Some(to) = to.or_else(|| rfd::FileDialog::new().add_filter("txt", &["txt"]).set_file_name(core::file_name()).save_file()) else { return };
        // The very lines on the screen.
        match core::save(&to, &(w.lines.join("\n") + "\n")) {
            Ok(()) => { (w.saved, w.problem) = (Some(to), None); core::seen(&self.app.paths); self.report.ask = false; }
            Err(e) => w.problem = Some(format!("{e:#}")),
        }
    }

    pub fn report_windows(&mut self, ctx: &egui::Context) {
        if self.report.win.is_some() { self.report_window(ctx); } else if self.report.ask && self.error.is_none() { self.crash_window(ctx); }
    }

    /// Programs that cannot start on a fresh Windows.
    pub fn runtime_notice(&mut self, ui: &mut egui::Ui) {
        let Some(why) = &self.status.runtime else { return };
        banner(ui, RED, |ui| {
            ui.add(egui::Label::new(why).wrap());
            if ui.button(t("Microsoft'un sayfasını aç", "Open Microsoft's page")).clicked() { win::shell_open(sunucuk::vcrt::PAGE); }
        });
    }

    fn crash_window(&mut self, ctx: &egui::Context) {
        let m = Self::window(ctx, "crash", 460.0, |ui| {
            ui.label(bold(t("Son seferde beklenmeyen bir hata oldu", "Something unexpected went wrong last time")).size(18.0));
            dim(ui, t("Sunucuk hatayı kendi kayıt klasörüne not etti. Düzeltilebilmesi için bir rapor hazırlayabilirsiniz; önce size gösterilir, hiçbir yere gönderilmez.",
                "Sunucuk wrote it down in its logs folder. You can make a report so that it can be fixed; you see it first, and it is sent nowhere."));
            ui.add_space(4.0);
            ui.horizontal(|ui| (ui.add(primary(t("Raporu göster", "Show the report"))).clicked(), ui.button(t("Şimdi değil", "Not now")).clicked())).inner
        });
        let (yes, no) = m.inner;
        if yes || no || m.should_close() {
            self.report.ask = false;
            core::seen(&self.app.paths);
            if yes { self.open_report(None); }
        }
    }

    fn report_window(&mut self, ctx: &egui::Context) {
        self.remake_report();
        let screen = ctx.content_rect().size();
        let (width, height) = ((screen.x - 90.0).min(1120.0), (screen.y - 90.0).min(760.0));
        let (mut close, mut save, mut copy) = (false, false, false);
        let Some(w) = &mut self.report.win else { return };
        if w.stale.is_some() { ctx.request_repaint_after(Duration::from_millis(100)); }
        let m = Self::window(ctx, "report", width, |ui| {
            row(ui, |ui| { ui.label(bold(t("Sorun bildir", "Report a problem")).size(18.0)); }, |ui| close |= icon_button(ui, ico::CLOSE, "", false, vec2(0.0, 0.0)).on_hover_text(t("Kapat", "Close")).clicked());
            hint(ui, t("Sağda gördüğünüz, dosyanın tamamıdır. Kaydedip GitHub'a ya da e-postaya siz eklersiniz; Sunucuk hiçbir yere göndermez.", "What you see on the right is the whole file. You save it and attach it to an issue or e-mail yourself; Sunucuk sends nothing."));
            let foot = 44.0;
            let area = vec2(ui.available_width(), height - 84.0 - foot);
            let side = if width > 900.0 { 290.0 } else { 236.0 };
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = GAP;
                ui.allocate_ui_with_layout(vec2(side, area.y), Layout::top_down(Align::Min), |ui| { ui.set_width(side); ScrollArea::vertical().id_salt("reportside").auto_shrink(false).show(ui, |ui| { ui.set_max_width(side - 12.0); w.side(ui); }); });
                ui.allocate_ui_with_layout(vec2(area.x - side - GAP, area.y), Layout::top_down(Align::Min), |ui| w.preview(ui));
            });
            ui.add_space(6.0);
            row(ui, |ui| {
                ui.set_min_height(34.0);
                let c = tones(ui).dim;
                if let Some(e) = &w.problem { ui.add(egui::Label::new(RichText::new(e).color(kit::readable(ui, RED))).truncate()).on_hover_text(e); }
                else if w.working || w.stale.is_some() { ui.spinner(); }
                else if let Some(f) = &w.saved { kit::state(ui, t("Kaydedildi", "Saved"), GREEN).on_hover_text(f.display().to_string()); if ui.link(t("Klasörü aç", "Open folder")).clicked() && let Some(d) = f.parent() { win::shell_open(d); } }
                else { ui.label(RichText::new(format!("{} {}", w.lines.len(), t("satır", "lines"))).color(c)); }
            }, |ui| {
                ui.add_enabled_ui(w.ready(), |ui| {
                    save = icon_button(ui, ico::SAVE, t("Dosyaya kaydet…", "Save to a file…"), true, vec2(0.0, 34.0)).clicked();
                    copy = icon_button(ui, ico::COPY, t("Özeti kopyala", "Copy summary"), false, vec2(0.0, 34.0)).on_hover_text(w.shown.summary.as_str()).clicked();
                });
            });
        });
        let summary = w.shown.summary.clone();
        if copy { ctx.copy_text(summary); self.toast(t("Özet kopyalandı", "Summary copied")); }
        if save { self.save_report(None); }
        if close || m.should_close() { self.report.win = None; }
    }
}

impl Win {
    fn side(&mut self, ui: &mut egui::Ui) {
        let mut changed = false;
        ui.label(bold(t("Ne oldu?", "What happened?")).size(14.0));
        changed |= ui.add(egui::TextEdit::multiline(&mut self.words).hint_text(t("Ne yaptınız, ne bekliyordunuz? (isteğe bağlı)", "What did you do, what did you expect? (optional)")).desired_rows(3).desired_width(f32::INFINITY)).changed();
        ui.add_space(4.0);
        ui.label(bold(t("Gizlenenler", "What is hidden")).size(14.0));
        hint(ui, t("Parolalar, anahtarlar, .env değerleri, e-postalar, kullanıcı ve bilgisayar adı her zaman çıkarılır.", "Passwords, keys, .env values, e-mail addresses, your user name and the computer's name are always taken out."));
        let (mut names, mut sql) = (!self.keep.names, !self.keep.sql);
        changed |= ui.checkbox(&mut names, t("Site ve veritabanı adları", "Names of sites and databases")).changed();
        changed |= ui.checkbox(&mut sql, t("SQL sorgularındaki değerler", "Values in SQL queries")).changed();
        self.keep = Keep { names: !names, sql: !sql };
        if !names || !sql { ui.add(egui::Label::new(RichText::new(t("Bunlar müşteri bilgisi içerebilir. Kaydetmeden önce sağdaki metni okuyun.", "These can hold customer data. Read the text on the right before you save.")).size(12.5).color(kit::readable(ui, AMBER))).wrap()); }
        hint(ui, t("Sitelere gelen istekler ve projelerin kendi Laravel kayıtları rapora hiç girmez.", "Requests to your sites and the projects' own Laravel logs never go in."));
        ui.add_space(4.0);
        ui.label(bold(t("Rapora girenler", "What goes in")).size(14.0));
        let (mut flip, mut at) = (false, 0);
        if self.raw.is_none() { ui.spinner(); }
        // The title line of each part, counted the way the file is put together.
        let mut line = core::compose(&[]).lines().count();
        for p in &mut self.shown.parts {
            let here = line + 1;
            if p.on { line += 2 + p.lines(); }
            ui.horizontal(|ui| {
                ui.set_min_height(24.0);
                let c = ui.checkbox(&mut p.on, "");
                c.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, p.on, &p.title));
                flip |= c.changed();
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(RichText::new(p.lines().to_string()).size(12.0).color(tones(ui).dim));
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        let name = RichText::new(&p.title).size(13.0).color(if p.on { ui.visuals().text_color() } else { tones(ui).dim });
                        if ui.add(egui::Label::new(name).truncate().selectable(false).sense(egui::Sense::click())).on_hover_text(p.title.as_str()).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() && p.on { at = here; }
                    });
                });
            });
        }
        if at > 0 { self.go = Some(at); }
        if flip { self.compose(); self.saved = None; }
        if changed { (self.stale, self.saved) = (Some(Instant::now()), None); }
    }

    fn preview(&mut self, ui: &mut egui::Ui) {
        let (ink, soft) = (ui.visuals().text_color(), tones(ui).dim);
        let (head, mark) = (kit::readable(ui, EMBER), kit::readable(ui, GREEN));
        egui::Frame::new().fill(ui.visuals().extreme_bg_color).stroke(egui::Stroke::new(1.0, tones(ui).line)).corner_radius(8).inner_margin(egui::Margin::symmetric(10, 8)).show(ui, |ui| {
            ui.set_min_size(ui.available_size());
            if self.raw.is_none() { ui.centered_and_justified(|ui| ui.label(RichText::new(t("Kayıtlar toplanıyor…", "Collecting the logs…")).color(soft))); return; }
            ui.spacing_mut().item_spacing.y = 0.0;
            let wide = ui.fonts_mut(|f| f.glyph_width(&FontId::monospace(12.0), 'M'));
            let cols = (((ui.available_width() - 14.0) / wide) as usize).max(20);
            if cols != self.cols { (self.cols, self.rows) = (cols, broken(&self.lines, cols)); }
            let mut area = ScrollArea::vertical().id_salt("reportlines").auto_shrink(false);
            if let Some(n) = self.go.take() { area = area.vertical_scroll_offset(self.rows.iter().position(|r| r.0 == n).unwrap_or(0) as f32 * LINE); }
            area.show_rows(ui, LINE, self.rows.len(), |ui, range| for &(n, from, to) in &self.rows[range] {
                ui.allocate_ui_with_layout(vec2(ui.available_width(), LINE), Layout::left_to_right(Align::Center), |ui| { ui.set_height(LINE); if from > 0 { ui.add_space(wide * 2.0); } ui.add(egui::Label::new(paint(&self.lines[n][from..to], ink, head, mark)).extend().selectable(true)); });
            });
        });
    }
}

/// Breaks long lines at a space where there is one near the end; the rest of a line is set in a little.
fn broken(lines: &[String], cols: usize) -> Vec<(usize, usize, usize)> {
    let mut out = vec![];
    for (n, l) in lines.iter().enumerate() {
        let mut from = 0;
        loop {
            let room = if from > 0 { cols - 2 } else { cols };
            let Some((end, _)) = l[from..].char_indices().nth(room) else { break };
            let to = from + l[from..from + end].rfind(' ').filter(|i| *i > end / 2).map_or(end, |i| i + 1);
            out.push((n, from, to));
            from = to;
        }
        out.push((n, from, l.len()));
    }
    out
}

/// One line of the file; what was taken out stands out.
fn paint(l: &str, ink: Color32, head: Color32, mark: Color32) -> LayoutJob {
    let mut job = LayoutJob::default();
    let f = |c| TextFormat::simple(FontId::monospace(12.0), c);
    if l.starts_with("=== ") { job.append(l, 0.0, f(head)); return job; }
    let marks = [t("[gizli]", "[hidden]"), t("[e-posta]", "[e-mail]"), t("[kullanıcı]", "[user]"), t("[bilgisayar]", "[computer]"), t("[adres]", "[address]"), t("[değerler çıkarıldı]", "[values left out]"), t("[veritabanı]", "[database]"), t("[projenin kendi mesajı]", "[message of a project]"), t("[bir projenin kendi yazdığı satırlar çıkarıldı]", "[lines written by a project were left out]")];
    let mut rest = l;
    while let Some((i, m)) = marks.iter().filter_map(|m| rest.find(m).map(|i| (i, *m))).min() {
        job.append(&rest[..i], 0.0, f(ink));
        job.append(m, 0.0, f(mark));
        rest = &rest[i + m.len()..];
    }
    job.append(rest, 0.0, f(ink));
    job
}

#[cfg(test)]
mod tests {
    use super::broken;

    #[test]
    fn long_lines_are_shown_whole() {
        let lines = ["", "kısa", "şşşşşşşşşşşşşşşşşşşşşşşşşşşşşşşşşşşşşşşşşşşşşşş", "bir iki üç dört beş altı yedi sekiz dokuz on on bir on iki"].map(String::from);
        let rows = broken(&lines, 20);
        for (n, l) in lines.iter().enumerate() { assert_eq!(&rows.iter().filter(|r| r.0 == n).map(|r| &l[r.1..r.2]).collect::<String>(), l); }
        assert!(rows.iter().all(|r| lines[r.0][r.1..r.2].chars().count() <= 20));
    }
}
