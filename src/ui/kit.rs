//! Building blocks every page shares: page header, coloured figures, tables, side panels.
use super::theme::*;
use eframe::egui::{self, Align, Align2, Color32, FontFamily, FontId, Layout, Rect, Response, RichText, Sense, Stroke, StrokeKind, pos2, vec2};

pub const GAP: f32 = 14.0;

/// Picture in front of a title: a line icon or a program's own logo.
#[derive(Clone, Copy)]
pub enum Mark<'a> { Icon(&'a str, Color32), Logo(&'a str) }

impl Mark<'_> {
    pub fn paint(&self, ui: &egui::Ui, center: egui::Pos2, size: f32) {
        match self {
            Mark::Icon(g, c) => paint_icon(ui.painter(), center, g, size, readable(ui, *c)),
            Mark::Logo(k) => logo(ui, center, size * 1.2, k),
        }
    }
    pub fn show(&self, ui: &mut egui::Ui, size: f32) {
        let (r, _) = ui.allocate_exact_size(vec2(size * 1.35, size.max(20.0)), Sense::hover());
        self.paint(ui, r.center(), size);
    }
}

/// The colour as is on dark cards, darker on light ones.
pub fn readable(ui: &egui::Ui, c: Color32) -> Color32 { if ui.visuals().dark_mode { c } else { c.lerp_to_gamma(Color32::BLACK, 0.3) } }

pub fn bold_font(size: f32) -> FontId { FontId::new(size, FontFamily::Name("bold".into())) }

/// Thin line across the free width.
pub fn hairline(ui: &mut egui::Ui) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().hline(r.x_range(), r.center().y, Stroke::new(1.0, tones(ui).line));
}

/// Ember strip at the top of a page. `right` holds its buttons, laid out from the right edge.
pub fn header(ui: &mut egui::Ui, mark: Mark, title: &str, sub: &str, right: impl FnOnce(&mut egui::Ui)) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 54.0), Sense::hover());
    let k = if ui.visuals().dark_mode { 0.12 } else { 0.10 };
    ui.painter().rect(r, 10.0, tones(ui).card.lerp_to_gamma(EMBER, k), Stroke::new(1.0, EMBER.gamma_multiply(0.75)), StrokeKind::Inside);
    let mut inner = ui.new_child(egui::UiBuilder::new().id_salt("pagehead").max_rect(r.shrink2(vec2(14.0, 10.0))).layout(Layout::left_to_right(Align::Center)));
    mark.show(&mut inner, 20.0);
    inner.label(bold(title).size(19.0));
    inner.with_layout(Layout::right_to_left(Align::Center), |ui| {
        right(ui);
        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
            if ui.available_width() > 80.0 { ui.add_space(8.0); ui.add(egui::Label::new(RichText::new(sub).color(tones(ui).dim)).truncate()); }
        });
    });
    ui.add_space(GAP - ui.spacing().item_spacing.y);
}

/// One coloured figure card.
pub struct Stat<'a> {
    pub icon: &'a str,
    pub color: Color32,
    pub name: &'a str,
    pub value: String,
    /// Small label at the right: text and colour.
    pub note: Option<(String, Color32)>,
    /// Bar from 0 to 1 under the value.
    pub meter: Option<f32>,
}

