use egui::{Color32, CornerRadius, FontData, FontDefinitions, FontFamily, Response, RichText, Stroke, Ui, Vec2, vec2};
use std::sync::Arc;

pub const ACCENT: Color32 = Color32::from_rgb(255, 92, 66);
pub const BG: Color32 = Color32::from_rgb(17, 18, 22);
pub const PANEL: Color32 = Color32::from_rgb(25, 27, 33);
pub const RAISED: Color32 = Color32::from_rgb(40, 43, 52);
pub const LINE: Color32 = Color32::from_rgb(48, 51, 61);
pub const TEXT: Color32 = Color32::from_rgb(236, 237, 241);
pub const DIM: Color32 = Color32::from_rgb(152, 156, 170);
pub const BAD: Color32 = Color32::from_rgb(140, 38, 38);
pub const GOOD: Color32 = Color32::from_rgb(74, 201, 126);

/// `more` are fonts for scripts that Inter does not have.
pub fn fonts(ctx: &egui::Context, more: &[(String, FontData)]) {
    let mut f = FontDefinitions::default();
    f.font_data.insert("inter".into(), Arc::new(FontData::from_static(include_bytes!("../../assets/Inter.ttf"))));
    f.families.get_mut(&FontFamily::Proportional).unwrap().insert(0, "inter".into());
    for (n, d) in more {
        f.font_data.insert(n.clone(), Arc::new(d.clone()));
        f.families.values_mut().for_each(|v| v.push(n.clone()));
    }
    ctx.set_fonts(f);
}
pub fn apply(ctx: &egui::Context) {
    fonts(ctx, &[]);
    ctx.set_theme(egui::Theme::Dark);
    let mut v = egui::Visuals::dark();
    v.panel_fill = BG;
    v.window_fill = PANEL;
    v.window_stroke = Stroke::new(1.0, LINE);
    v.window_corner_radius = CornerRadius::same(10);
    v.extreme_bg_color = Color32::from_rgb(13, 14, 17);
    v.override_text_color = Some(TEXT);
    v.selection.bg_fill = ACCENT.gamma_multiply(0.75);
    v.selection.stroke = Stroke::new(1.0, TEXT);
    v.hyperlink_color = ACCENT;
    for (w, c) in [(&mut v.widgets.inactive, RAISED), (&mut v.widgets.hovered, Color32::from_rgb(54, 58, 70)), (&mut v.widgets.active, Color32::from_rgb(66, 70, 84)), (&mut v.widgets.open, RAISED)] {
        w.bg_fill = c;
        w.weak_bg_fill = c;
        w.bg_stroke = Stroke::NONE;
        w.corner_radius = CornerRadius::same(6);
        w.expansion = 0.0;
    }
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, LINE);
    ctx.set_visuals_of(egui::Theme::Dark, v);
    ctx.global_style_mut(|s| {
        s.spacing.button_padding = vec2(10.0, 5.0);
        s.spacing.item_spacing = vec2(8.0, 7.0);
        s.spacing.interact_size.y = 26.0;
        s.spacing.slider_width = 104.0;
        s.interaction.selectable_labels = false;
        for (t, sz) in [(egui::TextStyle::Body, 13.5), (egui::TextStyle::Button, 13.5), (egui::TextStyle::Small, 11.5)] {
            if let Some(f) = s.text_styles.get_mut(&t) {
                f.size = sz;
            }
        }
    });
}

