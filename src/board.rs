//! Drawing while recording: a frozen picture of the screen, shown in its place, with pens. It runs as a program of its own.
use crate::capture::Area;
use crate::media::{Res, Yuv};
use egui::{Color32, Key, Modifiers, Pos2, Rect, Stroke, pos2, vec2};
use std::path::PathBuf;
use std::process::{Child, Command};

/// Shows `f` over `area` of the desktop, or on the whole screen.
pub fn open(f: &Yuv, area: Area, whole: bool) -> Res<Child> {
    let file = std::env::temp_dir().join(format!("zigframe-board-{}.raw", std::process::id()));
    std::fs::write(&file, f.to_rgba()).map_err(|e| e.to_string())?;
    // Full screen on a Mac slides to another desktop, so there the window only gets that size.
    let whole = whole && !cfg!(target_os = "macos");
    let n = [f.w as i32, f.h as i32, area.x, area.y, area.w, area.h, whole as i32].map(|n| n.to_string());
    std::env::current_exe().and_then(|e| Command::new(e).arg("--board").arg(file).args(n).spawn()).map_err(|e| e.to_string())
}

#[derive(Clone, Copy, PartialEq)]
enum Tool {
    Pen,
    Arrow,
    Box,
}
struct Line {
    tool: Tool,
    color: Color32,
    points: Vec<Pos2>,
}
const COLORS: [Color32; 5] = [Color32::from_rgb(255, 66, 54), Color32::from_rgb(255, 214, 10), Color32::from_rgb(48, 209, 88), Color32::from_rgb(64, 156, 255), Color32::WHITE];

struct Board {
    area: Area,
    placed: bool,
    whole: bool,
    raw: Option<egui::ColorImage>,
    tex: Option<egui::TextureHandle>,
    lines: Vec<Line>,
    tool: Tool,
    color: usize,
    drawing: bool,
}

pub fn run(args: &[String]) -> Res<()> {
    let [file, n @ ..] = args else { return Err("nothing to draw on".into()) };
    let n: Vec<i32> = n.iter().filter_map(|n| n.parse().ok()).collect();
    let [w, h, x, y, aw, ah, whole] = n[..] else { return Err("nothing to draw on".into()) };
    let file = PathBuf::from(file);
    let raw = std::fs::read(&file).map_err(|e| e.to_string())?;
    let _ = std::fs::remove_file(&file);
    if w <= 0 || h <= 0 || raw.len() != w as usize * h as usize * 4 {
        return Err("nothing to draw on".into());
    }
    let img = egui::ColorImage::new([w as usize, h as usize], raw.chunks_exact(4).map(|c| Color32::from_rgb(c[0], c[1], c[2])).collect());
    let mut vp = egui::ViewportBuilder::default().with_title("Zigframe drawing").with_app_id("zigframe").with_decorations(false).with_always_on_top().with_taskbar(false).with_position([x as f32, y as f32]);
    if cfg!(target_os = "macos") {
        vp = vp.with_icon(egui::IconData::default());
    }
    if aw > 0 {
        vp = vp.with_inner_size([aw as f32, ah as f32]);
    }
    let o = eframe::NativeOptions { viewport: vp.with_fullscreen(whole != 0 && aw <= 0), renderer: eframe::Renderer::Glow, ..Default::default() };
    let b = Board { area: Area { x, y, w: aw, h: ah }, placed: aw <= 0, whole: whole != 0, raw: Some(img), tex: None, lines: vec![], tool: Tool::Pen, color: 0, drawing: false };
    eframe::run_native("Zigframe drawing", o, Box::new(move |cc| {
        crate::ui::theme::apply(&cc.egui_ctx);
        Ok(Box::new(b))
    })).map_err(|e| e.to_string())
}

