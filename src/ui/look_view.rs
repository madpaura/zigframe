//! How the video looks: background, corners, frame and shape; themes that keep all of it; chapters.
use super::item_view::font_box;
use super::*;
use crate::styles::{self, Style};
use egui::{Color32, Rect, RichText, TextStyle as Ts, Ui, pos2, vec2};

/// The user's own backgrounds, kept with the app so that every video can use them.
pub(super) fn picture_dir() -> Option<PathBuf> {
    Some(crate::names::config()?.join("backgrounds"))
}
const PICTURES: [&str; 5] = ["png", "jpg", "jpeg", "webp", "bmp"];
pub(super) fn own_pictures() -> Vec<PathBuf> {
    let mut v: Vec<(std::time::SystemTime, PathBuf)> = picture_dir().and_then(|d| std::fs::read_dir(d).ok()).into_iter().flatten().flatten()
        .filter(|e| e.path().extension().is_some_and(|x| PICTURES.contains(&x.to_string_lossy().to_lowercase().as_str())))
        .map(|e| (e.metadata().and_then(|m| m.modified()).unwrap_or(std::time::UNIX_EPOCH), e.path())).collect();
    v.sort();
    v.into_iter().rev().map(|v| v.1).collect()
}

/// A theme with everything its tile needs.
pub(super) struct Theme {
    pub name: String,
    pub own: bool,
    style: Style,
}
pub(super) fn all_themes() -> Vec<Theme> {
    let Some(dir) = styles::dir() else { return vec![] };
    let own = styles::list(&dir);
    let ready = styles::READY.iter().filter(|r| !own.iter().any(|o| o == *r)).map(|n| (n.to_string(), false));
    own.iter().map(|n| (n.clone(), true)).chain(ready).filter_map(|(name, own)| Some(Theme { style: styles::load(&dir, &name).ok()?, name, own })).collect()
}
pub(super) enum ThemeAct {
    Use(String),
    /// Name, and whether texts and pictures go along.
    Save(String, bool),
    Update(String),
    Copy(String),
    Rename(String, String),
    Delete(String),
    Give(String),
    Take,
}

