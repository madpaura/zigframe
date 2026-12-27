//! The panels for one clip or one thing on top of it, for the camera, and for the mouse.
use super::*;
use egui::{Color32, RichText, Sense, Stroke, Ui, vec2};

/// A text that is ready to use.
struct Ready {
    name: &'static str,
    style: TextStyle,
    at: (f64, f64),
    size: f64,
    /// Strength of the plate behind it.
    plate: Option<f64>,
    /// The plate has the channel's colour.
    loud: bool,
    outline: f64,
    anim: Anim,
    upper: bool,
}
const TEXTS: [Ready; 8] = [
    Ready { name: "Title", style: TextStyle::Title, at: (0.5, 0.5), size: 0.1, plate: None, loud: false, outline: 0.0, anim: Anim::Fade, upper: false },
    Ready { name: "Name tag", style: TextStyle::LowerThird, at: (0.06, 0.84), size: 0.05, plate: Some(0.78), loud: false, outline: 0.0, anim: Anim::Slide, upper: false },
    Ready { name: "Caption", style: TextStyle::Caption, at: (0.5, 0.9), size: 0.045, plate: Some(0.78), loud: false, outline: 0.0, anim: Anim::Fade, upper: false },
    Ready { name: "Badge", style: TextStyle::Title, at: (0.5, 0.12), size: 0.05, plate: Some(1.0), loud: true, outline: 0.0, anim: Anim::Pop, upper: false },
    Ready { name: "HOOK", style: TextStyle::Title, at: (0.5, 0.3), size: 0.14, plate: None, loud: false, outline: 0.1, anim: Anim::Pop, upper: true },
    Ready { name: "Chapter", style: TextStyle::LowerThird, at: (0.06, 0.16), size: 0.07, plate: Some(1.0), loud: true, outline: 0.0, anim: Anim::Slide, upper: false },
    Ready { name: "Typing…", style: TextStyle::Title, at: (0.5, 0.5), size: 0.07, plate: Some(0.9), loud: false, outline: 0.0, anim: Anim::Type, upper: false },
    Ready { name: "Word by word", style: TextStyle::Title, at: (0.5, 0.5), size: 0.09, plate: None, loud: false, outline: 0.0, anim: Anim::Words, upper: false },
];
/// The plain title in the channel's colours.
pub(super) fn new_text(b: &Brand) -> Kind {
    Kind::Text { text: "Your title".into(), style: TextStyle::Title, x: 0.5, y: 0.5, size: 0.1, color: b.text, backing: false, look: TextLook { font: b.font.clone(), ..Default::default() } }
}
/// A shape at a size that makes sense, around a middle. `n` is the number of a step.
pub(super) fn new_shape(form: Form, (cx, cy): (f64, f64), ratio: f64, color: [u8; 3], n: u32) -> Kind {
    let (w, h) = match form {
        Form::Arrow | Form::Line => (0.15, -0.15),
        Form::Box | Form::Ellipse => (0.3, 0.25),
        Form::Marker => (0.3, 0.06),
        Form::Step => (0.09 / ratio.max(1.0), 0.09 * ratio.min(1.0)),
    };
    Kind::Shape { form, x: cx - w / 2.0, y: cy - h / 2.0, w, h, color: if form == Form::Marker { [255, 225, 40] } else { color }, width: 0.012, fill: false, n, pinned: true }
}

fn gain(ui: &mut Ui, l: &str, v: &mut f32) {
    let mut x = *v as f64;
    slide(ui, l, &mut x, 0.0..=2.0, Unit::Percent);
    *v = x as f32;
}
fn tune_panel(ui: &mut Ui, t: &mut Tune) {
    for (l, v) in [("Brightness", &mut t.light), ("Contrast", &mut t.contrast), ("Colour", &mut t.colour), ("Warmth", &mut t.warmth)] {
        slide(ui, l, v, -1.0..=1.0, Unit::Percent);
    }
    if *t != Tune::default() && button(ui, icons::ROTATE_CCW, "Reset colours").clicked() {
        *t = Tune::default();
    }
}
/// A part of a panel that can be folded away; it starts open when something in it was changed.
pub(super) fn fold(ui: &mut Ui, name: &str, open: bool, f: impl FnOnce(&mut Ui)) {
    let p = pal();
    ui.add_space(2.0);
    let id = ui.make_persistent_id(name);
    let mut st = egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), id, open);
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::click());
    let ink = if resp.hovered() { p.text } else { p.text.gamma_multiply(0.9) };
    ui.painter().text(r.left_center(), egui::Align2::LEFT_CENTER, name, egui::FontId::proportional(12.5), ink);
    ui.painter().text(r.right_center() - vec2(9.0, 0.0), egui::Align2::CENTER_CENTER, if st.is_open() { icons::CHEVRON_DOWN } else { icons::CHEVRON_RIGHT }, icon_font(15.0), p.dim);
    let (on, words) = (st.is_open(), name.to_string());
    resp.widget_info(move || egui::WidgetInfo::selected(egui::Role::Button, true, on, &words));
    if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
        st.toggle(ui);
    }
    st.show_body_unindented(ui, f);
}

