use super::*;
use crate::render::{cam_rect, zoom_at};
use crate::wave::PPS;
use egui::{Color32, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, TextureOptions, Ui, pos2, vec2};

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
pub(super) fn find_pauses(p: &Project, s: &Pauses) -> Vec<(f64, f64)> {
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

impl Pauses {
    pub fn new() -> Pauses {
        Pauses { sensitivity: 0.4, min_len: 0.7, keep: 0.15, found: vec![], key: None }
    }
}
impl App {
    pub(super) fn edit_page(&mut self, ui: &mut Ui) {
        let Some(d) = &mut self.doc else {
            egui::CentralPanel::default().show(ui, |ui| {
                ui.vertical_centered(|ui| {
                    ui.add_space(ui.available_height() * 0.36);
                    ui.label(icon(icons::FILM, 42.0).color(pal().dim));
                    ui.label(RichText::new("Nothing to edit yet").size(20.0).strong());
                    ui.label(RichText::new("Record something, open a file, or drop a video here.").color(pal().dim));
                    ui.add_space(8.0);
                    if primary_icon(ui, icons::FOLDER_OPEN, "Open files").clicked() {
                        self.pick_files();
                    }
                });
            });
            return;
        };
        if let Some(t) = d.until {
            if !d.player.playing() || d.player.time() >= t {
                d.player.play(false);
                d.until = None;
            }
        }
        if let Some(i) = d.player.take_frame() {
            match &mut d.tex {
                Some(t) => t.set(i, TextureOptions::LINEAR),
                None => d.tex = Some(ui.ctx().load_texture("preview", i, TextureOptions::LINEAR)),
            }
        }
        let p = pal();
        egui::Panel::bottom("tl").default_size(306.0).size_range(200.0..=580.0).resizable(true).frame(egui::Frame::new().fill(p.panel)).show(ui, |ui| {
            self.strip(ui);
            let act = self.doc.as_mut().and_then(|d| timeline::show(ui, d));
            if let Some(a) = act {
                self.run(a);
            }
        });
        egui::Panel::right("rail").exact_size(66.0).frame(egui::Frame::new().fill(p.panel).inner_margin(egui::Margin::symmetric(4, 6))).show(ui, |ui| {
            egui::ScrollArea::vertical().scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden).show(ui, |ui| self.rail(ui));
        });
        egui::Panel::right("insp").exact_size(304.0).frame(egui::Frame::new().fill(p.panel)).show(ui, |ui| {
            let side = self.doc.as_ref().map(|d| (d.side, d.sel, d.pauses.is_some()));
            egui::ScrollArea::vertical().id_salt(format!("{side:?}")).auto_shrink([false, false]).show(ui, |ui| {
                egui::Frame::new().inner_margin(egui::Margin { left: 14, right: 14, top: 12, bottom: 16 }).show(ui, |ui| self.inspector(ui));
            });
        });
        egui::CentralPanel::default().frame(egui::Frame::new().fill(p.bg).inner_margin(14.0)).show(ui, |ui| self.stage_view(ui));
    }

    /// The tabs at the right edge. They are always there, whatever is selected.
    fn rail(&mut self, ui: &mut Ui) {
        let Some(d) = &mut self.doc else { return };
        ui.spacing_mut().item_spacing.y = 2.0;
        let (i, l) = match d.sel {
            Sel::Overlay(id) => d.p.overlays.iter().find(|o| o.id == id).map_or((icons::FILM, "Clip"), |o| super::timeline::face(&o.kind)),
            Sel::Join(_) => (icons::BLEND, "Transition"),
            _ => (icons::FILM, "Clip"),
        };
        let tabs = [
            (Side::Look, icons::PALETTE, "Look", "Background, corners, shadow, frame and shape of the video"),
            (Side::Themes, icons::SWATCH_BOOK, "Themes", "Ready-made and own themes, your colours and your font"),
            (Side::Item, i, l, "What is selected on the timeline"),
            (Side::Camera, icons::CAMERA, "Camera", "Layout, shape, place and background of the camera"),
            (Side::Mouse, icons::MOUSE_POINTER_2, "Mouse", "Zoom on clicks, pointer, click effects and shortcuts"),
            (Side::Words, icons::CAPTIONS, "Captions", "Captions, subtitles, and cutting the video by its words"),
            (Side::Sound, icons::AUDIO_LINES, "Sound", "Voice-over, sound effects, equaliser and levels"),
            (Side::Chapters, icons::BOOKMARK, "Chapters", "Chapters for YouTube"),
        ];
        for (s, i, l, tip) in tabs {
            if tool(ui, i, l, tip, d.side == s && d.pauses.is_none(), vec2(58.0, 48.0)).clicked() {
                d.side = s;
                d.pauses = None;
            }
        }
    }

    fn inspector(&mut self, ui: &mut Ui) {
        let Some(d) = &mut self.doc else { return };
        if d.pauses.is_some() {
            return pauses_panel(ui, d);
        }
        match d.side {
            Side::Look => self.look_panel(ui),
            Side::Themes => self.themes_panel(ui),
            Side::Item => self.item_panel(ui),
            Side::Camera => self.camera_panel(ui),
            Side::Mouse => self.mouse_panel(ui),
            Side::Words => self.words_panel(ui),
            Side::Sound => self.sound_panel(ui),
            Side::Chapters => self.chapters_panel(ui),
        }
    }

    /// Play, the tools, and the size of the timeline. With a stretch selected the tools are those that work on it.
    fn strip(&mut self, ui: &mut Ui) {
        let Some(d) = &mut self.doc else { return };
        let (t, len, playing, region, part) = (d.player.time(), d.p.main_len(), d.player.playing(), d.region, d.p.part);
        let any = d.sel != Sel::None;
        let p = pal();
        let mut act = None;
        let frame = egui::Frame::new().fill(if region.is_some() { p.accent.gamma_multiply(0.10) } else { p.panel }).inner_margin(egui::Margin { left: 10, right: 10, top: 5, bottom: 3 });
        frame.show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                if play_button(ui, playing).on_hover_text("Play or pause (Space)").clicked() {
                    act = Some("play");
                }
                ui.add_space(8.0);
                let (r, _) = ui.allocate_exact_size(vec2(70.0, 44.0), Sense::hover());
                let mono = |s: f32| egui::FontId::monospace(s);
                ui.painter().text(r.left_center() - vec2(0.0, 7.0), egui::Align2::LEFT_CENTER, format!("{}.{}", clock(t), (t * 10.0) as i64 % 10), mono(16.0), p.text);
                ui.painter().text(r.left_center() + vec2(0.0, 10.0), egui::Align2::LEFT_CENTER, clock(len), mono(11.0), p.dim);
                let size = vec2(54.0, 44.0);
                let gap = |ui: &mut Ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(9.0, 44.0), Sense::hover());
                    ui.painter().vline(r.center().x, r.shrink2(vec2(0.0, 9.0)).y_range(), Stroke::new(1.0, p.line));
                };
                if let Some([a, b]) = region {
                    let (r, _) = ui.allocate_exact_size(vec2(82.0, 44.0), Sense::hover());
                    ui.painter().text(r.left_center() - vec2(0.0, 7.0), egui::Align2::LEFT_CENTER, "Selected", egui::FontId::proportional(11.0), p.accent);
                    ui.painter().text(r.left_center() + vec2(0.0, 8.0), egui::Align2::LEFT_CENTER, format!("{:.1} seconds", b - a), egui::FontId::proportional(12.0), p.text);
                    let mut b = |ui: &mut Ui, i, l, tip, id| {
                        if tool(ui, i, l, tip, false, size).clicked() {
                            act = Some(id);
                        }
                    };
                    b(ui, icons::SCISSORS, "Cut out", "Take this stretch out of the video (Delete)", "delete");
                    b(ui, icons::CROP, "Keep only", "Take everything else out", "keep");
                    gap(ui);
                    let slow = tool(ui, icons::TURTLE, "Slow", "Slow motion", false, size);
                    let fast = tool(ui, icons::RABBIT, "Fast", "Speed it up", false, size);
                    for (resp, list) in [(slow, [("slow2", "Half speed"), ("slow4", "Quarter speed"), ("normal", "Normal speed")]), (fast, [("fast2", "2× speed"), ("fast4", "4× speed"), ("fast8", "8× speed")])] {
                        egui::Popup::menu(&resp).show(|ui| {
                            for (id, l) in list {
                                if menu_item(ui, icons::GAUGE, l, "").clicked() {
                                    act = Some(id);
                                }
                            }
                        });
                    }
                    let mut b = |ui: &mut Ui, i, l, tip, id| {
                        if tool(ui, i, l, tip, false, size).clicked() {
                            act = Some(id);
                        }
                    };
                    gap(ui);
                    b(ui, icons::ZOOM_IN, "Zoom", "Zoom in for this stretch", "zoom");
                    b(ui, icons::EYE_OFF, "Blur", "Hide something for this stretch", "blur");
                    b(ui, icons::TYPE, "Text", "Show a text for this stretch", "text");
                    b(ui, icons::HIGHLIGHTER, "Highlight", "Mark something for this stretch", "highlight");
                    gap(ui);
                    b(ui, icons::VOLUME_X, "Mute", "Silence this stretch, or bring its sound back", "mute");
                    b(ui, icons::DOWNLOAD, "Export", "Export only this stretch", "export-part");
                } else {
                    gap(ui);
                    let live = len > 0.0;
                    let mut b = |ui: &mut Ui, on: bool, i, l, tip, id| {
                        if ui.add_enabled_ui(on, |ui| tool(ui, i, l, tip, false, size)).inner.clicked() {
                            act = Some(id);
                        }
                    };
                    b(ui, live, icons::SCISSORS, "Split", "Cut at the playhead (S). Q and W trim before and after it", "split");
                    b(ui, any, icons::TRASH_2, "Delete", "Remove what is selected and close the gap (Delete)", "delete");
                    b(ui, live, icons::SNOWFLAKE, "Freeze", "Hold the picture at the playhead for two seconds", "freeze");
                    b(ui, live, icons::BLEND, "Transition", "How one clip turns into the next (X)", "transition");
                    b(ui, live, icons::EAR, "Pauses", "Find silent stretches and cut them all at once", "pauses");
                    gap(ui);
                    b(ui, live, icons::TYPE, "Text", "Title, name tag, caption and more", "text");
                    let shape = ui.add_enabled_ui(live, |ui| tool(ui, icons::SHAPES, "Shape", "Arrow, box, highlight or step number", false, size)).inner;
                    egui::Popup::menu(&shape).show(|ui| {
                        for (id, i, l) in [("arrow", icons::ARROW_UP_RIGHT, "Arrow"), ("line", icons::SLASH, "Line"), ("box", icons::SQUARE, "Box"), ("ellipse", icons::CIRCLE, "Circle"), ("highlight", icons::HIGHLIGHTER, "Highlight"), ("step", icons::HASH, "Step number")] {
                            if menu_item(ui, i, l, "").clicked() {
                                act = Some(id);
                            }
                        }
                    });
                    let mut b = |ui: &mut Ui, on: bool, i, l, tip, id| {
                        if ui.add_enabled_ui(on, |ui| tool(ui, i, l, tip, false, size)).inner.clicked() {
                            act = Some(id);
                        }
                    };
                    b(ui, live, icons::ZOOM_IN, "Zoom", "Zoom in on part of the screen (Z)", "zoom");
                    b(ui, live, icons::EYE_OFF, "Blur", "Hide something private (B)", "blur");
                    b(ui, live, icons::BOOKMARK, "Chapter", "Mark a YouTube chapter here (M)", "chapter");
                    b(ui, true, icons::IMAGE_PLUS, "Media", "Add video, pictures or music", "media");
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if region.is_some() {
                        if icon_button(ui, icons::X, "Nothing selected (Escape)").clicked() {
                            act = Some("clear");
                        }
                        return;
                    }
                    for (i, tip, id) in [(icons::MAXIMIZE_2, "Show the whole timeline", "fit"), (icons::PLUS, "Larger (Ctrl+scroll)", "in"), (icons::MINUS, "Smaller (Ctrl+scroll)", "out")] {
                        if icon_button(ui, i, tip).clicked() {
                            act = Some(id);
                        }
                    }
                    if let Some([a, b]) = part {
                        ui.add_space(6.0);
                        let s = format!("Exports {} to {}", clock(a), clock(b));
                        if ui.add(egui::Button::new((RichText::new(s).small(), icon(icons::X, 12.0))).fill(p.accent.gamma_multiply(0.2))).on_hover_text("Click to export the whole video again").clicked() {
                            act = Some("export-all");
                        }
                    }
                });
            });
        });
        if let Some(a) = act {
            self.run(a);
        }
    }

    pub(super) fn add_overlay(&mut self, dur: f64, mut kind: Kind) {
        let Some(d) = &mut self.doc else { return };
        if let Kind::Shape { x, y, w, h, pinned: true, .. } = &mut kind {
            // Put it where it can be seen, also in the middle of a zoom.
            let z = crate::render::zoom_at(&d.p, d.player.time());
            (*x, *y, *w, *h) = (*x / z.0 + z.1, *y / z.0 + z.2, *w / z.0, *h / z.0);
        }
        let len = d.p.main_len();
        let (start, dur) = match d.region.take() {
            Some([a, b]) => (a, b - a),
            None => {
                let start = d.player.time().min((len - 0.5).max(0.0));
                (start, dur.min((len - start).max(0.5)))
            }
        };
        let id = d.p.id();
        d.p.overlays.push(Overlay::new(id, start, dur, kind));
        d.sel = Sel::Overlay(id);
        // Titles and pictures fade in, so step past that or the new item looks missing.
        let t = d.player.time();
        if !d.player.playing() && (t < start + FADE || t > start + dur) {
            d.player.seek(start + FADE.min(dur / 2.0));
        }
    }
    pub(super) fn split(&mut self) {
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
    pub(super) fn delete(&mut self) {
        if self.cut_words() {
            return;
        }
        let Some(d) = &mut self.doc else { return };
        if let Some([a, b]) = d.region.take() {
            d.p.cut(a, b);
            return d.player.seek(a);
        }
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
            Sel::Join(id) => d.p.clips.iter_mut().filter(|c| c.id == id).for_each(|c| c.join = Join::Cut),
            Sel::None => {}
        }
        d.sel = Sel::None;
    }
    /// Trim everything before or after the playhead off the clip under it.
    pub(super) fn trim_to_playhead(&mut self, before: bool) {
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

    pub(super) fn copy(&mut self) -> bool {
        let Some(d) = &self.doc else { return false };
        self.copied = match d.sel {
            Sel::Clip(id) => d.p.clips.iter().find(|c| c.id == id).and_then(|c| Some(Copied::Clip(c.clone(), d.p.media(c.media)?.clone()))),
            Sel::Overlay(id) => d.p.overlays.iter().find(|o| o.id == id).map(|o| {
                let m = if let Kind::Audio { media, .. } = o.kind { d.p.media(media).cloned() } else { None };
                Copied::Overlay(o.clone(), m)
            }),
            Sel::Join(_) | Sel::None => return false,
        };
        // Something has to be on the computer's clipboard, or Ctrl+V does not reach the app.
        self.ctx.copy_text("Zigframe".into());
        self.copied.is_some()
    }
    pub(super) fn paste(&mut self) {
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
    pub(super) fn freeze(&mut self) {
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
        for (k, act) in [(Key::S, "split"), (Key::Delete, "delete"), (Key::Backspace, "delete"), (Key::Q, "trim-before"), (Key::W, "trim-after"), (Key::M, "chapter"), (Key::T, "text"), (Key::Z, "zoom"), (Key::B, "blur"), (Key::X, "transition"), (Key::Escape, "clear")] {
            if hit(k) {
                self.run(act);
            }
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
    /// Moves the start or the end of the selected stretch to the playhead.
    fn mark(&mut self, end: bool) {
        let Some(d) = &mut self.doc else { return };
        let (t, len) = (d.player.time(), d.p.main_len());
        let [mut a, mut b] = d.region.unwrap_or([0.0, len]);
        if end { b = t } else { a = t }
        if b - a < MIN_LEN {
            (a, b) = if end { (0.0, t) } else { (t, len) };
        }
        d.region = (b - a > MIN_LEN).then_some([a, b]);
        d.sel = Sel::None;
    }
    pub(super) fn add_marker(&mut self) {
        let Some(d) = &mut self.doc else { return };
        let t = d.player.time();
        if !d.p.markers.iter().any(|m| (m.t - t).abs() < 0.5) {
            let n = d.p.markers.len() + 1;
            d.p.markers.push(Marker { t, name: format!("Chapter {n}") });
            d.p.markers.sort_by(|a, b| a.t.total_cmp(&b.t));
            (d.sel, d.side) = (Sel::None, Side::Chapters);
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
        ui.painter().add(egui::Shadow { offset: [0, 4], blur: 24, spread: 0, color: Color32::from_black_alpha(90) }.as_shape(pic, 0.0));
        if let Some(t) = &d.tex {
            ui.painter().image(t.id(), pic, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
        }
        if d.p.clips.is_empty() {
            ui.painter().text(pic.center(), egui::Align2::CENTER_CENTER, "Drop a video here, or press Media", egui::FontId::proportional(15.0), pal().dim);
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
            Sel::Join(_) | Sel::None => {}
        }
        let clip = ui.painter_at(pic.expand(2.0));
        if let Some((b, sizable)) = boxed {
            clip.rect_stroke(b, 2.0, Stroke::new(1.5, pal().accent), StrokeKind::Outside);
            if sizable {
                clip.circle_filled(handle.unwrap_or(b.right_bottom()), 6.0, pal().accent);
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
                Sel::Join(_) | Sel::None => {}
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
                    // Whatever is drawn under the pointer comes first.
                    let q = resp.interact_pointer_pos().unwrap_or_default();
                    let hit = d.p.overlays.iter().rev().filter(|o| now >= o.start && now < o.end()).find(|o| match &*o.placed(now) {
                        Kind::Text { .. } => crate::render::DRAWN.lock().unwrap().iter().any(|(id, [x, y, w, h])| *id == o.id && Rect::from_min_size(at(*x, *y), vec2(*w as f32 * pic.width(), *h as f32 * pic.height())).contains(q)),
                        Kind::Shape { x, y, w, h, pinned, .. } => (if *pinned { Rect::from_two_pos(atz(*x, *y), atz(x + w, y + h)) } else { Rect::from_two_pos(at(*x, *y), at(x + w, y + h)) }).expand(4.0).contains(q),
                        Kind::Image { x, y, w, .. } => Rect::from_center_size(at(*x, *y), vec2(*w as f32 * pic.width(), *w as f32 * pic.width() * 0.6)).contains(q),
                        Kind::Blur { x, y, w, h } => Rect::from_min_max(atz(*x, *y), atz(x + w, y + h)).contains(q),
                        _ => false,
                    });
                    if let Some(o) = hit {
                        d.sel = Sel::Overlay(o.id);
                    } else if let Some((i, _)) = d.p.clip_at(now) {
                        let c = &d.p.clips[i];
                        d.sel = Sel::Clip(c.id);
                        let cam = c.layout == Layout::ScreenCam && d.p.media(c.media).is_some_and(|m| m.camera.is_some());
                        let r = cam_rect(c, pic.width() as f64, pic.height() as f64, z.0);
                        if cam && Rect::from_min_size(pic.min + vec2(r.x as f32, r.y as f32), vec2(r.w as f32, r.h as f32)).contains(q) {
                            d.side = Side::Camera;
                        }
                    }
                }
            }
        }
    }

    pub(super) fn pick_picture(&mut self, set: fn(&mut Project, PathBuf)) {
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
    pub(super) fn track(&mut self, id: Id) {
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

fn pauses_panel(ui: &mut Ui, d: &mut Doc) {
    let Some(s) = &mut d.pauses else { return };
    title(ui, icons::EAR, "Cut pauses");
    note(ui, "The parts marked red on the timeline will be cut.");
    ui.add_space(6.0);
    let mut quiet = s.sensitivity as f64;
    slide(ui, "Quietness", &mut quiet, 0.0..=1.0, Unit::Percent);
    s.sensitivity = quiet as f32;
    slide(ui, "Shortest", &mut s.min_len, 0.3..=3.0, Unit::Seconds);
    slide(ui, "Keep", &mut s.keep, 0.0..=0.5, Unit::Seconds);
    note(ui, "Quietness is how soft counts as silence. Keep leaves some breathing room.");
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
        if ui.add_enabled_ui(!s.found.is_empty(), |ui| primary_icon(ui, icons::SCISSORS, "Cut them")).inner.clicked() {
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