type Rgb = [u8; 3];
fn rgb(c: Rgb) -> Color32 {
    Color32::from_rgb(c[0], c[1], c[2])
}
/// The background as a small picture.
fn paint_back(ctx: &Context, p: &egui::Painter, r: Rect, l: &Look, round: f32) {
    match l.kind {
        Back::Preset => {
            let (_, a, b) = BACKDROPS[l.backdrop.min(BACKDROPS.len() - 1)];
            blend(p, r, a, b, round)
        }
        Back::Color | Back::Moving => blend(p, r, l.colors[0], l.colors[1], round),
        Back::Glow => blend4(p, r, l.glow, round),
        Back::Scene => cover(p, r, &scene_picture(ctx, l.scene, l.scene_colors), round),
        Back::Picture => match l.picture.as_ref().and_then(|f| crate::film::poster(ctx, f)) {
            Some(t) => cover(p, r, &t, round),
            None => drop(p.rect_filled(r, round, pal().hover)),
        },
        Back::Screen => blend4(p, r, [[60, 72, 92], [92, 104, 120], [44, 52, 70], [120, 124, 130]], round),
    }
}
/// A scene drawn small. Kept, because the panel shows many of them.
fn scene_picture(ctx: &Context, s: Scene, c: [Rgb; 4]) -> egui::TextureHandle {
    type Made = std::collections::HashMap<(Scene, [Rgb; 4]), egui::TextureHandle>;
    static MADE: std::sync::LazyLock<std::sync::Mutex<Made>> = std::sync::LazyLock::new(Default::default);
    let mut made = MADE.lock().unwrap();
    // Trying out colours makes many that nobody asks for again.
    if made.len() > 120 {
        made.clear();
    }
    made.entry((s, c)).or_insert_with(|| {
        let px = crate::scenes::draw(s, c, 0.0, 256, 144);
        ctx.load_texture("scene", egui::ColorImage::from_rgba_unmultiplied([256, 144], &px), egui::TextureOptions::LINEAR)
    }).clone()
}
/// A picture that fills the box, cut off where it does not fit.
pub(super) fn cover(p: &egui::Painter, r: Rect, t: &egui::TextureHandle, round: f32) {
    let (s, a) = (t.resolution_vec2(), r.width() / r.height());
    let k = s.x / s.y;
    let (w, h) = if k > a { (a / k, 1.0) } else { (1.0, k / a) };
    let uv = Rect::from_center_size(pos2(0.5, 0.5), vec2(w, h));
    p.add(egui::epaint::RectShape::filled(r, round, Color32::WHITE).with_texture(t.id(), uv));
}
/// A theme as a small video: background, screen, frame and camera.
fn paint_theme(ctx: &Context, p: &egui::Painter, r: Rect, s: &Style) {
    paint_back(ctx, p, r, &s.look, 7.0);
    let l = &s.look;
    let accent = rgb(s.brand.as_ref().map_or([120, 130, 150], |b| b.accent));
    let pad = (l.padding as f32 * r.height() * 1.9).max(if l.padding > 0.0 { 6.0 } else { 0.0 });
    let mut q = r.shrink2(vec2(pad * 1.3, pad));
    let clip = s.clip.clone().unwrap_or_default();
    if s.aspect == Aspect::Tall {
        let w = r.height() * 0.56;
        q = Rect::from_center_size(r.center(), vec2(w, r.height()));
        p.rect_filled(r, 7.0, Color32::from_rgb(24, 26, 32));
    }
    let split = clip.layout == Layout::Split && s.aspect != Aspect::Tall;
    let mut face = None;
    if split {
        let w = q.width() * 0.28;
        face = Some(Rect::from_min_max(pos2(q.right() - w, q.top()), q.max));
        q.max.x -= w + 4.0;
    }
    let round = (l.radius as f32 * r.height() * 2.2).clamp(if l.padding > 0.0 { 2.0 } else { 0.0 }, 9.0);
    if l.shadow > 0.0 {
        p.add(egui::Shadow { offset: [0, 3], blur: 10, spread: 0, color: Color32::from_black_alpha((l.shadow * 110.0) as u8) }.as_shape(q, round));
    }
    let day = l.frame != Frame::None && l.frame_light;
    let (fill, ink) = if day { (Color32::from_rgb(250, 250, 252), Color32::from_gray(205)) } else { (Color32::from_rgb(30, 33, 41), Color32::from_gray(84)) };
    p.rect_filled(q, round, fill);
    let mut top = q.top() + 6.0;
    if matches!(l.frame, Frame::Window | Frame::Browser) {
        for (i, c) in [Color32::from_rgb(255, 95, 87), Color32::from_rgb(254, 188, 46), Color32::from_rgb(40, 200, 64)].iter().enumerate() {
            p.circle_filled(pos2(q.left() + 6.0 + i as f32 * 5.0, q.top() + 5.0), 1.6, *c);
        }
        top += 5.0;
    }
    let bar = |x: f32, y: f32, w: f32, c| p.rect_filled(Rect::from_min_size(pos2(q.left() + 6.0 + x, y), vec2(w * (q.width() - 12.0), 3.0)), 1.5, c);
    bar(0.0, top, 0.42, accent);
    let mut y = top + 7.0;
    for w in [0.7, 0.55, 0.64, 0.4] {
        if y < q.bottom() - 5.0 {
            bar(0.0, y, w, ink);
        }
        y += 7.0;
    }
    let skin = Color32::from_rgb(214, 170, 140);
    let person = |f: Rect, round: f32| {
        p.rect_filled(f, round, Color32::from_rgb(88, 104, 132));
        let k = f.width().min(f.height());
        p.circle_filled(f.center() - vec2(0.0, k * 0.08), k * 0.2, skin);
        p.with_clip_rect(f.intersect(p.clip_rect())).circle_filled(pos2(f.center().x, f.bottom() + k * 0.08), k * 0.3, accent);
    };
    if let Some(f) = face {
        person(f, round);
    } else if clip.layout == Layout::ScreenCam {
        let h = clip.cam_size as f32 * r.height();
        let c = pos2(r.left() + clip.cam_pos.0 as f32 * r.width(), r.top() + clip.cam_pos.1 as f32 * r.height());
        let (w, k) = match clip.cam_shape {
            Shape::Circle => (h, h / 2.0),
            Shape::Rounded => (h * clip.cam.ratio as f32, 4.0),
            Shape::Square => (h * clip.cam.ratio as f32, 0.0),
        };
        let f = Rect::from_center_size(c, vec2(w, h));
        if clip.cam.border > 0.0 {
            p.rect_filled(f.expand(1.5), k + 1.5, rgb(clip.cam.border_color));
        }
        person(f, k);
    }
}

