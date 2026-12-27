//! The panel for the transition between two clips, with a small moving picture of every effect.
use super::*;
use crate::joins::{self, About, Turn};
use crate::media::Yuv;
use egui::{Align2, Color32, FontId, Rect, RichText, Ui, pos2};
use std::collections::HashMap;

const W: usize = 160;
const H: usize = 90;

/// What decides how the two clips look at the cut.
type Key = (Id, Id, u64, u64);
/// Small pictures from both sides of the selected cut.
#[derive(Default)]
pub struct Samples {
    key: Option<Key>,
    rx: Option<Receiver<(Yuv, Yuv)>>,
    pair: Option<(Yuv, Yuv)>,
    /// Both clips look the same here, so they were given colours.
    alike: bool,
    /// Direction, whether it rests, and the picture.
    shown: HashMap<Join, (Option<Way>, bool, egui::TextureHandle)>,
}
impl Samples {
    fn load(&mut self, ctx: &Context, p: &Project, i: usize) {
        let (a, b) = (&p.clips[i - 1], &p.clips[i]);
        let key = (a.id, b.id, a.src_out.to_bits(), b.src_in.to_bits());
        if self.key != Some(key) {
            *self = Samples { key: Some(key), ..Default::default() };
            let (tx, rx) = channel();
            self.rx = Some(rx);
            let mut p = p.clone();
            p.clips.iter_mut().for_each(|c| c.join = Join::Cut);
            p.overlays.clear();
            let s = p.clip_start(i);
            let (x, y) = (s - (0.5f64).min(p.clips[i - 1].len() / 2.0), s + (0.5f64).min(p.clips[i].len() / 2.0));
            let ctx = ctx.clone();
            std::thread::spawn(move || {
                let mut r = crate::render::Renderer::on(None);
                // Tall videos are shown cut to the shape of the tiles.
                let h = ((W as f64 / p.aspect.ratio()) as usize).max(H) & !1;
                let mut one = |t| {
                    let f = r.frame(&p, t, W, h);
                    let mut o = Yuv::new(W, H);
                    let all = |h: usize, y: f64| crate::scale::RectF::new(0.0, y, W as f64, h as f64);
                    crate::scale::blit(&f.view(), all(H, ((h - H) / 2) as f64), &mut o, all(H, 0.0), 0.0, false);
                    o
                };
                let _ = tx.send((one(x), one(y)));
                ctx.request_repaint();
            });
        }
        if let Some(mut v) = self.rx.as_ref().and_then(|r| r.try_recv().ok()) {
            self.alike = v.0.likeness(&v.1) > 19.0;
            if self.alike {
                for (f, u, w) in [(&mut v.0, 168, 104), (&mut v.1, 92, 176)] {
                    f.u.iter_mut().for_each(|x| *x = ((*x as u16 + 2 * u) / 3) as u8);
                    f.v.iter_mut().for_each(|x| *x = ((*x as u16 + 2 * w) / 3) as u8);
                }
            }
            (self.pair, self.rx) = (Some(v), None);
        }
    }
    /// The picture for one effect. It moves while the pointer is on it.
    fn picture(&mut self, ctx: &Context, how: Join, way: Option<Way>, moving: bool) -> Option<egui::TextureId> {
        let (a, b) = self.pair.as_ref()?;
        if let Some((.., t)) = self.shown.get(&how).filter(|s| !moving && s.0 == way && s.1) {
            return Some(t.id());
        }
        let k = if moving { (ctx.input(|i| i.time) % 1.5 / 1.1).min(1.0) } else { match how { Join::Black => 0.27, Join::Flash => 0.2, _ => 0.42 } };
        // The real thing moves the camera and the screen; a soft change says enough here.
        let how2 = if how == Join::Glide { Join::Dissolve } else { how };
        let f = crate::effects::join(&Turn { how: how2, way, k, open: 0.0 }, a.clone(), b.clone());
        let px = egui::ColorImage::from_rgba_unmultiplied([f.w, f.h], &f.to_rgba());
        if moving {
            ctx.request_repaint();
        }
        let e = self.shown.entry(how).or_insert_with(|| (way, true, ctx.load_texture("join", px.clone(), egui::TextureOptions::LINEAR)));
        (e.0, e.1) = (way, !moving);
        e.2.set(px, egui::TextureOptions::LINEAR);
        Some(e.2.id())
    }
}

