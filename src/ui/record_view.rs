use super::*;
use crate::capture::Area;
use crate::media::Yuv;
use egui::{Color32, ColorImage, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, TextureOptions, Ui, pos2, vec2};

/// Small live picture of the desktop, so the user sees what will be recorded.
#[derive(Default)]
pub struct ScreenPreview {
    run: Option<(Arc<std::sync::atomic::AtomicBool>, std::thread::JoinHandle<()>, Area)>,
    latest: Arc<Mutex<Option<ColorImage>>>,
    tex: Option<egui::TextureHandle>,
    drag: Option<Pos2>,
}
impl ScreenPreview {
    pub fn close(&mut self) {
        if let Some((stop, t, _)) = self.run.take() {
            stop.store(true, Relaxed);
            let _ = t.join();
        }
    }
    fn show(&mut self, area: Area, t: &Targets, ctx: &Context) {
        if self.run.as_ref().is_some_and(|r| r.2 == area) {
            return;
        }
        self.close();
        self.tex = None;
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (s2, out, ctx, mons) = (stop.clone(), self.latest.clone(), ctx.clone(), t.monitors.clone());
        let th = std::thread::spawn(move || {
            let Ok(mut src) = capture::open(area, &mons, 4, capture::Cursor::Separate, None, &mut |_| {}) else { return };
            while !s2.load(Relaxed) {
                let got = src.next(&mut |f| {
                    let k = (f.w as f64 / 1100.0).max(1.0);
                    let (mut big, mut small) = (Yuv::default(), Yuv::new((f.w as f64 / k) as usize, (f.h as f64 / k) as usize));
                    big.load_bgra(f.data, f.stride, f.w, f.h, f.rgb);
                    crate::scale::fit(&big.view(), &mut small);
                    *out.lock().unwrap() = Some(image(&small));
                    ctx.request_repaint();
                });
                if got.is_err() {
                    break;
                }
            }
        });
        self.run = Some((stop, th, area));
    }
}
fn image(f: &Yuv) -> ColorImage {
    ColorImage::new([f.w, f.h], f.to_rgba().chunks_exact(4).map(|c| Color32::from_rgb(c[0], c[1], c[2])).collect())
}

