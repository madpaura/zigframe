use super::*;
use crate::render::{cam_rect, zoom_at};
use crate::wave::PPS;
use egui::{Color32, Pos2, Rect, RichText, Sense, Slider, Stroke, StrokeKind, TextureOptions, Ui, pos2, vec2};

/// Something being dragged on the preview picture.
pub struct StageDrag {
    what: Grab,
    from: Pos2,
    origin: Project,
}
#[derive(Clone, Copy, PartialEq)]
enum Grab {
    Move,
    Size,
}

/// Something copied, with the recording it needs, so it can go into another project too.
#[derive(Clone)]
pub enum Copied {
    Clip(Clip, Media),
    Overlay(Overlay, Option<Media>),
}

/// The "remove pauses" panel.
pub struct Pauses {
    sensitivity: f32,
    min_len: f64,
    keep: f64,
    /// Timeline ranges that would go.
    pub found: Vec<(f64, f64)>,
    key: Option<(f32, f64, f64, usize)>,
}

/// Quiet ranges of the whole timeline.
fn find_pauses(p: &Project, s: &Pauses) -> Vec<(f64, f64)> {
    let mut out: Vec<(f64, f64)> = vec![];
    for (start, c) in p.starts() {
        let Some(w) = p.media(c.media).and_then(|m| m.mic_clean.as_ref().or(m.mic.as_ref()).or(m.system.as_ref())).and_then(|f| wave::get(f)) else { continue };
        let pk = w.peaks();
        let (a, b) = (((c.src_in * PPS as f64) as usize).min(pk.len()), ((c.src_out * PPS as f64) as usize).min(pk.len()));
        for (x, y) in wave::pauses(&pk[a..b], s.sensitivity, s.min_len * c.pace(), s.keep * c.pace()) {
            out.push((start + c.when(c.src_in + x), start + c.when(c.src_in + y)));
        }
    }
    out
}

/// Length of the fade that overlays start with.
const FADE: f64 = 0.25;

