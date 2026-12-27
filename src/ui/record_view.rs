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
        let fps = if crate::window::software() { 1 } else { 4 };
        let th = std::thread::spawn(move || {
            let Ok(mut src) = capture::open(area, &mons, fps, capture::Cursor::Separate, None, &mut |_| {}) else { return };
            while !s2.load(Relaxed) {
                // Nobody sees it then.
                if ctx.input(|i| i.viewport().minimized == Some(true)) {
                    std::thread::sleep(Duration::from_millis(100));
                    continue;
                }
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

/// Name and picture of a project on the list, unless it was deleted.
fn about(f: &Path) -> Option<(String, PathBuf)> {
    crate::names::is_there(f).then(|| face(f))
}
fn face(f: &Path) -> (String, PathBuf) {
    let dir = f.parent().unwrap_or(f);
    let draft = saving::draft(f);
    let p = Project::load(if draft.exists() { &draft } else { f }).ok();
    let own = if f.file_name().is_some_and(|n| n == "project.zigframe" || n == "project.zipreel") { dir.file_name() } else { f.file_stem() }.unwrap_or_default().to_string_lossy().into_owned();
    let name = p.as_ref().map(|p| p.name.trim().to_string()).filter(|n| !n.is_empty()).unwrap_or(own);
    let video = p.and_then(|p| p.clips.first().and_then(|c| p.media(c.media)).and_then(|m| m.video.clone().or(m.camera.clone())));
    (name, video.unwrap_or(dir.join("screen.mkv")))
}

impl App {
    pub(super) fn record_page(&mut self, ui: &mut Ui) {
        // Notice devices that were plugged in meanwhile.
        if self.looked.elapsed() > Duration::from_secs(4) && ui.ctx().input(|i| i.focused) {
            self.look();
        }
        let p = pal();
        ui.ctx().request_repaint_after(Duration::from_millis(match self.set.mic || self.set.system {
            true if crate::window::software() => 250,
            true => 60,
            false => 1000,
        }));
        egui::Panel::right("rec-set").exact_size(348.0).frame(egui::Frame::new().fill(p.panel)).show(ui, |ui| {
            egui::Panel::bottom("rec-go").exact_size(100.0).show_separator_line(false).frame(egui::Frame::new().fill(p.panel).inner_margin(egui::Margin::symmetric(16, 8))).show(ui, |ui| {
                let b = egui::Button::new((icon(icons::CIRCLE_DOT, 19.0).color(p.on), RichText::new("Start recording").size(16.0).strong().color(p.on))).fill(p.accent).corner_radius(12);
                if ui.add_sized([ui.available_width(), 48.0], b).clicked() {
                    if self.set.join { self.begin() } else { self.leave(saving::Then::Record) }
                }
                let hint = if self.keys_ok { "Ctrl+Alt+R starts and stops from any app" } else { "" };
                ui.vertical_centered(|ui| ui.label(RichText::new(keyed(hint)).small().color(p.dim)));
            });
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                egui::Frame::new().inner_margin(egui::Margin { left: 16, right: 16, top: 12, bottom: 8 }).show(ui, |ui| self.record_options(ui));
            });
        });
        egui::CentralPanel::default().frame(egui::Frame::new().fill(p.bg).inner_margin(20.0)).show(ui, |ui| {
            let recent = self.on_the_list();
            let recent_h = if recent.is_empty() { 70.0 } else { 172.0 };
            let h = (ui.available_height() - recent_h).max(160.0);
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::hover());
            self.stage(ui, r);
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new("Your videos").size(15.0).strong());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if button(ui, icons::FOLDER_OPEN, "Open a file").on_hover_text("Edit a video you already have").clicked() {
                        self.pick_files();
                    }
                });
            });
            self.recent(ui, recent);
        });
    }

    fn record_options(&mut self, ui: &mut Ui) {
        heading(ui, "What to record");
        let w = ui.available_width() - 12.0;
        if self.found.targets.system_picker {
            ui.label(RichText::new("Your desktop asks which screen or window to share when you start.").color(pal().dim));
            toggle(ui, &mut self.set.remember_share, "Remember my choice");
        } else {
            #[cfg(target_os = "macos")]
            if !capture::allowed() {
                note(ui, "macOS has to let Zigframe see the screen first. Switch Zigframe on under Screen & System Audio Recording, then open Zigframe again.");
                if wide_button(ui, icons::SETTINGS, "Open System Settings").clicked() {
                    capture::open_screen_settings();
                }
                ui.add_space(6.0);
            }
            choice_icons(ui, &mut self.set.source, &[(Source::Screen, icons::MONITOR, "Screen"), (Source::Window, icons::APP_WINDOW, "Window"), (Source::Area, icons::SQUARE_DASHED_MOUSE_POINTER, "Area")]);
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
                    let short = |s: &str| if s.chars().count() > 40 { s.chars().take(39).collect::<String>() + "…" } else { s.to_string() };
                    let cur = self.window.and_then(|i| v.get(i)).map(|x| short(&x.title)).unwrap_or("Choose a window".into());
                    egui::ComboBox::from_id_salt("win").width(w).selected_text(cur).show_ui(ui, |ui| {
                        for (i, x) in v.iter().enumerate() {
                            ui.selectable_value(&mut self.window, Some(i), short(&x.title));
                        }
                    });
                    note(ui, "Keep the window in place while recording.");
                }
                Source::Area => note(ui, self.set.area.map(|a| format!("{} × {}. Drag on the picture to change it.", a.w, a.h)).unwrap_or("Drag on the picture to choose.".into())),
            }
        }
        // One card for each thing that can be recorded along with the screen.
        let card = |ui: &mut Ui, f: &mut dyn FnMut(&mut Ui)| {
            egui::Frame::new().fill(pal().raised.gamma_multiply(0.75)).corner_radius(10).inner_margin(egui::Margin::symmetric(12, 8)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                f(ui)
            });
        };
        let head = |ui: &mut Ui, on: &mut bool, yes: &str, no: &str, s: &str| {
            ui.horizontal(|ui| {
                ui.label(icon(if *on { yes } else { no }, 18.0).color(if *on { pal().accent } else { pal().dim }));
                ui.label(RichText::new(s).size(13.5).strong());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| switch(ui, on));
            });
        };
        let err = |ui: &mut Ui, e: Option<String>| {
            if let Some(e) = e {
                ui.label(RichText::new(e).small().color(BAD));
            }
        };
        heading(ui, "Along with it");
        card(ui, &mut |ui| {
            head(ui, &mut self.set.mic, icons::MIC, icons::MIC_OFF, "Microphone");
            if self.set.mic {
                let a = &self.found.audio;
                let cur = a.mics.iter().find(|m| m.id == self.set.mic_id).or(a.mics.iter().find(|m| m.id == a.default_mic));
                egui::ComboBox::from_id_salt("mic").width(ui.available_width() - 12.0).selected_text(cur.map(|m| m.name.as_str()).unwrap_or("Default microphone")).truncate().show_ui(ui, |ui| {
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
        });
        card(ui, &mut |ui| {
            head(ui, &mut self.set.system, icons::VOLUME_2, icons::VOLUME_X, "Computer sound");
            if let (true, Some(i)) = (self.set.system, &self.system) {
                meter(ui, i.level());
                err(ui, i.error());
            }
        });
        card(ui, &mut |ui| {
            head(ui, &mut self.set.camera, icons::CAMERA, icons::CAMERA_OFF, "Camera");
            if self.set.camera {
                self.camera_choice(ui);
                for x in &self.cameras {
                    err(ui, x.1.error.lock().unwrap().clone());
                }
            }
        });
        heading(ui, "Afterwards");
        ui.horizontal(|ui| {
            side_label(ui, "Theme");
            egui::ComboBox::from_id_salt("rec-theme").selected_text(self.set.style.as_deref().unwrap_or("No theme")).width(ui.available_width() - 12.0).height(320.0).show_ui(ui, |ui| {
                ui.selectable_value(&mut self.set.style, None, "No theme");
                for t in &self.themes {
                    ui.selectable_value(&mut self.set.style, Some(t.name.clone()), &t.name);
                }
            });
        });
        let picker = self.found.targets.system_picker;
        if !picker {
            toggle(ui, &mut self.set.auto_zoom, "Zoom in on clicks").on_hover_text("Adds zooms that follow the mouse. You can change or remove them in the editor.");
        }
        if let Some(d) = &self.doc {
            choice(ui, &mut self.set.join, &[(false, "New project"), (true, "Add to the open one")]);
            if self.set.join {
                note(ui, format!("It lands at the end of {}.", d.p.name));
            }
        }
        heading(ui, "Recording");
        choice(ui, &mut self.set.fps, &[(30, "30 fps"), (60, "60 fps")]);
        toggle(ui, &mut self.set.cursor, "Show the mouse pointer");
        if !picker {
            toggle(ui, &mut self.set.keys, "Show the shortcuts I press").on_hover_text(keyed("Ctrl+C, F5, Enter and the like appear in the video. What you type is never written down."));
            toggle(ui, &mut self.set.countdown, "3 second countdown");
        }
        item_view::fold(ui, "Timer", self.set.start_at.is_some() || self.set.stop_after.is_some(), |ui| {
            let mut at = self.set.start_at.is_some();
            if toggle(ui, &mut at, "Start by itself").changed() {
                use chrono::Timelike;
                let n = chrono::Local::now();
                // The next full five minutes.
                self.set.start_at = at.then(|| ((n.hour() * 60 + n.minute()) / 5 + 1) * 5 % 1440);
            }
            if let Some(m) = &mut self.set.start_at {
                ui.horizontal(|ui| {
                    side_label(ui, "At");
                    let (mut h, mut min) = (*m / 60, *m % 60);
                    ui.add(egui::DragValue::new(&mut h).range(0..=23).speed(0.1).custom_formatter(|v, _| format!("{v:02.0}")));
                    ui.label(":");
                    ui.add(egui::DragValue::new(&mut min).range(0..=59).speed(0.2).custom_formatter(|v, _| format!("{v:02.0}")));
                    *m = h * 60 + min;
                });
            }
            let mut on = self.set.stop_after.is_some();
            if toggle(ui, &mut on, "Stop by itself").changed() {
                self.set.stop_after = on.then_some(10);
            }
            if let Some(m) = &mut self.set.stop_after {
                ui.horizontal(|ui| {
                    side_label(ui, "After");
                    ui.add(egui::DragValue::new(m).range(1..=1440).speed(0.2).suffix(" min"));
                });
            }
        });
        ui.add_space(6.0);
        if wide_button(ui, icons::STICKY_NOTE, "Open my notes").on_hover_text(if cfg!(any(windows, target_os = "macos")) { "A window for your script. It does not show up in the recording." } else { "A window for your script. Linux cannot hide it from recordings, so keep it on another screen or outside the area." }).clicked() {
            self.helper(&["--notes"]);
        }
        if !capture::bar_hidden() && self.set.bar {
            toggle(ui, &mut self.set.bar_seen, "Always show the control bar");
            note(ui, "This desktop cannot leave the bar out of the video. When this is off, the bar steps aside if it would be in the picture, and Ctrl+Alt+R stops the recording.");
        }
        ui.horizontal(|ui| {
            if icon_button(ui, icons::FOLDER, "Change the folder").clicked() {
                self.pick_folder();
            }
            ui.add(egui::Label::new(RichText::new(self.set.folder.display().to_string()).small().color(pal().dim)).truncate());
        });
    }
    fn camera_choice(&mut self, ui: &mut Ui) {
        let c = &self.found.cameras;
        if c.is_empty() {
            ui.label(RichText::new("No camera found").color(pal().dim));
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
                if icon_button(ui, icons::X, "Leave it out").clicked() {
                    gone = Some(k);
                }
            });
        }
        if let Some(k) = gone {
            self.set.more_cameras.remove(k);
        }
        let free = c.iter().find(|x| !self.cameras.iter().any(|y| y.0 == x.0) && !self.set.more_cameras.contains(&x.0)).map(|x| x.0.clone());
        if let Some(id) = free.filter(|_| !self.cameras.is_empty()) {
            if button(ui, icons::PLUS, "Another camera").on_hover_text("Both record at the same time. Choose between them in the editor.").clicked() {
                self.set.more_cameras.push(id);
            }
        }
    }

    /// The big picture: desktop, chosen area and camera.
    fn stage(&mut self, ui: &mut Ui, r: Rect) {
        let p = ui.painter_at(r);
        p.rect_filled(r, 10.0, pal().deep);
        let t = self.found.targets.clone();
        let mon = t.monitors.get(self.set.monitor).or(t.monitors.first()).map(|m| m.area);
        let view = match self.set.source {
            Source::Screen => mon,
            Source::Window => self.window.and_then(|i| t.windows.get(i)).map(|w| w.area).or(mon),
            // macOS captures one display at a time.
            Source::Area if cfg!(target_os = "macos") => mon,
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
            p.text(r.center(), egui::Align2::CENTER_CENTER, "Press Start, then pick what to share", egui::FontId::proportional(15.0), pal().dim);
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
            p.rect_stroke(q, 0.0, Stroke::new(2.0, pal().accent), StrokeKind::Inside);
        }
    }

    /// Your videos: file, name and picture. An open project is there even before it is saved.
    fn on_the_list(&mut self) -> Vec<(PathBuf, String, PathBuf)> {
        let open = self.doc.as_ref().map(|d| &d.file);
        let cards = &mut self.cards;
        self.set.recent.iter().filter_map(|f| {
            let (name, video) = cards.entry(f.clone()).or_insert_with(|| about(f)).clone().or_else(|| (open == Some(f)).then(|| face(f)))?;
            Some((f.clone(), name, video))
        }).collect()
    }
    fn recent(&mut self, ui: &mut Ui, list: Vec<(PathBuf, String, PathBuf)>) {
        if list.is_empty() {
            ui.label(RichText::new("Your recordings and projects show up here.").color(pal().dim));
            return;
        }
        let (mut open, mut gone) = (None, None);
        egui::ScrollArea::horizontal().auto_shrink([false, true]).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                for (f, name, video) in &list {
                    let now = self.doc.as_ref().is_some_and(|d| d.file == *f);
                    ui.vertical(|ui| {
                        ui.set_width(150.0);
                        ui.spacing_mut().item_spacing.y = 4.0;
                        let resp = tile(ui, vec2(150.0, 84.0), now, &format!("Open {name}"), |p, r| {
                            p.rect_filled(r, 7.0, pal().raised);
                            match crate::film::poster(p.ctx(), video) {
                                Some(t) => look_view::cover(p, r, &t, 7.0),
                                None => drop(p.text(r.center(), egui::Align2::CENTER_CENTER, icons::FILM, icon_font(24.0), pal().dim)),
                            }
                            if saving::draft(f).exists() {
                                let q = Rect::from_min_size(r.min + vec2(6.0, 6.0), vec2(58.0, 17.0));
                                p.rect_filled(q, 4.0, pal().accent);
                                p.text(q.center(), egui::Align2::CENTER_CENTER, "Not saved", egui::FontId::proportional(10.0), pal().on);
                            }
                        });
                        if resp.clicked() {
                            open = Some(f.clone());
                        }
                        resp.context_menu(|ui| {
                            if menu_item(ui, icons::FOLDER_OPEN, "Show in the folder", "").clicked() {
                                show_in_folder(f);
                            }
                            if menu_item(ui, icons::X, "Take off this list", "").clicked() {
                                gone = Some(f.clone());
                            }
                        });
                        ui.add(egui::Label::new(RichText::new(name).size(11.5)).truncate());
                        ui.add_space(12.0);
                    });
                }
            });
        });
        if let Some(f) = gone {
            self.set.recent.retain(|r| *r != f);
        }
        if let Some(f) = open {
            // A folder without a project file is a recording that was cut short.
            if self.doc.as_ref().is_some_and(|d| d.file == f) {
                self.page = Page::Edit;
            } else if f.exists() {
                self.leave(saving::Then::Open(f));
            } else {
                self.leave(saving::Then::Folder(f.parent().unwrap_or(&f).to_path_buf()));
            }
        }
    }

}