/// The groups of backgrounds, as the user thinks of them.
#[derive(Clone, Copy, PartialEq)]
enum Group {
    Scene,
    Glow,
    Gradient,
    Plain,
    Moving,
    Picture,
    Screen,
}
fn group(l: &Look) -> Group {
    match l.kind {
        Back::Glow => Group::Glow,
        Back::Scene => Group::Scene,
        Back::Moving => Group::Moving,
        Back::Picture => Group::Picture,
        Back::Screen => Group::Screen,
        Back::Color if l.colors[0] == l.colors[1] => Group::Plain,
        Back::Color => Group::Gradient,
        Back::Preset if BACKDROPS.get(l.backdrop).is_some_and(|b| b.1 == b.2) => Group::Plain,
        Back::Preset => Group::Gradient,
    }
}
const PLAIN: [Rgb; 12] = [[0, 0, 0], [245, 245, 247], [30, 41, 59], [17, 94, 89], [30, 58, 138], [91, 33, 182], [190, 24, 93], [185, 28, 28], [234, 88, 12], [255, 214, 0], [22, 163, 74], [148, 163, 184]];

/// Tiles of equal size, so many in a row.
pub(super) fn grid<T>(ui: &mut Ui, across: usize, all: impl IntoIterator<Item = T>, h: f32, mut one: impl FnMut(&mut Ui, egui::Vec2, T)) {
    let w = (ui.available_width() - 8.0 * (across - 1) as f32) / across as f32;
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
        let mut all = all.into_iter().peekable();
        while all.peek().is_some() {
            ui.horizontal(|ui| {
                for x in all.by_ref().take(across) {
                    one(ui, vec2(w, h), x);
                }
            });
        }
    });
}

