//! Everything the editor can do, by name. Buttons, menus, keys and the search box all end up here.
use super::item_view::{new_shape, new_text};
use super::*;
use egui::{RichText, Ui, vec2};

/// Name inside the app, picture, words, key.
type Cmd = (&'static str, &'static str, &'static str, &'static str);
#[rustfmt::skip]
static ALL: &[Cmd] = &[
    ("play", icons::PLAY, "Play or pause", "Space"),
    ("split", icons::SCISSORS, "Split at the playhead", "S"),
    ("trim-before", icons::ARROW_LEFT_TO_LINE, "Trim off all before the playhead", "Q"),
    ("trim-after", icons::ARROW_RIGHT_TO_LINE, "Trim off all after the playhead", "W"),
    ("delete", icons::TRASH_2, "Delete what is selected", "Del"),
    ("keep", icons::CROP, "Keep only the selected stretch", ""),
    ("slow2", icons::TURTLE, "Slow motion: half speed", ""),
    ("slow4", icons::TURTLE, "Slow motion: quarter speed", ""),
    ("fast2", icons::RABBIT, "Speed up: 2×", ""),
    ("fast4", icons::RABBIT, "Speed up: 4×", ""),
    ("normal", icons::GAUGE, "Normal speed", ""),
    ("freeze", icons::SNOWFLAKE, "Freeze the picture", ""),
    ("mute", icons::VOLUME_X, "Mute or bring back the sound", ""),
    ("pauses", icons::EAR, "Cut pauses", ""),
    ("transition", icons::BLEND, "Add a transition between two clips", "X"),
    ("join-all", icons::BLEND, "Transition on every cut", ""),
    ("join-none", icons::ERASER, "Remove every transition", ""),
    ("polish", icons::WAND_SPARKLES, "Polish the video for me", ""),
    ("text", icons::TYPE, "Add text", "T"),
    ("zoom", icons::ZOOM_IN, "Add zoom", "Z"),
    ("follow", icons::MOUSE_POINTER_2, "Zoom in on clicks", ""),
    ("blur", icons::EYE_OFF, "Blur something private", "B"),
    ("arrow", icons::ARROW_UP_RIGHT, "Add arrow", ""),
    ("line", icons::SLASH, "Add line", ""),
    ("box", icons::SQUARE, "Add box", ""),
    ("ellipse", icons::CIRCLE, "Add circle", ""),
    ("highlight", icons::HIGHLIGHTER, "Add highlight", ""),
    ("step", icons::HASH, "Add step number", ""),
    ("chapter", icons::BOOKMARK, "Add chapter here", "M"),
    ("media", icons::IMAGE_PLUS, "Add video, pictures or music", "Ctrl+O"),
    ("copy", icons::COPY, "Copy", "Ctrl+C"),
    ("paste", icons::STICKY_NOTE, "Paste", "Ctrl+V"),
    ("duplicate", icons::COPY_PLUS, "Duplicate", "Ctrl+D"),
    ("undo", icons::UNDO_2, "Undo", "Ctrl+Z"),
    ("redo", icons::REDO_2, "Redo", "Ctrl+Shift+Z"),
    ("look", icons::PALETTE, "Change the background and corners", ""),
    ("themes", icons::SWATCH_BOOK, "Themes, colours and font", ""),
    ("camera", icons::CAMERA, "Camera shape, place and background", ""),
    ("mouse", icons::MOUSE_POINTER_2, "Pointer, clicks and shortcuts", ""),
    ("words", icons::CAPTIONS, "Captions and transcript", ""),
    ("sound", icons::AUDIO_LINES, "Voice-over, effects and levels", ""),
    ("save", icons::SAVE, "Save the project", "Ctrl+S"),
    ("export", icons::DOWNLOAD, "Export the video", "Ctrl+E"),
    ("export-part", icons::DOWNLOAD, "Export only the selected stretch", ""),
    ("fit", icons::MAXIMIZE_2, "Show the whole timeline", ""),
    ("record", icons::CIRCLE_DOT, "Record something new", ""),
    ("notes", icons::STICKY_NOTE, "Open my notes", ""),
    ("settings", icons::SETTINGS, "Settings and app colours", "Ctrl+,"),
    ("keys", icons::KEYBOARD, "All shortcuts", "F1"),
    ("close", icons::X, "Close the project", ""),
];
/// Keys that belong to no command.
const MORE_KEYS: [(&str, &str); 9] = [
    ("Search every action", "Ctrl+K"),
    ("Start and end of a selection", "I and O"),
    ("Clear the selection", "Esc"),
    ("One frame back or forward", "← →"),
    ("One second back or forward", "Shift+← →"),
    ("Five seconds back or forward", "J and L"),
    ("Start or end of the video", "Home, End"),
    ("Zoom the timeline", "Ctrl+scroll"),
    ("Record, pause and draw from any app", "Ctrl+Alt+R, P, A"),
];