/// The part of the timeline that a transition takes, around the start of clip i.
pub(super) fn span(p: &Project, i: usize) -> [f64; 2] {
    let (s, c) = (p.clip_start(i), &p.clips[i]);
    let d = c.join_len.min(p.clips[i - 1].len()).min(c.len());
    [s - d / 2.0, s + d / 2.0]
}

impl App {
    /// The cut that a transition would go to: the selected one, or else the nearest to the playhead.
    fn near_cut(&self) -> Option<Id> {
        let d = self.doc.as_ref()?;
        if let Sel::Join(id) | Sel::Clip(id) = d.sel {
            if d.p.clips.iter().skip(1).any(|c| c.id == id) {
                return Some(id);
            }
        }
        let t = d.player.time();
        d.p.starts().skip(1).min_by(|a, b| (a.0 - t).abs().total_cmp(&(b.0 - t).abs())).map(|(_, c)| c.id)
    }
    pub(super) fn add_join(&mut self) {
        let Some(id) = self.near_cut() else { return self.say("A transition goes between two clips. Split the video first (S)") };
        let Some(d) = &mut self.doc else { return };
        d.sel = Sel::Join(id);
        d.side = Side::Item;
        if let Some(c) = d.p.clips.iter_mut().find(|c| c.id == id && c.join == Join::Cut) {
            c.join = Join::Dissolve;
            self.play_join();
        }
    }
    /// Plays the selected transition with a little of both clips around it.
    pub(super) fn play_join(&mut self) {
        let Some(d) = &mut self.doc else { return };
        let Sel::Join(id) = d.sel else { return };
        let Some(i) = d.p.clips.iter().position(|c| c.id == id).filter(|i| *i > 0) else { return };
        let [a, b] = span(&d.p, i);
        d.player.set_project(Arc::new(d.p.clone()));
        d.sent = d.p.clone();
        d.player.seek((a - 0.5).max(0.0));
        d.player.play(true);
        d.until = Some((b + 0.5).min(d.p.main_len() - 0.02));
    }
    pub(super) fn all_joins(&mut self, on: bool) {
        let Some(d) = &mut self.doc else { return };
        let c = match d.sel {
            Sel::Join(id) if on => d.p.clips.iter().find(|c| c.id == id).cloned(),
            _ => None,
        }
        .unwrap_or_else(|| Clip { join: if on { Join::Dissolve } else { Join::Cut }, ..Default::default() });
        let n = d.p.clips.len().saturating_sub(1);
        d.p.clips.iter_mut().skip(1).for_each(|x| (x.join, x.join_len, x.join_way) = (c.join, c.join_len, c.join_way));
        self.say(if on { format!("{} on {n} cut{}", joins::about(c.join).name, if n == 1 { "" } else { "s" }) } else { "All transitions removed".into() });
    }