impl App {
    pub(super) fn item_panel(&mut self, ui: &mut Ui) {
        match self.doc.as_ref().map(|d| d.sel) {
            Some(Sel::Overlay(id)) => self.overlay_panel(ui, id),
            Some(_) => self.clip_panel(ui),
            None => {}
        }
    }
    /// The selected clip, or the one under the playhead.
    fn current(&self) -> Option<usize> {
        let d = self.doc.as_ref()?;
        match d.sel {
            Sel::Clip(id) => d.p.clips.iter().position(|c| c.id == id),
            _ => d.p.clip_at(d.player.time()).map(|c| c.0),
        }
    }

    fn clip_panel(&mut self, ui: &mut Ui) {
        title(ui, icons::FILM, "Clip");
        let Some(i) = self.current() else { return note(ui, "Click a clip on the timeline to change it.") };
        let Some(d) = &mut self.doc else { return };
        let Some(m) = d.p.media(d.p.clips[i].media).cloned() else { return };
        ui.add(egui::Label::new(RichText::new(&m.name).small().color(pal().dim)).truncate());
        let (at, old) = (d.p.clip_start(i), d.p.clips[i].len());
        let c = &mut d.p.clips[i];
        if !m.still && !c.frozen() {
            heading(ui, "Speed");
            let mut s = (c.speed * 100.0).round() as i64;
            choice(ui, &mut s, &[(50, "½×"), (100, "1×"), (125, "1.25×"), (150, "1.5×"), (200, "2×"), (400, "4×")]);
            ui.horizontal(|ui| {
                side_label(ui, if c.ramp > 0.0 { "From" } else { "Exact" });
                ui.add(egui::DragValue::new(&mut s).speed(1.0).range(10..=1600).suffix("%"));
                if c.ramp > 0.0 {
                    ui.label(RichText::new("to").color(pal().dim));
                    let mut e = (c.ramp * 100.0).round() as i64;
                    ui.add(egui::DragValue::new(&mut e).speed(1.0).range(10..=1600).suffix("%"));
                    c.ramp = e as f64 / 100.0;
                }
            });
            c.speed = s as f64 / 100.0;
            let mut on = c.ramp > 0.0;
            if toggle(ui, &mut on, "Change speed along the way").changed() {
                c.ramp = if on { (c.speed * 2.0).min(8.0) } else { 0.0 };
            }
        }
        if c.frozen() {
            heading(ui, "Frozen picture");
            let mut len = c.len();
            slide(ui, "Length", &mut len, 0.2..=20.0, Unit::Seconds);
            c.src_out = c.src_in + len * c.speed;
        }
        if !c.frozen() && (m.mic.is_some() || m.system.is_some()) {
            heading(ui, "Sound");
            let mut on = !c.muted;
            toggle(ui, &mut on, "Play its sound");
            c.muted = !on;
            if on {
                gain(ui, "Volume", &mut c.volume);
            }
        }
        if i > 0 {
            heading(ui, "Transition from the clip before");
            choice_icons(ui, &mut c.join, &[(Join::Cut, icons::SCISSORS, "Cut"), (Join::Dissolve, icons::BLEND, "Dissolve"), (Join::Glide, icons::MOVE, "Glide"), (Join::Slide, icons::CHEVRONS_LEFT, "Slide")]);
            choice_icons(ui, &mut c.join, &[(Join::Wipe, icons::BLINDS, "Wipe"), (Join::Zoom, icons::ZOOM_IN, "Zoom"), (Join::Flash, icons::ZAP, "Flash")]);
            if c.join != Join::Cut {
                slide(ui, "Length", &mut c.join_len, 0.1..=3.0, Unit::Seconds);
            }
            if c.join == Join::Glide {
                note(ui, "The screen and the camera move from their old places to the new ones. Split a clip, then change the layout of the second part.");
            }
        }
        heading(ui, "Picture");
        choice(ui, &mut c.fill, &[(false, "Fit"), (true, "Fill")]);
        fold(ui, "Crop", c.crop != [0.0; 4], |ui| {
            for (k, l) in ["Left", "Top", "Right", "Bottom"].iter().enumerate() {
                slide(ui, l, &mut c.crop[k], 0.0..=0.45, Unit::Percent);
            }
        });
        fold(ui, "Colours", c.tune != Tune::default(), |ui| tune_panel(ui, &mut c.tune));
        fold(ui, "Fade from and to black", c.fade_in + c.fade_out > 0.0, |ui| {
            slide(ui, "In", &mut c.fade_in, 0.0..=2.0, Unit::Seconds);
            slide(ui, "Out", &mut c.fade_out, 0.0..=2.0, Unit::Seconds);
        });
        let new = d.p.clips[i].len();
        if (new - old).abs() > 1e-9 {
            d.p.stretch(at, at + old, new);
        }
        ui.add_space(8.0);
        if d.p.clips.len() > 1 && wide_button(ui, icons::COPY_PLUS, "Use crop and colours on every clip").clicked() {
            let c = d.p.clips[i].clone();
            d.p.clips.iter_mut().for_each(|x| (x.fill, x.crop, x.tune) = (c.fill, c.crop, c.tune));
        }
    }

