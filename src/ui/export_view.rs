use super::*;
use crate::export::{self, Progress, Settings as Job_};
use egui::{RichText, Ui};

pub struct Dialog {
    path: PathBuf,
    fps: u32,
    cpu: bool,
    run: Option<(Arc<Progress>, Receiver<Res<f64>>, Instant)>,
    done: Option<Res<f64>>,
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

impl App {
    pub(super) fn open_export(&mut self) {
        let Some(d) = self.doc.as_ref().filter(|d| !d.p.clips.is_empty()) else { return };
        d.player.play(false);
        let safe: String = d.p.name.chars().map(|c| if "/\\:*?\"<>|".contains(c) || c.is_control() { '-' } else { c }).collect();
        let safe = if safe.trim().is_empty() { "Video".to_string() } else { safe.trim().to_string() };
        self.export = Some(Dialog { path: self.set.folder.join(format!("{safe}.mp4")), fps: d.p.fps, cpu: false, run: None, done: None, limit: false, max_mb: 100.0, guess: None });
    }

    pub(super) fn export_dialog(&mut self) {
        let (Some(mut x), Some(d)) = (self.export.take(), self.doc.as_ref()) else { return };
        let (p, t) = (d.p.clone(), d.player.time());
        if let Some((_, rx, _)) = &x.run {
            if let Ok(r) = rx.try_recv() {
                x.run = None;
                if !matches!(&r, Err(e) if e == "cancelled") {
                    x.done = Some(r);
                }
            }
        }
        let mut close = false;
        let mut say = None;
        let ctx = self.ctx.clone();
        let m = egui::Modal::new(egui::Id::unique("export")).frame(egui::Frame::popup(&ctx.global_style()).inner_margin(20.0)).show(&ctx, |ui: &mut Ui| {
            ui.set_width(430.0);
            ui.label(RichText::new("Export").size(19.0).strong());
            ui.add_space(4.0);
            if let Some((prog, _, at)) = &x.run {
                let (n, all) = (prog.done.load(Relaxed) as f32, prog.total.load(Relaxed).max(1) as f32);
                ui.add(egui::ProgressBar::new(n / all).show_percentage().fill(ACCENT));
                let s = at.elapsed().as_secs_f32();
                let line = if n < 5.0 { "Preparing sound…".to_string() } else { format!("{} left, {:.1}× real time", clock((s / n * (all - n)).ceil() as f64), n / x.fps as f32 / s) };
                ui.label(RichText::new(line).color(DIM));
                if ui.button("Cancel").clicked() {
                    prog.cancel.store(true, Relaxed);
                }
                ctx.request_repaint_after(Duration::from_millis(100));
                return;
            }
            if let Some(r) = &x.done {
                match r {
                    Ok(s) => {
                        ui.label(RichText::new(format!("Done in {}", if *s < 60.0 { format!("{s:.0} seconds") } else { clock(*s) })).size(15.0).color(GOOD));
                        let mb = std::fs::metadata(&x.path).map(|m| m.len() as f64 / 1e6).unwrap_or(0.0);
                        ui.add(egui::Label::new(RichText::new(format!("{}  ({mb:.0} MB)", x.path.display())).color(DIM)).wrap());
                    }
                    Err(e) => drop(ui.label(RichText::new(e).color(ACCENT))),
                }
                ui.add_space(6.0);
                let ok = r.is_ok();
                ui.horizontal(|ui| {
                    if ok && primary(ui, "Show file").clicked() {
                        show_in_folder(&x.path);
                    }
                    if ok && !p.markers.is_empty() && ui.button("Copy chapters").on_hover_text("Paste into your YouTube description").clicked() {
                        ctx.copy_text(p.chapters());
                        say = Some("Chapters copied");
                    }
                    if ui.button("Close").clicked() {
                        close = true;
                    }
                });
                return;
            }
            heading(ui, "SIZE");
            choice(ui, &mut self.set.export_height, &[(480, "480p"), (720, "720p"), (1080, "1080p"), (1440, "1440p"), (2160, "4K")]);
            let (w, h) = p.aspect.size(self.set.export_height);
            let src = p.clips.iter().filter_map(|c| p.media(c.media)).map(|m| m.size.0.min(m.size.1)).max().unwrap_or(0) as usize;
            let mut note = format!("{w} × {h}, {}", clock(p.main_len()));
            if src > 0 && self.set.export_height > src + 40 {
                note += ". Larger than your recording, but YouTube gives bigger uploads better quality.";
            }
            ui.label(RichText::new(note).small().color(DIM));
            heading(ui, "FRAME RATE");
            choice(ui, &mut x.fps, &[(24, "24"), (30, "30"), (60, "60")]);
            heading(ui, "QUALITY");
            choice(ui, &mut x.limit, &[(false, "By quality"), (true, "By file size")]);
            if x.limit {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("At most").color(DIM));
                    ui.add(egui::DragValue::new(&mut x.max_mb).speed(1.0).range(1.0..=100_000.0).max_decimals(0).suffix(" MB"));
                    for m in [25.0, 100.0, 500.0] {
                        if ui.small_button(format!("{m:.0}")).clicked() {
                            x.max_mb = m;
                        }
                    }
                });
            } else {
                ui.horizontal(|ui| {
                    ui.spacing_mut().slider_width = 270.0;
                    ui.add(egui::Slider::new(&mut self.set.export_level, 0..=100).trailing_fill(true).suffix("%"));
                    let l = self.set.export_level;
                    ui.label(RichText::new(if l < 35 { "Small" } else if l < 65 { "Good" } else if l < 90 { "High" } else { "Best" }).color(DIM));
                });
            }
            heading(ui, "EFFORT");
            choice(ui, &mut self.set.export_effort, &[(0, "Fast"), (1, "Normal"), (2, "Careful")]);
            let gpu = self.gpu.lock().unwrap().as_ref().and_then(|v| v.first().cloned());
            if let Some(g) = &gpu {
                let mut on = !x.cpu;
                ui.checkbox(&mut on, format!("Use the {} (faster)", g.label));
                x.cpu = !on;
            }
            let codec = gpu.filter(|_| !x.cpu).unwrap_or(Codec::cpu());
            let job = Job_ { path: x.path.clone(), size: (w, h), fps: x.fps, quality: self.set.export_level, effort: self.set.export_effort, limit: x.limit.then_some(x.max_mb), codec };
            if !x.limit {
                let same = Job_ { path: PathBuf::new(), ..job.clone() };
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
                ui.label(RichText::new(line).small().color(DIM));
            }
            heading(ui, "SAVE AS");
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
                ui.label(RichText::new(format!("Will be saved as {}", real.file_name().unwrap_or_default().to_string_lossy())).small().color(DIM));
            }
            if real.exists() {
                ui.label(RichText::new("This file exists and will be replaced.").small().color(ACCENT));
            }
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if primary(ui, "Export video").clicked() {
                    x.guess = None;
                    x.path = real.clone();
                    let s = Job_ { path: real, ..job };
                    let (tx, rx) = channel();
                    let prog: Arc<Progress> = Default::default();
                    let (p2, g2, c2) = (p.clone(), prog.clone(), ctx.clone());
                    std::thread::spawn(move || {
                        let _ = tx.send(export::run(&p2, &s, &g2));
                        c2.request_repaint();
                    });
                    x.run = Some((prog, rx, Instant::now()));
                }
                if ui.button("Save thumbnail").on_hover_text("The frame at the playhead, as a picture").clicked() {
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
        if m.should_close() && x.run.is_none() {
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