impl App {
    pub(super) fn edit_page(&mut self, ui: &mut Ui) {
        let Some(d) = &mut self.doc else {
            egui::CentralPanel::default().show(ui, |ui| {
                ui.vertical_centered(|ui| {
                    ui.add_space(ui.available_height() * 0.36);
                    ui.label(RichText::new("Nothing to edit yet").size(20.0).strong());
                    ui.label(RichText::new("Record something, open a file, or drop a video here.").color(DIM));
                    ui.add_space(8.0);
                    if primary(ui, "Open files…").clicked() {
                        self.pick_files();
                    }
                });
            });
            return;
        };
        if let Some(i) = d.player.take_frame() {
            match &mut d.tex {
                Some(t) => t.set(i, TextureOptions::LINEAR),
                None => d.tex = Some(ui.ctx().load_texture("preview", i, TextureOptions::LINEAR)),
            }
        }
        egui::Panel::bottom("tl").default_size(270.0).size_range(170.0..=520.0).resizable(true).frame(egui::Frame::new().fill(PANEL)).show(ui, |ui| {
            self.tools(ui);
            if let Some(d) = &mut self.doc {
                timeline::show(ui, d);
            }
        });
        egui::Panel::right("insp").exact_size(292.0).frame(egui::Frame::new().fill(PANEL).inner_margin(14.0)).show(ui, |ui| {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| self.inspector(ui));
        });
        egui::CentralPanel::default().frame(egui::Frame::new().fill(BG).inner_margin(12.0)).show(ui, |ui| self.stage_view(ui));
    }

    fn add_overlay(&mut self, dur: f64, mut kind: Kind) {
        let Some(d) = &mut self.doc else { return };
        if let Kind::Shape { x, y, w, h, pinned: true, .. } = &mut kind {
            // Put it where it can be seen, also in the middle of a zoom.
            let z = crate::render::zoom_at(&d.p, d.player.time());
            (*x, *y, *w, *h) = (*x / z.0 + z.1, *y / z.0 + z.2, *w / z.0, *h / z.0);
        }
        let len = d.p.main_len();
        let start = d.player.time().min((len - 0.5).max(0.0));
        let dur = dur.min((len - start).max(0.5));
        let id = d.p.id();
        d.p.overlays.push(Overlay::new(id, start, dur, kind));
        d.sel = Sel::Overlay(id);
        // Titles and pictures fade in, so step past that or the new item looks missing.
        if !d.player.playing() && start + dur > d.player.time() + FADE {
            d.player.seek(start + FADE);
        }
    }
    fn split(&mut self) {
        let Some(d) = &mut self.doc else { return };
        let t = d.player.time();
        if let Sel::Overlay(id) = d.sel {
            // Split the selected sound or title instead of the video.
            let new = d.p.id();
            if let Some(i) = d.p.overlays.iter().position(|o| o.id == id && t > o.start + MIN_LEN && t < o.end() - MIN_LEN) {
                let mut b = d.p.overlays[i].clone();
                let cut = t - b.start;
                (b.id, b.start, b.dur) = (new, t, b.dur - cut);
                b.shift_path(cut);
                if let Kind::Audio { src_in, .. } = &mut b.kind {
                    *src_in += cut;
                }
                d.p.overlays[i].dur = cut;
                d.p.overlays.push(b);
                return;
            }
        }
        if d.p.split(t) {
            if let Some((i, _)) = d.p.clip_at(t + 1e-4) {
                d.sel = Sel::Clip(d.p.clips[i].id);
            }
        }
    }
    fn delete(&mut self) {
        if self.cut_words() {
            return;
        }
        let Some(d) = &mut self.doc else { return };
        match d.sel {
            Sel::Clip(id) => {
                if let Some(i) = d.p.clips.iter().position(|c| c.id == id) {
                    let (a, l) = (d.p.clip_start(i), d.p.clips[i].len());
                    d.p.clips.remove(i);
                    d.p.close_gap(a, a + l);
                    let t = d.player.time();
                    if t > a {
                        d.player.seek(if t > a + l { t - l } else { a });
                    }
                }
            }
            Sel::Overlay(id) => d.p.overlays.retain(|o| o.id != id),
            Sel::None => {}
        }
        d.sel = Sel::None;
    }
    /// Trim everything before or after the playhead off the clip under it.
    fn trim_to_playhead(&mut self, before: bool) {
        let Some(d) = &mut self.doc else { return };
        let t = d.player.time();
        let Some((i, s)) = d.p.clip_at(t) else { return };
        let e = s + d.p.clips[i].len();
        if before {
            d.p.cut(s, t);
            d.player.seek(s);
        } else {
            d.p.cut(t, e);
        }
    }

    fn copy(&mut self) -> bool {
        let Some(d) = &self.doc else { return false };
        self.copied = match d.sel {
            Sel::Clip(id) => d.p.clips.iter().find(|c| c.id == id).and_then(|c| Some(Copied::Clip(c.clone(), d.p.media(c.media)?.clone()))),
            Sel::Overlay(id) => d.p.overlays.iter().find(|o| o.id == id).map(|o| {
                let m = if let Kind::Audio { media, .. } = o.kind { d.p.media(media).cloned() } else { None };
                Copied::Overlay(o.clone(), m)
            }),
            Sel::None => return false,
        };
        // Something has to be on the computer's clipboard, or Ctrl+V does not reach the app.
        self.ctx.copy_text("Zipreel".into());
        self.copied.is_some()
    }
    fn paste(&mut self) {
        let (Some(what), Some(d)) = (self.copied.clone(), &mut self.doc) else { return };
        let t = d.player.time();
        // The recording may not be in this project yet.
        let known = |p: &mut Project, m: Media| match p.media.iter().find(|x| x.video == m.video && x.mic == m.mic && x.system == m.system) {
            Some(x) => x.id,
            None => {
                let id = p.id();
                p.media.push(Media { id, ..m });
                id
            }
        };
        match what {
            Copied::Clip(mut c, m) => {
                c.media = known(&mut d.p, m);
                c.id = d.p.id();
                // After the clip under the playhead.
                let at = d.p.clip_at(t).map_or(0, |(i, s)| if t - s < d.p.clips[i].len() / 2.0 && t - s < 0.05 { i } else { i + 1 });
                let (start, len, id) = (d.p.clip_start(at), c.len(), c.id);
                d.p.clips.insert(at, c);
                d.p.open_gap(start, len);
                d.sel = Sel::Clip(id);
                d.player.seek(start);
            }
            Copied::Overlay(mut o, m) => {
                if let (Some(m), Kind::Audio { media, .. }) = (m, &mut o.kind) {
                    *media = known(&mut d.p, m);
                }
                o.id = d.p.id();
                o.start = t.min((d.p.main_len() - 0.5).max(0.0));
                d.sel = Sel::Overlay(o.id);
                d.p.overlays.push(o);
            }
        }
    }
    /// Ctrl+C, X, V and D.
    pub(super) fn clipboard(&mut self) {
        let has = |f: fn(&egui::Event) -> bool| self.ctx.input(|i| i.events.iter().any(f));
        let (c, x, v) = (has(|e| matches!(e, egui::Event::Copy)), has(|e| matches!(e, egui::Event::Cut)), has(|e| matches!(e, egui::Event::Paste(_))));
        let twice = self.ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::D));
        if (c || x || twice) && self.copy() && x {
            self.delete();
        }
        if v || twice {
            self.paste();
        }
    }
    fn freeze(&mut self) {
        let Some(d) = &mut self.doc else { return };
        if let Some(id) = d.p.freeze(d.player.time(), 2.0) {
            d.sel = Sel::Clip(id);
            let i = d.p.clips.iter().position(|c| c.id == id).unwrap_or(0);
            let t = d.p.clip_start(i);
            d.player.seek(t);
        }
    }

    pub(super) fn edit_keys(&mut self) {
        let ctx = self.ctx.clone();
        let hit = |k: Key| ctx.input_mut(|i| i.consume_key(Modifiers::NONE, k));
        if hit(Key::S) {
            self.split();
        }
        if hit(Key::Delete) || hit(Key::Backspace) {
            self.delete();
        }
        if hit(Key::Q) {
            self.trim_to_playhead(true);
        }
        if hit(Key::W) {
            self.trim_to_playhead(false);
        }
        if hit(Key::M) {
            self.add_marker();
        }
        for (k, end) in [(Key::I, false), (Key::O, true)] {
            if hit(k) {
                self.mark(end);
            }
        }
        let Some(d) = &mut self.doc else { return };
        if hit(Key::Space) || hit(Key::K) {
            let on = !d.player.playing();
            d.player.play(on);
        }
        let (step, len) = (1.0 / d.p.fps.max(1) as f64, d.p.main_len());
        let shift = ctx.input(|i| i.modifiers.shift);
        let mut go = None;
        let t = d.player.time();
        for (k, by) in [(Key::ArrowLeft, -1.0), (Key::ArrowRight, 1.0)] {
            if ctx.input_mut(|i| i.consume_key(Modifiers::SHIFT, k) || i.consume_key(Modifiers::NONE, k)) {
                go = Some(t + by * if shift { 1.0 } else { step });
            }
        }
        if hit(Key::J) {
            go = Some(t - 5.0);
        }
        if hit(Key::L) {
            go = Some(t + 5.0);
        }
        if hit(Key::Home) {
            go = Some(0.0);
        }
        if hit(Key::End) {
            go = Some(len);
        }
        if let Some(t) = go {
            d.player.seek(t.clamp(0.0, len));
            d.tl.follow = true;
        }
    }
    /// Marks where the part to export starts or ends. Marking at the very start or end takes the mark away.
    fn mark(&mut self, end: bool) {
        let Some(d) = &mut self.doc else { return };
        let (t, len) = (d.player.time(), d.p.main_len());
        let [mut a, mut b] = d.p.part.unwrap_or([0.0, len]);
        if end { b = t } else { a = t }
        if b - a < MIN_LEN {
            (a, b) = if end { (0.0, t) } else { (t, len) };
        }
        d.p.part = (b - a > MIN_LEN && (a > 0.01 || b < len - 0.01)).then_some([a, b]);
    }
    fn add_marker(&mut self) {
        let Some(d) = &mut self.doc else { return };
        let t = d.player.time();
        if !d.p.markers.iter().any(|m| (m.t - t).abs() < 0.5) {
            let n = d.p.markers.len() + 1;
            d.p.markers.push(Marker { t, name: format!("Chapter {n}") });
            d.p.markers.sort_by(|a, b| a.t.total_cmp(&b.t));
            d.sel = Sel::None;
        }
    }

    fn tools(&mut self, ui: &mut Ui) {
        let Some(d) = &mut self.doc else { return };
        let (t, len, playing) = (d.player.time(), d.p.main_len(), d.player.playing());
        let (undo, redo) = (!d.undo.is_empty() || d.p != d.committed, !d.redo.is_empty());
        let mut act = "";
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.add_space(8.0);
            ui.spacing_mut().item_spacing.x = 5.0;
            if play_button(ui, playing).on_hover_text("Play or pause (Space)").clicked() {
                act = "play";
            }
            let mut b = |ui: &mut Ui, on: bool, s: &str, tip: &str, id: &'static str| {
                if ui.add_enabled(on, egui::Button::new(s)).on_hover_text(tip).clicked() {
                    act = id;
                }
            };
            ui.label(RichText::new(format!("{}.{}", clock(t), (t * 10.0) as i64 % 10)).monospace().size(14.0));
            ui.label(RichText::new(format!("/ {}", clock(len))).monospace().color(DIM));
            ui.separator();
            b(ui, undo, "Undo", "Ctrl+Z", "undo");
            b(ui, redo, "Redo", "Ctrl+Shift+Z", "redo");
            ui.separator();
            b(ui, len > 0.0, "Split", "Cut at the playhead (S). Q and W trim before and after it.", "split");
            b(ui, len > 0.0, "Freeze", "Hold the picture at the playhead for two seconds", "freeze");
            b(ui, true, "Delete", "Remove the selection and close the gap (Del)", "del");
            b(ui, len > 0.0, "Pauses", "Find silent stretches and cut them all at once", "pauses");
            ui.separator();
            b(ui, len > 0.0, "Text", "Title, name tag or caption", "text");
            b(ui, len > 0.0, "Shape", "Arrow, box, highlight or step number", "shape");
            b(ui, len > 0.0, "Zoom", "Zoom in on part of the screen", "zoom");
            b(ui, len > 0.0, "Blur", "Hide something private", "blur");
            b(ui, len > 0.0, "Chapter", "Mark a YouTube chapter here (M)", "mark");
            b(ui, true, "Media", "Add video, music or a logo", "media");
            ui.separator();
            b(ui, len > 0.0, "Mouse", "Follow the mouse, zoom on clicks, pointer and shortcuts", "mouse");
            b(ui, len > 0.0, "Captions", "Captions, subtitles, and cutting the video by its words", "words");
            b(ui, len > 0.0, "Sound", "Record your voice, sound effects, equaliser and levels", "sound");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_space(8.0);
                if let Some(d) = &mut self.doc {
                    if ui.button("Fit").on_hover_text("Show the whole timeline (Ctrl+scroll zooms)").clicked() {
                        d.tl.fit = true;
                    }
                }
            });
        });
        ui.add_space(2.0);
        match act {
            "play" => self.doc.iter().for_each(|d| d.player.play(!playing)),
            "undo" => {
                self.sync_doc();
                self.doc.iter_mut().for_each(|d| d.step(true));
            }
            "redo" => self.doc.iter_mut().for_each(|d| d.step(false)),
            "split" => self.split(),
            "del" => self.delete(),
            "freeze" => self.freeze(),
            "pauses" => {
                if let Some(d) = &mut self.doc {
                    d.sel = Sel::None;
                    d.pauses = Some(Pauses { sensitivity: 0.4, min_len: 0.7, keep: 0.15, found: vec![], key: None });
                }
            }
            "text" => self.add_overlay(4.0, Kind::Text { text: "Your title".into(), style: TextStyle::Title, x: 0.5, y: 0.5, size: 0.1, color: [255; 3], backing: false, look: TextLook::default() }),
            "shape" => self.add_overlay(3.0, Kind::Shape { form: Form::Arrow, x: 0.3, y: 0.65, w: 0.15, h: -0.15, color: [255, 64, 64], width: 0.012, fill: false, n: 1, pinned: true }),
            "zoom" => self.add_overlay(4.0, Kind::zoom(1.8, false)),
            "blur" => self.add_overlay(4.0, Kind::Blur { x: 0.35, y: 0.4, w: 0.3, h: 0.12 }),
            "mark" => self.add_marker(),
            "mouse" | "words" | "sound" => {
                if let Some(d) = &mut self.doc {
                    (d.sel, d.pauses) = (Sel::None, None);
                    let to = match act {
                        "mouse" => Side::Mouse,
                        "words" => Side::Words,
                        _ => Side::Sound,
                    };
                    d.side = if d.side == to { Side::Project } else { to };
                }
            }
            "media" => self.pick_files(),
            _ => {}
        }
    }

    /// The preview, with handles for whatever is selected.
    fn stage_view(&mut self, ui: &mut Ui) {
        let Some(d) = &mut self.doc else { return };
        let r = ui.available_rect_before_wrap();
        let pic = {
            let a = d.p.aspect.ratio() as f32;
            let w = r.width().min(r.height() * a);
            Rect::from_center_size(r.center(), vec2(w, w / a))
        };
        let px = ui.ctx().pixels_per_point();
        let snap = |v: f32| ((v * px / 32.0).round() as usize * 32).clamp(64, 3840);
        let w = snap(pic.width());
        d.player.set_size((w, ((w as f64 / d.p.aspect.ratio()) as usize) & !1));
        if let Some(t) = &d.tex {
            ui.painter().image(t.id(), pic, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
        }
        if d.p.clips.is_empty() {
            ui.painter().text(pic.center(), egui::Align2::CENTER_CENTER, "Drop a video here, or press + Media", egui::FontId::proportional(15.0), DIM);
        }

        let now = d.player.time();
        let resp = ui.interact(pic, ui.scope_id().with("stage"), Sense::click_and_drag());
        let z = zoom_at(&d.p, now);
        // Canvas fractions to screen, following the zoom for things that move with the picture.
        let at = |x: f64, y: f64| pic.min + vec2(x as f32 * pic.width(), y as f32 * pic.height());
        let atz = |x: f64, y: f64| at((x - z.1) * z.0, (y - z.2) * z.0);
        let mut boxed: Option<(Rect, bool)> = None;
        // The point that resizes, when it is not the lower right corner.
        let mut handle: Option<Pos2> = None;
        match d.sel {
            Sel::Overlay(id) => {
                if let Some(o) = d.p.overlays.iter().find(|o| o.id == id && now >= o.start - 1e-6 && now < o.end()) {
                    match &*o.placed(now) {
                        Kind::Text { .. } => {
                            if let Some((_, [x, y, w, h])) = crate::render::DRAWN.lock().unwrap().iter().find(|d| d.0 == id) {
                                boxed = Some((Rect::from_min_size(at(*x, *y), vec2(*w as f32 * pic.width(), *h as f32 * pic.height())), false));
                            }
                        }
                        Kind::Shape { x, y, w, h, pinned, .. } => {
                            let (a, b) = if *pinned { (atz(*x, *y), atz(x + w, y + h)) } else { (at(*x, *y), at(x + w, y + h)) };
                            boxed = Some((Rect::from_two_pos(a, b), true));
                            handle = Some(b);
                        }
                        Kind::Image { x, y, w, .. } => boxed = Some((Rect::from_center_size(at(*x, *y), vec2(*w as f32 * pic.width(), *w as f32 * pic.width() * 0.6)), true)),
                        Kind::Blur { x, y, w, h } => boxed = Some((Rect::from_min_max(atz(*x, *y), atz(x + w, y + h)), true)),
                        Kind::Zoom { follow: true, .. } => {}
                        Kind::Zoom { x, y, scale, .. } => {
                            // Shown on the unzoomed picture while adjusting.
                            let (vx, vy) = ((x - 0.5 / scale).clamp(0.0, 1.0 - 1.0 / scale), (y - 0.5 / scale).clamp(0.0, 1.0 - 1.0 / scale));
                            boxed = Some((Rect::from_min_max(atz(vx, vy), atz(vx + 1.0 / scale, vy + 1.0 / scale)), false));
                        }
                        Kind::Audio { .. } => {}
                    }
                }
            }
            Sel::Clip(id) => {
                if let Some((i, _)) = d.p.clip_at(now) {
                    let c = &d.p.clips[i];
                    if c.id == id && c.layout == Layout::ScreenCam && d.p.media(c.media).is_some_and(|m| m.camera.is_some()) {
                        let q = cam_rect(c, pic.width() as f64, pic.height() as f64, z.0);
                        boxed = Some((Rect::from_min_size(pic.min + vec2(q.x as f32, q.y as f32), vec2(q.w as f32, q.h as f32)), true));
                    }
                }
            }
            Sel::None => {}
        }
        let clip = ui.painter_at(pic.expand(2.0));
        if let Some((b, sizable)) = boxed {
            clip.rect_stroke(b, 2.0, Stroke::new(1.5, ACCENT), StrokeKind::Outside);
            if sizable {
                clip.circle_filled(handle.unwrap_or(b.right_bottom()), 6.0, ACCENT);
            }
        }
        if resp.drag_started() {
            if let (Some((b, sizable)), Some(p)) = (boxed, ui.ctx().input(|i| i.pointer.press_origin())) {
                let size = sizable && p.distance(handle.unwrap_or(b.right_bottom())) < 16.0;
                if size || b.expand(6.0).contains(p) {
                    d.player.play(false);
                    d.drag = Some(StageDrag { what: if size { Grab::Size } else { Grab::Move }, from: p, origin: d.p.clone() });
                }
            }
        }
        if let (Some(g), Some(p)) = (&d.drag, resp.interact_pointer_pos()) {
            let v = p - g.from;
            let (dx, dy) = ((v.x / pic.width()) as f64, (v.y / pic.height()) as f64);
            let (zx, zy) = (dx / z.0, dy / z.0);
            let unit = |v: f64| {
                let v = v.clamp(0.0, 1.0);
                if (v - 0.5).abs() < 0.012 { 0.5 } else { v } // centre snap
            };
            let size = g.what == Grab::Size;
            match d.sel {
                Sel::Overlay(id) => {
                    if let (Some(o), Some(n)) = (g.origin.overlays.iter().find(|o| o.id == id), d.p.overlays.iter_mut().find(|o| o.id == id)) {
                        let kind = o.placed(now);
                        match (&*kind, &mut n.kind) {
                            (Kind::Text { x: ox, y: oy, .. }, Kind::Text { x, y, .. }) => (*x, *y) = (unit(ox + dx), unit(oy + dy)),
                            (Kind::Image { x: ox, y: oy, w: ow, .. }, Kind::Image { x, y, w, .. }) => {
                                if size { *w = (ow + dx * 2.0).clamp(0.02, 1.0) } else { (*x, *y) = (unit(ox + dx), unit(oy + dy)) }
                            }
                            (Kind::Blur { x: ox, y: oy, w: ow, h: oh }, Kind::Blur { x, y, w, h }) => {
                                if size {
                                    (*w, *h) = ((ow + zx).clamp(0.02, 1.0 - ox), (oh + zy).clamp(0.02, 1.0 - oy));
                                } else {
                                    (*x, *y) = ((ox + zx).clamp(0.0, 1.0 - ow), (oy + zy).clamp(0.0, 1.0 - oh));
                                }
                            }
                            (Kind::Shape { x: ox, y: oy, w: ow, h: oh, pinned, form, .. }, Kind::Shape { x, y, w, h, .. }) => {
                                let (dx, dy) = if *pinned { (zx, zy) } else { (dx, dy) };
                                if size {
                                    let least = if matches!(form, Form::Arrow | Form::Line) { -1.0 } else { 0.01 };
                                    (*w, *h) = ((ow + dx).clamp(least, 1.0), (oh + dy).clamp(least, 1.0));
                                } else {
                                    (*x, *y) = (ox + dx, oy + dy);
                                }
                            }
                            (Kind::Zoom { x: ox, y: oy, .. }, Kind::Zoom { x, y, .. }) => (*x, *y) = ((ox + zx).clamp(0.0, 1.0), (oy + zy).clamp(0.0, 1.0)),
                            _ => {}
                        }
                        if let Some((x, y)) = n.kind.place().map(|(x, y)| (*x, *y)).filter(|_| !size && !n.path.is_empty()) {
                            n.path = o.path.clone();
                            n.put(now, (x, y));
                        }
                    }
                }
                Sel::Clip(id) => {
                    if let (Some(o), Some(n)) = (g.origin.clips.iter().find(|c| c.id == id), d.p.clips.iter_mut().find(|c| c.id == id)) {
                        if size {
                            n.cam_size = (o.cam_size + dy * 2.0).clamp(0.08, 0.95);
                        } else {
                            n.cam_pos = ((o.cam_pos.0 + dx).clamp(0.0, 1.0), (o.cam_pos.1 + dy).clamp(0.0, 1.0));
                        }
                    }
                }
                Sel::None => {}
            }
        }
        if resp.drag_stopped() {
            d.drag = None;
        }
        if resp.clicked() {
            // Click picks the clip under the playhead, so its camera and look can be changed.
            match boxed {
                Some((b, _)) if resp.interact_pointer_pos().is_some_and(|p| b.contains(p)) => {}
                _ => {
                    if let Some((i, _)) = d.p.clip_at(now) {
                        d.sel = Sel::Clip(d.p.clips[i].id);
                    }
                }
            }
        }
    }

    fn inspector(&mut self, ui: &mut Ui) {
        let Some(d) = &mut self.doc else { return };
        if d.pauses.is_some() {
            return pauses_panel(ui, d);
        }
        if d.sel != Sel::None {
            d.words.sel = None;
        } else if d.side == Side::Mouse {
            if mouse_panel(ui, d) {
                self.pick_picture(|p, f| p.pointer.picture = Some(f));
            }
            return;
        } else if d.side == Side::Words {
            return self.words_panel(ui);
        } else if d.side == Side::Sound {
            return self.sound_panel(ui);
        }
        let slider = |ui: &mut Ui, l: &str, v: &mut f64, r: std::ops::RangeInclusive<f64>, pct: bool| {
            ui.horizontal(|ui| {
                side_label(ui, l);
                let s = Slider::new(v, r).trailing_fill(true);
                ui.add(if pct { s.custom_formatter(|v, _| format!("{:.0}%", v * 100.0)).custom_parser(|s| s.trim_end_matches('%').trim().parse::<f64>().ok().map(|v| v / 100.0)) } else { s.max_decimals(2).suffix(" s") });
            });
        };
        let gain = |ui: &mut Ui, l: &str, v: &mut f32| {
            let mut x = *v as f64;
            slider(ui, l, &mut x, 0.0..=2.0, true);
            *v = x as f32;
        };
        let (mut pick_back, mut track) = (false, false);
        let (mut styled, mut marked) = (None, None);
        match d.sel {
            Sel::Clip(id) => {
                let Some(i) = d.p.clips.iter().position(|c| c.id == id) else { return d.sel = Sel::None };
                let m = d.p.media(d.p.clips[i].media).cloned();
                let Some(m) = m else { return };
                ui.label(RichText::new("Clip").size(17.0).strong());
                ui.add(egui::Label::new(RichText::new(&m.name).small().color(DIM)).truncate());
                let old = d.p.clip_start(i) + d.p.clips[i].len();
                let d_ratio = d.p.aspect.ratio();
                let c = &mut d.p.clips[i];
                if m.camera.is_some() {
                    heading(ui, "LAYOUT");
                    choice(ui, &mut c.layout, &[(Layout::ScreenCam, "Both"), (Layout::Split, "Side"), (Layout::Screen, "Screen"), (Layout::Camera, "Me")]);
                    if c.layout == Layout::ScreenCam {
                        choice(ui, &mut c.cam_shape, &[(Shape::Circle, "Circle"), (Shape::Rounded, "Rounded"), (Shape::Square, "Square")]);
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
                        slider(ui, "Size", &mut c.cam_size, 0.08..=0.95, true);
                        if c.cam_shape == Shape::Rounded {
                            slider(ui, "Corners", &mut c.cam.round, 0.0..=0.5, true);
                        }
                        heading(ui, "CAMERA PLACE");
                        ui.horizontal(|ui| {
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing = vec2(3.0, 3.0);
                                let ratio = d_ratio;
                                let (h, w) = (c.cam_size, if c.cam_shape == Shape::Circle { c.cam_size / ratio } else { c.cam_size * c.cam.ratio / ratio });
                                // The same gap to the edge both ways.
                                let gap = 0.035;
                                let spot = |k: usize, size: f64, gap: f64| match k {
                                    0 => (size / 2.0 + gap).min(0.5),
                                    1 => 0.5,
                                    _ => (1.0 - size / 2.0 - gap).max(0.5),
                                };
                                let (all, resp) = ui.allocate_exact_size(vec2(84.0, 56.0), Sense::click());
                                for (row, col) in (0..9).map(|k| (k / 3, k % 3)) {
                                    let to = (spot(col, w, gap / ratio.max(1.0)), spot(row, h, gap));
                                    let on = (to.0 - c.cam_pos.0).abs() < 0.01 && (to.1 - c.cam_pos.1).abs() < 0.01;
                                    let q = Rect::from_min_size(all.min + vec2(col as f32 * 28.5, row as f32 * 19.0), vec2(27.0, 17.5));
                                    let over = resp.hover_pos().is_some_and(|p| q.contains(p));
                                    ui.painter().rect_filled(q, 3.0, if on { ACCENT } else if over { LINE } else { RAISED });
                                    if resp.clicked() && over {
                                        c.cam_pos = to;
                                    }
                                }
                            });
                            ui.add_space(8.0);
                            ui.vertical(|ui| {
                                for (l, v) in [("X", &mut c.cam_pos.0), ("Y", &mut c.cam_pos.1)] {
                                    ui.horizontal(|ui| {
                                        ui.label(RichText::new(l).color(DIM));
                                        let mut k = *v * 100.0;
                                        if ui.add(egui::DragValue::new(&mut k).speed(0.2).range(0.0..=100.0).max_decimals(1).suffix("%")).changed() {
                                            *v = k / 100.0;
                                        }
                                    });
                                }
                            });
                        });
                        ui.label(RichText::new("Or drag the camera on the picture.").small().color(DIM));
                        heading(ui, "CAMERA STYLE");
                        slider(ui, "Outline", &mut c.cam.border, 0.0..=0.08, true);
                        if c.cam.border > 0.0 {
                            ui.horizontal(|ui| {
                                ui.label(RichText::new("Colour").color(DIM));
                                ui.color_edit_button_srgb(&mut c.cam.border_color);
                            });
                        }
                        slider(ui, "Shadow", &mut c.cam.shadow, 0.0..=1.0, true);
                        ui.checkbox(&mut c.cam.shrink, "Smaller while zoomed in");
                    }
                    if c.layout != Layout::Screen && !m.more_cams.is_empty() {
                        heading(ui, "CAMERA");
                        let names: Vec<String> = (0..=m.more_cams.len()).map(|i| format!("{}", i + 1)).collect();
                        choice(ui, &mut c.cam_no, &names.iter().enumerate().map(|(i, n)| (i, n.as_str())).collect::<Vec<_>>());
                        ui.label(RichText::new("Split the clip to change cameras along the way.").small().color(DIM));
                    }
                    if c.layout != Layout::Screen {
                        slider(ui, "Zoom", &mut c.cam.zoom, 1.0..=3.0, true);
                        ui.checkbox(&mut c.cam.mirror, "Mirror the camera");
                        heading(ui, "BEHIND YOU");
                        choice(ui, &mut c.cam.behind, &[(Behind::Keep, "Keep"), (Behind::Person, "Remove"), (Behind::Green, "Green")]);
                        if c.cam.behind != Behind::Keep {
                            choice(ui, &mut c.cam.soften, &[(false, "See-through"), (true, "Blurred")]);
                        }
                        if c.cam.behind == Behind::Green {
                            ui.horizontal(|ui| {
                                side_label(ui, "Wall");
                                ui.color_edit_button_srgb(&mut c.cam.green);
                            });
                            slider(ui, "Reach", &mut c.cam.reach, 0.0..=1.0, true);
                        }
                        tune_panel(ui, "Camera colours", &mut c.cam.tune, &slider);
                    }
                }
                if i > 0 {
                    heading(ui, "TRANSITION FROM THE CLIP BEFORE");
                    choice(ui, &mut c.join, &[(Join::Cut, "Cut"), (Join::Dissolve, "Dissolve"), (Join::Glide, "Glide"), (Join::Slide, "Slide")]);
                    choice(ui, &mut c.join, &[(Join::Wipe, "Wipe"), (Join::Zoom, "Zoom"), (Join::Flash, "Flash")]);
                    if c.join != Join::Cut {
                        slider(ui, "Length", &mut c.join_len, 0.1..=3.0, false);
                    }
                    if c.join == Join::Glide {
                        ui.label(RichText::new("The screen and the camera move from their old places to the new ones. Split a clip, then change the layout of the second part.").small().color(DIM));
                    }
                }
                heading(ui, "PICTURE");
                choice(ui, &mut c.fill, &[(false, "Fit"), (true, "Fill")]);
                egui::CollapsingHeader::new("Crop").default_open(c.crop != [0.0; 4]).show(ui, |ui| {
                    for (k, l) in ["Left", "Top", "Right", "Bottom"].iter().enumerate() {
                        slider(ui, l, &mut c.crop[k], 0.0..=0.45, true);
                    }
                });
                tune_panel(ui, "Colours", &mut c.tune, &slider);
                if !c.frozen() && (m.mic.is_some() || m.system.is_some()) {
                    heading(ui, "SOUND");
                    ui.checkbox(&mut c.muted, "Mute this clip");
                    if !c.muted {
                        gain(ui, "Volume", &mut c.volume);
                    }
                }
                if !m.still && !c.frozen() {
                    heading(ui, "SPEED");
                    let mut s = (c.speed * 100.0).round() as i64;
                    choice(ui, &mut s, &[(50, "½×"), (100, "1×"), (125, "1.25×"), (150, "1.5×"), (200, "2×"), (400, "4×")]);
                    ui.horizontal(|ui| {
                        side_label(ui, if c.ramp > 0.0 { "From" } else { "Exact" });
                        ui.add(egui::DragValue::new(&mut s).speed(1.0).range(10..=1600).suffix("%"));
                        if c.ramp > 0.0 {
                            ui.label(RichText::new("to").color(DIM));
                            let mut e = (c.ramp * 100.0).round() as i64;
                            ui.add(egui::DragValue::new(&mut e).speed(1.0).range(10..=1600).suffix("%"));
                            c.ramp = e as f64 / 100.0;
                        }
                    });
                    c.speed = s as f64 / 100.0;
                    let mut on = c.ramp > 0.0;
                    if ui.checkbox(&mut on, "Change speed along the way").changed() {
                        c.ramp = if on { (c.speed * 2.0).min(8.0) } else { 0.0 };
                    }
                }
                if c.frozen() {
                    heading(ui, "FROZEN PICTURE");
                    let mut len = c.len();
                    slider(ui, "Length", &mut len, 0.2..=20.0, false);
                    c.src_out = c.src_in + len * c.speed;
                }
                heading(ui, "FADE FROM AND TO BLACK");
                slider(ui, "In", &mut c.fade_in, 0.0..=2.0, false);
                slider(ui, "Out", &mut c.fade_out, 0.0..=2.0, false);
                let new = d.p.clip_start(i) + d.p.clips[i].len();
                if new < old - 1e-9 {
                    d.p.close_gap(new, old);
                } else if new > old + 1e-9 {
                    d.p.open_gap(old, new - old);
                }
                if d.p.clips.len() > 1 && ui.button("Use this look on every clip").on_hover_text("Copies layout, camera and crop").clicked() {
                    let c = d.p.clips[i].clone();
                    for x in &mut d.p.clips {
                        (x.layout, x.cam_shape, x.cam_size, x.cam_pos, x.fill, x.crop, x.cam, x.tune) = (c.layout, c.cam_shape, c.cam_size, c.cam_pos, c.fill, c.crop, c.cam.clone(), c.tune);
                    }
                }
            }
            Sel::Overlay(id) => {
                let d_ratio = d.p.aspect.ratio();
                let steps = d.p.overlays.iter().filter(|o| o.id != id).filter_map(|o| if let Kind::Shape { form: Form::Step, n, .. } = o.kind { Some(n) } else { None }).max().unwrap_or(0);
                let Some(o) = d.p.overlays.iter_mut().find(|o| o.id == id) else { return d.sel = Sel::None };
                match &mut o.kind {
                    Kind::Text { text, style, x, y, size, color, backing, look } => {
                        ui.label(RichText::new("Text").size(17.0).strong());
                        ui.add(egui::TextEdit::multiline(text).desired_rows(2).desired_width(f32::INFINITY));
                        if choice(ui, style, &[(TextStyle::Title, "Title"), (TextStyle::LowerThird, "Name tag"), (TextStyle::Caption, "Caption")]) {
                            (*x, *y, *size, *backing) = match style {
                                TextStyle::Title => (0.5, 0.5, 0.1, false),
                                TextStyle::LowerThird => (0.06, 0.84, 0.05, true),
                                TextStyle::Caption => (0.5, 0.9, 0.045, true),
                            };
                        }
                        slider(ui, "Size", size, 0.02..=0.4, true);
                        ui.horizontal(|ui| {
                            side_label(ui, "Colour");
                            ui.color_edit_button_srgb(color);
                        });
                        text_look(ui, look, backing, &self.fonts, true);
                        ui.label(RichText::new("Drag it on the picture to move it.").small().color(DIM));
                    }
                    Kind::Image { x, y, w, opacity, .. } => {
                        ui.label(RichText::new("Picture").size(17.0).strong());
                        ui.horizontal(|ui| {
                            for (l, v) in [("Logo", (0.92, 0.1, 0.1)), ("Middle", (0.5, 0.5, 0.4)), ("Full screen", (0.5, 0.5, 1.0))] {
                                if ui.button(l).clicked() {
                                    (*x, *y, *w) = v;
                                }
                            }
                        });
                        slider(ui, "Width", w, 0.02..=1.0, true);
                        let mut x = *opacity as f64;
                        slider(ui, "Opacity", &mut x, 0.0..=1.0, true);
                        *opacity = x as f32;
                    }
                    Kind::Shape { form, x, y, w, h, color, width, fill, n, pinned } => {
                        ui.label(RichText::new("Shape").size(17.0).strong());
                        let old = *form;
                        for row in [[(Form::Arrow, "Arrow"), (Form::Line, "Line"), (Form::Step, "Step")], [(Form::Box, "Box"), (Form::Ellipse, "Ellipse"), (Form::Marker, "Highlight")]] {
                            choice(ui, form, &row);
                        }
                        if old != *form {
                            // Start each one at a size that makes sense, around the same middle.
                            let (cx, cy) = (*x + *w / 2.0, *y + *h / 2.0);
                            let a = d_ratio;
                            (*w, *h) = match form {
                                Form::Arrow | Form::Line => (0.15, -0.15),
                                Form::Box | Form::Ellipse => (0.3, 0.25),
                                Form::Marker => (0.3, 0.06),
                                Form::Step => (0.09 / a.max(1.0), 0.09 * a.min(1.0)),
                            };
                            (*x, *y) = (cx - *w / 2.0, cy - *h / 2.0);
                            if *form == Form::Marker && *color == [255, 64, 64] {
                                *color = [255, 225, 40];
                            } else if old == Form::Marker && *color == [255, 225, 40] {
                                *color = [255, 64, 64];
                            }
                            if *form == Form::Step {
                                *n = steps + 1;
                            }
                        }
                        ui.horizontal(|ui| {
                            side_label(ui, "Colour");
                            ui.color_edit_button_srgb(color);
                            if matches!(form, Form::Box | Form::Ellipse) {
                                ui.checkbox(fill, "Tint inside");
                            }
                        });
                        match form {
                            Form::Step => drop(ui.horizontal(|ui| {
                                side_label(ui, "Number");
                                ui.add(egui::DragValue::new(n).speed(0.1).range(0..=999));
                            })),
                            Form::Marker => {}
                            _ => slider(ui, "Line", width, 0.002..=0.05, true),
                        }
                        ui.checkbox(pinned, "Move with the picture when it zooms");
                        ui.label(RichText::new("Drag it on the picture. The dot changes its size and direction.").small().color(DIM));
                    }
                    Kind::Zoom { scale, follow, ease, tilt, .. } => {
                        ui.label(RichText::new("Zoom").size(17.0).strong());
                        slider(ui, "Amount", scale, 1.0..=5.0, true);
                        choice(ui, follow, &[(false, "One place"), (true, "Follow mouse")]);
                        let tip = if *follow { "The view glides after the mouse, and rests while the mouse stays near the middle." } else { "Drag the frame on the picture to choose where to look." };
                        ui.label(RichText::new(tip).small().color(DIM));
                        heading(ui, "MOVE");
                        choice(ui, ease, &[(Ease::Smooth, "Smooth"), (Ease::Quick, "Quick"), (Ease::Gentle, "Gentle")]);
                        choice(ui, ease, &[(Ease::Even, "Even"), (Ease::Spring, "Springy")]);
                        heading(ui, "LEAN IN SPACE");
                        for (l, v) in [("Sideways", &mut tilt.0), ("Back", &mut tilt.1)] {
                            ui.horizontal(|ui| {
                                side_label(ui, l);
                                ui.add(Slider::new(v, -35.0..=35.0).max_decimals(0).suffix("°").trailing_fill(true));
                            });
                        }
                        if *tilt != (0.0, 0.0) && ui.button("Straight").clicked() {
                            *tilt = (0.0, 0.0);
                        }
                    }
                    Kind::Blur { .. } => {
                        ui.label(RichText::new("Blur").size(17.0).strong());
                        ui.label(RichText::new("Drag the box over what you want to hide. Pull its corner to resize.").small().color(DIM));
                    }
                    Kind::Audio { volume, fade_in, fade_out, duck, .. } => {
                        ui.label(RichText::new("Sound").size(17.0).strong());
                        gain(ui, "Volume", volume);
                        slider(ui, "Fade in", fade_in, 0.0..=10.0, false);
                        slider(ui, "Fade out", fade_out, 0.0..=10.0, false);
                        ui.checkbox(duck, "Lower it while someone talks");
                    }
                }
                let now = d.player.time();
                if let Some((x, y)) = o.kind.place().map(|(x, y)| (*x, *y)) {
                    heading(ui, "MOVEMENT");
                    let mut on = !o.path.is_empty();
                    if ui.checkbox(&mut on, "Moves over time").changed() {
                        o.path = if on { vec![[(now - o.start).clamp(0.0, o.dur), x, y]] } else { vec![] };
                    }
                    if on {
                        ui.label(RichText::new(format!("{} stop{}. Move the playhead, then drag it to its next place.", o.path.len(), if o.path.len() == 1 { "" } else { "s" })).small().color(DIM));
                    }
                    if matches!(o.kind, Kind::Blur { .. }) {
                        track = ui.button("Follow what is under it").on_hover_text("Finds the same spot in every frame and keeps the blur on it, also while scrolling").clicked();
                    }
                }
                heading(ui, "TIME");
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Start").color(DIM));
                    ui.add(egui::DragValue::new(&mut o.start).speed(0.05).range(0.0..=1e6).max_decimals(2).suffix(" s"));
                    ui.label(RichText::new("Length").color(DIM));
                    ui.add(egui::DragValue::new(&mut o.dur).speed(0.05).range(0.1..=1e6).max_decimals(2).suffix(" s"));
                });
                ui.add_space(8.0);
                let gone = ui.button("Delete").clicked();
                if track {
                    self.track(id);
                }
                if gone {
                    self.delete();
                }
            }
            Sel::None => {
                ui.label(RichText::new("Video").size(17.0).strong());
                styled = style_panel(ui, &self.styles, &mut self.new_style, &mut self.set.style);
                let d = self.doc.as_mut().unwrap();
                heading(ui, "SHAPE");
                for (a, l) in Aspect::ALL {
                    ui.radio_value(&mut d.p.aspect, a, l);
                }
                heading(ui, "BACKGROUND");
                let l = &mut d.p.look;
                if choice(ui, &mut l.kind, &[(Back::Preset, "Ready"), (Back::Color, "Colour"), (Back::Picture, "Picture")]) | choice(ui, &mut l.kind, &[(Back::Moving, "Moving"), (Back::Screen, "Blurred screen")]) && l.padding == 0.0 {
                    (l.padding, l.radius) = (0.05, 0.02);
                }
                match l.kind {
                    Back::Preset => drop(ui.horizontal_wrapped(|ui| {
                        for (i, (name, a, b)) in BACKDROPS.iter().enumerate() {
                            let (r, resp) = ui.allocate_exact_size(vec2(23.0, 23.0), Sense::click());
                            let c = |c: &[u8; 3]| Color32::from_rgb(c[0], c[1], c[2]);
                            ui.painter().rect_filled(r, 6.0, c(a));
                            ui.painter().rect_filled(Rect::from_min_max(r.center_top(), r.max), 6.0, c(b));
                            if l.backdrop == i {
                                ui.painter().rect_stroke(r, 6.0, Stroke::new(2.0, ACCENT), StrokeKind::Outside);
                            }
                            if resp.on_hover_text(*name).clicked() {
                                l.backdrop = i;
                                if l.padding == 0.0 && i > 0 {
                                    (l.padding, l.radius) = (0.05, 0.02);
                                }
                            }
                        }
                    })),
                    Back::Color | Back::Moving => drop(ui.horizontal(|ui| {
                        ui.label(RichText::new("From").color(DIM));
                        ui.color_edit_button_srgb(&mut l.colors[0]);
                        ui.label(RichText::new("to").color(DIM));
                        ui.color_edit_button_srgb(&mut l.colors[1]);
                        if ui.small_button("Plain").on_hover_text("Use the first colour everywhere").clicked() {
                            l.colors[1] = l.colors[0];
                        }
                    })),
                    Back::Picture => {
                        ui.horizontal(|ui| {
                            pick_back = ui.button("Choose picture").clicked();
                            let n = l.picture.as_ref().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or("None yet".into());
                            ui.add(egui::Label::new(RichText::new(n).small().color(DIM)).truncate());
                        });
                        slider(ui, "Blur", &mut l.blur, 0.0..=1.0, true);
                    }
                    Back::Screen => slider(ui, "Blur", &mut l.blur, 0.0..=1.0, true),
                }
                slider(ui, "Border", &mut l.padding, 0.0..=0.2, true);
                slider(ui, "Corners", &mut l.radius, 0.0..=0.1, true);
                slider(ui, "Shadow", &mut l.shadow, 0.0..=1.0, true);
                heading(ui, "FRAME AROUND THE SCREEN");
                let old = l.frame;
                choice(ui, &mut l.frame, &[(Frame::None, "None"), (Frame::Window, "Window"), (Frame::Browser, "Browser")]);
                choice(ui, &mut l.frame, &[(Frame::Laptop, "Laptop"), (Frame::Phone, "Phone")]);
                if old != l.frame && l.padding < 0.03 {
                    l.padding = 0.05;
                }
                if l.frame != Frame::None {
                    ui.checkbox(&mut l.frame_light, "Light");
                }
                if l.frame == Frame::Browser {
                    ui.add(egui::TextEdit::singleline(&mut l.address).hint_text("Address to show").desired_width(f32::INFINITY));
                }
                heading(ui, "PART TO EXPORT");
                let mut mark = None;
                ui.horizontal(|ui| {
                    for (end, n, k) in [(false, "Start here", "I"), (true, "End here", "O")] {
                        if ui.button(n).on_hover_text(format!("At the playhead. Key: {k}")).clicked() {
                            mark = Some(end);
                        }
                    }
                });
                if let Some([a, b]) = d.p.part {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(format!("{} to {}", clock(a), clock(b))).color(DIM));
                        if ui.small_button("Everything").clicked() {
                            d.p.part = None;
                        }
                    });
                }
                marked = mark;
                let l = &mut d.p.look;
                heading(ui, "MOTION");
                ui.checkbox(&mut l.motion_blur, "Motion blur").on_hover_text("Smears fast moves like a film camera. Exports take longer where something moves.");
                if !d.p.markers.is_empty() {
                    heading(ui, "CHAPTERS");
                    let mut del = None;
                    for (i, m) in d.p.markers.iter_mut().enumerate() {
                        ui.horizontal(|ui| {
                            if ui.add(egui::Button::new(RichText::new(clock(m.t)).monospace()).small()).clicked() {
                                d.player.seek(m.t);
                            }
                            ui.add(egui::TextEdit::singleline(&mut m.name).desired_width(150.0));
                            if ui.small_button("x").clicked() {
                                del = Some(i);
                            }
                        });
                    }
                    if let Some(i) = del {
                        d.p.markers.remove(i);
                    }
                    if ui.button("Copy for YouTube").clicked() {
                        ui.ctx().copy_text(d.p.chapters());
                    }
                }
            }
        }
        if let Some(end) = marked {
            self.mark(end);
        }
        if let Some(s) = styled {
            self.style(s);
        }
        if pick_back {
            self.pick_picture(|p, f| p.look.picture = Some(f));
        }
    }
    fn style(&mut self, act: StyleAct) {
        use crate::styles;
        let (Some(dir), Some(d)) = (styles::dir(), &mut self.doc) else { return };
        let r = match act {
            StyleAct::Use(n) => styles::load(&dir, &n).map(|s| {
                let all = 0..d.p.clips.len();
                s.apply(&mut d.p, all);
                format!("{n} is on. Undo takes it off again")
            }),
            StyleAct::Save(n, items) => styles::Style::of(&d.p, None, items).save(&dir, &n).map(|_| format!("Saved as {n}")),
            StyleAct::Delete(n) => {
                styles::delete(&dir, &n);
                if self.set.style.as_ref() == Some(&n) {
                    self.set.style = None;
                }
                Ok(format!("{n} deleted"))
            }
        };
        self.styles = styles::list(&dir);
        match r {
            Ok(s) => self.say(s),
            Err(e) => self.fail(e),
        }
    }
    fn pick_picture(&mut self, set: fn(&mut Project, PathBuf)) {
        self.job("Choosing a picture", move |_| {
            let f = rfd::FileDialog::new().add_filter("Pictures", &["png", "jpg", "jpeg", "webp", "bmp"]).pick_file();
            Ok(Box::new(move |app: &mut App| {
                if let (Some(f), Some(d)) = (f, app.doc.as_mut()) {
                    set(&mut d.p, f);
                }
            }))
        });
    }
    /// Keeps a blur on the thing it covers.
    fn track(&mut self, id: Id) {
        let Some(d) = &self.doc else { return };
        let (p, file) = (d.p.clone(), d.file.clone());
        self.job("Following", move |prog| {
            let (path, lost) = crate::track::follow(&p, id, &|k| prog.store((k * 100.0) as u32, Relaxed))?;
            Ok(Box::new(move |app: &mut App| {
                let Some(d) = app.doc.as_mut().filter(|d| d.file == file) else { return };
                if let Some(o) = d.p.overlays.iter_mut().find(|o| o.id == id) {
                    o.path = path;
                }
                match lost {
                    None => app.say("The blur now moves with it. Play it once to check."),
                    Some(t) => app.fail(format!("The blur could not see it any more at {}. Check from there on, and drag it where needed.", clock(t))),
                }
            }))
        });
    }
}