    pub(super) fn camera_panel(&mut self, ui: &mut Ui) {
        title(ui, icons::CAMERA, "Camera");
        let Some(i) = self.current() else { return note(ui, "There is no clip here.") };
        let Some(d) = &mut self.doc else { return };
        let m = d.p.media(d.p.clips[i].media).cloned().unwrap_or_default();
        if m.camera.is_none() {
            ui.label(RichText::new("This clip was recorded without a camera.").color(pal().dim));
            return note(ui, "Switch the camera on before you record, and you can place it, cut out its background and change its shape here.");
        }
        if d.p.clips.len() > 1 {
            choice(ui, &mut d.every, &[(true, "Every clip"), (false, "Only this clip")]);
        }
        let ratio = d.p.aspect.ratio();
        let before = d.p.clips[i].clone();
        let c = &mut d.p.clips[i];
        heading(ui, "Layout");
        choice_icons(ui, &mut c.layout, &[(Layout::ScreenCam, icons::PICTURE_IN_PICTURE_2, "Both"), (Layout::Split, icons::COLUMNS_2, "Side"), (Layout::Screen, icons::MONITOR, "Screen"), (Layout::Camera, icons::USER_ROUND, "Me")]);
        if c.layout == Layout::ScreenCam {
            heading(ui, "Shape");
            choice_icons(ui, &mut c.cam_shape, &[(Shape::Circle, icons::CIRCLE, "Circle"), (Shape::Rounded, icons::SQUARE_ROUND_CORNER, "Rounded"), (Shape::Square, icons::SQUARE, "Square")]);
            if c.cam_shape != Shape::Circle {
                let mut k = (c.cam.ratio * 100.0).round() as i64;
                choice(ui, &mut k, &[(178, "16:9"), (133, "4:3"), (100, "1:1"), (75, "3:4"), (56, "9:16")]);
                c.cam.ratio = match k {
                    178 => 16.0 / 9.0,
                    133 => 4.0 / 3.0,
                    56 => 9.0 / 16.0,
                    k => k as f64 / 100.0,
                };
            }
            slide(ui, "Size", &mut c.cam_size, 0.08..=0.95, Unit::Percent);
            if c.cam_shape == Shape::Rounded {
                slide(ui, "Corners", &mut c.cam.round, 0.0..=0.5, Unit::Percent);
            }
            heading(ui, "Place");
            ui.horizontal(|ui| {
                place_grid(ui, c, ratio);
                ui.add_space(8.0);
                ui.vertical(|ui| {
                    for (l, v) in [("X", &mut c.cam_pos.0), ("Y", &mut c.cam_pos.1)] {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(l).color(pal().dim));
                            let mut k = *v * 100.0;
                            if ui.add(egui::DragValue::new(&mut k).speed(0.2).range(0.0..=100.0).max_decimals(1).suffix("%")).changed() {
                                *v = k / 100.0;
                            }
                        });
                    }
                });
            });
            note(ui, "Or drag the camera on the picture.");
            heading(ui, "Style");
            slide(ui, "Outline", &mut c.cam.border, 0.0..=0.08, Unit::Percent);
            if c.cam.border > 0.0 {
                swatches(ui, "Colour", &mut c.cam.border_color, &[d.p.brand.accent, d.p.brand.text]);
            }
            slide(ui, "Shadow", &mut c.cam.shadow, 0.0..=1.0, Unit::Percent);
            toggle(ui, &mut c.cam.shrink, "Smaller while zoomed in");
        }
        if c.layout != Layout::Screen {
            if !m.more_cams.is_empty() {
                heading(ui, "Which camera");
                let names: Vec<String> = (0..=m.more_cams.len()).map(|i| format!("{}", i + 1)).collect();
                choice(ui, &mut c.cam_no, &names.iter().enumerate().map(|(i, n)| (i, n.as_str())).collect::<Vec<_>>());
                note(ui, "Split the clip to change cameras along the way.");
            }
            heading(ui, "Background behind you");
            choice_icons(ui, &mut c.cam.behind, &[(Behind::Keep, icons::IMAGE, "Keep"), (Behind::Person, icons::USER_ROUND, "Remove"), (Behind::Green, icons::PIPETTE, "Green wall")]);
            if c.cam.behind != Behind::Keep {
                choice(ui, &mut c.cam.soften, &[(false, "See-through"), (true, "Blurred")]);
            }
            if c.cam.behind == Behind::Green {
                colour(ui, "Wall", &mut c.cam.green);
                slide(ui, "Reach", &mut c.cam.reach, 0.0..=1.0, Unit::Percent);
            }
            heading(ui, "Picture");
            slide(ui, "Zoom", &mut c.cam.zoom, 1.0..=3.0, Unit::Percent);
            toggle(ui, &mut c.cam.mirror, "Mirror");
            fold(ui, "Colours", c.cam.tune != Tune::default(), |ui| tune_panel(ui, &mut c.cam.tune));
        }
        let c = d.p.clips[i].clone();
        if d.every && c != before {
            let ids: Vec<Id> = d.p.media.iter().filter(|m| m.camera.is_some()).map(|m| m.id).collect();
            for x in d.p.clips.iter_mut().filter(|x| ids.contains(&x.media)) {
                (x.cam_shape, x.cam_size, x.cam_pos, x.cam) = (c.cam_shape, c.cam_size, c.cam_pos, c.cam.clone());
                // A layout that was chosen for a scene stays until the layout itself is changed.
                if c.layout != before.layout {
                    x.layout = c.layout;
                }
            }
        }
    }

    fn overlay_panel(&mut self, ui: &mut Ui, id: Id) {
        let Some(d) = &mut self.doc else { return };
        let ratio = d.p.aspect.ratio();
        let brand = d.p.brand.clone();
        let steps = d.p.overlays.iter().filter(|o| o.id != id).filter_map(|o| if let Kind::Shape { form: Form::Step, n, .. } = o.kind { Some(n) } else { None }).max().unwrap_or(0);
        let len = d.p.main_len();
        let Some(o) = d.p.overlays.iter_mut().find(|o| o.id == id) else { return d.sel = Sel::None };
        let (i, name) = timeline::face(&o.kind);
        title(ui, i, name);
        match &mut o.kind {
            Kind::Text { text, style, x, y, size, color, backing, look } => {
                ui.add(egui::TextEdit::multiline(text).desired_rows(2).desired_width(f32::INFINITY).font(egui::FontId::proportional(15.0)).margin(8.0));
                heading(ui, "Ready to use");
                let w = (ui.available_width() - 24.0) / 4.0;
                ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
                for row in TEXTS.chunks(4) {
                    ui.horizontal(|ui| {
                        for t in row {
                            let on = *style == t.style && look.anim == t.anim && (*size - t.size).abs() < 1e-6 && look.upper == t.upper;
                            let paint = |p: &egui::Painter, r: egui::Rect| {
                                p.rect_filled(r, 7.0, pal().deep);
                                let c = |c: [u8; 3]| Color32::from_rgb(c[0], c[1], c[2]);
                                let size = if t.size > 0.12 { 13.0 } else if t.name.len() > 8 { 8.5 } else { 10.5 };
                                let ink = if pal().light && t.plate.is_none() { pal().text } else { Color32::WHITE };
                                let g = p.layout_no_wrap(t.name.into(), egui::FontId::proportional(size), ink);
                                let q = egui::Rect::from_center_size(r.center(), g.size());
                                if t.plate.is_some() {
                                    p.rect_filled(q.expand2(vec2(5.0, 3.0)), 3.0, if t.loud { c(brand.accent) } else { Color32::from_rgb(50, 53, 62) });
                                }
                                p.galley(q.min, g, ink);
                            };
                            if tile(ui, vec2(w, 40.0), on, t.name, paint).clicked() {
                                (*style, *x, *y, *size, *backing) = (t.style, t.at.0, t.at.1, t.size, t.plate.is_some());
                                (look.anim, look.outline, look.upper) = (t.anim, t.outline, t.upper);
                                look.plate = if t.loud { brand.accent } else { TextLook::default().plate };
                                look.plate_alpha = t.plate.unwrap_or(0.78);
                            }
                        }
                    });
                }
                heading(ui, "Letters");
                slide(ui, "Size", size, 0.02..=0.4, Unit::Percent);
                swatches(ui, "Colour", color, &[brand.text, brand.accent]);
                text_look(ui, look, backing, &self.fonts, true, &brand);
                note(ui, "Drag it on the picture to move it.");
            }
            Kind::Image { x, y, w, opacity, .. } => {
                ui.horizontal(|ui| {
                    for (l, v) in [("Logo", (0.92, 0.1, 0.1)), ("Middle", (0.5, 0.5, 0.4)), ("Full screen", (0.5, 0.5, 1.0))] {
                        if ui.button(l).clicked() {
                            (*x, *y, *w) = v;
                        }
                    }
                });
                slide(ui, "Width", w, 0.02..=1.0, Unit::Percent);
                let mut x = *opacity as f64;
                slide(ui, "Opacity", &mut x, 0.0..=1.0, Unit::Percent);
                *opacity = x as f32;
            }
            Kind::Shape { form, x, y, w, h, color, width, fill, n, pinned } => {
                let old = *form;
                choice_icons(ui, form, &[(Form::Arrow, icons::ARROW_UP_RIGHT, "Arrow"), (Form::Line, icons::SLASH, "Line"), (Form::Step, icons::HASH, "Step")]);
                choice_icons(ui, form, &[(Form::Box, icons::SQUARE, "Box"), (Form::Ellipse, icons::CIRCLE, "Circle"), (Form::Marker, icons::HIGHLIGHTER, "Highlight")]);
                if old != *form {
                    let c = if old == Form::Marker && *color == [255, 225, 40] { brand.accent } else { *color };
                    if let Kind::Shape { x: nx, y: ny, w: nw, h: nh, color: nc, .. } = new_shape(*form, (*x + *w / 2.0, *y + *h / 2.0), ratio, c, 1) {
                        (*x, *y, *w, *h, *color) = (nx, ny, nw, nh, nc);
                    }
                    if *form == Form::Step {
                        *n = steps + 1;
                    }
                }
                ui.add_space(4.0);
                swatches(ui, "Colour", color, &[brand.accent, brand.text]);
                match form {
                    Form::Step => drop(ui.horizontal(|ui| {
                        side_label(ui, "Number");
                        ui.add(egui::DragValue::new(n).speed(0.1).range(0..=999));
                    })),
                    Form::Marker => {}
                    _ => drop(slide(ui, "Line", width, 0.002..=0.05, Unit::Percent)),
                }
                if matches!(form, Form::Box | Form::Ellipse) {
                    toggle(ui, fill, "Tint inside");
                }
                toggle(ui, pinned, "Move with the picture when it zooms");
                note(ui, "Drag it on the picture. The dot changes its size and direction.");
            }
            Kind::Zoom { scale, follow, ease, tilt, .. } => {
                slide(ui, "Amount", scale, 1.0..=5.0, Unit::Percent);
                choice_icons(ui, follow, &[(false, icons::MAP_PIN, "One place"), (true, icons::MOUSE_POINTER_2, "Follow the mouse")]);
                note(ui, if *follow { "The view glides after the mouse, and rests while the mouse stays near the middle." } else { "Drag the frame on the picture to choose where to look." });
                heading(ui, "Movement");
                choice(ui, ease, &[(Ease::Smooth, "Smooth"), (Ease::Quick, "Quick"), (Ease::Gentle, "Gentle"), (Ease::Even, "Even"), (Ease::Spring, "Springy")]);
                heading(ui, "Lean in space");
                slide(ui, "Sideways", &mut tilt.0, -35.0..=35.0, Unit::Degrees);
                slide(ui, "Back", &mut tilt.1, -35.0..=35.0, Unit::Degrees);
                if *tilt != (0.0, 0.0) && button(ui, icons::ROTATE_CCW, "Straight").clicked() {
                    *tilt = (0.0, 0.0);
                }
            }
            Kind::Blur { .. } => note(ui, "Drag the box over what you want to hide. Pull its corner to resize."),
            Kind::Audio { volume, fade_in, fade_out, duck, .. } => {
                gain(ui, "Volume", volume);
                slide(ui, "Fade in", fade_in, 0.0..=10.0, Unit::Seconds);
                slide(ui, "Fade out", fade_out, 0.0..=10.0, Unit::Seconds);
                toggle(ui, duck, "Lower it while someone talks");
            }
        }
        let (now, mut track) = (d.player.time(), false);
        if let Some((x, y)) = o.kind.place().map(|(x, y)| (*x, *y)) {
            heading(ui, "Moving");
            let mut on = !o.path.is_empty();
            if toggle(ui, &mut on, "Moves over time").changed() {
                o.path = if on { vec![[(now - o.start).clamp(0.0, o.dur), x, y]] } else { vec![] };
            }
            if on {
                note(ui, format!("{} stop{}. Move the playhead, then drag it to its next place.", o.path.len(), if o.path.len() == 1 { "" } else { "s" }));
            }
            if matches!(o.kind, Kind::Blur { .. }) {
                track = wide_button(ui, icons::FOCUS, "Follow what is under it").on_hover_text("Finds the same spot in every frame and keeps the blur on it, also while scrolling").clicked();
            }
        }
        heading(ui, "Time");
        ui.horizontal(|ui| {
            ui.label(RichText::new("Start").color(pal().dim));
            ui.add(egui::DragValue::new(&mut o.start).speed(0.05).range(0.0..=1e6).max_decimals(2).suffix(" s"));
            ui.label(RichText::new("Length").color(pal().dim));
            ui.add(egui::DragValue::new(&mut o.dur).speed(0.05).range(0.1..=1e6).max_decimals(2).suffix(" s"));
        });
        let sound = matches!(o.kind, Kind::Audio { .. });
        ui.add_space(6.0);
        let mut act = None;
        ui.horizontal(|ui| {
            if button(ui, icons::COPY_PLUS, "Duplicate").clicked() {
                act = Some("duplicate");
            }
            if !sound && button(ui, icons::EXPAND, "Whole video").on_hover_text("Show it from the start to the end").clicked() {
                o.path.iter_mut().for_each(|s| s[0] += o.start);
                (o.start, o.dur) = (0.0, len.max(0.5));
            }
            if icon_button(ui, icons::TRASH_2, "Delete").clicked() {
                act = Some("delete");
            }
        });
        if track {
            self.track(id);
        }
        if let Some(a) = act {
            self.run(a);
        }
    }

    pub(super) fn mouse_panel(&mut self, ui: &mut Ui) {
        title(ui, icons::MOUSE_POINTER_2, "Mouse");
        let Some(d) = &mut self.doc else { return };
        let tracks: Vec<_> = d.p.clips.iter().filter_map(|c| d.p.media(c.media)?.mouse.as_ref()).filter_map(|f| crate::mouse::get(f)).collect();
        if tracks.is_empty() {
            return note(ui, "These clips have no recorded mouse path. Everything you record with Zigframe has one.");
        }
        let clicks = tracks.iter().any(|t| !t.clicks.is_empty());
        heading(ui, "Follow the mouse");
        let tip = if clicks { "Zooms in around every click and follows the mouse there" } else { "No clicks were recorded. Wayland desktops keep them private." };
        if ui.add_enabled_ui(clicks, |ui| wide_button(ui, icons::MOUSE_POINTER_CLICK, "Zoom in on clicks")).inner.on_hover_text(tip).on_disabled_hover_text(tip).clicked() {
            d.p.zoom_on_clicks(0..d.p.clips.len(), 1.8);
        }
        if wide_button(ui, icons::FOCUS, "Follow all the time").on_hover_text("One zoom over the whole video").clicked() {
            d.p.overlays.retain(|o| !matches!(o.kind, Kind::Zoom { follow: true, .. }));
            let (id, dur) = (d.p.id(), d.p.main_len());
            d.p.overlays.push(Overlay::new(id, 0.0, dur, Kind::zoom(1.6, true)));
        }
        let mut zooms: Vec<&mut f64> = d.p.overlays.iter_mut().filter_map(|o| if let Kind::Zoom { follow: true, scale, .. } = &mut o.kind { Some(scale) } else { None }).collect();
        if let Some(mut z) = zooms.first().map(|z| **z) {
            if slide(ui, "Zoom", &mut z, 1.1..=4.0, Unit::Percent) {
                zooms.iter_mut().for_each(|s| **s = z);
            }
            note(ui, "Each zoom is a purple bar on the timeline. Drag, trim or delete it there.");
        }
        let brand = d.p.brand.clone();
        let p = &mut d.p.pointer;
        let mut pick = false;
        heading(ui, "Pointer");
        toggle(ui, &mut p.show, "Show the pointer");
        if p.show {
            choice_icons(ui, &mut p.arrow, &[(Arrow::Dark, icons::MOON, "Dark"), (Arrow::Light, icons::SUN, "Light"), (Arrow::Dot, icons::CIRCLE_DOT, "Dot"), (Arrow::Picture, icons::IMAGE, "Own")]);
            if p.arrow == Arrow::Picture {
                ui.horizontal(|ui| {
                    pick = button(ui, icons::IMAGE_PLUS, "Choose picture").on_hover_text("A PNG with a clear background").clicked();
                    let n = p.picture.as_ref().and_then(|f| f.file_name()).map_or("None yet".into(), |n| n.to_string_lossy().into_owned());
                    ui.add(egui::Label::new(RichText::new(n).small().color(pal().dim)).truncate());
                });
                slide(ui, "Tip across", &mut p.tip.0, 0.0..=1.0, Unit::Percent);
                slide(ui, "Tip down", &mut p.tip.1, 0.0..=1.0, Unit::Percent);
            }
            slide(ui, "Size", &mut p.size, 0.5..=4.0, Unit::Percent);
            toggle(ui, &mut p.hide_idle, "Hide it while it rests");
        }
        slide(ui, "Smoothing", &mut p.smooth, 0.0..=1.0, Unit::Percent);
        heading(ui, "Clicks");
        choice_icons(ui, &mut p.click, &[(Click::None, icons::X, "None"), (Click::Ring, icons::CIRCLE, "Ring"), (Click::Ripple, icons::CIRCLE_DOT, "Ripple")]);
        let mut loud = p.sound as f64;
        slide(ui, "Sound", &mut loud, 0.0..=1.0, Unit::Percent);
        p.sound = loud as f32;
        heading(ui, "Highlight");
        choice_icons(ui, &mut p.highlight, &[(Highlight::None, icons::X, "None"), (Highlight::Glow, icons::SUN, "Glow"), (Highlight::Spotlight, icons::SPOTLIGHT, "Spotlight")]);
        if p.click != Click::None || p.highlight == Highlight::Glow {
            swatches(ui, "Colour", &mut p.color, &[brand.accent, brand.text]);
        }
        if d.p.media.iter().any(|m| m.keys.is_some()) {
            let k = &mut d.p.keys;
            heading(ui, "Shortcuts you pressed");
            toggle(ui, &mut k.show, "Show them in the video");
            if k.show {
                toggle(ui, &mut k.only_shortcuts, "Leave out single keys like Enter");
                choice(ui, &mut k.light, &[(false, "Dark"), (true, "Light")]);
                slide(ui, "Size", &mut k.size, 0.02..=0.12, Unit::Percent);
                slide(ui, "Across", &mut k.x, 0.05..=0.95, Unit::Percent);
                slide(ui, "Height", &mut k.y, 0.05..=0.95, Unit::Percent);
            }
        }
        if pick {
            self.pick_picture(|p, f| p.pointer.picture = Some(f));
        }
    }
}