/// A row of figure cards (two rows where it is narrow). Returns the one that was clicked.
pub fn stats(ui: &mut egui::Ui, list: &[Stat]) -> Option<usize> {
    let w = ui.available_width();
    let per = if w < 700.0 { 2 } else { list.len().max(1) };
    let (h, cw) = (84.0, (w - GAP * (per - 1) as f32) / per as f32);
    let lines = list.len().div_ceil(per);
    let (all, _) = ui.allocate_exact_size(vec2(w, h * lines as f32 + GAP * lines.saturating_sub(1) as f32), Sense::hover());
    let mut hit = None;
    for (i, s) in list.iter().enumerate() {
        let r = Rect::from_min_size(all.min + vec2((i % per) as f32 * (cw + GAP), (i / per) as f32 * (h + GAP)), vec2(cw, h));
        let resp = ui.interact(r, ui.scope_id().with(("stat", i)), Sense::click());
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("{}: {}", s.name, s.value)));
        let dark = ui.visuals().dark_mode;
        ui.painter().rect(r, 12.0, tones(ui).card.lerp_to_gamma(s.color, if dark { 0.12 } else { 0.07 }), Stroke::new(1.0, s.color.gamma_multiply(if resp.hovered() { 0.9 } else { 0.45 })), StrokeKind::Inside);
        let side = if cw < 190.0 { 38.0 } else if s.meter.is_some() { 44.0 } else { 48.0 };
        let up = if s.meter.is_some() { 6.0 } else { 0.0 };
        let ib = Rect::from_center_size(pos2(r.left() + 14.0 + side / 2.0, r.center().y - up), vec2(side, side));
        ui.painter().rect_filled(ib, 10.0, s.color.gamma_multiply(0.16));
        paint_icon(ui.painter(), ib.center(), s.icon, side * 0.5, readable(ui, s.color));
        let clip = ui.painter().with_clip_rect(r.shrink(6.0));
        let (x, ink) = (ib.right() + 13.0, ui.visuals().text_color());
        clip.text(pos2(x, r.top() + 26.0 - up), Align2::LEFT_CENTER, s.name, FontId::proportional(13.0), ink);
        // "2,4 GB / 8,0 GB": what follows the slash is quieter.
        let (main, rest) = s.value.find(" / ").map_or((s.value.as_str(), ""), |i| s.value.split_at(i));
        let mut v = clip.text(pos2(x, r.top() + 54.0 - up), Align2::LEFT_CENTER, main, bold_font(if s.value.len() > 10 { 18.0 } else { 23.0 }), ink);
        if !rest.is_empty() { v = v.union(clip.text(pos2(v.right(), r.top() + 55.0 - up), Align2::LEFT_CENTER, rest, FontId::proportional(12.5), ink)); }
        if let Some(m) = s.meter {
            let bar = Rect::from_min_max(pos2(ib.left(), r.bottom() - 17.0), pos2(r.right() - 14.0, r.bottom() - 10.0));
            clip.rect_filled(bar, 3.0, s.color.gamma_multiply(0.22));
            clip.rect_filled(Rect::from_min_size(bar.min, vec2(bar.width() * m.clamp(0.0, 1.0), bar.height())), 3.0, s.color);
        }
        if let Some((text, c)) = &s.note {
            let g = ui.painter().layout_no_wrap(text.clone(), FontId::proportional(12.0), *c);
            if v.right() + 8.0 + g.size().x + 30.0 < r.right() - 8.0 { pill(ui, pos2(r.right() - 10.0, r.top() + 55.0 - up), text, *c); }
        }
        if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() { hit = Some(i); }
    }
    ui.add_space(GAP - ui.spacing().item_spacing.y);
    hit
}

/// Splits the rest of the page into a main area and a side panel, filling the window but at least `min_h` high.
/// Where it is narrow the side panel comes below, `side_h` high. The page scrolls if it has to.
pub fn split(ui: &mut egui::Ui, side_w: f32, min_h: f32, side_h: f32) -> (Rect, Rect) {
    let a = ui.available_rect_before_wrap();
    // Counted from the top of the page, not of the window, or the page would grow while it scrolls.
    let h = (ui.clip_rect().height() - (a.top() - ui.min_rect().top())).max(min_h);
    if a.width() - side_w - GAP >= 520.0 {
        let (r, _) = ui.allocate_exact_size(vec2(a.width(), h), Sense::hover());
        let x = r.right() - side_w;
        (Rect::from_min_max(r.min, pos2(x - GAP, r.bottom())), Rect::from_min_max(pos2(x, r.top()), r.max))
    } else {
        let (r, _) = ui.allocate_exact_size(vec2(a.width(), h + GAP + side_h), Sense::hover());
        (Rect::from_min_size(r.min, vec2(r.width(), h)), Rect::from_min_size(pos2(r.left(), r.top() + h + GAP), vec2(r.width(), side_h)))
    }
}