impl App {
    pub(super) fn look_panel(&mut self, ui: &mut Ui) {
        title(ui, icons::PALETTE, "Look");
        let ctx = ui.ctx().clone();
        let Some(d) = &mut self.doc else { return };
        let brand = d.p.brand.clone();
        choice_icons(ui, &mut d.p.aspect, &[(Aspect::Wide, icons::RECTANGLE_HORIZONTAL, "YouTube 16:9"), (Aspect::Tall, icons::RECTANGLE_VERTICAL, "Shorts 9:16"), (Aspect::Square, icons::SQUARE, "Square 1:1")]);
        let l = &mut d.p.look;
        heading(ui, "Background");
        let mut on = l.padding > 0.0;
        if toggle(ui, &mut on, "Show a background").changed() {
            (l.padding, l.radius, l.shadow) = if on { (0.06, 0.02, 0.6) } else { (0.0, 0.0, 0.0) };
            if on && l.kind == Back::Preset && l.backdrop == 0 {
                l.kind = Back::Glow;
            }
        }
        let was = l.clone();
        let old = group(l);
        let mut g = old;
        choice_icons(ui, &mut g, &[(Group::Scene, icons::SHAPES, "Scenes"), (Group::Glow, icons::SPARKLES, "Glow"), (Group::Gradient, icons::BLEND, "Gradient"), (Group::Plain, icons::DROPLET, "Colour")]);
        choice_icons(ui, &mut g, &[(Group::Picture, icons::IMAGE, "Picture"), (Group::Moving, icons::WAVES, "Moving"), (Group::Screen, icons::DROPLETS, "Blurred screen")]);
        if g != old {
            match g {
                Group::Scene => l.kind = Back::Scene,
                Group::Glow => l.kind = Back::Glow,
                Group::Gradient => (l.kind, l.colors) = (Back::Color, [BACKDROPS[6].1, BACKDROPS[6].2]),
                Group::Plain => (l.kind, l.colors) = (Back::Color, [[30, 41, 59]; 2]),
                Group::Moving => {
                    l.kind = Back::Moving;
                    if l.colors[0] == l.colors[1] {
                        l.colors = [BACKDROPS[6].1, BACKDROPS[3].2];
                    }
                }
                Group::Picture => l.kind = Back::Picture,
                Group::Screen => (l.kind, l.blur) = (Back::Screen, l.blur.max(0.5)),
            }
        }
        let mut act = None;
        if g == Group::Picture && old != g {
            self.backs = own_pictures();
            self.backs.retain(|b| !self.set.hidden.contains(b));
            l.picture = l.picture.take().filter(|f| f.exists()).or(self.backs.first().cloned());
        }
        match g {
            Group::Scene => {
                ui.horizontal(|ui| {
                    side_label(ui, "Its colours");
                    ui.spacing_mut().interact_size = vec2(32.0, 24.0);
                    for c in &mut l.scene_colors {
                        ui.color_edit_button_srgb(c);
                    }
                });
                if l.scene.moves() {
                    toggle(ui, &mut l.drift, "Let it move slowly");
                }
                grid(ui, 3, crate::scenes::SCENES, 46.0, |ui, size, (n, s, c)| {
                    let on = (l.scene, l.scene_colors) == (s, c);
                    if tile(ui, size, on, n, |p, r| cover(p, r, &scene_picture(&ctx, s, c), 7.0)).clicked() {
                        (l.scene, l.scene_colors) = (s, c);
                    }
                });
            }
            Group::Glow => {
                grid(ui, 4, GLOWS, 42.0, |ui, size, (n, c)| {
                    if tile(ui, size, l.glow == c, n, |p, r| blend4(p, r, c, 7.0)).clicked() {
                        l.glow = c;
                    }
                });
                ui.horizontal(|ui| {
                    side_label(ui, "Your mix");
                    ui.spacing_mut().interact_size = vec2(32.0, 24.0);
                    for c in &mut l.glow {
                        ui.color_edit_button_srgb(c);
                    }
                });
            }
            Group::Gradient | Group::Moving => {
                let now = if l.kind == Back::Preset { let b = BACKDROPS[l.backdrop.min(15)]; [b.1, b.2] } else { l.colors };
                grid(ui, 4, BACKDROPS.into_iter().filter(|b| b.1 != b.2), 34.0, |ui, size, (n, a, b)| {
                    if tile(ui, size, now == [a, b], n, |p, r| blend(p, r, a, b, 7.0)).clicked() {
                        l.colors = [a, b];
                        if g == Group::Gradient {
                            l.kind = Back::Color;
                        }
                    }
                });
                let mut mine = now;
                let mut hit = swatches(ui, "From", &mut mine[0], &[brand.accent]);
                hit |= swatches(ui, "To", &mut mine[1], &[brand.accent]);
                if g == Group::Gradient {
                    hit |= slide(ui, "Direction", &mut l.angle, 0.0..=360.0, Unit::Degrees);
                }
                if hit {
                    // Two equal colours would turn it into a plain one while the user is still choosing.
                    if mine[0] == mine[1] {
                        mine[1][2] = mine[1][2].wrapping_add(if mine[1][2] > 128 { 255 } else { 1 });
                    }
                    l.colors = mine;
                    if g == Group::Gradient {
                        l.kind = Back::Color;
                    }
                }
            }
            Group::Plain => {
                let mut now = if l.kind == Back::Preset { BACKDROPS[l.backdrop.min(15)].1 } else { l.colors[0] };
                let mut hit = false;
                grid(ui, 4, PLAIN, 28.0, |ui, size, c| {
                    if tile(ui, size, now == c, "", |p, r| { p.rect_filled(r, 7.0, rgb(c)); }).clicked() {
                        (now, hit) = (c, true);
                    }
                });
                let mut more = vec![brand.accent];
                more.extend(self.set.swatches.iter().copied());
                hit |= swatches(ui, "Any colour", &mut now, &more);
                if hit {
                    (l.kind, l.colors) = (Back::Color, [now; 2]);
                }
            }
            Group::Picture => {
                let mut gone = None;
                if self.backs.is_empty() {
                    if wide_button(ui, icons::IMAGE_PLUS, "Add your own picture").clicked() {
                        act = Some(());
                    }
                    note(ui, "A photo, your channel art or a wallpaper. It stays here for all your videos.");
                }
                let tiles = std::iter::once(None).filter(|_| !self.backs.is_empty()).chain(self.backs.iter().map(Some));
                grid(ui, 4, tiles, 42.0, |ui, size, f| match f {
                    None => {
                        let paint = |p: &egui::Painter, r: Rect| {
                            p.rect_filled(r, 7.0, pal().raised);
                            p.text(r.center(), egui::Align2::CENTER_CENTER, icons::IMAGE_PLUS, icon_font(18.0), pal().accent);
                        };
                        if tile(ui, size, false, "Add your own picture", paint).clicked() {
                            act = Some(());
                        }
                    }
                    Some(f) => {
                        let on = l.picture.as_ref() == Some(f);
                        let paint = |p: &egui::Painter, r: Rect| match crate::film::poster(&ctx, f) {
                            Some(t) => cover(p, r, &t, 7.0),
                            None => drop(p.rect_filled(r, 7.0, pal().raised)),
                        };
                        let resp = tile(ui, size, on, "Click to use it. Right-click to remove it from this list.", paint);
                        if resp.clicked() {
                            l.picture = Some(f.clone());
                        }
                        resp.context_menu(|ui| {
                            if menu_item(ui, icons::TRASH_2, "Remove from this list", "").clicked() {
                                gone = Some(f.clone());
                            }
                        });
                    }
                });
                slide(ui, "Blur", &mut l.blur, 0.0..=1.0, Unit::Percent);
                if let Some(f) = gone {
                    // Only out of sight: other videos may still use it.
                    self.backs.retain(|b| *b != f);
                    self.set.hidden.push(f);
                }
            }
            Group::Screen => {
                note(ui, "Your own recording, enlarged and out of focus.");
                slide(ui, "Blur", &mut l.blur, 0.0..=1.0, Unit::Percent);
            }
        }
        // Choosing a background shows it, also when there was no room for it yet.
        if l.padding == 0.0 && (l.kind != was.kind || l.glow != was.glow || l.scene != was.scene || l.scene_colors != was.scene_colors ||  l.colors != was.colors || l.picture != was.picture) {
            (l.padding, l.radius, l.shadow) = (0.06, 0.02, 0.6);
        }
        heading(ui, "Corners and space");
        slide(ui, "Space", &mut l.padding, 0.0..=0.2, Unit::Percent);
        slide(ui, "Corners", &mut l.radius, 0.0..=0.1, Unit::Percent);
        slide(ui, "Shadow", &mut l.shadow, 0.0..=1.0, Unit::Percent);
        heading(ui, "Frame around the screen");
        let old = l.frame;
        choice_icons(ui, &mut l.frame, &[(Frame::None, icons::X, "None"), (Frame::Window, icons::APP_WINDOW_MAC, "Window"), (Frame::Browser, icons::GLOBE, "Browser"), (Frame::Laptop, icons::LAPTOP, "Laptop"), (Frame::Phone, icons::SMARTPHONE, "Phone")]);
        if old != l.frame && l.padding < 0.03 {
            l.padding = 0.05;
        }
        if l.frame != Frame::None {
            choice(ui, &mut l.frame_light, &[(false, "Dark"), (true, "Light")]);
        }
        if l.frame == Frame::Browser {
            ui.add(egui::TextEdit::singleline(&mut l.address).hint_text("Address to show").desired_width(f32::INFINITY));
        }
        heading(ui, "Motion");
        toggle(ui, &mut l.motion_blur, "Motion blur").on_hover_text("Smears fast moves like a film camera. Exports take longer where something moves.");
        ui.add_space(10.0);
        let mut go = None;
        if wide_button(ui, icons::SAVE, "Keep this look as a theme").clicked() {
            go = Some(());
        }
        if go.is_some() {
            self.new_style = Some((String::new(), false));
            self.doc.iter_mut().for_each(|d| d.side = Side::Themes);
        }
        if act.is_some() {
            self.add_background();
        }
    }
    /// Copies a picture into the app's own collection and uses it.
    fn add_background(&mut self) {
        self.job("Choosing a picture", move |_| {
            let f = rfd::FileDialog::new().add_filter("Pictures", &PICTURES).pick_files();
            let mut new = None;
            for f in f.into_iter().flatten() {
                new = Some(keep_picture(&f)?);
            }
            Ok(Box::new(move |app: &mut App| {
                app.set.hidden.retain(|h| Some(h) != new.as_ref());
                app.backs = own_pictures();
                app.backs.retain(|b| !app.set.hidden.contains(b));
                if let (Some(f), Some(d)) = (new, app.doc.as_mut()) {
                    (d.p.look.kind, d.p.look.picture) = (Back::Picture, Some(f));
                    if d.p.look.padding == 0.0 {
                        (d.p.look.padding, d.p.look.radius, d.p.look.shadow) = (0.06, 0.02, 0.6);
                    }
                }
            }))
        });
    }

