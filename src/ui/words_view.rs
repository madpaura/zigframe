//! Captions and editing by transcript.
use super::*;
use crate::captions::{self, Said};
use crate::speech;
use egui::{Color32, Rect, RichText, Sense, Ui, pos2, vec2};
use std::sync::atomic::AtomicBool;

#[derive(Default)]
pub struct Words {
    /// First and last selected word, as numbers in the list of spoken words.
    pub sel: Option<(usize, usize)>,
    from: usize,
    edit: Option<(Id, usize, String)>,
    /// Stops the running recognition.
    busy: Option<Arc<AtomicBool>>,
}

const MARK: Color32 = Color32::from_rgb(120, 62, 52);

impl App {
    /// Recognise the speech of every recording and video that is on the timeline.
    fn listen(&mut self) {
        let (lang, translate) = (self.set.speech_lang.clone(), self.set.speech_english);
        let model = self.set.speech_model.clone();
        let Some(d) = &mut self.doc else { return };
        let mut todo: Vec<(Id, PathBuf)> = vec![];
        for c in &d.p.clips {
            if let Some(m) = d.p.media(c.media).filter(|_| !c.muted) {
                if let Some(f) = m.mic_clean.as_ref().or(m.mic.as_ref()).or(m.system.as_ref()).filter(|_| !todo.iter().any(|t| t.0 == m.id)) {
                    todo.push((m.id, f.clone()));
                }
            }
        }
        for o in &d.p.overlays {
            if let Kind::Audio { media, .. } = o.kind {
                if let Some(f) = d.p.media(media).filter(|m| m.mic.is_some() && !todo.iter().any(|t| t.0 == m.id)).and_then(|m| m.mic_clean.as_ref().or(m.mic.as_ref())) {
                    todo.push((media, f.clone()));
                }
            }
        }
        if todo.is_empty() {
            return self.fail("There is no sound to listen to");
        }
        let stop: Arc<AtomicBool> = Default::default();
        d.words.busy = Some(stop.clone());
        let file = d.file.clone();
        let ctx = self.ctx.clone();
        self.job("Listening", move |prog| {
            let n = todo.len() as f64;
            let r: Res<Vec<(Id, speech::Transcript)>> = todo.iter().enumerate().map(|(i, (id, f))| {
                let step = |k: f64| {
                    prog.store(((i as f64 + k) / n * 100.0) as u32, Relaxed);
                    ctx.request_repaint();
                };
                let ask = speech::Ask { sound: f, lang: &lang, translate, model: model.clone() };
                Ok((*id, speech::listen(&ask, &stop, &step)?))
            }).collect();
            Ok(Box::new(move |app: &mut App| {
                let Some(d) = app.doc.as_mut().filter(|d| d.file == file) else { return };
                d.words.busy = None;
                match r {
                    Ok(v) => {
                        let count: usize = v.iter().map(|t| t.1.words.len()).sum();
                        for (id, t) in v {
                            let t = Arc::new(t);
                            d.everywhere(|p| {
                                if let Some(m) = p.media.iter_mut().find(|m| m.id == id) {
                                    m.words = Some(t.clone());
                                }
                            });
                        }
                        let _ = d.p.save(&d.file);
                        if count == 0 {
                            app.fail("No speech was found");
                        }
                    }
                    Err(e) if e == "cancelled" => {}
                    Err(e) => app.fail(e),
                }
            }))
        });
    }

    fn save_srt(&mut self) {
        let Some(d) = &self.doc else { return };
        let (text, name) = (captions::srt(&d.p, None), format!("{}.srt", d.p.name));
        let dir = self.set.folder.clone();
        self.job("Choosing a place", move |_| {
            let f = rfd::FileDialog::new().add_filter("Subtitles", &["srt"]).set_directory(dir).set_file_name(name).save_file();
            Ok(Box::new(move |app: &mut App| {
                let Some(f) = f else { return };
                let f = if f.extension().is_none() { f.with_extension("srt") } else { f };
                match std::fs::write(&f, text) {
                    Ok(()) => app.say(format!("Saved {}", f.file_name().unwrap_or_default().to_string_lossy())),
                    Err(e) => app.fail(format!("cannot save the subtitles: {e}")),
                }
            }))
        });
    }