/// Title line of a card with its buttons at the right.
pub fn head(ui: &mut egui::Ui, mark: Mark, title: &str, right: impl FnOnce(&mut egui::Ui)) {
    ui.horizontal(|ui| {
        ui.set_min_height(30.0);
        mark.show(ui, 17.0);
        ui.label(bold(title).size(16.0));
        ui.with_layout(Layout::right_to_left(Align::Center), right);
    });
    ui.add_space(2.0);
    hairline(ui);
    ui.add_space(2.0);
}

/// Smaller title inside a side panel.
pub fn section(ui: &mut egui::Ui, title: &str) {
    ui.add_space(6.0);
    hairline(ui);
    ui.add_space(4.0);
    ui.label(bold(title).size(15.0));
}

/// Label with a status dot, as wide as its text.
pub fn state(ui: &mut egui::Ui, text: &str, color: Color32) -> Response {
    let g = ui.painter().layout_no_wrap(text.into(), FontId::proportional(12.0), color);
    let (r, resp) = ui.allocate_exact_size(vec2(g.size().x + 30.0, 24.0), Sense::hover());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, text));
    pill(ui, r.right_center(), text, color);
    resp
}

/// Small coloured label without a dot, e.g. a log level or a version.
pub fn chip(ui: &mut egui::Ui, text: &str, color: Color32) -> Response {
    let g = ui.painter().layout_no_wrap(text.into(), bold_font(11.5), readable(ui, color));
    let (r, resp) = ui.allocate_exact_size(vec2(g.size().x + 16.0, 21.0), Sense::hover());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, text));
    ui.painter().rect_filled(r, 6.0, color.gamma_multiply(0.18));
    let at = r.center() - g.size() / 2.0;
    ui.painter().galley(at, g, color);
    resp
}

pub fn search(ui: &mut egui::Ui, text: &mut String, hint: &str, width: f32) -> Response {
    let resp = ui.add_sized(vec2(width, 32.0), egui::TextEdit::singleline(text).hint_text(hint).align(egui::Align2::LEFT_CENTER).margin(egui::Margin { left: 32, right: 8, top: 6, bottom: 6 }));
    paint_icon(ui.painter(), pos2(resp.rect.left() + 17.0, resp.rect.center().y), ico::SEARCH, 13.0, tones(ui).dim);
    resp
}

/// Row of choices of which one is on. Wraps where it is narrow. Returns true when it changed.
pub fn tabs(ui: &mut egui::Ui, list: &[(Option<Mark>, String)], sel: &mut usize) -> bool {
    let before = *sel;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
        for (i, (mark, text)) in list.iter().enumerate() {
            let on = *sel == i;
            let ink = if on { Color32::from_rgb(34, 18, 4) } else { ui.visuals().text_color() };
            let g = ui.painter().layout_no_wrap(text.clone(), if on { bold_font(13.5) } else { FontId::proportional(13.5) }, ink);
            let lead = if mark.is_some() { 24.0 } else { 0.0 };
            let (r, resp) = ui.allocate_exact_size(vec2(g.size().x + lead + 26.0, 32.0), Sense::click());
            resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, true, on, text));
            let fill = if on { EMBER } else if resp.hovered() { ui.visuals().widgets.hovered.bg_fill } else { tones(ui).card };
            ui.painter().rect(r, 8.0, fill, Stroke::new(1.0, if on || resp.hovered() || resp.has_focus() { EMBER } else { tones(ui).line }), StrokeKind::Inside);
            if let Some(m) = mark {
                let c = pos2(r.left() + 21.0, r.center().y);
                match m { Mark::Icon(glyph, _) => paint_icon(ui.painter(), c, glyph, 15.0, ink), Mark::Logo(k) => logo(ui, c, 18.0, k) }
            }
            ui.painter().galley(pos2(r.left() + 13.0 + lead, r.center().y - g.size().y / 2.0), g, ink);
            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() { *sel = i; }
        }
    });
    before != *sel
}