/// What "Polish it for me" should do.
pub(super) struct Polish {
    theme: Option<String>,
    zoom: bool,
    pauses: bool,
    captions: bool,
    voice: bool,
}

impl App {
    pub(super) fn run(&mut self, act: &str) {
        match act {
            "settings" => return self.show_settings = true,
            "keys" => return self.show_keys = true,
            "media" => return self.pick_files(),
            "notes" => return self.helper(&["--notes"]),
            "record" => {
                self.page = Page::Record;
                return self.look();
            }
            "close" => return self.leave(saving::Then::Close),
            _ => {}
        }
        let Some(d) = &mut self.doc else { return };
        let (len, region) = (d.p.main_len(), d.region);
        // Overlays need something to lie on.
        let live = len > 0.0;
        let brand = d.p.brand.clone();
        let shape = |f: Form, d: &Doc| {
            let n = d.p.overlays.iter().filter_map(|o| if let Kind::Shape { form: Form::Step, n, .. } = o.kind { Some(n) } else { None }).max().unwrap_or(0) + 1;
            new_shape(f, (0.5, 0.5), d.p.aspect.ratio(), brand.accent, n)
        };
        match act {
            "play" => {
                let on = !d.player.playing();
                if let (true, Some([a, b])) = (on, region) {
                    // A selected stretch plays from its start.
                    let t = d.player.time();
                    if t < a - 0.01 || t >= b - 0.05 {
                        d.player.seek(a);
                    }
                }
                d.player.play(on);
            }
            "undo" | "redo" => {
                self.sync_doc();
                self.doc.iter_mut().for_each(|d| d.step(act == "undo"));
            }
            "split" => self.split(),
            "delete" => self.delete(),
            "trim-before" => self.trim_to_playhead(true),
            "trim-after" => self.trim_to_playhead(false),
            "copy" => drop(self.copy()),
            "paste" => self.paste(),
            "duplicate" => {
                if self.copy() {
                    self.paste();
                }
            }
            "freeze" => self.freeze(),
            "keep" => {
                let Some([a, b]) = d.region.take() else { return self.say("Drag over the timeline first to select a stretch") };
                d.p.keep(a, b);
                d.player.seek(0.0);
                d.tl.fit = true;
            }
            "slow2" | "slow4" | "fast2" | "fast4" | "fast8" | "normal" => {
                let k = match act { "slow2" => 0.5, "slow4" => 0.25, "fast2" => 2.0, "fast4" => 4.0, "fast8" => 8.0, _ => 1.0 };
                let clip = |id: Id| d.p.clips.iter().position(|c| c.id == id).map(|i| { let a = d.p.clip_start(i); [a, a + d.p.clips[i].len()] });
                let span = region.or(if let Sel::Clip(id) = d.sel { clip(id) } else { None });
                let Some([a, b]) = span else { return self.say("Select a clip or a stretch of the timeline first") };
                let end = d.p.speed(a, b, k);
                if region.is_some() {
                    d.region = Some([a, end]);
                }
                d.player.seek(a);
            }
            "mute" => {
                let range = match (region, d.sel) {
                    (Some([a, b]), _) => d.p.isolate(a, b),
                    (_, Sel::Clip(id)) => d.p.clips.iter().position(|c| c.id == id).map_or(0..0, |i| i..i + 1),
                    _ => d.p.clip_at(d.player.time()).map_or(0..0, |(i, _)| i..i + 1),
                };
                let on = d.p.clips[range.clone()].iter().any(|c| !c.muted);
                d.p.clips[range].iter_mut().for_each(|c| c.muted = on);
            }
            "pauses" => (d.sel, d.region, d.pauses) = (Sel::None, None, Some(edit_view::Pauses::new())),
            "polish" if live => self.polish = Some(Polish { theme: self.set.style.clone().or(Some("Release notes".into())), zoom: true, pauses: true, captions: false, voice: true }),
            "text" if live => self.add_overlay(4.0, new_text(&brand)),
            "zoom" if live => self.add_overlay(4.0, Kind::zoom(1.8, false)),
            "follow" if live => {
                let n = d.p.zoom_on_clicks(0..d.p.clips.len(), 1.8);
                d.side = Side::Mouse;
                self.say(if n == 0 { "No clicks were recorded here".into() } else { format!("{n} zoom{} added", if n == 1 { "" } else { "s" }) });
            }
            "blur" if live => self.add_overlay(4.0, Kind::Blur { x: 0.35, y: 0.4, w: 0.3, h: 0.12 }),
            "arrow" | "line" | "box" | "ellipse" | "highlight" | "step" if live => {
                let f = match act { "arrow" => Form::Arrow, "line" => Form::Line, "box" => Form::Box, "ellipse" => Form::Ellipse, "highlight" => Form::Marker, _ => Form::Step };
                let k = shape(f, d);
                self.add_overlay(3.0, k);
            }
            "transition" if live => self.add_join(),
            "join-play" => self.play_join(),
            "join-all" | "join-none" => self.all_joins(act == "join-all"),
            "chapter" => self.add_marker(),
            "look" => d.side = Side::Look,
            "themes" => d.side = Side::Themes,
            "camera" => d.side = Side::Camera,
            "mouse" => d.side = Side::Mouse,
            "words" => d.side = Side::Words,
            "sound" => d.side = Side::Sound,
            "save" => drop(self.save()),
            "export" => self.open_export(),
            "export-part" => {
                if region.is_none() {
                    return self.say("Drag over the timeline first to select a stretch");
                }
                d.p.part = region;
                d.region = None;
                self.open_export();
            }
            "export-all" => d.p.part = None,
            "fit" => d.tl.fit = true,
            "in" => d.tl.grow(1.5, d.player.time()),
            "out" => d.tl.grow(1.0 / 1.5, d.player.time()),
            "clear" => {
                (d.sel, d.region, d.pauses) = (Sel::None, None, None);
                d.words.sel = None;
            }
            _ => {}
        }
    }

