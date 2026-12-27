//! While recording, the window becomes a small bar at the top of the screen.
use super::*;
use crate::capture::Area;
use egui::{Color32, RichText, Sense, Stroke, StrokeKind, Ui, Vec2, pos2, vec2};

const FULL: Vec2 = vec2(566.0, 56.0);
const SMALL: Vec2 = vec2(240.0, 44.0);

/// What the bar asks about before it does it.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Sure {
    Discard,
    Again,
}
#[derive(Default)]
pub(super) struct Bar {
    pub on: bool,
    /// Only the time and stop.
    small: bool,
    pub sure: Option<Sure>,
    /// It would be in the picture, so it is minimised while recording.
    pub away: bool,
    /// Where the window was, to put it back there.
    place: Option<egui::Pos2>,
    maximised: bool,
    /// Moved by the user, so it stays where it is.
    moved: bool,
}

impl App {
    /// The place on the desktop that is recorded, as far as it is known.
    pub(super) fn target_area(&self) -> Option<Area> {
        let t = &self.found.targets;
        if t.system_picker {
            return None;
        }
        match self.set.source {
            Source::Window => self.window.and_then(|i| t.windows.get(i)).map(|w| w.area),
            Source::Area if self.set.area.is_some() => self.set.area,
            _ => t.monitors.get(self.set.monitor).or(t.monitors.first()).map(|m| m.area),
        }
    }
    /// Upper left corner of the bar in desktop pixels, and whether it stays out of the video there.
    fn bar_spot(&self, size: Vec2) -> (Option<(i32, i32)>, bool) {
        let clean = capture::bar_hidden();
        let Some(area) = self.target_area() else { return (None, clean) };
        let k = capture::desktop_scale(&self.ctx);
        let (w, h, gap) = ((size.x * k) as i32, (size.y * k) as i32, (if cfg!(target_os = "macos") { 44.0 } else { 10.0 } * k) as i32); // below the Mac's menu bar
        let over = |x: i32, y: i32| { let i = Area { x, y, w, h }.intersect(area); i.w > 0 && i.h > 0 };
        let mons = &self.found.targets.monitors;
        let mid = (area.x + area.w / 2, area.y + area.h / 2);
        let has = |m: &Area| mid.0 >= m.x && mid.0 < m.x + m.w && mid.1 >= m.y && mid.1 < m.y + m.h;
        let home = mons.iter().map(|m| m.area).find(has).unwrap_or(area);
        let top = |m: Area| (m.x + (m.w - w) / 2, m.y + gap);
        let mut spots = vec![top(home)];
        if !clean {
            // Somewhere beside the picture, on this screen or on another one.
            spots.push((home.x + (home.w - w) / 2, home.y + home.h - h - gap * 5));
            spots.extend(mons.iter().filter(|m| m.area != home).map(|m| top(m.area)));
        }
        match spots.iter().find(|s| clean || !over(s.0, s.1)) {
            Some(s) => (Some(*s), true),
            None => (Some(spots[0]), false),
        }
    }
    /// Turns the window into the bar.
    pub(super) fn shrink(&mut self) {
        if !self.bar.on {
            let (r, o, max) = self.ctx.input(|i| (i.viewport().inner_rect, i.viewport().outer_rect, i.viewport().maximized == Some(true)));
            self.bar = Bar { on: true, small: false, maximised: max, place: o.map(|o| o.min), ..Default::default() };
            if let Some(r) = r.filter(|r| r.width() > FULL.x && !max) {
                self.normal_size = r.size();
            }
        }
        self.ctx.send_viewport_cmd(VC::Maximized(false));
        for c in [VC::ContentProtected(true), VC::MinInnerSize(vec2(120.0, 40.0)), VC::Decorations(false), VC::Resizable(false), VC::WindowLevel(egui::WindowLevel::AlwaysOnTop)] {
            self.ctx.send_viewport_cmd(c);
        }
        self.fit_bar();
        self.bar.away = !(self.set.bar && (self.bar_spot(FULL).1 || self.set.bar_seen));
        capture::show_bar(true);
    }
    fn fit_bar(&mut self) {
        let size = if self.bar.small { SMALL } else { FULL };
        self.ctx.send_viewport_cmd(VC::InnerSize(size));
        if let (Some((x, y)), false) = (self.bar_spot(size).0, self.bar.moved) {
            let k = capture::desktop_scale(&self.ctx);
            self.ctx.send_viewport_cmd(VC::OuterPosition(pos2(x as f32 / k, y as f32 / k)));
        }
    }
    pub(super) fn unshrink(&mut self) {
        // One planned start is one recording.
        self.set.start_at = None;
        capture::show_bar(false);
        let b = std::mem::take(&mut self.bar);
        for c in [VC::ContentProtected(false), VC::Minimized(false), VC::WindowLevel(egui::WindowLevel::Normal), VC::Resizable(true), VC::Decorations(true), VC::MinInnerSize(vec2(900.0, 560.0)), VC::InnerSize(self.normal_size)] {
            self.ctx.send_viewport_cmd(c);
        }
        if let Some(p) = b.place {
            self.ctx.send_viewport_cmd(VC::OuterPosition(p));
        }
        if b.maximised {
            self.ctx.send_viewport_cmd(VC::Maximized(true));
        }
        self.ctx.send_viewport_cmd(VC::Focus);
        // Window managers settle the frame first and then ignore what came before it.
        self.settle = Some((Instant::now() + Duration::from_millis(350), b.place.filter(|_| !b.maximised)));
        self.ctx.request_repaint_after(Duration::from_millis(360));
    }
    pub(super) fn settle(&mut self) {
        let Some((at, place)) = self.settle else { return };
        if at > Instant::now() {
            return self.ctx.request_repaint_after(at - Instant::now());
        }
        self.settle = None;
        if self.bar.on {
            return;
        }
        if let Some(p) = place {
            self.ctx.send_viewport_cmd(VC::OuterPosition(p));
        }
        self.ctx.send_viewport_cmd(VC::Focus);
    }

