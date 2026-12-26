//! Voice-over, sound effects and the sound mix.
use super::edit_view::side_label;
use super::*;
use crate::record::Take;
use crate::sounds;
use egui::{RichText, Slider, Ui};

/// A voice-over on its way.
pub enum Voice {
    Opening(Receiver<Res<Take>>),
    Running {
        take: Box<Take>,
        /// Timeline place of the first sample, measured while both clocks run.
        start: f64,
    },
}

impl App {
    fn begin_voice(&mut self) {
        let mic = self.set.mic_id.clone();
        let Some(d) = &mut self.doc else { return };
        let mut n = 1;
        let mut file = d.cache().join("voice 1.wav");
        while file.exists() {
            n += 1;
            file = d.cache().join(format!("voice {n}.wav"));
        }
        let (tx, rx) = channel();
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(Take::start(&mic, &file));
            ctx.request_repaint();
        });
        d.voice = Some(Voice::Opening(rx));
    }
    /// Called every frame while a voice-over is wanted.
    pub(super) fn voice_tick(&mut self) {
        let mut bad = None;
        let Some(d) = &mut self.doc else { return };
        let mut stop = false;
        match &mut d.voice {
            None => return,
            Some(Voice::Opening(rx)) => match rx.try_recv() {
                Ok(Ok(take)) => {
                    let start = d.player.time();
                    d.player.play(true);
                    d.voice = Some(Voice::Running { take: Box::new(take), start });
                }
                Ok(Err(e)) => {
                    d.voice = None;
                    bad = Some(e);
                }
                Err(_) => {}
            },
            Some(Voice::Running { take, start, .. }) => {
                let t = d.player.time();
                let gone = take.clock.now();
                if d.player.playing() && gone > 0.8 {
                    // What is seen now is what is spoken about now.
                    *start += (t - gone - *start) * if gone < 2.0 { 0.5 } else { 0.05 };
                }
                stop = gone > 0.8 && !d.player.playing();
            }
        }
        self.ctx.request_repaint_after(Duration::from_millis(50));
        if stop {
            self.end_voice(true);
        }
        if let Some(e) = bad {
            self.fail(e);
        }
    }
    fn end_voice(&mut self, keep: bool) {
        let Some(d) = &mut self.doc else { return };
        d.player.play(false);
        let Some(Voice::Running { take, start, .. }) = d.voice.take() else { return };
        let file = take.path.clone();
        let len = match take.finish() {
            Ok(l) if keep && l > 0.3 => l,
            r => {
                let _ = std::fs::remove_file(&file);
                if let Err(e) = r {
                    self.fail(e);
                }
                return;
            }
        };
        let id = d.p.id();
        let name = file.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        d.p.media.push(Media { id, name, duration: len, mic: Some(file), ..Default::default() });
        // A clip that starts before the timeline loses its first moment.
        let (start, src_in) = (start.max(0.0), (-start).max(0.0));
        let oid = d.p.id();
        let kind = Kind::Audio { media: id, src_in, volume: 1.0, fade_in: 0.0, fade_out: 0.0, duck: false };
        d.p.overlays.push(Overlay::new(oid, start, len - src_in, kind));
        d.sel = Sel::Overlay(oid);
        d.player.seek(start);
        self.clean_voice(id);
    }

    /// Makes the echo-free copy of every voice, when it is wanted.
    pub(super) fn dry_voice(&mut self) {
        let Some(d) = self.doc.as_ref().filter(|d| d.p.mix.echo) else { return };
        let todo: Vec<(Id, PathBuf)> = d.p.media.iter().filter(|m| m.mic_dry.is_none()).filter_map(|m| Some((m.id, m.mic_clean.clone()?))).collect();
        if todo.is_empty() || self.jobs.iter().any(|j| j.label == "Removing echo") {
            return;
        }
        let file = d.file.clone();
        self.job("Removing echo", move |_| {
            let done = todo.into_iter().map(|(id, f)| {
                let out = f.with_extension("dry.wav");
                sounds::dry(&f, &out).map(|_| (id, out))
            }).collect::<Res<Vec<_>>>()?;
            Ok(Box::new(move |app: &mut App| {
                let Some(d) = app.doc.as_mut().filter(|d| d.file == file) else { return };
                d.everywhere(|p| {
                    for (id, f) in &done {
                        if let Some(m) = p.media.iter_mut().find(|m| m.id == *id) {
                            m.mic_dry = Some(f.clone());
                        }
                    }
                });
                let _ = d.p.save(&d.file);
            }))
        });
    }

    fn add_sound(&mut self, name: &str) {
        let Some(d) = &mut self.doc else { return };
        let file = d.cache().join(format!("{name}.wav"));
        let dur = match d.p.media.iter().find(|m| m.system.as_ref() == Some(&file)) {
            Some(m) => Ok(m.duration),
            None => sounds::write(name, &file),
        };
        let dur = match dur {
            Ok(l) => l,
            Err(e) => return self.fail(e),
        };
        let id = match d.p.media.iter().find(|m| m.system.as_ref() == Some(&file)) {
            Some(m) => m.id,
            None => {
                let id = d.p.id();
                d.p.media.push(Media { id, name: name.into(), duration: dur, system: Some(file), ..Default::default() });
                id
            }
        };
        let oid = d.p.id();
        let start = d.player.time();
        d.p.overlays.push(Overlay::new(oid, start, dur, Kind::Audio { media: id, src_in: 0.0, volume: 0.6, fade_in: 0.0, fade_out: 0.0, duck: false }));
        d.sel = Sel::Overlay(oid);
        d.player.seek(start);
        d.player.play(true);
    }

    pub(super) fn sound_panel(&mut self, ui: &mut Ui) {
        ui.label(RichText::new("Sound").size(17.0).strong());
        heading(ui, "RECORD YOUR VOICE");
        let mut act = 0;
        let mut effect = None;
        let Some(d) = &mut self.doc else { return };
        match &d.voice {
            None => {
                let a = &self.found.audio;
                let cur = a.mics.iter().find(|m| m.id == self.set.mic_id).map(|m| m.name.as_str()).unwrap_or("Default microphone");
                egui::ComboBox::from_id_salt("voice-mic").width(ui.available_width() - 16.0).selected_text(cur).truncate().show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.set.mic_id, String::new(), "Default microphone");
                    for m in &a.mics {
                        ui.selectable_value(&mut self.set.mic_id, m.id.clone(), &m.name);
                    }
                });
                ui.label(RichText::new("The video plays from the playhead while you speak. Wear headphones, or your microphone hears it too.").small().color(DIM));
                if primary(ui, "Start speaking").clicked() {
                    act = 1;
                }
            }
            Some(Voice::Opening(_)) => drop(ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Opening the microphone…");
            })),
            Some(Voice::Running { take, .. }) => {
                ui.label(RichText::new(format!("Recording  {}", clock(take.clock.now()))).strong().color(ACCENT));
                meter(ui, take.level());
                ui.horizontal(|ui| {
                    if primary(ui, "Stop").clicked() {
                        act = 2;
                    }
                    if ui.button("Throw away").clicked() {
                        act = 3;
                    }
                });
            }
        }
        heading(ui, "SOUND EFFECTS");
        ui.horizontal_wrapped(|ui| {
            for n in sounds::LIBRARY {
                if ui.button(n).on_hover_text("Add it at the playhead").clicked() {
                    effect = Some(n);
                }
            }
        });
        ui.horizontal(|ui| {
            if ui.button("Add music or a sound file").clicked() {
                act = 4;
            }
        });
        heading(ui, "LEVELS");
        let m = &mut d.p.mix;
        let row = |ui: &mut Ui, l: &str, v: &mut f32, most: f64| {
            let mut k = *v as f64 * 100.0;
            ui.horizontal(|ui| {
                side_label(ui, l);
                if ui.add(Slider::new(&mut k, 0.0..=most).max_decimals(0).suffix("%").trailing_fill(true)).changed() {
                    *v = (k / 100.0) as f32;
                }
            });
        };
        row(ui, "Voice", &mut m.mic, 200.0);
        row(ui, "Computer", &mut m.system, 200.0);
        heading(ui, "VOICE");
        ui.checkbox(&mut m.denoise, "Remove background noise");
        if ui.checkbox(&mut m.echo, "Remove the echo of the room").changed() && m.echo {
            act = 5;
        }
        row(ui, "Even out", &mut m.level, 100.0);
        for (l, v) in ["Low", "Middle", "High"].iter().zip(&mut m.eq) {
            ui.horizontal(|ui| {
                side_label(ui, l);
                ui.add(Slider::new(v, -12.0..=12.0).max_decimals(0).suffix(" dB").trailing_fill(true));
            });
        }
        ui.horizontal(|ui| {
            for (l, eq, k) in [("Warm", [3.0, 0.0, -1.0], 0.3), ("Clear", [-2.0, 3.0, 2.0], 0.4), ("Radio", [3.0, 4.0, 1.0], 0.8), ("Off", [0.0; 3], 0.0)] {
                if ui.button(l).clicked() {
                    (m.eq, m.level) = (eq, k);
                }
            }
        });
        heading(ui, "EXPORT");
        ui.checkbox(&mut m.loudness, "Match YouTube loudness");
        match act {
            1 => self.begin_voice(),
            2 => self.end_voice(true),
            3 => self.end_voice(false),
            4 => self.pick_files(),
            5 => self.dry_voice(),
            _ => {}
        }
        if let Some(n) = effect {
            self.add_sound(n);
        }
    }
}
