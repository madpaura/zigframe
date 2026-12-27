//! Colours, fonts and the small building blocks that every page uses.
use super::icons;
use egui::{Color32, CornerRadius, CursorIcon, FontData, FontDefinitions, FontFamily, FontId, Rect, Response, RichText, Sense, Stroke, StrokeKind, Ui, Vec2, pos2, vec2};
use serde::{Deserialize, Serialize};
use std::ops::RangeInclusive;
use std::sync::{Arc, RwLock};

type Rgb = [u8; 3];
/// How the app itself looks. Everything else is worked out from these.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Skin {
    pub accent: Rgb,
    pub back: Rgb,
    pub panel: Rgb,
    pub text: Rgb,
    /// Corner radius of buttons.
    pub round: f32,
    pub scale: f32,
}
impl Default for Skin {
    fn default() -> Self {
        SKINS[0].1.clone()
    }
}
const fn skin(accent: Rgb, back: Rgb, panel: Rgb, text: Rgb) -> Skin {
    Skin { accent, back, panel, text, round: 7.0, scale: 1.0 }
}
pub static SKINS: [(&str, Skin); 8] = [
    ("Zigframe", skin([255, 92, 66], [14, 15, 19], [22, 24, 30], [236, 237, 242])),
    ("Midnight", skin([99, 132, 255], [10, 13, 24], [17, 22, 38], [230, 235, 250])),
    ("Graphite", skin([64, 156, 255], [24, 24, 26], [36, 36, 39], [240, 240, 242])),
    ("Forest", skin([46, 190, 124], [12, 18, 16], [20, 29, 26], [228, 240, 234])),
    ("Grape", skin([190, 104, 255], [18, 13, 26], [29, 22, 41], [240, 233, 250])),
    ("Contrast", skin([255, 204, 0], [0, 0, 0], [12, 12, 12], [255, 255, 255])),
    ("Daylight", skin([233, 75, 50], [228, 230, 235], [248, 249, 251], [28, 30, 38])),
    ("Paper", skin([176, 88, 32], [232, 225, 212], [248, 243, 233], [52, 43, 34])),
];

/// The colours in use.
#[derive(Clone, Copy)]
pub struct Palette {
    pub accent: Color32,
    /// Text on the accent colour.
    pub on: Color32,
    pub bg: Color32,
    pub panel: Color32,
    pub raised: Color32,
    pub hover: Color32,
    pub line: Color32,
    pub text: Color32,
    pub dim: Color32,
    /// Wells: text fields, the timeline track.
    pub deep: Color32,
    pub round: u8,
    pub light: bool,
}
pub const BAD: Color32 = Color32::from_rgb(214, 64, 58);
pub const WARN: Color32 = Color32::from_rgb(230, 162, 60);
pub const GOOD: Color32 = Color32::from_rgb(58, 184, 112);

fn mix(a: Rgb, b: Rgb, k: f32) -> Color32 {
    let m = |i: usize| (a[i] as f32 + (b[i] as f32 - a[i] as f32) * k).round() as u8;
    Color32::from_rgb(m(0), m(1), m(2))
}
fn light(c: Rgb) -> f32 {
    (c[0] as f32 * 0.3 + c[1] as f32 * 0.59 + c[2] as f32 * 0.11) / 255.0
}
impl Palette {
    const fn blank() -> Palette {
        let c = Color32::BLACK;
        Palette { accent: c, on: c, bg: c, panel: c, raised: c, hover: c, line: c, text: c, dim: c, deep: c, round: 7, light: false }
    }
    fn of(s: &Skin) -> Palette {
        let (p, t) = (s.panel, s.text);
        let day = light(p) > light(t);
        Palette {
            accent: mix(s.accent, s.accent, 0.0),
            on: if light(s.accent) > 0.68 { Color32::from_rgb(20, 20, 24) } else { Color32::WHITE },
            bg: mix(s.back, s.back, 0.0),
            panel: mix(p, p, 0.0),
            raised: mix(p, t, if day { 0.075 } else { 0.075 }),
            hover: mix(p, t, 0.15),
            line: mix(p, t, 0.11),
            text: mix(t, t, 0.0),
            dim: mix(p, t, if day { 0.62 } else { 0.58 }),
            deep: if day { mix(p, t, 0.05) } else { mix(s.back, [0; 3], 0.25) },
            round: s.round as u8,
            light: day,
        }
    }
}
static NOW: RwLock<Palette> = RwLock::new(Palette::blank());
pub fn pal() -> Palette {
    *NOW.read().unwrap()
}