    /// The bar itself.
    pub(super) fn bar(&mut self, ui: &mut Ui) {
        let p = pal();
        let whole = ui.max_rect();
        if let Some(r) = ui.ctx().input(|i| i.viewport().inner_rect) {
            let k = capture::desktop_scale(ui.ctx());
            capture::set_bar_rect(Area { x: (r.left() * k) as i32, y: (r.top() * k) as i32, w: (r.width() * k) as i32, h: (r.height() * k) as i32 });
        }
        ui.painter().rect_filled(whole, 16.0, p.panel);
        ui.painter().rect_stroke(whole, 16.0, Stroke::new(1.0, p.line), StrokeKind::Inside);
        let bg = ui.interact(whole, ui.scope_id().with("bar"), Sense::drag());
        if bg.drag_started() {
            self.bar.moved = true;
            ui.ctx().send_viewport_cmd(VC::StartDrag);
        }
        let mut act = "";
        let blink = (ui.input(|i| i.time) * 1.5) as i64 % 2 == 0;
        ui.scope_builder(egui::UiBuilder::new().max_rect(whole.shrink2(vec2(10.0, 0.0))).layout(egui::Layout::left_to_right(egui::Align::Center)), |ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let grip = |ui: &mut Ui| drop(ui.add(egui::Label::new(icon(icons::GRIP_VERTICAL, 16.0).color(p.dim)).selectable(false)).on_hover_text("Drag to move"));
            let round = |ui: &mut Ui, i: &str, tip: &str, fill: Color32, ink: Color32| {
                let (r, resp) = ui.allocate_exact_size(vec2(38.0, 38.0), Sense::click());
                ui.painter().circle_filled(r.center(), if resp.hovered() { 18.0 } else { 17.0 }, fill);
                let c = r.center();
                match i {
                    icons::SQUARE => { ui.painter().rect_filled(egui::Rect::from_center_size(c, vec2(13.0, 13.0)), 3.0, ink); }
                    icons::PAUSE => [-3.5, 3.5].iter().for_each(|x| { ui.painter().rect_filled(egui::Rect::from_center_size(c + vec2(*x, 0.0), vec2(4.0, 14.0)), 1.5, ink); }),
                    _ => { ui.painter().circle_filled(c, 7.0, ink); }
                }
                let tip = keyed(tip);
                let name = tip.clone();
                resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Button, true, &name));
                resp.on_hover_text(tip).clicked()
            };
            let small = vec2(36.0, 36.0);
            match &self.rec {
                Rec::Countdown(t) => {
                    grip(ui);
                    let left = (*t + COUNT).saturating_duration_since(Instant::now()).as_secs_f64();
                    let (r, _) = ui.allocate_exact_size(vec2(40.0, 40.0), Sense::hover());
                    ui.painter().circle_stroke(r.center(), 17.0, Stroke::new(3.0, p.hover));
                    let k = (left / COUNT.as_secs_f64()).clamp(0.0, 1.0);
                    let pts: Vec<_> = (0..=40).map(|i| { let a = (i as f64 / 40.0 * k * 360.0 - 90.0).to_radians(); r.center() + vec2(a.cos() as f32, a.sin() as f32) * 17.0 }).collect();
                    ui.painter().add(egui::Shape::line(pts, Stroke::new(3.0, p.accent)));
                    let n = left.ceil().max(1.0);
                    ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, if n > 59.0 { "…".into() } else { format!("{n:.0}") }, egui::FontId::proportional(17.0), p.text);
                    ui.add_space(6.0);
                    ui.label(RichText::new(if n > 59.0 { format!("Recording starts in {}", clock(n)) } else { "Get ready".into() }).size(15.0).strong());
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if button(ui, icons::X, "Cancel").clicked() {
                            act = "cancel";
                        }
                        if button(ui, icons::CIRCLE_DOT, "Start now").clicked() {
                            act = "now";
                        }
                    });
                }
                Rec::Active(a) => {
                    let paused = a.rec.clock.paused();
                    if let Some(s) = self.bar.sure {
                        ui.add_space(6.0);
                        ui.label(icon(icons::TRIANGLE_ALERT, 18.0).color(BAD));
                        ui.label(RichText::new(if s == Sure::Discard { "Delete this recording for good?" } else { "Delete this take and start again?" }).strong());
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.button("Keep it").clicked() {
                                act = "no";
                            }
                            if ui.add(egui::Button::new(RichText::new("Delete").color(Color32::WHITE)).fill(BAD)).clicked() {
                                act = if s == Sure::Discard { "discard" } else { "again" };
                            }
                        });
                        return;
                    }
                    grip(ui);
                    let (r, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
                    ui.painter().circle_filled(r.center(), 5.0, if paused { p.dim } else if blink { BAD } else { BAD.gamma_multiply(0.35) });
                    let (r, _) = ui.allocate_exact_size(vec2(if a.rec.clock.now() >= 3600.0 { 82.0 } else { 58.0 }, 36.0), Sense::hover());
                    ui.painter().text(r.left_center(), egui::Align2::LEFT_CENTER, clock(a.rec.clock.now()), egui::FontId::monospace(18.0), if paused { p.dim } else { p.text });
                    let wide = !self.bar.small;
                    if wide {
                        if let Some(m) = &a.mic {
                            let off = m.muted();
                            if icon_sized(ui, if off { icons::MIC_OFF } else { icons::MIC }, if off { "Your microphone is off. Click to switch it on" } else { "Switch the microphone off" }, off, small, 18.0).clicked() {
                                m.mute(!off);
                            }
                            let (r, _) = ui.allocate_exact_size(vec2(44.0, 6.0), Sense::hover());
                            paint_meter(ui.painter(), r, if off { 0.0 } else { m.level() });
                            ui.add_space(4.0);
                        }
                    }
                    if round(ui, if paused { icons::CIRCLE } else { icons::PAUSE }, if paused { "Go on recording (Ctrl+Alt+P)" } else { "Pause (Ctrl+Alt+P)" }, if paused { p.accent } else { p.raised }, if paused { p.on } else { p.text }) {
                        act = "pause";
                    }
                    if round(ui, icons::SQUARE, "Stop and edit (Ctrl+Alt+R)", BAD, Color32::WHITE) {
                        act = "stop";
                    }
                    if wide {
                        let (r, _) = ui.allocate_exact_size(vec2(9.0, 30.0), Sense::hover());
                        ui.painter().vline(r.center().x, r.y_range(), Stroke::new(1.0, p.line));
                        for (i, tip, id) in [
                            (icons::PENCIL, "Draw on the screen (Ctrl+Alt+A)", "draw"),
                            (icons::BOOKMARK, "Mark a chapter here", "mark"),
                            (icons::STICKY_NOTE, "Open my notes", "notes"),
                            (icons::ROTATE_CCW, "Start again", "ask-again"),
                            (icons::TRASH_2, "Delete this recording", "ask-discard"),
                        ] {
                            if icon_sized(ui, i, tip, id == "mark" && self.marked.is_some_and(|t| t.elapsed().as_secs_f32() < 1.2), small, 17.0).clicked() {
                                act = id;
                            }
                        }
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if icon_sized(ui, if wide { icons::CHEVRONS_RIGHT } else { icons::CHEVRONS_LEFT }, if wide { "Make the bar smaller" } else { "Show everything" }, false, vec2(28.0, 36.0), 16.0).clicked() {
                            act = "size";
                        }
                        if wide && icon_sized(ui, icons::MINUS, "Minimise. Ctrl+Alt+R still stops", false, vec2(28.0, 36.0), 16.0).clicked() {
                            act = "away";
                        }
                    });
                }
                Rec::Starting(_) => {
                    ui.add_space(8.0);
                    ui.spinner();
                    ui.label(if self.found.targets.system_picker { "Choose what to share…" } else { "Starting…" });
                }
                _ => {
                    ui.add_space(8.0);
                    ui.spinner();
                    ui.label("Finishing…");
                }
            }
        });
        match (act, &mut self.rec) {
            ("cancel", _) => self.cancel_countdown(),
            ("now", Rec::Countdown(t)) => *t = Instant::now() - COUNT,
            ("stop", _) => self.stop_recording(true),
            ("pause", Rec::Active(a)) => a.rec.clock.pause(!a.rec.clock.paused()),
            ("mark", Rec::Active(a)) => {
                a.marks.push(a.rec.clock.now());
                self.marked = Some(Instant::now());
            }
            ("notes", _) => self.helper(&["--notes"]),
            ("ask-discard", _) => self.bar.sure = Some(Sure::Discard),
            ("ask-again", _) => self.bar.sure = Some(Sure::Again),
            ("no", _) => self.bar.sure = None,
            ("discard", _) => self.discard_recording(false),
            ("again", _) => self.discard_recording(true),
            ("away", _) => self.ctx.send_viewport_cmd(VC::Minimized(true)),
            ("size", _) => {
                // The upper right corner stays under the pointer.
                self.bar.small = !self.bar.small;
                if self.bar.moved {
                    if let Some(r) = self.ctx.input(|i| i.viewport().outer_rect) {
                        let to = if self.bar.small { r.right() - SMALL.x } else { r.right() - FULL.x };
                        self.ctx.send_viewport_cmd(VC::OuterPosition(pos2(to.max(0.0), r.top())));
                    }
                }
                self.fit_bar();
            }
            ("draw", _) => {
                if capture::bar_hidden() {
                    self.draw();
                } else {
                    // This window must not be in the frozen picture.
                    self.ctx.send_viewport_cmd(VC::Minimized(true));
                    let (ctx, tx) = (self.ctx.clone(), self.later.clone());
                    std::thread::spawn(move || {
                        std::thread::sleep(Duration::from_millis(400));
                        let _ = tx.send(Remote::Draw);
                        ctx.request_repaint();
                    });
                }
            }
            _ => {}
        }
    }
}
