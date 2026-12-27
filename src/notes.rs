//! Notes for the speaker, in a small window that stays on top and can scroll by itself. It runs as a program of its own.
use crate::media::Res;
use crate::ui::theme;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::time::Instant;

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Notes {
    text: String,
    size: f32,
    /// Points per second.
    speed: f32,
    window: [f32; 2],
}
impl Default for Notes {
    fn default() -> Self {
        Notes { text: String::new(), size: 24.0, speed: 30.0, window: [520.0, 420.0] }
    }
}
fn file() -> Option<PathBuf> {
    Some(dirs::config_dir()?.join("zipreel").join("notes.json"))
}
struct View {
    n: Notes,
    saved: Notes,
    changed: Instant,
    roll: bool,
    at: f32,
    hidden: bool,
}

pub fn run() -> Res<()> {
    let n: Notes = file().and_then(|f| std::fs::read(f).ok()).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    let mut vp = egui::ViewportBuilder::default().with_title("Zipreel notes").with_app_id("zipreel").with_inner_size(n.window).with_min_inner_size([300.0, 160.0]).with_always_on_top();
    if cfg!(target_os = "macos") {
        vp = vp.with_icon(egui::IconData::default());
    }
    let o = eframe::NativeOptions { viewport: vp, renderer: eframe::Renderer::Glow, ..Default::default() };
    eframe::run_native("Zipreel notes", o, Box::new(move |cc| {
        theme::apply(&cc.egui_ctx);
        Ok(Box::new(View { saved: n.clone(), n, changed: Instant::now(), roll: false, at: 0.0, hidden: false }))
    }))
    .map_err(|e| e.to_string())
}
impl View {
    fn save(&mut self) {
        if let Some(f) = file().filter(|_| self.n != self.saved) {
            let _ = std::fs::create_dir_all(f.parent().unwrap());
            let _ = std::fs::write(f, serde_json::to_vec_pretty(&self.n).unwrap());
            self.saved = self.n.clone();
        }
    }
}
impl eframe::App for View {
    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let first = !std::mem::replace(&mut self.hidden, true);
        if first {
            // Windows leaves it out of every recording. On a Mac our own capture skips it (capture/mac.rs); on Linux this does nothing.
            ctx.send_viewport_cmd(egui::ViewportCommand::ContentProtected(true));
        }
        if let Some(r) = ctx.input(|i| i.viewport().inner_rect) {
            self.n.window = [r.width(), r.height()];
        }
        egui::Panel::bottom("tools").frame(egui::Frame::new().fill(theme::pal().panel).inner_margin(8.0)).show(ui, |ui| {
            ui.horizontal(|ui| {
                if theme::play_button(ui, self.roll).on_hover_text("Scroll by itself").clicked() {
                    self.roll = !self.roll;
                }
                ui.label("Speed");
                ui.add(egui::Slider::new(&mut self.n.speed, 5.0..=150.0).show_value(false));
                ui.label("Size");
                ui.add(egui::Slider::new(&mut self.n.size, 12.0..=72.0).show_value(false));
                if ui.button("Top").clicked() {
                    self.at = 0.0;
                }
            });
        });
        egui::CentralPanel::default().frame(egui::Frame::new().fill(theme::pal().bg).inner_margin(12.0)).show(ui, |ui| {
            if self.roll {
                self.at += self.n.speed * ctx.input(|i| i.stable_dt).min(0.1);
                ctx.request_repaint();
            }
            let o = egui::ScrollArea::vertical().auto_shrink([false, false]).vertical_scroll_offset(self.at).show(ui, |ui| {
                let e = egui::TextEdit::multiline(&mut self.n.text).hint_text("Write or paste what you want to say").font(egui::FontId::proportional(self.n.size)).desired_width(f32::INFINITY).frame(egui::Frame::NONE);
                let r = ui.add_sized(ui.available_size(), e);
                if first {
                    r.request_focus();
                }
                if r.changed() {
                    self.changed = Instant::now();
                }
                // Lets the last line reach the top.
                if self.roll {
                    ui.add_space(ui.clip_rect().height() * 0.7);
                }
            });
            let end = (o.content_size.y - o.inner_rect.height()).max(0.0);
            if self.roll && o.state.clamped_offset().y >= end - 0.5 {
                self.roll = false;
            }
            self.at = o.state.clamped_offset().y.max(if self.roll { self.at.min(end) } else { 0.0 });
        });
        if self.n != self.saved {
            if self.changed.elapsed().as_millis() > 500 {
                self.save();
            }
            ctx.request_repaint_after(std::time::Duration::from_millis(600));
        }
        if ctx.input(|i| i.viewport().close_requested()) {
            self.save();
        }
    }
}