/// `more` are fonts for scripts that Inter does not have.
pub fn fonts(ctx: &egui::Context, more: &[(String, FontData)]) {
    let mut f = FontDefinitions::default();
    f.font_data.insert("inter".into(), Arc::new(FontData::from_static(include_bytes!("../../assets/Inter.ttf"))));
    f.families.get_mut(&FontFamily::Proportional).unwrap().insert(0, "inter".into());
    f.font_data.insert("icons".into(), Arc::new(FontData::from_static(include_bytes!("../../assets/icons.ttf"))));
    f.families.insert(FontFamily::Name("icons".into()), vec!["icons".into()]);
    for (n, d) in more {
        f.font_data.insert(n.clone(), Arc::new(d.clone()));
        f.families.values_mut().for_each(|v| v.push(n.clone()));
    }
    ctx.set_fonts(f);
}
pub fn apply(ctx: &egui::Context) {
    fonts(ctx, &[]);
    dress(ctx, &crate::settings::Settings::load().skin);
}
pub fn dress(ctx: &egui::Context, s: &Skin) {
    let p = Palette::of(s);
    *NOW.write().unwrap() = p;
    let which = if p.light { egui::Theme::Light } else { egui::Theme::Dark };
    ctx.set_theme(which);
    let mut v = if p.light { egui::Visuals::light() } else { egui::Visuals::dark() };
    v.panel_fill = p.bg;
    v.window_fill = p.panel;
    v.window_stroke = Stroke::new(1.0, p.line);
    v.window_corner_radius = CornerRadius::same(12);
    v.menu_corner_radius = CornerRadius::same(10);
    v.extreme_bg_color = p.deep;
    v.text_edit_bg_color = Some(p.deep);
    v.override_text_color = Some(p.text);
    v.selection.bg_fill = p.accent.gamma_multiply(0.75);
    v.selection.stroke = Stroke::new(1.0, p.on);
    v.hyperlink_color = p.accent;
    for (w, c) in [(&mut v.widgets.inactive, p.raised), (&mut v.widgets.hovered, p.hover), (&mut v.widgets.active, p.hover), (&mut v.widgets.open, p.hover)] {
        w.bg_fill = c;
        w.weak_bg_fill = c;
        w.bg_stroke = Stroke::NONE;
        w.corner_radius = CornerRadius::same(p.round);
        w.expansion = 0.0;
    }
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, p.line);
    ctx.set_visuals_of(which, v);
    ctx.set_zoom_factor(s.scale.clamp(0.8, 1.6));
    ctx.global_style_mut(|s| {
        s.spacing.button_padding = vec2(10.0, 5.0);
        s.spacing.item_spacing = vec2(8.0, 8.0);
        s.spacing.interact_size.y = 26.0;
        s.spacing.menu_margin = egui::Margin::same(6);
        s.interaction.selectable_labels = false;
        s.interaction.tooltip_delay = 0.35;
        for (t, sz) in [(egui::TextStyle::Body, 13.0), (egui::TextStyle::Button, 13.0), (egui::TextStyle::Small, 11.0)] {
            if let Some(f) = s.text_styles.get_mut(&t) {
                f.size = sz;
            }
        }
    });
    ctx.request_repaint();
}

// ---- icons -----------------------------------------------------------------