    pub(super) fn words_panel(&mut self, ui: &mut Ui) {
        ui.label(RichText::new("Captions").size(17.0).strong());
        let Some(d) = &mut self.doc else { return };
        let have = d.p.media.iter().any(|m| m.words.as_ref().is_some_and(|w| !w.words.is_empty()));
        let mut act = "";
        if let Some(b) = &d.words.busy {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Listening to your voice…");
                if ui.button("Stop").clicked() {
                    b.store(true, Relaxed);
                }
            });
        } else if !have {
            ui.label(RichText::new("Zipreel writes down what you say, on this computer. Nothing is sent anywhere.").color(DIM));
            self.speech_options(ui);
            if primary(ui, "Write down my words").clicked() {
                act = "listen";
            }
        }
        if have {
            let d = self.doc.as_mut().unwrap();
            let c = &mut d.p.captions;
            ui.horizontal(|ui| {
                switch(ui, &mut c.show);
                ui.label("Show captions in the video");
            });
            ui.spacing_mut().indent = 0.0;
            if c.show {
                choice(ui, &mut c.karaoke, &[(Karaoke::Off, "Plain"), (Karaoke::Light, "Light"), (Karaoke::Grow, "Appear"), (Karaoke::Single, "Single")]);
                ui.collapsing("Caption style", |ui| {
                    let pct = |ui: &mut Ui, l: &str, v: &mut f64, r: std::ops::RangeInclusive<f64>| {
                        let mut k = *v * 100.0;
                        ui.horizontal(|ui| {
                            super::edit_view::side_label(ui, l);
                            if ui.add(egui::Slider::new(&mut k, r).max_decimals(1).suffix("%").trailing_fill(true)).changed() {
                                *v = k / 100.0;
                            }
                        });
                    };
                    pct(ui, "Size", &mut c.size, 2.0..=20.0);
                    pct(ui, "Height", &mut c.y, 5.0..=97.0);
                    if c.karaoke != Karaoke::Single {
                        ui.horizontal(|ui| {
                            super::edit_view::side_label(ui, "Letters");
                            ui.add(egui::Slider::new(&mut c.most, 10..=80).trailing_fill(true)).on_hover_text("The most letters shown at once");
                        });
                    }
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Colour").color(DIM));
                        ui.color_edit_button_srgb(&mut c.color);
                        if c.karaoke != Karaoke::Off {
                            ui.label(RichText::new("Spoken").color(DIM));
                            ui.color_edit_button_srgb(&mut c.accent);
                        }
                    });
                    super::edit_view::text_look(ui, &mut c.look, &mut c.backing, &self.fonts, false);
                });
            }
            let d = self.doc.as_ref().unwrap();
            let said = captions::said(&d.p);
            let fillers = said.iter().filter(|s| speech::filler(&s.word.text)).count();
            ui.horizontal_wrapped(|ui| {
                if ui.button("Save subtitle file").on_hover_text("An SRT file that YouTube accepts").clicked() {
                    act = "srt";
                }
                if fillers > 0 && ui.button(format!("Remove {fillers} filler word{}", if fillers == 1 { "" } else { "s" })).on_hover_text("Cuts um, uh and the like out of the video").clicked() {
                    act = "fillers";
                }
            });
            if d.words.busy.is_none() {
                ui.collapsing("Listen again", |ui| {
                    self.speech_options(ui);
                    if ui.button("Start over").on_hover_text("Replaces the words, and your corrections").clicked() {
                        act = "listen";
                    }
                });
            }
            heading(ui, "WHAT YOU SAID");
            ui.label(RichText::new("Select words and press Delete to cut them out of the video. Double-click a word to correct it.").small().color(DIM));
            self.transcript(ui);
        }
        match act {
            "listen" => self.listen(),
            "srt" => self.save_srt(),
            "fillers" => {
                let d = self.doc.as_mut().unwrap();
                let said = captions::said(&d.p);
                let cuts: Vec<(f64, f64)> = (0..said.len()).filter(|&i| speech::filler(&said[i].word.text)).map(|i| span(&said, i, i)).collect();
                drop(said);
                cuts.iter().rev().for_each(|&(a, b)| d.p.cut(a, b));
                d.words.sel = None;
                self.say(if cuts.len() == 1 { "1 filler word removed. Undo brings it back.".into() } else { format!("{} filler words removed. Undo brings them back.", cuts.len()) });
            }
            _ => {}
        }
    }

    fn speech_options(&mut self, ui: &mut Ui) {
        let mut pick = false;
        ui.horizontal(|ui| {
            ui.label(RichText::new("Language").color(DIM));
            let now = speech::LANGUAGES.iter().find(|l| l.0 == self.set.speech_lang).map_or("Find out", |l| l.1);
            egui::ComboBox::from_id_salt("speech-lang").selected_text(now).height(320.0).show_ui(ui, |ui| {
                for (code, name) in speech::LANGUAGES {
                    ui.selectable_value(&mut self.set.speech_lang, code.to_string(), name);
                }
            });
        });
        if self.set.speech_lang != "en" {
            ui.checkbox(&mut self.set.speech_english, "Translate into English");
        }
        ui.horizontal(|ui| match &self.set.speech_model {
            None => pick = ui.small_button("Use a larger speech model…").on_hover_text("Any whisper.cpp model file (ggml-*.bin). Larger ones make fewer mistakes and take longer.").clicked(),
            Some(f) => {
                ui.add(egui::Label::new(RichText::new(f.file_name().unwrap_or_default().to_string_lossy()).small().color(DIM)).truncate());
                if ui.small_button("Built-in").clicked() {
                    self.set.speech_model = None;
                }
            }
        });
        if pick {
            self.job("Choosing a file", |_| {
                let f = rfd::FileDialog::new().add_filter("Speech model", &["bin"]).pick_file();
                Ok(Box::new(move |app: &mut App| {
                    if f.is_some() {
                        app.set.speech_model = f;
                    }
                }))
            });
        }
    }

    /// The words as running text. One layout for all of it, so an hour of talk still scrolls smoothly.
    fn transcript(&mut self, ui: &mut Ui) {
        let Some(d) = &mut self.doc else { return };
        let said = captions::said(&d.p);
        if said.is_empty() {
            return;
        }
        if d.words.sel.is_some_and(|s| s.1 >= said.len()) {
            d.words.sel = None;
        }
        let mut text = String::new();
        // Letter ranges of the words.
        let mut at: Vec<(usize, usize)> = Vec::with_capacity(said.len());
        let mut n = 0;
        for (i, s) in said.iter().enumerate() {
            if i > 0 {
                let g = if s.a - said[i - 1].b > 1.5 && said[i - 1].word.text.ends_with(['.', '?', '!', '।', '。']) { "\n" } else { captions::gap(&said[i - 1].word.text, &s.word.text) };
                text += g;
                n += g.chars().count();
            }
            let k = s.word.text.chars().count();
            at.push((n, n + k));
            text += &s.word.text;
            n += k;
        }
        let job = egui::text::LayoutJob::simple(text, egui::FontId::proportional(14.0), TEXT, ui.available_width());
        let mut job = job;
        job.sections.iter_mut().for_each(|s| s.format.line_height = Some(22.0));
        let galley = ui.painter().layout_job(job);
        let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), galley.size().y), Sense::click_and_drag());
        let word_at = |p: egui::Pos2| {
            let c = galley.cursor_from_pos(p - r.min).index.0;
            at.partition_point(|w| w.1 < c).min(at.len() - 1)
        };
        let p = ui.painter_at(r.expand(3.0));
        let shade = |i: usize, c: Color32| {
            let (a, b) = (galley.pos_from_cursor(egui::text::CCursor::new(at[i].0)), galley.pos_from_cursor(egui::text::CCursor::new(at[i].1)));
            if (a.top() - b.top()).abs() < 2.0 {
                p.rect_filled(Rect::from_min_max(pos2(a.left(), a.top() + 1.0), pos2(b.left(), b.bottom() - 1.0)).translate(r.min.to_vec2()).expand2(vec2(1.5, 0.0)), 3.0, c);
            }
        };
        for (i, s) in said.iter().enumerate() {
            if speech::filler(&s.word.text) {
                shade(i, MARK);
            }
        }
        if let Some((a, b)) = d.words.sel {
            for i in a..=b {
                shade(i, ACCENT.gamma_multiply(0.75));
            }
        }
        let now = d.player.time();
        let k = said.partition_point(|s| s.a <= now);
        if k > 0 && now < said[k - 1].b + 0.4 {
            shade(k - 1, Color32::from_rgb(62, 72, 104));
        }
        p.galley(r.min, galley.clone(), TEXT);

        let mut seek = None;
        if resp.drag_started() {
            if let Some(q) = ui.ctx().input(|i| i.pointer.press_origin()) {
                d.words.from = word_at(q);
            }
        }
        if let Some(q) = resp.interact_pointer_pos() {
            if resp.dragged() {
                let (a, b) = (d.words.from, word_at(q));
                d.words.sel = Some((a.min(b), a.max(b)));
            } else if resp.double_clicked() {
                let s = &said[word_at(q)];
                d.words.edit = Some((s.media, s.i, s.word.text.clone()));
            } else if resp.clicked() {
                let i = word_at(q);
                let shift = ui.ctx().input(|i| i.modifiers.shift);
                d.words.sel = match d.words.sel {
                    Some((a, b)) if shift => Some((a.min(i), b.max(i))),
                    _ => Some((i, i)),
                };
                seek = Some(said[i].a);
            }
        }
        drop(said);
        if let Some(t) = seek {
            d.player.seek(t + 1e-3);
            d.sel = Sel::None;
        }
        // Correcting one word.
        if let Some((m, i, mut s)) = d.words.edit.take() {
            let mut open = true;
            egui::Window::new("Correct the word").collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0]).show(ui.ctx(), |ui| {
                let e = ui.add(egui::TextEdit::singleline(&mut s).desired_width(260.0));
                e.request_focus();
                let enter = ui.input(|i| i.key_pressed(Key::Enter));
                ui.horizontal(|ui| {
                    if primary(ui, "Save").clicked() || enter {
                        if let Some(w) = d.p.media.iter_mut().find(|x| x.id == m).and_then(|m| m.words.as_mut()) {
                            let w = Arc::make_mut(w);
                            if s.trim().is_empty() { drop(w.words.remove(i)) } else { w.words[i].text = s.trim().to_string() }
                        }
                        open = false;
                    }
                    if ui.button("Cancel").clicked() || ui.input(|i| i.key_pressed(Key::Escape)) {
                        open = false;
                    }
                });
            });
            if open {
                d.words.edit = Some((m, i, s));
            }
        }
    }

    /// Cuts the selected words out of the video. False when none are selected.
    pub(super) fn cut_words(&mut self) -> bool {
        let Some(d) = self.doc.as_mut().filter(|d| d.side == Side::Words) else { return false };
        let Some((i, j)) = d.words.sel.take() else { return false };
        let said = captions::said(&d.p);
        if j >= said.len() {
            return false;
        }
        let (a, b) = span(&said, i, j);
        drop(said);
        d.p.cut(a, b);
        d.player.seek(a);
        true
    }
}

/// Timeline range to cut so that words i to j are gone and the rest still sounds natural.
fn span(s: &[Said], i: usize, j: usize) -> (f64, f64) {
    let before = if i > 0 { s[i - 1].b } else { 0.0 };
    let next = s.get(j + 1).map_or(s[j].b + 0.1, |n| n.a);
    let a = s[i].a.max(before);
    // Take the breath after the words along, but leave a longer pause as it was.
    (a, if next - s[j].b < 0.45 { next } else { s[j].b + 0.05 })
}