/// Returns true when a pointer picture is to be chosen.
fn mouse_panel(ui: &mut Ui, d: &mut Doc) -> bool {
    ui.label(RichText::new("Mouse").size(17.0).strong());
    let tracks: Vec<_> = d.p.clips.iter().filter_map(|c| d.p.media(c.media)?.mouse.as_ref()).filter_map(|f| crate::mouse::get(f)).collect();
    if tracks.is_empty() {
        ui.label(RichText::new("These clips have no recorded mouse path. Recordings made with this version of Zipreel have one.").color(DIM));
        return false;
    }
    let clicks = tracks.iter().any(|t| !t.clicks.is_empty());
    heading(ui, "FOLLOW THE MOUSE");
    ui.horizontal(|ui| {
        let tip = if clicks { "Zooms in around every click and follows the mouse there" } else { "No clicks were recorded. Wayland desktops keep them private." };
        if ui.add_enabled(clicks, egui::Button::new("Zoom on clicks")).on_hover_text(tip).on_disabled_hover_text(tip).clicked() {
            d.p.zoom_on_clicks(0..d.p.clips.len(), 1.8);
        }
        if ui.button("Follow all the time").on_hover_text("One zoom over the whole video").clicked() {
            d.p.overlays.retain(|o| !matches!(o.kind, Kind::Zoom { follow: true, .. }));
            let (id, dur) = (d.p.id(), d.p.main_len());
            d.p.overlays.push(Overlay::new(id, 0.0, dur, Kind::zoom(1.6, true)));
        }
    });
    let mut zooms: Vec<&mut f64> = d.p.overlays.iter_mut().filter_map(|o| if let Kind::Zoom { follow: true, scale, .. } = &mut o.kind { Some(scale) } else { None }).collect();
    if let Some(first) = zooms.first().map(|z| **z) {
        let mut z = first * 100.0;
        ui.horizontal(|ui| {
            side_label(ui, "Zoom");
            if ui.add(Slider::new(&mut z, 110.0..=400.0).max_decimals(0).suffix("%").trailing_fill(true)).changed() {
                zooms.iter_mut().for_each(|s| **s = z / 100.0);
            }
        });
        ui.label(RichText::new("Each zoom is a purple bar on the timeline. Drag, trim or delete it there.").small().color(DIM));
    }
    let p = &mut d.p.pointer;
    let pct = |ui: &mut Ui, l: &str, v: &mut f64, r: std::ops::RangeInclusive<f64>| {
        let mut k = *v * 100.0;
        ui.horizontal(|ui| {
            side_label(ui, l);
            if ui.add(Slider::new(&mut k, r).max_decimals(0).suffix("%").trailing_fill(true)).changed() {
                *v = k / 100.0;
            }
        });
    };
    heading(ui, "POINTER");
    ui.checkbox(&mut p.show, "Show the pointer");
    if p.show {
        pct(ui, "Size", &mut p.size, 50.0..=400.0);
        ui.checkbox(&mut p.hide_idle, "Hide it while it rests");
    }
    let mut pick = false;
    if p.show {
        choice(ui, &mut p.arrow, &[(Arrow::Dark, "Dark"), (Arrow::Light, "Light"), (Arrow::Dot, "Dot"), (Arrow::Picture, "Own")]);
        if p.arrow == Arrow::Picture {
            ui.horizontal(|ui| {
                pick = ui.button("Choose picture").on_hover_text("A PNG with a clear background").clicked();
                let n = p.picture.as_ref().and_then(|f| f.file_name()).map_or("None yet".into(), |n| n.to_string_lossy().into_owned());
                ui.add(egui::Label::new(RichText::new(n).small().color(DIM)).truncate());
            });
            pct(ui, "Tip across", &mut p.tip.0, 0.0..=100.0);
            pct(ui, "Tip down", &mut p.tip.1, 0.0..=100.0);
        }
    }
    pct(ui, "Smoothing", &mut p.smooth, 0.0..=100.0);
    heading(ui, "CLICKS");
    choice(ui, &mut p.click, &[(Click::None, "None"), (Click::Ring, "Ring"), (Click::Ripple, "Ripple")]);
    let mut loud = p.sound as f64;
    pct(ui, "Sound", &mut loud, 0.0..=100.0);
    p.sound = loud as f32;
    heading(ui, "HIGHLIGHT");
    choice(ui, &mut p.highlight, &[(Highlight::None, "None"), (Highlight::Glow, "Glow"), (Highlight::Spotlight, "Spotlight")]);
    if p.click != Click::None || p.highlight == Highlight::Glow {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Colour").color(DIM));
            ui.color_edit_button_srgb(&mut p.color);
        });
    }
    if d.p.media.iter().any(|m| m.keys.is_some()) {
        let k = &mut d.p.keys;
        heading(ui, "SHORTCUTS YOU PRESSED");
        ui.checkbox(&mut k.show, "Show them");
        if k.show {
            ui.checkbox(&mut k.only_shortcuts, "Leave out single keys like Enter");
            choice(ui, &mut k.light, &[(false, "Dark"), (true, "Light")]);
            pct(ui, "Size", &mut k.size, 2.0..=12.0);
            pct(ui, "Across", &mut k.x, 5.0..=95.0);
            pct(ui, "Height", &mut k.y, 5.0..=95.0);
        }
    }
    pick
}
fn tune_panel(ui: &mut Ui, name: &str, t: &mut Tune, slider: &dyn Fn(&mut Ui, &str, &mut f64, std::ops::RangeInclusive<f64>, bool)) {
    egui::CollapsingHeader::new(name).default_open(*t != Tune::default()).show(ui, |ui| {
        ui.spacing_mut().indent = 0.0;
        for (l, v) in [("Brightness", &mut t.light), ("Contrast", &mut t.contrast), ("Colour", &mut t.colour), ("Warmth", &mut t.warmth)] {
            slider(ui, l, v, -1.0..=1.0, true);
        }
        if ui.add_enabled(*t != Tune::default(), egui::Button::new("Reset")).clicked() {
            *t = Tune::default();
        }
    });
}