/// Nine places for the camera, drawn as a small picture of the video.
fn place_grid(ui: &mut Ui, c: &mut Clip, ratio: f64) {
    let (h, w) = (c.cam_size, if c.cam_shape == Shape::Circle { c.cam_size / ratio } else { c.cam_size * c.cam.ratio / ratio });
    // The same gap to the edge both ways.
    let gap = 0.035;
    let spot = |k: usize, size: f64, gap: f64| match k {
        0 => (size / 2.0 + gap).min(0.5),
        1 => 0.5,
        _ => (1.0 - size / 2.0 - gap).max(0.5),
    };
    let (all, resp) = ui.allocate_exact_size(vec2(112.0, 66.0), Sense::click());
    ui.painter().rect_filled(all, 6.0, pal().deep);
    let cell = vec2(all.width() / 3.0, all.height() / 3.0);
    for (row, col) in (0..9).map(|k| (k / 3, k % 3)) {
        let to = (spot(col, w, gap / ratio.max(1.0)), spot(row, h, gap));
        let on = (to.0 - c.cam_pos.0).abs() < 0.01 && (to.1 - c.cam_pos.1).abs() < 0.01;
        let q = egui::Rect::from_min_size(all.min + vec2(col as f32 * cell.x, row as f32 * cell.y), cell);
        let over = resp.hover_pos().is_some_and(|p| q.contains(p));
        ui.painter().circle(q.center(), if on || over { 7.0 } else { 4.0 }, if on { pal().accent } else if over { pal().dim } else { pal().hover }, Stroke::NONE);
        if resp.clicked() && over {
            c.cam_pos = to;
        }
    }
}

