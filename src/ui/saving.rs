//! Keeping work safe: every edit goes to a file beside the project at once, and into the project itself when the user saves.
use super::*;
use egui::RichText;

/// What to do once the open project is out of the way.
#[derive(Clone)]
pub(super) enum Then {
    Close,
    Open(PathBuf),
    /// A recording without a project file.
    Folder(PathBuf),
    Record,
    Quit,
}
/// Where edits wait until they are saved.
pub(crate) fn draft(file: &Path) -> PathBuf {
    let mut f = file.as_os_str().to_owned();
    f.push(".unsaved");
    f.into()
}

impl Doc {
    /// Whether closing now would lose something the user did.
    pub(super) fn unsaved(&self) -> bool {
        (self.fresh || self.p != self.kept) && (!self.p.clips.is_empty() || !self.p.overlays.is_empty() || !self.fresh)
    }
    /// Puts the present state on the disk without touching the saved project.
    pub(super) fn keep(&self) -> Res<()> {
        if self.fresh || self.p != self.kept { self.p.save(&draft(&self.file)) } else { self.p.save(&self.file) }
    }
    pub(super) fn save(&mut self) -> Res<()> {
        self.p.save(&self.file)?;
        let _ = std::fs::remove_file(draft(&self.file));
        self.kept = self.p.clone();
        self.fresh = false;
        Ok(())
    }
}

impl App {
    pub(super) fn save(&mut self) -> bool {
        let Some(d) = &mut self.doc else { return true };
        let r = d.save();
        let file = d.file.clone();
        match r {
            Ok(()) => {
                self.set.add_recent(file);
                self.say("Saved");
                true
            }
            Err(e) => {
                self.fail(e);
                false
            }
        }
    }
    /// Goes on to something else, and asks first when there is unsaved work.
    pub(super) fn leave(&mut self, then: Then) {
        if self.doc.as_ref().is_some_and(|d| d.unsaved()) {
            self.doc.iter().for_each(|d| d.player.play(false));
            self.asking = Some(then);
            self.page = Page::Edit;
        } else {
            self.go(then);
        }
    }
    fn go(&mut self, then: Then) {
        match then {
            Then::Close => self.close_project(),
            Then::Open(f) => self.open_project(&f),
            Then::Folder(f) => self.open_folder(&f),
            Then::Record => {
                self.close_project();
                self.inputs();
                self.begin();
            }
            Then::Quit => {
                self.leaving = true;
                self.ctx.send_viewport_cmd(VC::Close);
            }
        }
    }
    /// Takes away a project that was never saved, with everything that was recorded for it.
    fn throw_away(&mut self) {
        let Some(d) = self.doc.take() else { return };
        let dir = d.file.parent().unwrap_or(Path::new(".")).to_path_buf();
        let _ = std::fs::remove_file(draft(&d.file));
        if d.fresh {
            for f in record::files().chain(["mic.clean.wav".into(), "mic.clean.dry.wav".into()]) {
                let _ = std::fs::remove_file(dir.join(f));
            }
            // Sound that was unpacked from imported files.
            for m in &d.p.media {
                for f in [&m.mic, &m.mic_clean, &m.mic_dry, &m.system].into_iter().flatten().filter(|f| f.starts_with(d.cache())) {
                    let _ = std::fs::remove_file(f);
                }
            }
            let _ = std::fs::remove_dir(d.cache());
            // Only when nothing else is in it.
            let _ = std::fs::remove_dir(&dir);
            self.set.recent.retain(|r| *r != d.file);
        }
    }
    pub(super) fn saving_dialog(&mut self) {
        let Some(then) = self.asking.clone() else { return };
        let Some(d) = &mut self.doc else { return self.asking = None };
        let (fresh, recorded) = (d.fresh, d.file.with_file_name("recording.json").exists());
        let ctx = self.ctx.clone();
        let mut act = 0;
        let m = egui::Modal::new(egui::Id::unique("unsaved")).frame(egui::Frame::popup(&ctx.global_style()).inner_margin(22.0)).show(&ctx, |ui| {
            ui.set_width(400.0);
            ui.label(RichText::new(if fresh { "Save this video project?" } else { "Save your changes?" }).size(18.0).strong());
            ui.label(RichText::new(match (fresh, recorded) {
                (true, true) => "You have not saved this recording yet. If you delete it, the video, the sound and your edits are gone for good.",
                (true, false) => "You have not saved this project yet. Your own files stay where they are, but the edits would be gone.",
                _ => "You changed this project since you last saved it.",
            }).color(pal().dim));
            if fresh {
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    side_label(ui, "Name");
                    ui.add(egui::TextEdit::singleline(&mut d.p.name).desired_width(f32::INFINITY));
                });
            }
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                if primary_icon(ui, icons::SAVE, "Save").clicked() {
                    act = 1;
                }
                let no = if !fresh { "Do not save" } else if recorded { "Delete the recording" } else { "Do not save" };
                if ui.add(egui::Button::new(RichText::new(no).color(if fresh { BAD } else { pal().text })).min_size(egui::vec2(0.0, 30.0))).clicked() {
                    act = 2;
                }
                if ui.add(egui::Button::new("Cancel").min_size(egui::vec2(0.0, 30.0))).clicked() {
                    act = 3;
                }
            });
        });
        if m.should_close() {
            act = 3;
        }
        match act {
            1 if self.save() => {
                self.asking = None;
                self.go(then);
            }
            2 => {
                self.asking = None;
                self.throw_away();
                self.go(then);
            }
            3 => self.asking = None,
            _ => {}
        }
    }
}