fn pauses_panel(ui: &mut Ui, d: &mut Doc) {
    let Some(s) = &mut d.pauses else { return };
    ui.label(RichText::new("Remove pauses").size(17.0).strong());
    ui.label(RichText::new("The parts marked red on the timeline will be cut.").small().color(DIM));
    ui.add_space(6.0);
    let row = |ui: &mut Ui, l: &str, w: Slider| {
        ui.label(RichText::new(l).color(DIM));
        ui.add(w.trailing_fill(true));
    };
    row(ui, "How quiet counts as a pause", Slider::new(&mut s.sensitivity, 0.0..=1.0).show_value(false));
    row(ui, "Shortest pause to cut", Slider::new(&mut s.min_len, 0.3..=3.0).max_decimals(1).suffix(" s"));
    row(ui, "Breathing room to keep", Slider::new(&mut s.keep, 0.0..=0.5).max_decimals(2).suffix(" s"));
    let key = (s.sensitivity, s.min_len, s.keep, d.p.clips.len());
    if s.key != Some(key) {
        s.key = Some(key);
        s.found = find_pauses(&d.p, s);
    }
    let total: f64 = s.found.iter().map(|r| r.1 - r.0).sum();
    ui.add_space(6.0);
    ui.label(RichText::new(if s.found.is_empty() { "No pauses found".into() } else { format!("{} pause{}, {total:.1} s shorter", s.found.len(), if s.found.len() == 1 { "" } else { "s" }) }).strong());
    ui.add_space(6.0);
    let mut close = false;
    ui.horizontal(|ui| {
        if ui.add_enabled_ui(!s.found.is_empty(), |ui| primary(ui, "Cut them")).inner.clicked() {
            // Back to front, so earlier positions stay valid.
            for &(a, b) in s.found.iter().rev() {
                d.p.cut(a, b);
            }
            close = true;
        }
        if ui.button("Cancel").clicked() {
            close = true;
        }
    });
    if close {
        d.pauses = None;
        d.player.seek(d.player.time().min(d.p.main_len()));
    }
}