pub fn icon_font(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("icons".into()))
}
pub fn icon(name: &str, size: f32) -> RichText {
    RichText::new(name).font(icon_font(size))
}
/// Its name for screen readers, and a tip with the same words.
fn named(r: Response, tip: &str) -> Response {
    let tip = keyed(tip);
    let t = tip.clone();
    r.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Button, true, &t));
    if tip.is_empty() { r } else { r.on_hover_text(tip) }
}
/// A square button with a picture on it.
pub fn icon_button(ui: &mut Ui, i: &str, tip: &str) -> Response {
    icon_toggle(ui, i, tip, false)
}
pub fn icon_toggle(ui: &mut Ui, i: &str, tip: &str, on: bool) -> Response {
    icon_sized(ui, i, tip, on, vec2(30.0, 28.0), 16.0)
}
pub fn icon_sized(ui: &mut Ui, i: &str, tip: &str, on: bool, size: Vec2, font: f32) -> Response {
    let p = pal();
    let (r, resp) = ui.allocate_exact_size(size, Sense::click());
    let live = ui.is_enabled();
    let fill = if on { p.accent.gamma_multiply(0.22) } else if resp.hovered() && live { p.hover } else { Color32::TRANSPARENT };
    ui.painter().rect_filled(r, p.round as f32, fill);
    let c = if !live { p.dim.gamma_multiply(0.45) } else if on { p.accent } else if resp.hovered() { p.text } else { p.text.gamma_multiply(0.82) };
    ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, i, icon_font(font), c);
    named(resp, tip)
}
/// A picture with its name below, for the tool strip and the side rail.
pub fn tool(ui: &mut Ui, i: &str, label: &str, tip: &str, on: bool, size: Vec2) -> Response {
    let p = pal();
    let (r, resp) = ui.allocate_exact_size(size, Sense::click());
    let live = ui.is_enabled();
    let fill = if on { p.accent.gamma_multiply(0.18) } else if resp.hovered() && live { p.hover } else { Color32::TRANSPARENT };
    ui.painter().rect_filled(r, p.round as f32 + 1.0, fill);
    let fade = |c: Color32| if live { c } else { c.gamma_multiply(0.4) };
    ui.painter().text(r.center() - vec2(0.0, 8.0), egui::Align2::CENTER_CENTER, i, icon_font(18.0), fade(if on { p.accent } else { p.text }));
    ui.painter().text(r.center() + vec2(0.0, 12.0), egui::Align2::CENTER_CENTER, label, FontId::proportional(10.5), fade(if on { p.accent } else { p.dim }));
    named(resp, if tip.is_empty() { label } else { tip })
}
/// Picture and words in one button.
pub fn button(ui: &mut Ui, i: &str, s: &str) -> Response {
    let p = pal();
    ui.add(egui::Button::new((icon(i, 14.0).color(p.text.gamma_multiply(0.85)), s)))
}
pub fn wide_button(ui: &mut Ui, i: &str, s: &str) -> Response {
    let w = ui.available_width();
    ui.add(egui::Button::new((icon(i, 14.0), s)).min_size(vec2(w, 30.0)))
}
/// Shortcuts as this computer writes them: a Mac has Cmd and Option.
pub fn keyed(s: &str) -> String {
    if cfg!(target_os = "macos") { s.replace("Ctrl+Alt+", "Control+Option+").replace("Ctrl+", "Cmd+") } else { s.into() }
}
pub fn menu_item(ui: &mut Ui, i: &str, s: &str, key: &str) -> Response {
    let p = pal();
    let mut b = egui::Button::new((icon(i, 14.0).color(p.dim), s)).fill(Color32::TRANSPARENT).min_size(vec2(190.0, 28.0));
    if !key.is_empty() {
        b = b.shortcut_text(RichText::new(keyed(key)).small().color(p.dim));
    }
    ui.add(b)
}

// ---- words and rows --------------------------------------------------------