/// "Icon  name        value" line of a side panel. `add` draws the value, from the left of the value column.
pub fn fact<R>(ui: &mut egui::Ui, icon: &str, name: &str, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::hover());
    let c = tones(ui).dim;
    if !icon.is_empty() { paint_icon(ui.painter(), pos2(r.left() + 10.0, r.center().y), icon, 14.0, c); }
    let x = r.left() + if icon.is_empty() { 0.0 } else { 28.0 };
    let v = r.left() + (r.width() * 0.44).max(110.0);
    ui.painter().with_clip_rect(Rect::from_min_max(r.min, pos2(v - 4.0, r.bottom()))).text(pos2(x, r.center().y), Align2::LEFT_CENTER, name, FontId::proportional(13.0), c);
    let mut inner = ui.new_child(egui::UiBuilder::new().id_salt(("fact", name)).max_rect(Rect::from_min_max(pos2(v, r.top()), r.max)).layout(Layout::left_to_right(Align::Center)));
    inner.set_clip_rect(ui.clip_rect().intersect(r.expand(1.0)));
    add(&mut inner)
}

/// Fact whose value is plain text, cut short where it does not fit.
pub fn fact_text(ui: &mut egui::Ui, icon: &str, name: &str, value: &str) { fact(ui, icon, name, |ui| ui.add(egui::Label::new(value).truncate())); }

/// Box with a value that a click copies.
pub fn copy_field(ui: &mut egui::Ui, icon: &str, value: &str) {
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, value));
    ui.painter().rect(r, 7.0, ui.visuals().widgets.inactive.bg_fill.gamma_multiply(0.6), Stroke::new(1.0, if resp.hovered() { EMBER.gamma_multiply(0.7) } else { tones(ui).line }), StrokeKind::Inside);
    let lead = if icon.is_empty() { 10.0 } else { paint_icon(ui.painter(), pos2(r.left() + 18.0, r.center().y), icon, 14.0, tones(ui).dim); 34.0 };
    let text = Rect::from_min_max(pos2(r.left() + lead, r.top()), pos2(r.right() - 34.0, r.bottom()));
    // The end of a path says more than its beginning.
    let fits = |s: &str| ui.painter().layout_no_wrap(s.into(), FontId::proportional(13.0), Color32::PLACEHOLDER).size().x <= text.width();
    let path = value.get(1..3) == Some(":\\") && !value.contains(' ');
    let short = (path && !fits(value)).then(|| { let at: Vec<usize> = value.char_indices().map(|c| c.0).collect(); let i = at.partition_point(|i| !fits(&format!("…{}", &value[*i..]))); format!("…{}", &value[at.get(i).copied().unwrap_or(0)..]) });
    ui.painter().with_clip_rect(text.intersect(ui.clip_rect())).text(text.left_center(), Align2::LEFT_CENTER, short.as_deref().unwrap_or(value), FontId::proportional(13.0), ui.visuals().text_color());
    paint_icon(ui.painter(), pos2(r.right() - 17.0, r.center().y), ico::COPY, 14.0, tones(ui).dim);
    if resp.on_hover_text(value).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() { ui.ctx().copy_text(value.into()); }
}