    /// Ctrl+K: type what you want and press Enter.
    pub(super) fn palette(&mut self) {
        let Some((text, at)) = &mut self.finder else { return };
        let ctx = self.ctx.clone();
        let editing = self.page == Page::Edit && self.doc.is_some();
        let words: Vec<String> = text.to_lowercase().split_whitespace().map(String::from).collect();
        let found: Vec<&Cmd> = ALL.iter().filter(|c| editing || matches!(c.0, "media" | "notes" | "settings" | "keys")).filter(|c| words.iter().all(|w| c.2.to_lowercase().contains(w.as_str()) || c.0.contains(w.as_str()))).collect();
        let (up, down, enter) = ctx.input_mut(|i| (i.consume_key(Modifiers::NONE, Key::ArrowUp), i.consume_key(Modifiers::NONE, Key::ArrowDown), i.consume_key(Modifiers::NONE, Key::Enter)));
        if up {
            *at = at.saturating_sub(1);
        }
        if down {
            *at += 1;
        }
        *at = (*at).min(found.len().saturating_sub(1));
        let mut act = found.get(*at).filter(|_| enter).map(|c| c.0);
        let m = egui::Modal::new(egui::Id::unique("finder")).area(egui::Modal::default_area(egui::Id::unique("finder")).anchor(egui::Align2::CENTER_TOP, [0.0, 90.0])).show(&ctx, |ui: &mut Ui| {
            ui.set_width(460.0);
            let e = ui.add(egui::TextEdit::singleline(text).hint_text("What do you want to do?").desired_width(f32::INFINITY).font(egui::FontId::proportional(17.0)).margin(10.0));
            e.request_focus();
            if e.changed() {
                *at = 0;
            }
            egui::ScrollArea::vertical().max_height(330.0).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                for (k, (id, i, l, key)) in found.iter().enumerate() {
                    let p = pal();
                    let b = egui::Button::new((icon(i, 15.0).color(p.dim), *l)).fill(if k == *at { p.hover } else { egui::Color32::TRANSPARENT }).min_size(vec2(ui.available_width(), 30.0)).shortcut_text(RichText::new(keyed(key)).small().color(p.dim));
                    let r = ui.add(b);
                    if k == *at && (up || down) {
                        r.scroll_to_me(None);
                    }
                    if r.clicked() {
                        act = Some(id);
                    }
                }
                if found.is_empty() {
                    note(ui, "Nothing by that name.");
                }
            });
        });
        if m.should_close() || act.is_some() {
            self.finder = None;
        }
        if let Some(a) = act {
            self.run(a);
        }
    }

    pub(super) fn keys_dialog(&mut self) {
        if !self.show_keys {
            return;
        }
        let ctx = self.ctx.clone();
        let m = egui::Modal::new(egui::Id::unique("keys")).frame(egui::Frame::popup(&ctx.global_style()).inner_margin(20.0)).show(&ctx, |ui| {
            ui.set_width(740.0);
            title(ui, icons::KEYBOARD, "Shortcuts");
            let all: Vec<(&str, &str)> = ALL.iter().filter(|c| !c.3.is_empty()).map(|c| (c.2, c.3)).chain(MORE_KEYS).collect();
            let half = all.len().div_ceil(2);
            ui.spacing_mut().item_spacing.x = 28.0;
            ui.columns(2, |cols| {
                for (ui, part) in cols.iter_mut().zip(all.chunks(half)) {
                    for (l, k) in part {
                        ui.horizontal(|ui| {
                            let w = ui.available_width();
                            ui.allocate_ui(vec2(w - 110.0, 20.0), |ui| {
                                ui.set_width(w - 110.0);
                                ui.add(egui::Label::new(RichText::new(*l).size(12.0)).truncate());
                            });
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                egui::Frame::new().fill(pal().raised).corner_radius(4).inner_margin(egui::Margin::symmetric(6, 2)).show(ui, |ui| ui.label(RichText::new(keyed(k)).size(11.0)));
                            });
                        });
                    }
                }
            });
        });
        if m.should_close() {
            self.show_keys = false;
        }
    }

    pub(super) fn polish_dialog(&mut self) {
        let Some(p) = &mut self.polish else { return };
        let ctx = self.ctx.clone();
        let (mut go, mut close) = (false, false);
        let clicks = self.doc.as_ref().is_some_and(|d| d.p.clips.iter().filter_map(|c| d.p.media(c.media)?.mouse.as_ref()).any(|f| crate::mouse::get(f).is_some_and(|t| !t.clicks.is_empty())));
        let m = egui::Modal::new(egui::Id::unique("polish")).frame(egui::Frame::popup(&ctx.global_style()).inner_margin(20.0)).show(&ctx, |ui| {
            ui.set_width(360.0);
            title(ui, icons::WAND_SPARKLES, "Polish it for me");
            note(ui, "Does the usual finishing work in one go. One undo takes all of it back.");
            ui.horizontal(|ui| {
                side_label(ui, "Theme");
                egui::ComboBox::from_id_salt("polish-theme").selected_text(p.theme.as_deref().unwrap_or("Leave as it is")).width(ui.available_width() - 10.0).height(300.0).show_ui(ui, |ui| {
                    ui.selectable_value(&mut p.theme, None, "Leave as it is");
                    for t in &self.themes {
                        ui.selectable_value(&mut p.theme, Some(t.name.clone()), &t.name);
                    }
                });
            });
            ui.add_enabled_ui(clicks, |ui| toggle(ui, &mut p.zoom, if clicks { "Zoom in where I clicked" } else { "Zoom in where I clicked (no clicks recorded)" }));
            toggle(ui, &mut p.pauses, "Cut the pauses");
            toggle(ui, &mut p.voice, "Even out my voice");
            toggle(ui, &mut p.captions, "Write captions");
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                go = primary_icon(ui, icons::WAND_SPARKLES, "Polish").clicked();
                close = ui.add(egui::Button::new("Cancel").min_size(vec2(0.0, 30.0))).clicked();
            });
        });
        if close || m.should_close() {
            self.polish = None;
        }
        if go {
            self.polish_now();
        }
    }
    fn polish_now(&mut self) {
        let (Some(o), Some(d)) = (self.polish.take(), &mut self.doc) else { return };
        let mut done = vec![];
        if o.pauses {
            let v = edit_view::find_pauses(&d.p, &edit_view::Pauses::new());
            let s: f64 = v.iter().map(|r| r.1 - r.0).sum();
            v.iter().rev().for_each(|&(a, b)| d.p.cut(a, b));
            done.push(if v.is_empty() { "no pauses found".into() } else { format!("{} pause{} cut ({s:.0} s)", v.len(), if v.len() == 1 { "" } else { "s" }) });
        }
        if let Some(t) = &o.theme {
            if let Some(s) = crate::styles::dir().and_then(|dir| crate::styles::load(&dir, t).ok()) {
                let all = 0..d.p.clips.len();
                s.apply(&mut d.p, all);
                done.push(format!("{t} theme on"));
            }
        }
        if o.zoom {
            let n = d.p.zoom_on_clicks(0..d.p.clips.len(), 1.8);
            if n > 0 {
                done.push(format!("{n} zoom{} added", if n == 1 { "" } else { "s" }));
            }
        }
        if o.voice {
            (d.p.mix.denoise, d.p.mix.level) = (true, d.p.mix.level.max(0.4));
        }
        let mut listen = false;
        if o.captions {
            d.p.captions.show = true;
            listen = !d.p.media.iter().any(|m| m.words.is_some());
        }
        (d.sel, d.region, d.side, d.tl.fit) = (Sel::None, None, Side::Look, true);
        d.player.seek(0.0);
        let mut s = done.join(", ");
        if let Some(c) = s.get(..1) {
            s = c.to_uppercase() + &s[1..];
        }
        self.say(if s.is_empty() { "Done".into() } else { s });
        if listen {
            self.listen();
        }
    }
}