impl App {
    pub(super) fn record_page(&mut self, ui: &mut Ui) {
        // Notice devices that were plugged in meanwhile.
        if self.looked.elapsed() > Duration::from_secs(4) && ui.ctx().input(|i| i.focused) {
            self.look();
        }
        ui.ctx().request_repaint_after(Duration::from_millis(if self.set.mic || self.set.system { 60 } else { 1000 }));
        egui::Panel::right("rec-set").exact_size(330.0).frame(egui::Frame::new().fill(PANEL).inner_margin(16.0)).show(ui, |ui| {
            egui::Panel::bottom("rec-go").exact_size(84.0).show_separator_line(false).frame(egui::Frame::new().fill(PANEL)).show(ui, |ui| {
                ui.add_space(10.0);
                let b = egui::Button::new(RichText::new("●  Start recording").size(16.0).strong().color(Color32::WHITE)).fill(ACCENT).corner_radius(10);
                if ui.add_sized([ui.available_width(), 46.0], b).clicked() {
                    self.begin();
                }
                let hint = if self.keys_ok { "Ctrl+Alt+R starts and stops, P pauses, A draws" } else { "" };
                ui.vertical_centered(|ui| ui.label(RichText::new(hint).small().color(DIM)));
            });
            egui::ScrollArea::vertical().show(ui, |ui| self.record_options(ui));
        });
        egui::CentralPanel::default().frame(egui::Frame::new().fill(BG).inner_margin(20.0)).show(ui, |ui| {
            let recent_h = if self.set.recent.is_empty() { 60.0 } else { 150.0 };
            let h = (ui.available_height() - recent_h).max(160.0);
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::hover());
            self.stage(ui, r);
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new("Recent").size(15.0).strong());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("Open files…").on_hover_text("Edit a video you already have").clicked() {
                        self.pick_files();
                    }
                });
            });
            self.recent(ui);
        });
    }

    fn record_options(&mut self, ui: &mut Ui) {
        heading(ui, "WHAT TO RECORD");
        if self.found.targets.system_picker {
            ui.label(RichText::new("Your desktop asks which screen or window to share when you start.").color(DIM));
            ui.checkbox(&mut self.set.remember_share, "Remember my choice");
        } else {
            choice(ui, &mut self.set.source, &[(Source::Screen, "Screen"), (Source::Window, "Window"), (Source::Area, "Area")]);
            let w = ui.available_width() - 16.0;
            match self.set.source {
                Source::Screen => {
                    let m = &self.found.targets.monitors;
                    self.set.monitor = self.set.monitor.min(m.len().saturating_sub(1));
                    if m.len() > 1 {
                        let name = |i: usize| m.get(i).map(|m| format!("{}  {}×{}", m.name, m.area.w, m.area.h)).unwrap_or_default();
                        egui::ComboBox::from_id_salt("mon").width(w).selected_text(name(self.set.monitor)).show_ui(ui, |ui| {
                            for i in 0..m.len() {
                                ui.selectable_value(&mut self.set.monitor, i, name(i));
                            }
                        });
                    }
                }
                Source::Window => {
                    let v = &self.found.targets.windows;
                    let short = |s: &str| if s.chars().count() > 38 { s.chars().take(37).collect::<String>() + "…" } else { s.to_string() };
                    let cur = self.window.and_then(|i| v.get(i)).map(|x| short(&x.title)).unwrap_or("Choose a window".into());
                    egui::ComboBox::from_id_salt("win").width(w).selected_text(cur).show_ui(ui, |ui| {
                        for (i, x) in v.iter().enumerate() {
                            ui.selectable_value(&mut self.window, Some(i), short(&x.title));
                        }
                    });
                    ui.label(RichText::new("Keep the window in place while recording.").small().color(DIM));
                }
                Source::Area => {
                    let t = self.set.area.map(|a| format!("{} × {}", a.w, a.h)).unwrap_or("Drag on the picture to choose".into());
                    ui.label(RichText::new(t).color(DIM));
                }
            }
        }
        ui.add_space(4.0);
        let row = |ui: &mut Ui, s: &str, on: &mut bool| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(s).strong());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| switch(ui, on));
            });
        };
        let err = |ui: &mut Ui, e: Option<String>| {
            if let Some(e) = e {
                ui.label(RichText::new(e).small().color(ACCENT));
            }
        };
        ui.separator();
        row(ui, "Microphone", &mut self.set.mic);
        if self.set.mic {
            let a = &self.found.audio;
            let cur = a.mics.iter().find(|m| m.id == self.set.mic_id).or(a.mics.iter().find(|m| m.id == a.default_mic));
            egui::ComboBox::from_id_salt("mic").width(ui.available_width() - 16.0).selected_text(cur.map(|m| m.name.as_str()).unwrap_or("Default microphone")).truncate().show_ui(ui, |ui| {
                ui.selectable_value(&mut self.set.mic_id, String::new(), "Default microphone");
                for m in &a.mics {
                    ui.selectable_value(&mut self.set.mic_id, m.id.clone(), &m.name);
                }
            });
            if let Some((_, i)) = &self.mic {
                meter(ui, i.level());
                err(ui, i.error());
            }
        }
        ui.separator();
        row(ui, "Computer sound", &mut self.set.system);
        if let (true, Some(i)) = (self.set.system, &self.system) {
            meter(ui, i.level());
            err(ui, i.error());
        }
        ui.separator();
        row(ui, "Camera", &mut self.set.camera);
        if self.set.camera {
            let c = &self.found.cameras;
            if c.is_empty() {
                ui.label(RichText::new("No camera found").color(DIM));
            } else {
                let cur = c.iter().find(|x| x.0 == self.set.camera_id).unwrap_or(&c[0]).1.clone();
                egui::ComboBox::from_id_salt("cam").width(ui.available_width() - 16.0).selected_text(cur).truncate().show_ui(ui, |ui| {
                    for x in c {
                        ui.selectable_value(&mut self.set.camera_id, x.0.clone(), &x.1);
                    }
                });
            }
            let mut gone = None;
            for (k, id) in self.set.more_cameras.iter_mut().enumerate() {
                ui.horizontal(|ui| {
                    let cur = c.iter().find(|x| x.0 == *id).map(|x| x.1.as_str()).unwrap_or("Not connected");
                    egui::ComboBox::from_id_salt(("cam", k)).width(ui.available_width() - 62.0).selected_text(cur).truncate().show_ui(ui, |ui| {
                        for x in c {
                            ui.selectable_value(id, x.0.clone(), &x.1);
                        }
                    });
                    if ui.small_button("x").clicked() {
                        gone = Some(k);
                    }
                });
            }
            if let Some(k) = gone {
                self.set.more_cameras.remove(k);
            }
            let free = c.iter().find(|x| !self.cameras.iter().any(|y| y.0 == x.0) && !self.set.more_cameras.contains(&x.0)).map(|x| x.0.clone());
            if let Some(id) = free.filter(|_| !self.cameras.is_empty()) {
                if ui.small_button("Add another camera").on_hover_text("Both record at the same time. Choose between them in the editor.").clicked() {
                    self.set.more_cameras.push(id);
                }
            }
            for x in &self.cameras {
                err(ui, x.1.error.lock().unwrap().clone());
            }
        }
        ui.separator();
        heading(ui, "OPTIONS");
        choice(ui, &mut self.set.fps, &[(30, "30 fps"), (60, "60 fps")]);
        ui.checkbox(&mut self.set.cursor, "Show mouse pointer");
        if !self.found.targets.system_picker {
            ui.checkbox(&mut self.set.auto_zoom, "Zoom in on clicks").on_hover_text("Adds zooms that follow the mouse. You can change or remove them in the editor.");
        }
        if !self.found.targets.system_picker {
            ui.checkbox(&mut self.set.keys, "Show the shortcuts I press").on_hover_text("Ctrl+C, F5, Enter and the like appear in the video. What you type is never written down.");
        }
        if !self.found.targets.system_picker {
            ui.checkbox(&mut self.set.countdown, "3 second countdown");
        }
        heading(ui, "TIMER");
        let mut at = self.set.start_at.is_some();
        ui.horizontal(|ui| {
            if ui.checkbox(&mut at, "Start at").changed() {
                use chrono::Timelike;
                let n = chrono::Local::now();
                // The next full five minutes.
                self.set.start_at = at.then(|| ((n.hour() * 60 + n.minute()) / 5 + 1) * 5 % 1440);
            }
            if let Some(m) = &mut self.set.start_at {
                let (mut h, mut min) = (*m / 60, *m % 60);
                ui.add(egui::DragValue::new(&mut h).range(0..=23).speed(0.1).custom_formatter(|v, _| format!("{v:02.0}")));
                ui.label(":");
                ui.add(egui::DragValue::new(&mut min).range(0..=59).speed(0.2).custom_formatter(|v, _| format!("{v:02.0}")));
                *m = h * 60 + min;
            }
        });
        ui.horizontal(|ui| {
            let mut on = self.set.stop_after.is_some();
            if ui.checkbox(&mut on, "Stop after").changed() {
                self.set.stop_after = on.then_some(10);
            }
            if let Some(m) = &mut self.set.stop_after {
                ui.add(egui::DragValue::new(m).range(1..=1440).speed(0.2).suffix(" min"));
            }
        });
        heading(ui, "NOTES");
        ui.horizontal(|ui| {
            if ui.button("Open my notes").clicked() {
                self.helper(&["--notes"]);
            }
        });
        ui.label(RichText::new(if cfg!(windows) { "A window for your script. It does not show up in the recording." } else { "A window for your script. Linux cannot hide a window from recordings, so keep it on another screen or outside the area." }).small().color(DIM));
        ui.add_space(4.0);
        self.card_view(ui);
        ui.horizontal(|ui| {
            ui.add(egui::Label::new(RichText::new(format!("Saves to {}", self.set.folder.display())).small().color(DIM)).truncate());
        });
        if ui.small_button("Change folder").clicked() {
            self.job("Choosing folder", |_| {
                let f = rfd::FileDialog::new().pick_folder();
                Ok(Box::new(move |a: &mut App| {
                    if let Some(f) = f {
                        a.set.folder = f;
                    }
                }))
            });
        }
    }

    /// The big picture: desktop, chosen area and camera.
    fn stage(&mut self, ui: &mut Ui, r: Rect) {
        let p = ui.painter_at(r);
        p.rect_filled(r, 10.0, Color32::from_rgb(10, 11, 13));
        let t = self.found.targets.clone();
        let mon = t.monitors.get(self.set.monitor).or(t.monitors.first()).map(|m| m.area);
        let view = match self.set.source {
            Source::Screen => mon,
            Source::Window => self.window.and_then(|i| t.windows.get(i)).map(|w| w.area).or(mon),
            Source::Area => Some(t.bounds()),
        };
        let mut pic = r;
        if let Some(a) = view.filter(|a| a.w > 0 && a.h > 0 && !t.system_picker) {
            self.screen.show(a, &t, ui.ctx());
            if let Some(i) = self.screen.latest.lock().unwrap().take() {
                match &mut self.screen.tex {
                    Some(t) => t.set(i, TextureOptions::LINEAR),
                    None => self.screen.tex = Some(ui.ctx().load_texture("screen", i, TextureOptions::LINEAR)),
                }
            }
            let k = (r.width() / a.w as f32).min(r.height() / a.h as f32);
            pic = Rect::from_center_size(r.center(), vec2(a.w as f32 * k, a.h as f32 * k));
            if let Some(t) = &self.screen.tex {
                p.image(t.id(), pic, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
            }
            if self.set.source == Source::Area {
                self.pick_area(ui, pic, a, k);
            }
        } else {
            p.text(r.center(), egui::Align2::CENTER_CENTER, "Press Start, then pick what to share", egui::FontId::proportional(15.0), DIM);
        }
        for (n, c) in self.cameras.iter().enumerate() {
            if let Some(f) = c.1.latest.lock().unwrap().take() {
                let i = image(&f);
                let have = self.cam_tex.len();
                if n < have {
                    self.cam_tex[n].set(i, TextureOptions::LINEAR);
                } else if n == have {
                    self.cam_tex.push(ui.ctx().load_texture("cam", i, TextureOptions::LINEAR));
                }
            }
            if let Some(t) = self.cam_tex.get(n) {
                let s = t.resolution_vec2();
                let d = pic.height() * if n == 0 { 0.3 } else { 0.2 };
                let b = Rect::from_center_size(pic.right_bottom() - vec2(pic.height() * (0.195 + 0.27 * n as f32), pic.height() * 0.045 + d / 2.0), vec2(d, d));
                let m = (1.0 - s.y / s.x) / 2.0;
                egui::Image::new((t.id(), s)).uv(Rect::from_min_max(pos2(m, 0.0), pos2(1.0 - m, 1.0))).corner_radius((d / 2.0).min(255.0) as u8).paint_at(ui, b);
            }
        }
    }

    fn pick_area(&mut self, ui: &mut Ui, pic: Rect, a: Area, k: f32) {
        let resp = ui.interact(pic, ui.scope_id().with("area"), Sense::drag()).on_hover_cursor(egui::CursorIcon::Crosshair);
        if resp.drag_started() {
            self.screen.drag = ui.ctx().input(|i| i.pointer.press_origin());
        }
        if let (Some(o), Some(n)) = (self.screen.drag, resp.interact_pointer_pos()) {
            let q = Rect::from_two_pos(o, n).intersect(pic);
            let to = |v: f32, o: f32, b: i32| b + ((v - o) / k).round() as i32;
            let (x, y) = (to(q.left(), pic.left(), a.x), to(q.top(), pic.top(), a.y));
            let area = Area { x, y, w: (q.width() / k) as i32 & !1, h: (q.height() / k) as i32 & !1 };
            if area.w >= 64 && area.h >= 64 {
                self.set.area = Some(area);
            }
        }
        if resp.drag_stopped() {
            self.screen.drag = None;
        }
        if let Some(s) = self.set.area {
            let q = Rect::from_min_size(pic.min + vec2((s.x - a.x) as f32 * k, (s.y - a.y) as f32 * k), vec2(s.w as f32 * k, s.h as f32 * k));
            let p = ui.painter_at(pic);
            let shade = Color32::from_black_alpha(150);
            for z in [Rect::from_min_max(pic.min, pos2(pic.right(), q.top())), Rect::from_min_max(pos2(pic.left(), q.bottom()), pic.max), Rect::from_min_max(pos2(pic.left(), q.top()), q.left_bottom()), Rect::from_min_max(q.right_top(), pos2(pic.right(), q.bottom()))] {
                p.rect_filled(z, 0.0, shade);
            }
            p.rect_stroke(q, 0.0, Stroke::new(2.0, ACCENT), StrokeKind::Inside);
        }
    }

    fn recent(&mut self, ui: &mut Ui) {
        if self.set.recent.is_empty() {
            ui.label(RichText::new("Your recordings and projects show up here.").color(DIM));
            return;
        }
        let mut open = None;
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            for f in &self.set.recent {
                let name = f.parent().and_then(|d| d.file_name()).unwrap_or_default().to_string_lossy().into_owned();
                ui.horizontal(|ui| {
                    if ui.add(egui::Button::new(RichText::new(name).size(14.0)).fill(Color32::TRANSPARENT)).clicked() {
                        open = Some(f.clone());
                    }
                });
            }
        });
        if let Some(f) = open {
            // A folder without a project file is a recording that was cut short.
            match f.exists() {
                true => self.open_project(&f),
                false => self.open_folder(f.parent().unwrap_or(&f)),
            }
        }
    }

    /// The small bar shown while recording.
    pub(super) fn bar(&mut self, ui: &mut Ui) {
        // The bar can be dragged anywhere.
        let bg = ui.interact(ui.max_rect(), ui.scope_id().with("bar"), Sense::drag());
        if bg.drag_started() {
            ui.ctx().send_viewport_cmd(VC::StartDrag);
        }
        let mut act = 0;
        ui.horizontal_centered(|ui| {
            ui.add_space(6.0);
            match &self.rec {
                Rec::Countdown(t) => {
                    let left = (*t + COUNT).saturating_duration_since(Instant::now()).as_secs_f64().ceil().max(1.0);
                    let left = if left > 59.0 { clock(left) } else { format!("{left:.0}") };
                    ui.label(RichText::new(format!("Recording in {left}")).size(20.0).strong());
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("Cancel").clicked() {
                            act = 4;
                        }
                    });
                }
                Rec::Active(a) => {
                    let paused = a.rec.clock.paused();
                    let on = !paused && (ui.input(|i| i.time) * 1.5) as i64 % 2 == 0;
                    let (r, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
                    ui.painter().circle_filled(r.center(), 6.0, if paused { DIM } else if on { ACCENT } else { ACCENT.gamma_multiply(0.4) });
                    ui.label(RichText::new(clock(a.rec.clock.now())).size(20.0).strong().monospace());
                    if paused {
                        ui.label(RichText::new("Paused").color(DIM));
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.add(egui::Button::new(RichText::new("Stop").strong().color(Color32::WHITE)).fill(ACCENT)).clicked() {
                            act = 1;
                        }
                        if ui.button(if paused { "Resume" } else { "Pause" }).clicked() {
                            act = 2;
                        }
                        if ui.button("Draw").on_hover_text("Freezes the picture so that you can draw on it (Ctrl+Alt+A)").clicked() {
                            act = 5;
                        }
                        ui.menu_button("Discard", |ui| {
                            if ui.button("Delete this recording").clicked() {
                                act = 3;
                                ui.close();
                            }
                        });
                    });
                }
                Rec::Starting(_) => {
                    ui.spinner();
                    ui.label(if self.found.targets.system_picker { "Choose what to share…" } else { "Starting…" });
                }
                _ => {
                    ui.spinner();
                    ui.label("Finishing…");
                }
            }
        });
        match (act, &self.rec) {
            (1, _) => self.stop_recording(true),
            (2, Rec::Active(a)) => a.rec.clock.pause(!a.rec.clock.paused()),
            (3, _) => self.discard_recording(),
            (4, _) => self.cancel_countdown(),
            (5, _) => {
                // This window must not be in the frozen picture.
                if cfg!(not(windows)) {
                    ui.ctx().send_viewport_cmd(VC::Minimized(true));
                    let ctx = self.ctx.clone();
                    let tx = self.later.clone();
                    std::thread::spawn(move || {
                        std::thread::sleep(Duration::from_millis(400));
                        let _ = tx.send(Remote::Draw);
                        ctx.request_repaint();
                    });
                } else {
                    self.draw();
                }
            }
            _ => {}
        }
    }

    /// Whether the graphics card is used, and for what.
    fn card_view(&mut self, ui: &mut Ui) {
        use crate::card::State;
        heading(ui, "GRAPHICS CARD");
        let encoder = self.gpu.lock().unwrap().as_ref().map(|v| Codec::best(v, media::Format::H264).is_some());
        let card = crate::card::state();
        if ui.checkbox(&mut self.set.gpu, "Use it when it works").on_hover_text("Zipreel tests your graphics card and lets it draw effects and encode video. If it fails, the processor takes over.").changed() {
            if self.set.gpu { super::look_for_card(ui.ctx()) } else { crate::card::stop() }
        }
        let say = |ui: &mut Ui, s: String| drop(ui.label(RichText::new(s).small().color(DIM)));
        if !self.set.gpu {
            return say(ui, "The processor does everything".into());
        }
        say(ui, match card {
            State::On(n) => format!("Effects: {n}"),
            State::No(e) => format!("Effects: processor, {e}"),
            _ => "Effects: testing your graphics card…".into(),
        });
        say(ui, match encoder {
            Some(true) => "Encoding: graphics card",
            Some(false) => "Encoding: processor",
            None => "Encoding: testing your graphics card…",
        }.into());
    }
}