    pub(super) fn themes_panel(&mut self, ui: &mut Ui) {
        title(ui, icons::SWATCH_BOOK, "Themes");
        note(ui, "One click changes the background, frame, camera, pointer, captions, colours and sound. Everything can be changed afterwards and saved as your own.");
        let ctx = ui.ctx().clone();
        let mut act = None;
        if let Some((name, items)) = &mut self.new_style {
            egui::Frame::new().fill(pal().raised).corner_radius(8).inner_margin(10.0).show(ui, |ui| {
                ui.label(RichText::new("Save as your theme").strong());
                let e = ui.add(egui::TextEdit::singleline(name).hint_text("Name, like My channel").desired_width(f32::INFINITY));
                if name.is_empty() && ui.ctx().memory(|m| m.focused().is_none()) {
                    e.request_focus();
                }
                toggle(ui, items, "With texts and pictures").on_hover_text("For a logo, an intro title or an ending that every video has");
                let n = styles::tidy(name);
                let old = self.themes.iter().any(|t| t.own && t.name == n);
                let enter = e.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                let mut done = false;
                ui.horizontal(|ui| {
                    if (ui.add_enabled_ui(!n.is_empty(), |ui| primary(ui, if old { "Replace" } else { "Save" })).inner.clicked() || enter) && !n.is_empty() {
                        act = Some(ThemeAct::Save(n, *items));
                        done = true;
                    }
                    done |= ui.button("Cancel").clicked();
                });
                if done {
                    ctx.data_mut(|d| d.insert_temp(egui::Id::unique("theme-done"), true));
                }
            });
            if ctx.data_mut(|d| d.remove_temp::<bool>(egui::Id::unique("theme-done"))).is_some() {
                self.new_style = None;
            }
        } else if wide_button(ui, icons::PLUS, "Save this video's look as a theme").clicked() {
            self.new_style = Some((String::new(), false));
        }
        let now = self.doc.as_ref().map(|d| (d.p.look.clone(), d.p.brand.clone(), d.p.aspect)).unwrap_or_default();
        for own in [true, false] {
            if !self.themes.iter().any(|t| t.own == own) {
                continue;
            }
            heading(ui, if own { "Yours" } else { "Ready-made" });
            let w = (ui.available_width() - 10.0) / 2.0;
            let list: Vec<&Theme> = self.themes.iter().filter(|t| t.own == own).collect();
            for row in list.chunks(2) {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    for t in row {
                        ui.vertical(|ui| {
                            ui.set_width(w);
                            ui.spacing_mut().item_spacing.y = 4.0;
                            let on = t.style.look == now.0 && t.style.aspect == now.2 && t.style.brand.as_ref().is_none_or(|b| *b == now.1);
                            let resp = tile(ui, vec2(w, w * 0.58), on, &format!("Use {}", t.name), |p, r| paint_theme(&ctx, p, r, &t.style));
                            if resp.clicked() {
                                act = Some(ThemeAct::Use(t.name.clone()));
                            }
                            let menu = |ui: &mut Ui, act: &mut Option<ThemeAct>| {
                                let n = || t.name.clone();
                                let mut it = |ui: &mut Ui, i, l, a: ThemeAct| {
                                    if menu_item(ui, i, l, "").clicked() {
                                        *act = Some(a);
                                    }
                                };
                                if t.own {
                                    it(ui, icons::REPLACE, "Update it with this video's look", ThemeAct::Update(n()));
                                }
                                it(ui, icons::COPY_PLUS, "Duplicate", ThemeAct::Copy(n()));
                                if t.own {
                                    it(ui, icons::PENCIL, "Rename", ThemeAct::Rename(n(), String::new()));
                                }
                                it(ui, icons::SHARE_2, "Save as a file to share", ThemeAct::Give(n()));
                                if t.own {
                                    it(ui, icons::TRASH_2, "Delete", ThemeAct::Delete(n()));
                                }
                            };
                            resp.context_menu(|ui| menu(ui, &mut act));
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 0.0;
                                ui.allocate_ui(vec2(w - 24.0, 20.0), |ui| {
                                    ui.set_width(w - 24.0);
                                    ui.add(egui::Label::new(RichText::new(&t.name).size(12.0)).truncate());
                                });
                                let more = icon_sized(ui, icons::ELLIPSIS, "More", false, vec2(24.0, 20.0), 14.0);
                                egui::Popup::menu(&more).show(|ui| menu(ui, &mut act));
                            });
                        });
                    }
                });
            }
        }
        ui.add_space(4.0);
        if wide_button(ui, icons::IMPORT, "Add a theme from a file").clicked() {
            act = Some(ThemeAct::Take);
        }
        heading(ui, "Your colours and font");
        if let Some(d) = &mut self.doc {
            let mut b = d.p.brand.clone();
            swatches(ui, "Main", &mut b.accent, &self.set.swatches);
            swatches(ui, "Text", &mut b.text, &[]);
            ui.horizontal(|ui| {
                side_label(ui, "Font");
                font_box(ui, "brand-font", &mut b.font, &self.fonts);
            });
            if b != d.p.brand {
                d.p.rebrand(b);
            }
        }
        note(ui, "Titles, captions, shapes, the pointer and the camera outline use them. Changing them here changes them everywhere in the video.");
        heading(ui, "New recordings start with");
        let always = &mut self.set.style;
        egui::ComboBox::from_id_salt("always").selected_text(always.as_deref().unwrap_or("No theme")).width(ui.available_width() - 12.0).height(320.0).show_ui(ui, |ui| {
            ui.selectable_value(always, None, "No theme");
            for t in &self.themes {
                ui.selectable_value(always, Some(t.name.clone()), &t.name);
            }
        });
        if let Some(a) = act {
            self.theme(a);
        }
        self.rename_dialog(ui);
    }
    fn rename_dialog(&mut self, ui: &mut Ui) {
        let Some((old, mut new)) = self.renaming.take() else { return };
        let mut open = true;
        let m = egui::Modal::new(egui::Id::unique("rename")).show(ui.ctx(), |ui| {
            ui.set_width(280.0);
            ui.label(RichText::new("Rename the theme").text_style(Ts::Heading));
            let e = ui.add(egui::TextEdit::singleline(&mut new).desired_width(f32::INFINITY));
            e.request_focus();
            let enter = ui.input(|i| i.key_pressed(Key::Enter));
            ui.horizontal(|ui| {
                let n = styles::tidy(&new);
                if (primary(ui, "Rename").clicked() || enter) && !n.is_empty() {
                    open = false;
                    if n != old {
                        self.theme(ThemeAct::Rename(old.clone(), n));
                    }
                }
                open &= !ui.button("Cancel").clicked();
            });
        });
        if open && !m.should_close() {
            self.renaming = Some((old, new));
        }
    }
    pub(super) fn theme(&mut self, act: ThemeAct) {
        let Some(dir) = styles::dir() else { return };
        let r = match act {
            ThemeAct::Use(n) => {
                let Some(d) = &mut self.doc else { return };
                styles::load(&dir, &n).map(|s| {
                    let all = 0..d.p.clips.len();
                    s.apply(&mut d.p, all);
                    format!("{n} is on. Undo takes it off again")
                })
            }
            ThemeAct::Save(n, items) => {
                let Some(d) = &self.doc else { return };
                for c in [d.p.brand.text, d.p.brand.accent] {
                    self.set.swatches.retain(|x| *x != c);
                    self.set.swatches.insert(0, c);
                }
                self.set.swatches.truncate(6);
                Style::of(&d.p, None, items).save(&dir, &n).map(|_| format!("Saved as {n}"))
            }
            ThemeAct::Update(n) => {
                let Some(d) = &self.doc else { return };
                // Its texts and pictures stay as they were.
                let old = styles::load(&dir, &n).map(|s| (s.items, s.length)).unwrap_or_default();
                let mut s = Style::of(&d.p, None, false);
                if !old.0.is_empty() {
                    (s.items, s.length) = old;
                }
                s.save(&dir, &n).map(|_| format!("{n} now looks like this video"))
            }
            ThemeAct::Copy(n) => {
                let new = styles::free(&dir, &format!("{n} copy"));
                styles::load(&dir, &n).and_then(|s| s.save(&dir, &new)).map(|_| format!("{new} is under Yours"))
            }
            ThemeAct::Rename(n, new) if new.is_empty() => {
                self.renaming = Some((n.clone(), n));
                return;
            }
            ThemeAct::Rename(n, new) => {
                let r = styles::rename(&dir, &n, &new);
                if r.is_ok() && self.set.style.as_ref() == Some(&n) {
                    self.set.style = Some(new.clone());
                }
                r.map(|_| format!("It is called {new} now"))
            }
            ThemeAct::Delete(n) => {
                styles::delete(&dir, &n);
                if self.set.style.as_ref() == Some(&n) {
                    self.set.style = None;
                }
                Ok(format!("{n} deleted"))
            }
            ThemeAct::Give(n) => {
                return self.job("Choosing a place", move |_| {
                    let f = rfd::FileDialog::new().add_filter("Zigframe theme", &[styles::PARCEL]).set_file_name(format!("{n}.{}", styles::PARCEL)).save_file();
                    let said = match f {
                        Some(f) => {
                            let f = if f.extension().is_none() { f.with_extension(styles::PARCEL) } else { f };
                            styles::pack(&dir, &n, &f)?;
                            Some(format!("Saved {}", f.file_name().unwrap_or_default().to_string_lossy()))
                        }
                        None => None,
                    };
                    Ok(Box::new(move |app: &mut App| said.into_iter().for_each(|s| app.say(s))))
                });
            }
            ThemeAct::Take => {
                return self.job("Choosing a theme", move |_| {
                    let f = rfd::FileDialog::new().add_filter("Zigframe theme", &[styles::PARCEL, styles::OLD_PARCEL]).pick_file();
                    Ok(Box::new(move |app: &mut App| f.into_iter().for_each(|f| app.take_theme(&f))))
                });
            }
        };
        self.themes = all_themes();
        match r {
            Ok(s) => self.say(s),
            Err(e) => self.fail(e),
        }
    }
    pub(super) fn take_theme(&mut self, f: &Path) {
        let Some(dir) = styles::dir() else { return };
        let _ = std::fs::create_dir_all(&dir);
        match styles::unpack(&dir, f) {
            Ok(n) => {
                self.themes = all_themes();
                self.doc.iter_mut().for_each(|d| d.side = Side::Themes);
                self.say(format!("{n} is under Yours"));
            }
            Err(e) => self.fail(e),
        }
    }

    pub(super) fn chapters_panel(&mut self, ui: &mut Ui) {
        title(ui, icons::BOOKMARK, "Chapters");
        note(ui, "YouTube shows them on the progress bar. Copy the list into the description of your video.");
        if wide_button(ui, icons::PLUS, "Add one at the playhead").on_hover_text("Key: M").clicked() {
            self.add_marker();
        }
        let Some(d) = &mut self.doc else { return };
        let mut gone = None;
        let now = d.player.time();
        let here = d.p.markers.iter().rposition(|m| m.t <= now + 0.05);
        for (i, m) in d.p.markers.iter_mut().enumerate() {
            ui.horizontal(|ui| {
                if ui.add(egui::Button::new(RichText::new(clock(m.t)).monospace().color(if here == Some(i) { pal().accent } else { pal().text })).small()).on_hover_text("Go there").clicked() {
                    d.player.seek(m.t);
                }
                ui.add(egui::TextEdit::singleline(&mut m.name).desired_width(ui.available_width() - 46.0));
                if icon_button(ui, icons::X, "Remove").clicked() {
                    gone = Some(i);
                }
            });
        }
        if let Some(i) = gone {
            d.p.markers.remove(i);
        }
        if !d.p.markers.is_empty() {
            ui.add_space(6.0);
            if wide_button(ui, icons::COPY, "Copy for YouTube").clicked() {
                ui.ctx().copy_text(d.p.chapters());
                self.say("Chapters copied");
            }
        }
    }
}

/// Puts a copy of a picture into the app's collection.
fn keep_picture(f: &Path) -> Res<PathBuf> {
    let dir = picture_dir().ok_or("there is no settings folder")?;
    let e = |e: std::io::Error| format!("cannot keep the picture: {e}");
    image::ImageReader::open(f).map_err(e)?.with_guessed_format().map_err(e)?.into_dimensions().map_err(|_| "this picture cannot be opened".to_string())?;
    std::fs::create_dir_all(&dir).map_err(e)?;
    if f.parent() == Some(&dir) {
        return Ok(f.to_path_buf());
    }
    let (stem, ext) = (f.file_stem().unwrap_or_default().to_string_lossy().into_owned(), f.extension().unwrap_or_default().to_string_lossy().to_lowercase());
    let to = (1..).map(|n| dir.join(if n == 1 { format!("{stem}.{ext}") } else { format!("{stem} {n}.{ext}") })).find(|p| !p.exists()).unwrap();
    std::fs::copy(f, &to).map_err(e)?;
    Ok(to)
}
