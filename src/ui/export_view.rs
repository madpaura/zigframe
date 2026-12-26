use super::*;
use crate::export::{self, Progress, Settings as Job_};
use crate::media::Format;
use egui::{RichText, Ui};

pub struct Dialog {
    path: PathBuf,
    fps: u32,
    cpu: bool,
    /// Only the marked part.
    part: bool,
    limit: bool,
    max_mb: f64,
    guess: Option<Guess>,
}
/// A size estimate being worked out for these settings.
struct Guess {
    of: Job_,
    since: Instant,
    cancel: Arc<std::sync::atomic::AtomicBool>,
    rx: Option<Receiver<Res<f64>>>,
    mb: Option<Res<f64>>,
}
impl Drop for Guess {
    fn drop(&mut self) {
        self.cancel.store(true, Relaxed);
    }
}

/// One export: waiting, running or finished.
pub struct Task {
    p: Arc<Project>,
    set: Job_,
    prog: Arc<Progress>,
    state: State,
}
enum State {
    Waiting,
    Running(Receiver<Res<f64>>, Instant),
    Done(Res<f64>),
}
impl Task {
    fn busy(&self) -> bool {
        !matches!(self.state, State::Done(_))
    }
}

impl App {
    /// Starts the next export when the last one is through.
    pub(super) fn queue_tick(&mut self) {
        let mut said = None;
        for t in &mut self.queue {
            if let State::Running(rx, _) = &t.state {
                if let Ok(r) = rx.try_recv() {
                    if !self.show_queue {
                        said = Some(match &r {
                            Ok(_) => Ok(format!("{} is ready", t.set.path.file_name().unwrap_or_default().to_string_lossy())),
                            Err(e) => Err(e.clone()),
                        });
                    }
                    t.state = State::Done(r);
                }
            }
        }
        self.queue.retain(|t| !matches!(&t.state, State::Done(Err(e)) if e == "cancelled"));
        match said {
            Some(Ok(s)) => self.say(s),
            Some(Err(e)) if e != "cancelled" => self.fail(e),
            _ => {}
        }
        if self.quitting {
            self.queue.retain(|t| !matches!(t.state, State::Waiting));
            self.queue.iter().for_each(|t| t.prog.cancel.store(true, Relaxed));
            if !self.queue.iter().any(Task::busy) {
                self.ctx.send_viewport_cmd(VC::Close);
            }
        }
        if !self.queue.iter().any(|t| matches!(t.state, State::Running(..))) {
            if let Some(t) = self.queue.iter_mut().find(|t| t.busy()) {
                let (tx, rx) = channel();
                let (p, s, g, c) = (t.p.clone(), t.set.clone(), t.prog.clone(), self.ctx.clone());
                std::thread::spawn(move || {
                    let _ = tx.send(export::run(&p, &s, &g));
                    c.request_repaint();
                });
                t.state = State::Running(rx, Instant::now());
            }
        }
        if self.queue.iter().any(Task::busy) {
            self.ctx.request_repaint_after(Duration::from_millis(200));
            if self.ctx.input(|i| i.viewport().close_requested()) && !self.quitting {
                self.ctx.send_viewport_cmd(VC::CancelClose);
                (self.show_queue, self.ask_quit) = (true, true);
                self.export = None;
            }
        } else if !self.quitting {
            self.ask_quit = false;
        }
    }
    /// The export's state on the top bar; a click opens the list.
    pub(super) fn queue_button(&mut self, ui: &mut Ui) {
        if self.queue.is_empty() {
            return;
        }
        let left = self.queue.iter().filter(|t| t.busy()).count();
        let label = match self.queue.iter().find(|t| matches!(t.state, State::Running(..))) {
            Some(t) => format!("Exporting {}%{}", t.prog.done.load(Relaxed) * 100 / t.prog.total.load(Relaxed).max(1), if left > 1 { format!(", {} waiting", left - 1) } else { String::new() }),
            None => "Exports".into(),
        };
        if button(ui, icons::DOWNLOAD, &label).clicked() {
            self.show_queue = true;
        }
    }
    pub(super) fn queue_dialog(&mut self) {
        if !self.show_queue {
            return;
        }
        let ctx = self.ctx.clone();
        let (mut close, mut say, mut gone) = (false, None, None);
        let m = egui::Modal::new(egui::Id::unique("queue")).frame(egui::Frame::popup(&ctx.global_style()).inner_margin(20.0)).show(&ctx, |ui: &mut Ui| {
            ui.set_width(430.0);
            title(ui, icons::DOWNLOAD, "Exports");
            ui.add_space(4.0);
            egui::ScrollArea::vertical().max_height(420.0).show(ui, |ui| {
                for (i, t) in self.queue.iter().enumerate() {
                    if i > 0 {
                        ui.separator();
                    }
                    let name = t.set.path.file_name().unwrap_or_default().to_string_lossy().into_owned();
                    ui.add(egui::Label::new(RichText::new(name).size(15.0)).truncate()).on_hover_text(t.set.path.display().to_string());
                    match &t.state {
                        State::Waiting => drop(ui.horizontal(|ui| {
                            ui.label(RichText::new("Waiting").color(pal().dim));
                            if ui.small_button("Remove").clicked() {
                                gone = Some(i);
                            }
                        })),
                        State::Running(_, at) => {
                            let (n, all) = (t.prog.done.load(Relaxed) as f32, t.prog.total.load(Relaxed).max(1) as f32);
                            ui.add(egui::ProgressBar::new(n / all).show_percentage().fill(pal().accent).corner_radius(5));
                            let s = at.elapsed().as_secs_f32();
                            let line = if n < 5.0 { "Preparing sound…".to_string() } else { format!("{} left, {:.1}× real time", clock((s / n * (all - n)).ceil() as f64), n / t.set.fps as f32 / s) };
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(line).color(pal().dim));
                                if ui.small_button("Cancel").clicked() {
                                    t.prog.cancel.store(true, Relaxed);
                                }
                            });
                        }
                        State::Done(r) => {
                            match r {
                                Ok(s) => {
                                    let mb = std::fs::metadata(&t.set.path).map(|m| m.len() as f64 / 1e6).unwrap_or(0.0);
                                    ui.label(RichText::new(format!("Done in {}, {} MB", if *s < 60.0 { format!("{s:.0} seconds") } else { clock(*s) }, if mb < 10.0 { format!("{mb:.1}") } else { format!("{mb:.0}") })).color(GOOD));
                                }
                                Err(e) => drop(ui.add(egui::Label::new(RichText::new(e).color(BAD)).wrap())),
                            }
                            ui.horizontal(|ui| {
                                if r.is_ok() && button(ui, icons::FOLDER_OPEN, "Show file").clicked() {
                                    show_in_folder(&t.set.path);
                                }
                                if r.is_ok() && t.set.part.is_none() && !t.p.markers.is_empty() && button(ui, icons::COPY, "Copy chapters").on_hover_text("Paste into your YouTube description").clicked() {
                                    ctx.copy_text(t.p.chapters());
                                    say = Some("Chapters copied");
                                }
                                if r.is_ok() && button(ui, icons::UPLOAD, "YouTube").on_hover_text("Opens YouTube's upload page and the folder, so that you can drag the video in").clicked() {
                                    show_in_folder(&t.set.path);
                                    ctx.open_url(egui::OpenUrl::new_tab("https://www.youtube.com/upload"));
                                }
                                if icon_button(ui, icons::X, "Take off the list").clicked() {
                                    gone = Some(i);
                                }
                            });
                        }
                    }
                }
                if self.queue.is_empty() {
                    ui.label(RichText::new("Nothing to export").color(pal().dim));
                }
            });
            ui.add_space(8.0);
            let busy = self.queue.iter().any(Task::busy);
            ui.horizontal(|ui| {
                if self.ask_quit && busy {
                    if primary(ui, "Stop and quit").clicked() {
                        self.quitting = true;
                    }
                    if ui.button("Keep exporting").clicked() {
                        self.ask_quit = false;
                    }
                } else if ui.button(if busy { "Carry on editing" } else { "Close" }).clicked() {
                    close = true;
                }
            });
        });
        if let Some(i) = gone {
            self.queue.remove(i);
        }
        if m.should_close() || close {
            (self.show_queue, self.ask_quit) = (false, false);
        }
        if let Some(s) = say {
            self.say(s);
        }
    }

    pub(super) fn open_export(&mut self) {
        let Some(d) = self.doc.as_ref().filter(|d| !d.p.clips.is_empty()) else { return };
        d.player.play(false);
        let safe: String = d.p.name.chars().map(|c| if "/\\:*?\"<>|".contains(c) || c.is_control() { '-' } else { c }).collect();
        let safe = if safe.trim().is_empty() { "Video".to_string() } else { safe.trim().to_string() };
        // Two exports in the queue get two files.
        let taken = |p: &Path| self.queue.iter().any(|t| t.set.path == p);
        let path = (1..).map(|n| self.set.folder.join(if n == 1 { format!("{safe}.mp4") } else { format!("{safe} {n}.mp4") })).find(|p| !taken(p)).unwrap();
        self.export = Some(Dialog { path, fps: d.p.fps, cpu: !self.set.gpu, part: d.p.part.is_some(), limit: false, max_mb: 100.0, guess: None });
    }

    pub(super) fn export_dialog(&mut self) {
        let (Some(mut x), Some(d)) = (self.export.take(), self.doc.as_ref()) else { return };
        let (p, t) = (d.p.clone(), d.player.time());
        let mut close = false;
        let mut say = None;
        let ctx = self.ctx.clone();
        let m = egui::Modal::new(egui::Id::unique("export")).frame(egui::Frame::popup(&ctx.global_style()).inner_margin(20.0)).show(&ctx, |ui: &mut Ui| {
            ui.set_width(430.0);
            title(ui, icons::DOWNLOAD, "Export");
            ui.add_space(4.0);
            if let Some([a, b]) = p.part {
                choice(ui, &mut x.part, &[(false, "Whole video"), (true, "Only the selected part")]);
                if x.part {
                    note(ui, format!("From {} to {}", clock(a), clock(b)));
                }
            }
            let part = p.part.filter(|_| x.part);
            heading(ui, "Size");
            choice(ui, &mut self.set.export_height, &[(480, "480p"), (720, "720p"), (1080, "1080p"), (1440, "1440p"), (2160, "4K")]);
            let (w, h) = p.aspect.size(self.set.export_height);
            let src = p.clips.iter().filter_map(|c| p.media(c.media)).map(|m| m.size.0.min(m.size.1)).max().unwrap_or(0) as usize;
            let mut about = format!("{w} × {h}, {}", clock(part.map_or(p.main_len(), |[a, b]| b - a)));
            if src > 0 && self.set.export_height > src + 40 {
                about += ". Larger than your recording, but YouTube gives bigger uploads better quality.";
            }
            note(ui, about);
            heading(ui, "Frames per second");
            choice(ui, &mut x.fps, &[(24, "24"), (30, "30"), (60, "60")]);
            heading(ui, "Format");
            choice(ui, &mut self.set.export_format, &[(Format::H264, "H.264"), (Format::Hevc, "HEVC"), (Format::Av1, "AV1")]);
            ui.label(RichText::new(match self.set.export_format {
                Format::H264 => "Plays everywhere. Best choice for YouTube.",
                Format::Hevc => "Smaller files when the camera fills the picture. Not every player can show it.",
                Format::Av1 => "Smallest files. YouTube takes it, but older players do not.",
            }).small().color(pal().dim));
            heading(ui, "Quality");
            choice(ui, &mut x.limit, &[(false, "By quality"), (true, "By file size")]);
            if x.limit {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("At most").color(pal().dim));
                    ui.add(egui::DragValue::new(&mut x.max_mb).speed(1.0).range(1.0..=100_000.0).max_decimals(0).suffix(" MB"));
                    for m in [25.0, 100.0, 500.0] {
                        if ui.small_button(format!("{m:.0}")).clicked() {
                            x.max_mb = m;
                        }
                    }
                });
            } else {
                ui.horizontal(|ui| {
                    let mut q = self.set.export_level as f64 / 100.0;
                    let l = self.set.export_level;
                    slide(ui, if l < 35 { "Small file" } else if l < 65 { "Good" } else if l < 90 { "High" } else { "Best" }, &mut q, 0.0..=1.0, Unit::Percent);
                    self.set.export_level = (q * 100.0).round() as u8;
                });
            }
            heading(ui, "Effort");
            choice(ui, &mut self.set.export_effort, &[(0, "Fast"), (1, "Normal"), (2, "Careful")]);
            let gpu = self.gpu.lock().unwrap().as_ref().and_then(|v| Codec::best(v, self.set.export_format));
            if let Some(g) = &gpu {
                let mut on = !x.cpu;
                toggle(ui, &mut on, &format!("Use the {} (faster)", g.label));
                x.cpu = !on;
            }
            let codec = gpu.filter(|_| !x.cpu).unwrap_or(Codec::cpu_for(self.set.export_format));
            let talk = !crate::captions::said(&p).is_empty();
            let job = Job_ { path: x.path.clone(), size: (w, h), fps: x.fps, quality: self.set.export_level, effort: self.set.export_effort, limit: x.limit.then_some(x.max_mb), codec, part, srt: talk && self.set.export_srt };
            if !x.limit {
                let same = Job_ { path: PathBuf::new(), srt: false, ..job.clone() };
                if x.guess.as_ref().is_none_or(|g| g.of != same) {
                    x.guess = Some(Guess { of: same, since: Instant::now(), cancel: Default::default(), rx: None, mb: None });
                }
                let g = x.guess.as_mut().unwrap();
                // Wait until the slider rests.
                if g.rx.is_none() && g.since.elapsed().as_millis() > 500 {
                    let (tx, rx) = channel();
                    let (p2, s2, c2, x2) = (p.clone(), g.of.clone(), g.cancel.clone(), ctx.clone());
                    std::thread::spawn(move || {
                        let _ = tx.send(export::estimate(&p2, &s2, &c2));
                        x2.request_repaint();
                    });
                    g.rx = Some(rx);
                }
                if g.mb.is_none() {
                    g.mb = g.rx.as_ref().and_then(|r| r.try_recv().ok());
                    ctx.request_repaint_after(Duration::from_millis(150));
                }
                let line = match &g.mb {
                    None => "Working out the file size…".to_string(),
                    Some(Ok(m)) if *m < 10.0 => format!("About {m:.1} MB"),
                    Some(Ok(m)) => format!("About {m:.0} MB"),
                    Some(Err(_)) => String::new(),
                };
                note(ui, line);
            }
            heading(ui, "Save as");
            ui.horizontal(|ui| {
                let mut s = x.path.to_string_lossy().into_owned();
                if ui.add(egui::TextEdit::singleline(&mut s).desired_width(320.0)).changed() {
                    x.path = s.into();
                }
                if ui.button("Browse").clicked() {
                    let (dir, name) = (x.path.parent().map(|p| p.to_path_buf()).unwrap_or_default(), x.path.file_name().unwrap_or_default().to_string_lossy().into_owned());
                    self.job("Choosing file", move |_| {
                        let f = rfd::FileDialog::new().set_directory(dir).set_file_name(name).add_filter("MP4 video", &["mp4"]).save_file();
                        Ok(Box::new(move |a: &mut App| {
                            if let (Some(f), Some(x)) = (f, a.export.as_mut()) {
                                x.path = f;
                            }
                        }))
                    });
                }
            });
            let real = export::mp4(&x.path);
            if real != x.path && !x.path.as_os_str().is_empty() {
                note(ui, format!("Will be saved as {}", real.file_name().unwrap_or_default().to_string_lossy()));
            }
            if talk {
                toggle(ui, &mut self.set.export_srt, "Save the captions as a file too (SRT)").on_hover_text("Upload it to YouTube next to the video, so that viewers can turn captions on and off");
            }
            if real.exists() || self.queue.iter().any(|t| t.busy() && t.set.path == real) {
                ui.label(RichText::new("This file exists and will be replaced.").small().color(BAD));
            }
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let now = primary_icon(ui, icons::DOWNLOAD, "Export video").clicked();
                let later = button(ui, icons::PLUS, "Queue").on_hover_text("Exports in the background while you go on editing").clicked();
                if now || later {
                    self.queue.push(Task { p: Arc::new(p.clone()), set: Job_ { path: real, ..job }, prog: Default::default(), state: State::Waiting });
                    self.show_queue = now;
                    close = true;
                }
                if button(ui, icons::IMAGE, "Thumbnail").on_hover_text("The frame at the playhead, as a picture").clicked() {
                    let f = x.path.with_extension("png");
                    say = Some(match export::still(&p, t, p.aspect.size(1080), &f) {
                        Ok(()) => "Thumbnail saved next to the video",
                        Err(_) => "Could not save the thumbnail",
                    });
                }
                if ui.button("Close").clicked() {
                    close = true;
                }
            });
        });
        if m.should_close() {
            close = true;
        }
        if !close {
            self.export = Some(x);
        }
        if let Some(s) = say {
            self.say(s);
        }
    }
}