pub fn primary(ui: &mut Ui, s: &str) -> Response {
    ui.add(egui::Button::new(RichText::new(s).strong().color(Color32::WHITE)).fill(ACCENT).min_size(vec2(72.0, 28.0)))
}
pub fn tab(ui: &mut Ui, on: bool, s: &str) -> Response {
    let t = RichText::new(s).size(14.0).color(if on { TEXT } else { DIM });
    ui.add(egui::Button::new(t).fill(if on { RAISED } else { Color32::TRANSPARENT }).min_size(vec2(64.0, 28.0)))
}
pub fn heading(ui: &mut Ui, s: &str) {
    ui.add_space(6.0);
    ui.label(RichText::new(s).size(11.5).color(DIM).strong());
}
/// Row of exclusive choices sharing the width.
pub fn choice<T: PartialEq + Copy>(ui: &mut Ui, v: &mut T, all: &[(T, &str)]) -> bool {
    let mut hit = false;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        ui.spacing_mut().button_padding.x = 2.0;
        let w = (ui.available_width() - 4.0 * (all.len() - 1) as f32) / all.len() as f32;
        for (x, l) in all {
            let on = *v == *x;
            let b = egui::Button::new(RichText::new(*l).color(if on { Color32::WHITE } else { TEXT })).fill(if on { ACCENT.gamma_multiply(0.85) } else { RAISED });
            if ui.add_sized(vec2(w, 27.0), b).clicked() && !on {
                *v = *x;
                hit = true;
            }
        }
    });
    hit
}
pub fn switch(ui: &mut Ui, on: &mut bool) -> Response {
    let (r, mut resp) = ui.allocate_exact_size(vec2(34.0, 19.0), egui::Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, *on, ""));
    let k = ui.ctx().animate_bool(resp.id, *on);
    let c = egui::lerp(egui::Rgba::from(LINE)..=egui::Rgba::from(ACCENT), k);
    ui.painter().rect_filled(r, 9.5, c);
    ui.painter().circle_filled(egui::pos2(egui::lerp(r.left() + 9.5..=r.right() - 9.5, k), r.center().y), 7.0, Color32::WHITE);
    resp
}
pub fn meter(ui: &mut Ui, level: f32) {
    let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 6.0), egui::Sense::hover());
    ui.painter().rect_filled(r, 3.0, LINE);
    // -60 dB .. 0 dB
    let k = (1.0 + 20.0 * level.max(1e-5).log10() / 60.0).clamp(0.0, 1.0);
    let c = if level > 0.97 { ACCENT } else if k > 0.85 { Color32::from_rgb(240, 190, 70) } else { GOOD };
    ui.painter().rect_filled(egui::Rect::from_min_size(r.min, vec2(r.width() * k, r.height())), 3.0, c);
}
/// The timeline Z.
pub fn logo(ui: &mut Ui) {
    let (r, _) = ui.allocate_exact_size(egui::vec2(20.0, 20.0), egui::Sense::hover());
    let soft = Color32::from_rgb(255, 156, 134);
    let k = r.width() / 256.0;
    for (x, y, w, c) in [(32.0, 17.0, 192.0, ACCENT), (122.0, 63.0, 96.0, soft), (80.0, 109.0, 96.0, soft), (38.0, 155.0, 96.0, soft), (32.0, 201.0, 192.0, ACCENT)] {
        ui.painter().rect_filled(egui::Rect::from_min_size(r.min + egui::vec2(x, y) * k, egui::vec2(w, 38.0) * k), 11.0 * k, c);
    }
}
pub fn play_button(ui: &mut Ui, playing: bool) -> Response {
    let (r, resp) = ui.allocate_exact_size(vec2(34.0, 28.0), egui::Sense::click());
    let (p, c) = (ui.painter(), r.center());
    p.rect_filled(r, 6.0, if resp.hovered() { ACCENT } else { ACCENT.gamma_multiply(0.85) });
    if playing {
        for x in [-4.0, 4.0] {
            p.rect_filled(egui::Rect::from_center_size(c + vec2(x, 0.0), vec2(4.0, 13.0)), 1.0, Color32::WHITE);
        }
    } else {
        p.add(egui::Shape::convex_polygon(vec![c + vec2(-5.0, -7.0), c + vec2(7.0, 0.0), c + vec2(-5.0, 7.0)], Color32::WHITE, Stroke::NONE));
    }
    resp
}