    pub(super) fn join_panel(&mut self, ui: &mut Ui, id: Id) {
        title(ui, icons::BLEND, "Transition");
        let Some(d) = &mut self.doc else { return };
        let Some(i) = d.p.clips.iter().position(|c| c.id == id).filter(|i| *i > 0) else { return note(ui, "This clip is the first one now, so nothing comes before it.") };
        let ctx = ui.ctx().clone();
        self.samples.load(&ctx, &d.p, i);
        let most = d.p.clips[i - 1].len().min(d.p.clips[i].len()).clamp(0.2, 3.0);
        let c = &mut d.p.clips[i];
        let (before, mut play, mut whoosh, mut all) = ((c.join, c.join_way), false, false, None);
        let now = joins::about(c.join);
        if c.join == Join::Cut {
            note(ui, "A plain cut. Point at an effect to see it move, and click to use it.");
        } else {
            ui.horizontal(|ui| {
                ui.label(RichText::new(now.name).size(15.0).strong());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if icon_button(ui, icons::TRASH_2, "Back to a plain cut (Delete)").clicked() {
                        c.join = Join::Cut;
                    }
                    play |= button(ui, icons::PLAY, "Play").on_hover_text("Play the video around this cut").clicked();
                });
            });
            let mut len = c.join_len.min(most);
            if slide(ui, "Length", &mut len, 0.1..=most, Unit::Seconds) {
                c.join_len = len;
            }
            if let Some(own) = now.way {
                let mut way = c.join_way.unwrap_or(own);
                if choice_icons(ui, &mut way, &[(Way::Left, icons::ARROW_LEFT, "Left"), (Way::Right, icons::ARROW_RIGHT, "Right"), (Way::Up, icons::ARROW_UP, "Up"), (Way::Down, icons::ARROW_DOWN, "Down")]) {
                    c.join_way = Some(way).filter(|w| *w != own);
                }
            }
            if c.join == Join::Glide {
                note(ui, "The screen and the camera move from their old places to the new ones. Split a clip, then change the layout of the second part.");
            }
        }
        if self.samples.alike {
            note(ui, "Both clips look alike at this cut, so soft effects hardly show in the video. The small pictures are coloured.");
        }
        for (name, list) in joins::GROUPS {
            heading(ui, name);
            super::look_view::grid(ui, 3, list, 54.0, |ui, size, x: &About| {
                let way = if c.join == x.how { c.join_way.or(x.way) } else { x.way };
                let resp = tile(ui, size, c.join == x.how, x.name, |p, r| {
                    p.rect_filled(r, 7.0, pal().raised);
                    let moving = ui_hovers(p, r);
                    if let Some(t) = self.samples.picture(&ctx, x.how, way, moving) {
                        let k = 1.0 - (r.height() / r.width() * W as f32 / H as f32).min(1.0);
                        p.add(egui::epaint::RectShape::filled(r, 7.0, Color32::WHITE).with_texture(t, Rect::from_min_max(pos2(0.0, k / 2.0), pos2(1.0, 1.0 - k / 2.0))));
                    }
                    let low = Rect::from_min_max(pos2(r.left(), r.bottom() - 17.0), r.max);
                    p.rect_filled(low, egui::CornerRadius { sw: 7, se: 7, nw: 0, ne: 0 }, Color32::from_black_alpha(165));
                    p.text(low.center(), Align2::CENTER_CENTER, x.name, FontId::proportional(10.5), Color32::WHITE);
                });
                if resp.clicked() {
                    if c.join != x.how {
                        (c.join, c.join_way) = (x.how, None);
                    }
                    play = true;
                }
            });
        }
        ui.add_space(8.0);
        if c.join != Join::Cut {
            whoosh = wide_button(ui, icons::MUSIC_2, "Add a whoosh sound").clicked();
            if d.p.clips.len() > 2 && wide_button(ui, icons::COPY_PLUS, "Use it on every cut").clicked() {
                all = Some(true);
            }
        }
        if d.p.clips.iter().skip(1).any(|c| c.join != Join::Cut) && wide_button(ui, icons::ERASER, "Remove every transition").clicked() {
            all = Some(false);
        }
        let c = &d.p.clips[i];
        if whoosh {
            // The sound is loudest in its middle, and so is the transition.
            d.player.seek((d.p.clip_start(i) - 0.4).max(0.0));
            self.add_sound("Whoosh");
            self.doc.iter_mut().for_each(|d| d.sel = Sel::Join(id));
            self.play_join();
        } else if let Some(on) = all {
            self.all_joins(on);
        } else if c.join != Join::Cut && (play || before != (c.join, c.join_way)) {
            self.play_join();
        }
    }
}
fn ui_hovers(p: &egui::Painter, r: Rect) -> bool {
    p.ctx().input(|i| i.pointer.hover_pos()).is_some_and(|q| r.contains(q) && p.clip_rect().contains(q))
}