/// Clickable line with an arrow; `outside` shows that it leaves the window.
pub fn link(ui: &mut egui::Ui, mark: Mark, text: &str, outside: bool) -> Response {
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), text));
    if resp.hovered() || resp.has_focus() { ui.painter().rect_filled(r, 7.0, ui.visuals().widgets.inactive.bg_fill); }
    let a = if ui.is_enabled() { 1.0 } else { 0.4 };
    match mark { Mark::Icon(g, c) => paint_icon(ui.painter(), pos2(r.left() + 14.0, r.center().y), g, 14.0, readable(ui, c).gamma_multiply(a)), m => m.paint(ui, pos2(r.left() + 14.0, r.center().y), 14.0) }
    ui.painter().with_clip_rect(r.intersect(ui.clip_rect())).text(pos2(r.left() + 34.0, r.center().y), Align2::LEFT_CENTER, text, FontId::proportional(13.5), ui.visuals().text_color().gamma_multiply(a));
    paint_icon(ui.painter(), pos2(r.right() - 12.0, r.center().y), if outside { ico::OPEN } else { ico::RIGHT }, 11.0, tones(ui).dim.gamma_multiply(a));
    ui.painter().hline(r.x_range(), r.bottom(), Stroke::new(1.0, tones(ui).line.gamma_multiply(0.7)));
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Column widths of a table: positive numbers are points, negative ones share what is left (-1.0, -2.0, …).
pub struct Table { xs: Vec<(f32, f32)> }

pub struct Row { pub rect: Rect, pub resp: Response, cells: Vec<Rect> }

impl Table {
    pub fn new(ui: &egui::Ui, cols: &[f32]) -> Self {
        let (pad, gap) = (12.0, 8.0);
        let fixed: f32 = cols.iter().filter(|c| **c > 0.0).sum::<f32>() + gap * cols.len().saturating_sub(1) as f32 + 2.0 * pad;
        let shares: f32 = cols.iter().filter(|c| **c < 0.0).map(|c| -c).sum();
        let left = (ui.available_width() - fixed).max(0.0);
        let mut x = pad;
        Self { xs: cols.iter().map(|c| { let w = if *c > 0.0 { *c } else { left * -c / shares }; let r = (x, w); x += w + gap; r }).collect() }
    }

    /// Where the columns are on a line at `r`, for a header with controls of its own.
    pub fn cells(&self, r: Rect) -> Vec<Rect> { self.xs.iter().map(|(x, w)| Rect::from_min_size(pos2(r.left() + x, r.top()), vec2(*w, r.height()))).collect() }

    pub fn header(&self, ui: &mut egui::Ui, names: &[&str]) {
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::hover());
        ui.painter().rect_filled(r, 8.0, ui.visuals().widgets.inactive.bg_fill.gamma_multiply(0.55));
        for (n, (x, w)) in names.iter().zip(&self.xs) {
            let c = Rect::from_min_size(pos2(r.left() + x, r.top()), vec2(*w, r.height()));
            ui.painter().with_clip_rect(c.intersect(ui.clip_rect())).text(c.left_center(), Align2::LEFT_CENTER, *n, FontId::proportional(12.5), tones(ui).dim);
        }
    }

    /// A line that can be selected. Draw its cells afterwards with `Row::cell`.
    pub fn row(&self, ui: &mut egui::Ui, name: &str, height: f32, selected: bool) -> Row {
        let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click());
        resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, selected, name));
        if selected { ui.painter().rect(r, 8.0, EMBER.gamma_multiply(0.16), Stroke::new(1.0, EMBER.gamma_multiply(0.9)), StrokeKind::Inside); }
        else {
            if resp.hovered() || resp.has_focus() { ui.painter().rect_filled(r, 8.0, ui.visuals().widgets.inactive.bg_fill.gamma_multiply(0.6)); }
            ui.painter().hline(r.x_range(), r.bottom(), Stroke::new(1.0, tones(ui).line.gamma_multiply(0.7)));
        }
        let cells = self.xs.iter().map(|(x, w)| Rect::from_min_size(pos2(r.left() + x, r.top()), vec2(*w, height))).collect();
        Row { rect: r, resp, cells }
    }
}