pub fn primary(ui: &mut Ui, s: &str) -> Response {
    let p = pal();
    ui.add(egui::Button::new(RichText::new(s).strong().color(p.on)).fill(p.accent).min_size(vec2(72.0, 30.0)))
}
pub fn primary_icon(ui: &mut Ui, i: &str, s: &str) -> Response {
    let p = pal();
    ui.add(egui::Button::new((icon(i, 15.0).color(p.on), RichText::new(s).strong().color(p.on))).fill(p.accent).min_size(vec2(72.0, 30.0)))
}
/// The name of a side panel.
pub fn title(ui: &mut Ui, i: &str, s: &str) {
    ui.horizontal(|ui| {
        ui.label(icon(i, 17.0).color(pal().accent));
        ui.label(RichText::new(s).size(16.0).strong());
    });
}
pub fn heading(ui: &mut Ui, s: &str) {
    ui.add_space(8.0);
    ui.label(RichText::new(s).size(12.0).color(pal().text.gamma_multiply(0.9)).strong());
}
pub fn note(ui: &mut Ui, s: impl Into<String>) {
    ui.label(RichText::new(s).small().color(pal().dim));
}
/// Row of exclusive choices sharing the width.
pub fn choice<T: PartialEq + Copy>(ui: &mut Ui, v: &mut T, all: &[(T, &str)]) -> bool {
    segments(ui, v, all)
}
/// The same with pictures; the words become tips.
pub fn choice_icons<T: PartialEq + Copy>(ui: &mut Ui, v: &mut T, all: &[(T, &str, &str)]) -> bool {
    let p = pal();
    let h = 46.0;
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::hover());
    let gap = 5.0;
    let w = (r.width() - gap * (all.len() - 1) as f32) / all.len() as f32;
    let mut hit = false;
    for (k, (x, i, l)) in all.iter().enumerate() {
        let q = Rect::from_min_size(pos2(r.left() + k as f32 * (w + gap), r.top()), vec2(w, h));
        let resp = ui.interact(q, ui.scope_id().with((r.top() as i32, k, l)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
        let on = *v == *x;
        ui.painter().rect_filled(q, p.round as f32, if on { p.accent.gamma_multiply(0.16) } else if resp.hovered() { p.hover } else { p.raised });
        if on {
            ui.painter().rect_stroke(q, p.round as f32, Stroke::new(1.5, p.accent), StrokeKind::Inside);
        }
        let c = if on { p.accent } else { p.text };
        ui.painter().text(q.center() - vec2(0.0, 7.0), egui::Align2::CENTER_CENTER, *i, icon_font(17.0), c);
        ui.painter().text(q.center() + vec2(0.0, 13.0), egui::Align2::CENTER_CENTER, *l, FontId::proportional(10.0), if on { p.accent } else { p.dim });
        let name = l.to_string();
        resp.widget_info(move || egui::WidgetInfo::selected(egui::Role::RadioButton, true, on, &name));
        if resp.clicked() && !on {
            *v = *x;
            hit = true;
        }
    }
    hit
}
fn segments<T: PartialEq + Copy>(ui: &mut Ui, v: &mut T, all: &[(T, &str)]) -> bool {
    let p = pal();
    let mut hit = false;
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::hover());
    ui.painter().rect_filled(r, p.round as f32 + 1.0, p.deep);
    let inner = r.shrink(3.0);
    let w = inner.width() / all.len() as f32;
    for (k, (x, l)) in all.iter().enumerate() {
        let q = Rect::from_min_size(pos2(inner.left() + k as f32 * w, inner.top()), vec2(w, inner.height()));
        let resp = ui.interact(q, ui.scope_id().with((r.top() as i32, k, l)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
        let on = *v == *x;
        if on {
            ui.painter().rect_filled(q, p.round as f32 - 1.0, if p.light { Color32::WHITE } else { p.hover });
        }
        let c = if on || resp.hovered() { p.text } else { p.dim };
        ui.painter().text(q.center(), egui::Align2::CENTER_CENTER, *l, FontId::proportional(12.0), c);
        let name = l.to_string();
        resp.widget_info(move || egui::WidgetInfo::selected(egui::Role::RadioButton, true, on, &name));
        if resp.clicked() && !on {
            *v = *x;
            hit = true;
        }
    }
    hit
}
pub fn switch(ui: &mut Ui, on: &mut bool) -> Response {
    let p = pal();
    let (r, mut resp) = ui.allocate_exact_size(vec2(34.0, 19.0), Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, *on, ""));
    let k = ui.ctx().animate_bool(resp.id, *on);
    let c = egui::lerp(egui::Rgba::from(p.hover)..=egui::Rgba::from(p.accent), k);
    ui.painter().rect_filled(r, 9.5, c);
    ui.painter().circle_filled(pos2(egui::lerp(r.left() + 9.5..=r.right() - 9.5, k), r.center().y), 7.0, Color32::WHITE);
    resp
}
/// A line of words with a switch at the end of it.
pub fn toggle(ui: &mut Ui, on: &mut bool, s: &str) -> Response {
    let p = pal();
    let (r, mut resp) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    let (now, name) = (*on, s.to_string());
    resp.widget_info(move || egui::WidgetInfo::selected(egui::Role::CheckBox, true, now, &name));
    let live = ui.is_enabled();
    let k = ui.ctx().animate_bool(resp.id, *on);
    ui.painter().with_clip_rect(Rect::from_min_max(r.min, pos2(r.right() - 38.0, r.bottom())).intersect(ui.clip_rect())).text(r.left_center(), egui::Align2::LEFT_CENTER, s, FontId::proportional(13.0), if live { p.text } else { p.dim });
    let q = Rect::from_center_size(pos2(r.right() - 16.0, r.center().y), vec2(30.0, 17.0));
    let c = egui::Rgba::from(p.hover) * (1.0 - k) + egui::Rgba::from(p.accent) * k;
    ui.painter().rect_filled(q, 8.5, Color32::from(c).gamma_multiply(if live { 1.0 } else { 0.4 }));
    ui.painter().circle_filled(pos2(egui::lerp(q.left() + 8.5..=q.right() - 8.5, k), q.center().y), 6.0, Color32::WHITE);
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

/// What a slider counts in.
#[derive(Clone, Copy, PartialEq)]
pub enum Unit {
    Percent,
    Seconds,
    Degrees,
    Plain,
}
/// The name in front of a control, always equally wide so that they line up.
pub fn side_label(ui: &mut Ui, text: &str) {
    ui.allocate_ui_with_layout(vec2(78.0, 24.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
        ui.set_min_width(78.0);
        ui.label(RichText::new(text).size(12.5).color(pal().dim));
    });
}
/// Name, track and value in one line. The value can be dragged or typed.
pub fn slide(ui: &mut Ui, name: &str, v: &mut f64, range: RangeInclusive<f64>, unit: Unit) -> bool {
    let p = pal();
    let mut hit = false;
    ui.horizontal(|ui| {
        side_label(ui, name);
        let w = (ui.available_width() - 56.0).max(40.0);
        let (r, mut resp) = ui.allocate_exact_size(vec2(w, 24.0), Sense::click_and_drag());
        let (lo, hi) = (*range.start(), *range.end());
        let line = r.shrink2(vec2(7.0, 0.0));
        if let Some(q) = resp.interact_pointer_pos() {
            let k = ((q.x - line.left()) / line.width()).clamp(0.0, 1.0) as f64;
            let mut to = lo + (hi - lo) * k;
            // The middle of a scale that goes both ways is easy to hit.
            if lo < 0.0 && to.abs() < (hi - lo) * 0.02 {
                to = 0.0;
            }
            let step = match unit { Unit::Percent => 0.01, Unit::Seconds => 0.05, Unit::Degrees => 1.0, Unit::Plain => 0.0 };
            if step > 0.0 && hi - lo > step * 20.0 {
                to = (to / step).round() * step;
            }
            if to != *v {
                *v = to.clamp(lo, hi);
                resp.mark_changed();
                hit = true;
            }
        }
        let (n, x) = (name.to_string(), *v);
        resp.widget_info(move || egui::WidgetInfo::slider(true, x, &n));
        let at = |v: f64| line.left() + line.width() * ((v.clamp(lo, hi) - lo) / (hi - lo)) as f32;
        let (x, zero) = (at(*v), at(0f64.clamp(lo, hi)));
        let y = r.center().y;
        let bar = |a: f32, b: f32| Rect::from_min_max(pos2(a, y - 2.0), pos2(b, y + 2.0));
        ui.painter().rect_filled(bar(line.left(), line.right()), 2.0, p.hover);
        ui.painter().rect_filled(bar(x.min(zero), x.max(zero)), 2.0, p.accent);
        let big = resp.hovered() || resp.dragged();
        ui.painter().circle(pos2(x, y), if big { 7.0 } else { 6.0 }, Color32::WHITE, Stroke::new(1.0, Color32::from_black_alpha(70)));
        let d = egui::DragValue::new(v).range(range);
        let d = match unit {
            Unit::Percent => d.speed(0.004).custom_formatter(|v, _| format!("{:.0}%", v * 100.0)).custom_parser(|s| s.trim_end_matches('%').trim().parse::<f64>().ok().map(|v| v / 100.0)),
            Unit::Seconds => d.speed(0.02).max_decimals(2).suffix(" s"),
            Unit::Degrees => d.speed(0.2).max_decimals(0).suffix("°"),
            Unit::Plain => d.speed(0.05).max_decimals(1),
        };
        hit |= ui.scope(|ui| {
            ui.spacing_mut().button_padding = vec2(4.0, 2.0);
            ui.spacing_mut().interact_size = vec2(48.0, 22.0);
            ui.add(d).changed()
        }).inner;
    });
    hit
}
/// A colour with its name in front.
pub fn colour(ui: &mut Ui, name: &str, c: &mut Rgb) -> bool {
    ui.horizontal(|ui| {
        side_label(ui, name);
        ui.spacing_mut().interact_size = vec2(46.0, 22.0);
        ui.color_edit_button_srgb(c).changed()
    }).inner
}
/// A box that can be chosen; `paint` draws what is in it.
pub fn tile(ui: &mut Ui, size: Vec2, on: bool, tip: &str, paint: impl FnOnce(&egui::Painter, Rect)) -> Response {
    let p = pal();
    let (r, resp) = ui.allocate_exact_size(size, Sense::click());
    if ui.is_rect_visible(r) {
        paint(&ui.painter_at(r), r);
        if on {
            ui.painter().rect_stroke(r, 7.0, Stroke::new(2.0, p.accent), StrokeKind::Outside);
        } else if resp.hovered() {
            ui.painter().rect_stroke(r, 7.0, Stroke::new(1.5, p.text.gamma_multiply(0.7)), StrokeKind::Outside);
        }
    }
    named(resp, tip).on_hover_cursor(CursorIcon::PointingHand)
}
/// A smooth run of colours from the upper left to the lower right corner.
pub fn blend(p: &egui::Painter, r: Rect, a: Rgb, b: Rgb, round: f32) {
    let path = outline(r, round);
    let mut m = egui::Mesh::default();
    m.colored_vertex(r.center(), mix(a, b, 0.5));
    for q in &path {
        let k = ((q.x - r.left()) / r.width() + (q.y - r.top()) / r.height()) / 2.0;
        m.colored_vertex(*q, mix(a, b, k.clamp(0.0, 1.0)));
    }
    fan(&mut m, path.len() as u32);
    p.add(egui::Shape::mesh(m));
}
/// Four colours, one in each corner.
pub fn blend4(p: &egui::Painter, r: Rect, c: [Rgb; 4], round: f32) {
    let at = |x: f32, y: f32| {
        let (t, b) = (mix(c[0], c[1], x), mix(c[2], c[3], x));
        mix([t.r(), t.g(), t.b()], [b.r(), b.g(), b.b()], y)
    };
    let path = outline(r, round);
    let mut m = egui::Mesh::default();
    m.colored_vertex(r.center(), at(0.5, 0.5));
    for q in &path {
        m.colored_vertex(*q, at(((q.x - r.left()) / r.width()).clamp(0.0, 1.0), ((q.y - r.top()) / r.height()).clamp(0.0, 1.0)));
    }
    fan(&mut m, path.len() as u32);
    p.add(egui::Shape::mesh(m));
}
fn fan(m: &mut egui::Mesh, n: u32) {
    for i in 0..n {
        m.add_triangle(0, 1 + i, 1 + (i + 1) % n);
    }
}
fn outline(r: Rect, round: f32) -> Vec<egui::Pos2> {
    let o = round.min(r.width() / 2.0).min(r.height() / 2.0);
    let mids = [(r.right() - o, r.top() + o, -90.0), (r.right() - o, r.bottom() - o, 0.0), (r.left() + o, r.bottom() - o, 90.0), (r.left() + o, r.top() + o, 180.0f32)];
    mids.into_iter().flat_map(|(x, y, from)| (0..=6).map(move |k| { let a = (from + k as f32 * 15.0).to_radians(); pos2(x + o * a.cos(), y + o * a.sin()) })).collect()
}

pub fn meter(ui: &mut Ui, level: f32) {
    let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 5.0), Sense::hover());
    paint_meter(ui.painter(), r, level);
}
pub fn paint_meter(p: &egui::Painter, r: Rect, level: f32) {
    p.rect_filled(r, 2.5, pal().hover);
    // -60 dB .. 0 dB
    let k = (1.0 + 20.0 * level.max(1e-5).log10() / 60.0).clamp(0.0, 1.0);
    let c = if level > 0.97 { BAD } else if k > 0.85 { Color32::from_rgb(240, 190, 70) } else { GOOD };
    p.rect_filled(Rect::from_min_size(r.min, vec2(r.width() * k, r.height())), 2.5, c);
}
/// The timeline Z.
pub fn logo(ui: &mut Ui) {
    let (r, _) = ui.allocate_exact_size(vec2(20.0, 20.0), Sense::hover());
    let (hard, soft) = (Color32::from_rgb(255, 92, 66), Color32::from_rgb(255, 156, 134));
    let k = r.width() / 256.0;
    for (x, y, w, c) in [(32.0, 17.0, 192.0, hard), (122.0, 63.0, 96.0, soft), (80.0, 109.0, 96.0, soft), (38.0, 155.0, 96.0, soft), (32.0, 201.0, 192.0, hard)] {
        ui.painter().rect_filled(Rect::from_min_size(r.min + vec2(x, y) * k, vec2(w, 38.0) * k), 11.0 * k, c);
    }
}
/// The round button in the middle of the transport.
pub fn play_button(ui: &mut Ui, playing: bool) -> Response {
    let p = pal();
    let (r, resp) = ui.allocate_exact_size(vec2(36.0, 36.0), Sense::click());
    ui.painter().circle_filled(r.center(), if resp.hovered() { 18.0 } else { 17.0 }, p.accent);
    ui.painter().text(r.center() + vec2(if playing { 0.0 } else { 1.0 }, 0.0), egui::Align2::CENTER_CENTER, if playing { icons::PAUSE } else { icons::PLAY }, icon_font(16.0), p.on);
    resp
}
/// A colour with quick choices behind it: the channel's own colours and a few that always work.
pub fn swatches(ui: &mut Ui, name: &str, c: &mut Rgb, more: &[Rgb]) -> bool {
    let mut hit = false;
    ui.horizontal(|ui| {
        side_label(ui, name);
        ui.spacing_mut().item_spacing.x = 5.0;
        let own = ui.spacing().interact_size;
        ui.spacing_mut().interact_size = vec2(36.0, 22.0);
        hit = ui.color_edit_button_srgb(c).changed();
        ui.spacing_mut().interact_size = own;
        let mut seen: Vec<Rgb> = vec![];
        for x in more.iter().chain(&[[255; 3], [20, 22, 28], [255, 214, 10], [58, 184, 112], [64, 156, 255], [255, 64, 64]]) {
            if seen.contains(x) || seen.len() == 6 {
                continue;
            }
            seen.push(*x);
            let (r, resp) = ui.allocate_exact_size(vec2(18.0, 22.0), Sense::click());
            let col = Color32::from_rgb(x[0], x[1], x[2]);
            ui.painter().circle(r.center(), if resp.hovered() { 9.0 } else { 8.0 }, col, Stroke::new(if *x == *c { 2.0 } else { 1.0 }, if *x == *c { pal().accent } else { pal().line }));
            if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                *c = *x;
                hit = true;
            }
        }
    });
    hit
}
