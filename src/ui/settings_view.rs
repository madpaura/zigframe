//! How the app itself looks, and what belongs to the computer rather than to one video.
use super::*;
use egui::{Color32, RichText, vec2};

impl App {
    pub(super) fn settings_dialog(&mut self) {
        if !self.show_settings {
            return;
        }
        let ctx = self.ctx.clone();
        let mut close = false;
        let m = egui::Modal::new(egui::Id::unique("settings")).frame(egui::Frame::popup(&ctx.global_style()).inner_margin(20.0)).show(&ctx, |ui| {
            ui.set_width(520.0);
            ui.horizontal(|ui| {
                title(ui, icons::SETTINGS, "Settings");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| close = icon_button(ui, icons::X, "Close").clicked());
            });
            egui::ScrollArea::vertical().max_height((ctx.content_rect().height() - 160.0).max(200.0)).show(ui, |ui| {
                heading(ui, "Colours of the app");
                let was = self.set.skin.clone();
                let s = &mut self.set.skin;
                let w = (ui.available_width() - 36.0) / 4.0;
                for row in SKINS.chunks(4) {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 10.0;
                        for (name, k) in row {
                            ui.vertical(|ui| {
                                ui.set_width(w);
                                ui.spacing_mut().item_spacing.y = 3.0;
                                let c = |c: [u8; 3]| Color32::from_rgb(c[0], c[1], c[2]);
                                let on = (s.accent, s.back, s.panel, s.text) == (k.accent, k.back, k.panel, k.text);
                                let hit = tile(ui, vec2(w, 54.0), on, name, |p, r| {
                                    p.rect_filled(r, 7.0, c(k.back));
                                    let side = egui::Rect::from_min_max(egui::pos2(r.right() - r.width() * 0.34, r.top()), r.max);
                                    p.rect_filled(side, egui::CornerRadius { ne: 7, se: 7, nw: 0, sw: 0 }, c(k.panel));
                                    p.rect_filled(egui::Rect::from_min_size(side.min + vec2(6.0, 8.0), vec2(side.width() - 12.0, 8.0)), 3.0, c(k.accent));
                                    for y in [22.0, 30.0, 38.0] {
                                        p.rect_filled(egui::Rect::from_min_size(side.min + vec2(6.0, y), vec2(side.width() - 16.0, 2.5)), 1.0, c(k.text).gamma_multiply(0.6));
                                    }
                                    p.rect_filled(egui::Rect::from_min_size(r.min + vec2(8.0, 9.0), vec2(r.width() * 0.5, r.height() - 18.0)), 3.0, c(k.panel));
                                }).clicked();
                                if hit {
                                    (s.accent, s.back, s.panel, s.text) = (k.accent, k.back, k.panel, k.text);
                                }
                                ui.label(RichText::new(*name).size(11.5));
                            });
                        }
                    });
                }
                heading(ui, "Or mix your own");
                ui.columns(2, |c| {
                    colour(&mut c[0], "Highlight", &mut s.accent);
                    colour(&mut c[0], "Background", &mut s.back);
                    colour(&mut c[1], "Panels", &mut s.panel);
                    colour(&mut c[1], "Text", &mut s.text);
                });
                let mut round = s.round as f64 / 14.0;
                slide(ui, "Roundness", &mut round, 0.0..=1.0, Unit::Percent);
                s.round = (round * 14.0) as f32;
                let mut k = (s.scale * 100.0).round() as i64;
                ui.horizontal(|ui| {
                    side_label(ui, "Size");
                    choice(ui, &mut k, &[(90, "Small"), (100, "Normal"), (110, "Large"), (125, "Larger")]);
                });
                s.scale = k as f32 / 100.0;
                if *s != was {
                    dress(&ctx, s);
                }
                ui.add_space(6.0);
                ui.separator();
                self.card_view(ui);
                self.problems(ui);
                ui.separator();
                heading(ui, "Recording bar");
                toggle(ui, &mut self.set.bar, "Show the bar on the screen while recording");
                if !capture::bar_hidden() && self.set.bar {
                    toggle(ui, &mut self.set.bar_seen, "Also when it would appear in the video");
                    note(ui, "This desktop cannot leave a window out of a recording. The bar gets out of the way when it would be in the picture, unless you switch this on.");
                }
                heading(ui, "Where recordings and exports go");
                ui.horizontal(|ui| {
                    if button(ui, icons::FOLDER_OPEN, "Change").clicked() {
                        self.pick_folder();
                    }
                    ui.add(egui::Label::new(RichText::new(self.set.folder.display().to_string()).small().color(pal().dim)).truncate());
                });
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if button(ui, icons::KEYBOARD, "All shortcuts").clicked() {
                        self.show_keys = true;
                    }
                    note(ui, format!("Zigframe {}", env!("CARGO_PKG_VERSION")));
                });
            });
        });
        if m.should_close() || close {
            self.show_settings = self.show_keys;
            if close || !self.show_keys {
                self.show_settings = false;
            }
        }
    }
    pub(super) fn pick_folder(&mut self) {
        self.job("Choosing folder", |_| {
            let f = rfd::FileDialog::new().pick_folder();
            Ok(Box::new(move |a: &mut App| {
                if let Some(f) = f {
                    a.set.folder = f;
                }
            }))
        });
    }

    /// Whether the graphics card is used, and for what.
    fn card_view(&mut self, ui: &mut egui::Ui) {
        use crate::card::State;
        heading(ui, "Graphics card");
        let encoder = self.gpu.lock().unwrap().as_ref().map(|v| Codec::best(v, media::Format::H264).is_some());
        let card = crate::card::state();
        if toggle(ui, &mut self.set.gpu, "Use it when it works").on_hover_text("Zigframe tests your graphics card and lets it draw effects and encode video. If it fails, the processor takes over.").changed() {
            if self.set.gpu { super::look_for_card(ui.ctx()) } else { crate::card::stop() }
        }
        if !self.set.gpu {
            return note(ui, "The processor does everything");
        }
        note(ui, match card {
            State::On(n) => format!("Effects: {n}"),
            State::No(e) => format!("Effects: processor, {e}"),
            _ => "Effects: testing your graphics card…".into(),
        });
        note(ui, match encoder {
            Some(true) => "Encoding: graphics card",
            Some(false) => "Encoding: processor",
            None => "Encoding: testing…",
        });
        if cfg!(target_os = "linux") && encoder == Some(false) {
            note(ui, "Intel and AMD cards need a video driver to encode. On Ubuntu and Debian it is the package va-driver-all.");
        }
        note(ui, "An export tries the card and the processor at the start and goes on with the faster one.");
    }
    fn problems(&mut self, ui: &mut egui::Ui) {
        if let Some(f) = crate::log::file().filter(|f| f.exists()) {
            heading(ui, "Problems");
            note(ui, "Zigframe writes down what went wrong. The file stays on your computer; send it along when you report a problem.");
            if button(ui, icons::FOLDER_OPEN, "Show the file").clicked() {
                super::show_in_folder(&f);
            }
        }
    }
}