/// Font, outline, plate and animation, for titles and captions alike.
pub(super) fn text_look(ui: &mut Ui, l: &mut TextLook, backing: &mut bool, fonts: &Mutex<Vec<String>>, title: bool, brand: &Brand) {
    ui.horizontal(|ui| {
        side_label(ui, "Font");
        font_box(ui, "font", &mut l.font, fonts);
    });
    ui.horizontal(|ui| {
        side_label(ui, "Style");
        for (v, i, tip) in [(&mut l.bold, icons::BOLD, "Bold"), (&mut l.italic, icons::ITALIC, "Italic"), (&mut l.upper, icons::CASE_UPPER, "Capitals")] {
            if icon_toggle(ui, i, tip, *v).clicked() {
                *v = !*v;
            }
        }
    });
    if title {
        ui.horizontal(|ui| {
            side_label(ui, "Align");
            for (a, i, tip) in [(Align::Left, icons::ALIGN_LEFT, "Left"), (Align::Middle, icons::ALIGN_CENTER, "Middle"), (Align::Right, icons::ALIGN_RIGHT, "Right")] {
                if icon_toggle(ui, i, tip, l.align == a).clicked() {
                    l.align = a;
                }
            }
        });
    }
    slide(ui, "Outline", &mut l.outline, 0.0..=0.2, Unit::Percent);
    if l.outline > 0.0 {
        swatches(ui, "", &mut l.outline_color, &[[0; 3], brand.accent]);
    }
    toggle(ui, backing, "Plate behind the letters");
    if *backing {
        swatches(ui, "Plate", &mut l.plate, &[TextLook::default().plate, brand.accent]);
        slide(ui, "Strength", &mut l.plate_alpha, 0.0..=1.0, Unit::Percent);
    } else {
        toggle(ui, &mut l.shadow, "Soft shadow");
    }
    if title {
        heading(ui, "Animation");
        choice(ui, &mut l.anim, &[(Anim::None, "None"), (Anim::Fade, "Fade"), (Anim::Slide, "Slide")]);
        choice(ui, &mut l.anim, &[(Anim::Pop, "Pop"), (Anim::Type, "Typing"), (Anim::Words, "Words")]);
    }
}
pub(super) fn font_box(ui: &mut Ui, id: &str, font: &mut String, fonts: &Mutex<Vec<String>>) -> bool {
    let old = font.clone();
    egui::ComboBox::from_id_salt(id).selected_text(&*font).width(ui.available_width() - 10.0).truncate().height(340.0).show_ui(ui, |ui| {
        for f in fonts.lock().unwrap().iter() {
            ui.selectable_value(font, f.clone(), f);
        }
    });
    *font != old
}