impl eframe::App for Board {
    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        use egui::ViewportCommand as VC;
        let ctx = ui.ctx().clone();
        if !self.placed {
            // Sizes were given in pixels; now the scale of this screen is known.
            self.placed = true;
            let k = crate::capture::desktop_scale(&ctx);
            ctx.send_viewport_cmd(VC::OuterPosition(pos2(self.area.x as f32 / k, self.area.y as f32 / k)));
            if self.whole {
                ctx.send_viewport_cmd(VC::Fullscreen(true));
            } else {
                ctx.send_viewport_cmd(VC::InnerSize(vec2(self.area.w as f32 / k, self.area.h as f32 / k)));
            }
            ctx.send_viewport_cmd(VC::Focus);
        }
        if let Some(i) = self.raw.take() {
            self.tex = Some(ctx.load_texture("board", i, egui::TextureOptions::LINEAR));
        }
        let hit = |m, k| ctx.input_mut(|i| i.consume_key(m, k));
        if hit(Modifiers::NONE, Key::Escape) || hit(Modifiers::NONE, Key::Enter) || ctx.input(|i| i.pointer.secondary_clicked()) {
            return ctx.send_viewport_cmd(VC::Close);
        }
        if hit(Modifiers::COMMAND, Key::Z) || hit(Modifiers::NONE, Key::Z) {
            self.lines.pop();
        }
        if hit(Modifiers::NONE, Key::C) {
            self.lines.clear();
        }
        for (k, t) in [(Key::P, Tool::Pen), (Key::A, Tool::Arrow), (Key::B, Tool::Box)] {
            if hit(Modifiers::NONE, k) {
                self.tool = t;
            }
        }
        for (i, k) in [Key::Num1, Key::Num2, Key::Num3, Key::Num4, Key::Num5].into_iter().enumerate() {
            if hit(Modifiers::NONE, k) {
                self.color = i;
            }
        }
        let all = ctx.content_rect();
        let resp = ui.interact(all, ui.scope_id().with("board"), egui::Sense::drag()).on_hover_cursor(egui::CursorIcon::Crosshair);
        let p = ui.painter().clone();
        if let Some(t) = &self.tex {
            p.image(t.id(), all, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
        }
        if resp.drag_started() {
            if let Some(a) = ctx.input(|i| i.pointer.press_origin()) {
                self.lines.push(Line { tool: self.tool, color: COLORS[self.color], points: vec![a] });
                self.drawing = true;
            }
        }
        if let (true, Some(q), Some(l)) = (self.drawing, resp.interact_pointer_pos(), self.lines.last_mut()) {
            if l.tool == Tool::Pen {
                if l.points.last().is_none_or(|a| a.distance(q) > 1.5) {
                    l.points.push(q);
                }
            } else {
                l.points.truncate(1);
                l.points.push(q);
            }
        }
        if resp.drag_stopped() {
            self.drawing = false;
        }
        let w = (all.height() / 200.0).clamp(3.0, 9.0);
        for l in &self.lines {
            let s = Stroke::new(w, l.color);
            let (a, b) = (l.points[0], *l.points.last().unwrap());
            let round = |c: Pos2| {
                p.circle_filled(c, w / 2.0, l.color);
            };
            match l.tool {
                Tool::Pen => {
                    p.line(l.points.clone(), s);
                    l.points.iter().for_each(|c| round(*c));
                }
                Tool::Arrow => {
                    let d = (b - a).normalized();
                    let head = (w * 7.0).min(a.distance(b));
                    p.line_segment([a, b - d * head * 0.7], s);
                    round(a);
                    let n = vec2(-d.y, d.x) * head * 0.5;
                    p.add(egui::Shape::convex_polygon(vec![b, b - d * head + n, b - d * head - n], l.color, Stroke::NONE));
                }
                Tool::Box => drop(p.rect_stroke(Rect::from_two_pos(a, b), w, s, egui::StrokeKind::Middle)),
            }
        }
        // The tools hide while drawing, and come back near the lower edge.
        let near = ctx.input(|i| i.pointer.latest_pos()).is_some_and(|q| q.y > all.bottom() - 90.0);
        if !self.drawing && (self.lines.is_empty() || near) {
            egui::Area::new(egui::Id::unique("pens")).anchor(egui::Align2::CENTER_BOTTOM, [0.0, -20.0]).show(&ctx, |ui| {
                egui::Frame::new().fill(Color32::from_rgb(25, 27, 33)).corner_radius(10).inner_margin(8.0).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        for (t, n) in [(Tool::Pen, "Pen"), (Tool::Arrow, "Arrow"), (Tool::Box, "Box")] {
                            if ui.selectable_label(self.tool == t, n).clicked() {
                                self.tool = t;
                            }
                        }
                        for (i, c) in COLORS.into_iter().enumerate() {
                            let (r, resp) = ui.allocate_exact_size(vec2(22.0, 22.0), egui::Sense::click());
                            ui.painter().circle_filled(r.center(), if self.color == i { 10.0 } else { 7.0 }, c);
                            if resp.clicked() {
                                self.color = i;
                            }
                        }
                        if ui.button("Undo").clicked() {
                            self.lines.pop();
                        }
                        if ui.button("Clear").clicked() {
                            self.lines.clear();
                        }
                        if ui.button("Done (Esc)").clicked() {
                            ctx.send_viewport_cmd(VC::Close);
                        }
                    });
                });
            });
        }
    }
}