impl Row {
    pub fn cell<R>(&self, ui: &mut egui::Ui, i: usize, add: impl FnOnce(&mut egui::Ui) -> R) -> R { self.place(ui, i, Layout::left_to_right(Align::Center), add) }
    /// Laid out from the cell's right edge.
    pub fn cell_right<R>(&self, ui: &mut egui::Ui, i: usize, add: impl FnOnce(&mut egui::Ui) -> R) -> R { self.place(ui, i, Layout::right_to_left(Align::Center), add) }
    fn place<R>(&self, ui: &mut egui::Ui, i: usize, l: Layout, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
        let r = self.cells[i];
        let mut c = ui.new_child(egui::UiBuilder::new().id_salt((self.resp.id, i)).max_rect(r).layout(l));
        c.set_clip_rect(ui.clip_rect().intersect(r.expand2(vec2(2.0, 0.0))));
        add(&mut c)
    }
    /// Two lines of text in a cell: a strong one and a quiet one below.
    pub fn title(&self, ui: &egui::Ui, i: usize, top: &str, below: &str) {
        let r = self.cells[i];
        let p = ui.painter().with_clip_rect(r.intersect(ui.clip_rect()));
        let d = if below.is_empty() { 0.0 } else { 9.0 };
        p.text(pos2(r.left(), r.center().y - d), Align2::LEFT_CENTER, top, bold_font(14.0), ui.visuals().text_color());
        if d > 0.0 { p.text(pos2(r.left(), r.center().y + d), Align2::LEFT_CENTER, below, FontId::proportional(12.0), tones(ui).dim); }
    }
}

/// Filled line over time. `points` are (0..1 from left to right, value); `max` is the top of the scale.
pub fn chart(ui: &mut egui::Ui, height: f32, points: &[(f32, f32)], max: f32, color: Color32, label: impl Fn(f32) -> String) {
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let max = max.max(f32::EPSILON);
    let plot = Rect::from_min_max(pos2(r.left() + 46.0, r.top() + 8.0), pos2(r.right() - 4.0, r.bottom() - 8.0));
    for i in 0..=4 {
        let (v, y) = (max * i as f32 / 4.0, plot.bottom() - plot.height() * i as f32 / 4.0);
        ui.painter().hline(plot.x_range(), y, Stroke::new(1.0, tones(ui).line.gamma_multiply(0.6)));
        if i % 2 == 0 { ui.painter().text(pos2(plot.left() - 6.0, y), Align2::RIGHT_CENTER, label(v), FontId::proportional(10.5), tones(ui).dim); }
    }
    let at = |p: &(f32, f32)| pos2(plot.left() + plot.width() * p.0.clamp(0.0, 1.0), plot.bottom() - plot.height() * (p.1 / max).clamp(0.0, 1.0));
    if points.len() > 1 {
        let mut m = egui::Mesh::default();
        for p in points {
            let q = at(p);
            m.colored_vertex(q, color.gamma_multiply(0.40));
            m.colored_vertex(pos2(q.x, plot.bottom()), color.gamma_multiply(0.03));
        }
        for i in 0..points.len() as u32 - 1 { let k = i * 2; m.add_triangle(k, k + 1, k + 2); m.add_triangle(k + 1, k + 2, k + 3); }
        ui.painter().add(egui::Shape::mesh(m));
        ui.painter().add(egui::Shape::line(points.iter().map(at).collect(), Stroke::new(1.8, color)));
    }
    if let Some(p) = resp.hover_pos() && let Some(near) = points.iter().min_by(|a, b| (at(a).x - p.x).abs().total_cmp(&(at(b).x - p.x).abs())) {
        ui.painter().circle_filled(at(near), 3.5, color);
        resp.on_hover_text(label(near.1));
    }
}

pub fn size_text(bytes: u64) -> String {
    let b = bytes as f64;
    let n = |v: f64, d: usize| { let s = format!("{v:.d$}"); if sunucuk::i18n::is_turkish() { s.replace('.', ",") } else { s } };
    if b >= 1073741824.0 { format!("{} GB", n(b / 1073741824.0, 2)) } else if b >= 1048576.0 { format!("{} MB", n(b / 1048576.0, 1)) } else { format!("{} KB", n((b / 1024.0).ceil(), 0)) }
}