/// The name in front of a slider, always equally wide so the sliders line up.
pub(super) fn side_label(ui: &mut Ui, text: &str) {
    ui.allocate_ui_with_layout(vec2(74.0, 20.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
        ui.set_min_width(74.0);
        ui.label(RichText::new(text).color(DIM));
    });
}

/// Font, outline, plate and animation, for titles and captions alike.
pub(super) fn text_look(ui: &mut Ui, l: &mut TextLook, backing: &mut bool, fonts: &Mutex<Vec<String>>, title: bool) {
    ui.horizontal(|ui| {
        side_label(ui, "Font");
        egui::ComboBox::from_id_salt("font").selected_text(&l.font).width(150.0).height(340.0).show_ui(ui, |ui| {
            for f in fonts.lock().unwrap().iter() {
                ui.selectable_value(&mut l.font, f.clone(), f);
            }
        });
    });
    ui.horizontal(|ui| {
        ui.toggle_value(&mut l.bold, "Bold");
        ui.toggle_value(&mut l.italic, "Italic");
        ui.toggle_value(&mut l.upper, "CAPITALS");
    });
    if title {
        choice(ui, &mut l.align, &[(Align::Left, "Left"), (Align::Middle, "Middle"), (Align::Right, "Right")]);
    }
    let pct = |ui: &mut Ui, name: &str, v: &mut f64, most: f64| {
        let mut k = *v * 100.0;
        if ui.add(Slider::new(&mut k, 0.0..=most).max_decimals(0).suffix("%").trailing_fill(true)).on_hover_text(name).changed() {
            *v = k / 100.0;
        }
    };
    ui.horizontal(|ui| {
        side_label(ui, "Outline");
        pct(ui, "Outline", &mut l.outline, 20.0);
    });
    if l.outline > 0.0 {
        ui.horizontal(|ui| {
            side_label(ui, "");
            ui.color_edit_button_srgb(&mut l.outline_color);
        });
    }
    ui.horizontal(|ui| {
        ui.checkbox(backing, "Plate behind");
        if *backing {
            ui.color_edit_button_srgb(&mut l.plate);
        }
    });
    if *backing {
        ui.horizontal(|ui| {
            side_label(ui, "Strength");
            pct(ui, "Plate strength", &mut l.plate_alpha, 100.0);
        });
    } else {
        ui.checkbox(&mut l.shadow, "Soft shadow");
    }
    if title {
        heading(ui, "ANIMATION");
        choice(ui, &mut l.anim, &[(Anim::None, "None"), (Anim::Fade, "Fade"), (Anim::Slide, "Slide")]);
        choice(ui, &mut l.anim, &[(Anim::Pop, "Pop"), (Anim::Type, "Typing"), (Anim::Words, "Words")]);
    }
}

