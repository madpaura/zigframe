use super::*;
use crate::export::{self, Progress, Settings as Job_};
use egui::{RichText, Ui};

pub struct Dialog {
    path: PathBuf,
    fps: u32,
    cpu: bool,
    run: Option<(Arc<Progress>, Receiver<Res<f64>>, Instant)>,
    done: Option<Res<f64>>,
}

impl App {
    pub(super) fn open_export(&mut self) {
        let Some(d) = self.doc.as_ref().filter(|d| !d.p.clips.is_empty()) else { return };
        d.player.play(false);
        let safe: String = d.p.name.chars().map(|c| if "/\\:*?\"<>|".contains(c) || c.is_control() { '-' } else { c }).collect();
        let safe = if safe.trim().is_empty() { "Video".to_string() } else { safe.trim().to_string() };
        self.export = Some(Dialog { path: self.set.folder.join(format!("{safe}.mp4")), fps: d.p.fps, cpu: false, run: None, done: None });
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
            choice(ui, &mut self.set.export_height, &[(720, "720p"), (1080, "1080p"), (1440, "1440p"), (2160, "4K")]);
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
            choice(ui, &mut self.set.export_quality, &[(0, "Fastest"), (1, "Balanced"), (2, "Best")]);
            let gpu = self.gpu.lock().unwrap().as_ref().and_then(|v| v.first().cloned());
            if let Some(g) = &gpu {
                let mut on = !x.cpu;
                ui.checkbox(&mut on, format!("Use the {} (faster)", g.label));
                x.cpu = !on;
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
            if x.path.extension().is_none_or(|e| !["mp4", "mov", "mkv"].contains(&e.to_string_lossy().to_lowercase().as_str())) && !x.path.as_os_str().is_empty() {
                let mut n = x.path.clone().into_os_string();
                n.push(".mp4");
                ui.label(RichText::new(format!("Will be saved as {}", Path::new(&n).file_name().unwrap_or_default().to_string_lossy())).small().color(DIM));
            }
            if x.path.exists() {
                ui.label(RichText::new("This file exists and will be replaced.").small().color(ACCENT));
            }
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if primary(ui, "Export video").clicked() {
                    if x.path.extension().is_none_or(|e| !["mp4", "mov", "mkv"].contains(&e.to_string_lossy().to_lowercase().as_str())) {
                        let mut n = x.path.clone().into_os_string();
                        n.push(".mp4");
                        x.path = n.into();
                    }
                    let codec = gpu.filter(|_| !x.cpu).unwrap_or(Codec::cpu());
                    let s = Job_ { path: x.path.clone(), size: (w, h), fps: x.fps, quality: self.set.export_quality, codec };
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