enum StyleAct {
    Use(String),
    Save(String, bool),
    Delete(String),
}
/// Saved styles: use one, keep this one, or choose one for new recordings.
fn style_panel(ui: &mut Ui, own: &[String], new: &mut Option<(String, bool)>, always: &mut Option<String>) -> Option<StyleAct> {
    use crate::styles;
    let mut act = None;
    heading(ui, "STYLE");
    ui.horizontal(|ui| {
        egui::ComboBox::from_id_salt("style").selected_text("Use a style").width(150.0).show_ui(ui, |ui| {
            for n in own.iter().map(|s| s.as_str()).chain(styles::READY.into_iter().filter(|r| !own.iter().any(|o| o == r))) {
                if ui.selectable_label(false, n).clicked() {
                    act = Some(StyleAct::Use(n.into()));
                }
            }
        });
        if ui.button("Save this").on_hover_text("Keep this look, sound and layout for other videos").clicked() {
            *new = Some((String::new(), false));
        }
    });
    if let Some((name, items)) = new {
        ui.add(egui::TextEdit::singleline(name).hint_text("Name, like My channel").desired_width(f32::INFINITY));
        ui.checkbox(items, "With texts, pictures and shapes").on_hover_text("For a logo, an intro title or an ending that every video has");
        let n = styles::tidy(name);
        let old = own.contains(&n);
        let mut done = false;
        ui.horizontal(|ui| {
            if ui.add_enabled(!n.is_empty(), egui::Button::new(if old { "Replace" } else { "Save" })).clicked() {
                act = Some(StyleAct::Save(n, *items));
                done = true;
            }
            done |= ui.button("Cancel").clicked();
        });
        if done {
            *new = None;
        }
    }
    ui.horizontal(|ui| {
        ui.label(RichText::new("New recordings").small().color(DIM));
        egui::ComboBox::from_id_salt("always").selected_text(always.as_deref().unwrap_or("Plain")).width(110.0).show_ui(ui, |ui| {
            ui.selectable_value(always, None, "Plain");
            for n in own.iter().map(|s| s.as_str()).chain(styles::READY) {
                ui.selectable_value(always, Some(n.to_string()), n);
            }
        });
    });
    if !own.is_empty() {
        egui::CollapsingHeader::new(RichText::new("Delete styles").small().color(DIM)).show(ui, |ui| {
            for n in own {
                ui.horizontal(|ui| {
                    if ui.small_button("Delete").clicked() {
                        act = Some(StyleAct::Delete(n.clone()));
                    }
                    ui.label(n);
                });
            }
        });
    }
    act
}
