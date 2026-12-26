//! Draws one finished frame of the project. Preview and export share this code, so they always match.
use crate::media::{Decoder, View, Yuv};
use crate::project::*;
use crate::scale::{RectF, blit};
use crate::text::{Fonts, Sprite};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::Receiver;

type Key = (Id, bool);
struct Slot {
    dec: Option<Decoder>,
    path: PathBuf,
    used: u64,
}
struct Warm {
    key: Key,
    path: PathBuf,
    rx: Receiver<Option<Decoder>>,
}

pub struct Renderer {
    slots: HashMap<Key, Slot>,
    warm: Vec<Warm>,
    fonts: Option<Fonts>,
    sprites: HashMap<String, (Sprite, u64)>,
    back: Option<((usize, usize, usize), Yuv)>,
    tick: u64,
    /// Export quality scaling.
    pub sharp: bool,
}

/// Where the zoom looks at time t: (scale, view x, view y) in canvas fractions.
pub fn zoom_at(p: &Project, t: f64) -> (f64, f64, f64) {
    let mut best = (1.0, 0.0, 0.0);
    for o in &p.overlays {
        if let Kind::Zoom { x, y, scale } = o.kind {
            if t >= o.start && t < o.end() {
                let s = 1.0 + (scale - 1.0) * o.ease(t, 0.5);
                if s > best.0 {
                    best = (s, (x - 0.5 / s).clamp(0.0, 1.0 - 1.0 / s), (y - 0.5 / s).clamp(0.0, 1.0 - 1.0 / s));
                }
            }
        }
    }
    best
}

impl Renderer {
    pub fn new(sharp: bool) -> Self {
        Renderer { slots: HashMap::new(), warm: vec![], fonts: None, sprites: HashMap::new(), back: None, tick: 0, sharp }
    }

    fn open(key: Key, path: &PathBuf, slots: &mut HashMap<Key, Slot>, warm: &mut Vec<Warm>, tick: u64) {
        if slots.get(&key).is_some_and(|s| s.path == *path) {
            return;
        }
        let dec = match warm.iter().position(|w| w.key == key && w.path == *path) {
            Some(i) => warm.remove(i).rx.recv().ok().flatten(),
            None => Decoder::open(path).ok().map(|d| d.0),
        };
        if slots.len() >= 6 {
            if let Some(k) = slots.iter().min_by_key(|s| s.1.used).map(|s| *s.0) {
                slots.remove(&k);
            }
        }
        slots.insert(key, Slot { dec, path: path.clone(), used: tick });
    }

    /// Get the next clip's decoder going before the cut arrives, so playback does not stutter there.
    fn prepare(&mut self, p: &Project, i: usize, left: f64) {
        if left > 1.5 {
            return;
        }
        let Some(c) = p.clips.get(i + 1) else { return };
        let Some(m) = p.media(c.media) else { return };
        if m.still {
            return;
        }
        for (cam, path) in [(false, &m.video), (true, &m.camera)] {
            let (Some(path), key) = (path, (c.id, cam)) else { continue };
            if self.slots.contains_key(&key) || self.warm.iter().any(|w| w.key == key) {
                continue;
            }
            let (tx, rx) = std::sync::mpsc::channel();
            let (path2, at) = (path.clone(), c.src_in);
            std::thread::spawn(move || {
                let d = Decoder::open(&path2).ok().map(|mut d| {
                    d.0.at(at);
                    d.0
                });
                let _ = tx.send(d);
            });
            self.warm.push(Warm { key, path: path.clone(), rx });
        }
        if self.warm.len() > 4 {
            self.warm.remove(0);
        }
    }

    pub fn frame(&mut self, p: &Project, t: f64, w: usize, h: usize) -> Yuv {
        self.tick += 1;
        let mut out = self.backdrop(p.look.backdrop, w, h);
        let (fw, fh) = (w as f64, h as f64);
        let zoom = zoom_at(p, t);
        let zoomed = |r: RectF| RectF::new((r.x / fw - zoom.1) * zoom.0 * fw, (r.y / fh - zoom.2) * zoom.0 * fh, r.w * zoom.0, r.h * zoom.0);

        if let Some((i, start)) = p.clip_at(t).filter(|&(i, s)| t < s + p.clips[i].len()) {
            let c = &p.clips[i];
            self.prepare(p, i, start + c.len() - t);
            if let Some(m) = p.media(c.media) {
                let src_t = (c.src_in + (t - start) * c.speed).min(c.src_out - 1e-4);
                let pad = p.look.padding * fw.min(fh);
                let stage = RectF::new(pad, pad, fw - 2.0 * pad, fh - 2.0 * pad);
                let radius = p.look.radius * fw.min(fh);
                let has_cam = m.camera.is_some();
                let layout = match c.layout {
                    Layout::ScreenCam | Layout::Split | Layout::Camera if !has_cam => Layout::Screen,
                    l => l,
                };
                let bubble = c.cam_size * fh;
                let (screen, cam) = match layout {
                    Layout::Screen => (Some((stage, c.fill, radius)), None),
                    Layout::Camera => (None, Some((stage, true, radius))),
                    Layout::ScreenCam => {
                        let r = match c.cam_shape {
                            Shape::Circle => bubble,
                            Shape::Rounded => bubble * 0.12,
                            Shape::Square => 0.0,
                        };
                        let bw = if c.cam_shape == Shape::Circle { bubble } else { bubble * 4.0 / 3.0 };
                        let b = RectF::new(c.cam_pos.0 * fw - bw / 2.0, c.cam_pos.1 * fh - bubble / 2.0, bw, bubble);
                        (Some((stage, c.fill, radius)), Some((b, true, r)))
                    }
                    Layout::Split => {
                        let g = pad * 0.5;
                        if fh > fw {
                            let hh = stage.h / 2.0 - g / 2.0;
                            (Some((RectF { h: hh, ..stage }, true, radius)), Some((RectF { y: stage.y + stage.h - hh, h: hh, ..stage }, true, radius)))
                        } else {
                            let cw = stage.w * 0.3 - g / 2.0;
                            (Some((RectF { w: stage.w * 0.7 - g / 2.0, ..stage }, c.fill, radius)), Some((RectF { x: stage.x + stage.w - cw, w: cw, ..stage }, true, radius)))
                        }
                    }
                };
                // The camera bubble stays put while the screen zooms behind it.
                if let (Some((area, fill, r)), Some(path)) = (screen, &m.video) {
                    Self::open((c.id, false), path, &mut self.slots, &mut self.warm, self.tick);
                    let s = self.slots.get_mut(&(c.id, false)).unwrap();
                    s.used = self.tick;
                    if let Some(v) = s.dec.as_mut().and_then(|d| d.at(src_t)) {
                        place(&v, c.crop, &mut out, area, fill, r * zoom.0, self.sharp, &zoomed);
                    }
                }
                if let (Some((area, fill, r)), Some(path)) = (cam, &m.camera) {
                    Self::open((c.id, true), path, &mut self.slots, &mut self.warm, self.tick);
                    let s = self.slots.get_mut(&(c.id, true)).unwrap();
                    s.used = self.tick;
                    if let Some(v) = s.dec.as_mut().and_then(|d| d.at(src_t)) {
                        place(&v, [0.0; 4], &mut out, area, fill, r, self.sharp, &|r| r);
                    }
                }
            }
            let f = [(c.fade_in, t - start), (c.fade_out, start + c.len() - t)].iter().map(|&(d, x)| if d > 0.0 { (x / d).clamp(0.0, 1.0) } else { 1.0 }).fold(1.0, f64::min);
            if f < 1.0 {
                darken(&mut out, f);
            }
        }

        for o in p.overlays.iter().filter(|o| t >= o.start && t < o.end()) {
            if let Kind::Blur { x, y, w: bw, h: bh } = o.kind {
                blur_area(&mut out, zoomed(RectF::new(x * fw, y * fh, bw * fw, bh * fh)));
            }
        }
        for o in p.overlays.iter().filter(|o| t >= o.start && t < o.end()) {
            let k = o.ease(t, 0.25) as f32;
            match &o.kind {
                Kind::Image { path, x, y, w: iw, opacity } => {
                    let pw = (iw * fw) as usize;
                    let s = self.sprite(format!("i{}|{pw}", path.display()), |_| Sprite::image(path, pw));
                    s.draw(&mut out, (x * fw) as i64 - s.w as i64 / 2, (y * fh) as i64 - s.h as i64 / 2, opacity * k);
                }
                Kind::Text { text, style, x, y, size, color, backing } => {
                    let px = (size * fw.min(fh)) as f32;
                    let s = self.sprite(format!("t{style:?}{px}{color:?}{backing}{w}|{text}"), |f| Some(f.sprite(text, *style, px, w as f32 * 0.9, *color, *backing)));
                    let slide = ((1.0 - k) * px * 0.25) as i64;
                    let left = if *style == TextStyle::LowerThird { (x * fw) as i64 } else { (x * fw) as i64 - s.w as i64 / 2 };
                    s.draw(&mut out, left, (y * fh) as i64 - s.h as i64 / 2 + slide, k);
                }
                _ => {}
            }
        }
        let tick = self.tick;
        self.sprites.retain(|_, s| tick - s.1 < 600);
        out
    }

    fn sprite(&mut self, key: String, make: impl FnOnce(&mut Fonts) -> Option<Sprite>) -> &Sprite {
        if !self.sprites.contains_key(&key) {
            let s = make(self.fonts.get_or_insert_with(Fonts::new)).unwrap_or(Sprite { w: 0, h: 0, yuva: vec![] });
            self.sprites.insert(key.clone(), (s, 0));
        }
        let e = self.sprites.get_mut(&key).unwrap();
        e.1 = self.tick;
        &e.0
    }

    fn backdrop(&mut self, i: usize, w: usize, h: usize) -> Yuv {
        let key = (i, w, h);
        if self.back.as_ref().is_none_or(|b| b.0 != key) {
            let (_, a, b) = BACKDROPS[i.min(BACKDROPS.len() - 1)];
            let mut px = vec![0u8; w * h * 4];
            for y in 0..h {
                for x in 0..w {
                    let t = (x as f32 / w as f32 + y as f32 / h as f32) / 2.0;
                    for k in 0..3 {
                        // A little ordered noise hides banding.
                        let n = ((x * 7 + y * 13 + (x ^ y) * 5) % 16) as f32 / 16.0;
                        px[(y * w + x) * 4 + k] = (a[k] as f32 + (b[k] as f32 - a[k] as f32) * t + if a == b { 0.0 } else { n }).min(255.0) as u8;
                    }
                }
            }
            let mut f = Yuv::default();
            f.load_bgra(&px, w * 4, w, h, true);
            self.back = Some((key, f));
        }
        self.back.as_ref().unwrap().1.clone()
    }
}

#[allow(clippy::too_many_arguments)]
fn place(v: &View, crop: [f64; 4], out: &mut Yuv, area: RectF, fill: bool, radius: f64, sharp: bool, zoomed: &dyn Fn(RectF) -> RectF) {
    let (sw, sh) = (v.w as f64, v.h as f64);
    let mut src = RectF::new(crop[0] * sw, crop[1] * sh, sw * (1.0 - crop[0] - crop[2]), sh * (1.0 - crop[1] - crop[3]));
    let mut to = area;
    if fill {
        src = src.fit(area.w / area.h, false);
    } else {
        to = area.fit(src.w / src.h, false);
    }
    // Whole pixels keep a same-size recording untouched and sharp.
    let snap = |v: f64| (v / 2.0).round() * 2.0;
    let to = RectF::new(snap(to.x), snap(to.y), snap(to.w), snap(to.h));
    blit(v, src, out, zoomed(to), radius, sharp);
}

fn darken(f: &mut Yuv, k: f64) {
    let a = (k * 256.0) as i32;
    let table = |c: i32| -> Vec<u8> { (0..256).map(|v| (c + (((v - c) * a) >> 8)).clamp(0, 255) as u8).collect() };
    let (y, c) = (table(16), table(128));
    f.y.iter_mut().for_each(|v| *v = y[*v as usize]);
    f.u.iter_mut().chain(f.v.iter_mut()).for_each(|v| *v = c[*v as usize]);
}

/// Strong enough that passwords and e-mail addresses cannot be read back.
fn blur_area(f: &mut Yuv, r: RectF) {
    let c = |v: f64, m: usize| v.clamp(0.0, m as f64) as usize & !1;
    let (x0, x1, y0, y1) = (c(r.x, f.w), c(r.x + r.w, f.w), c(r.y, f.h), c(r.y + r.h, f.h));
    if x1 <= x0 + 2 || y1 <= y0 + 2 {
        return;
    }
    let cell = (f.h / 36).max(8) & !1;
    let w = f.w;
    for (p, k) in [(&mut f.y, 1), (&mut f.u, 2), (&mut f.v, 2)] {
        let (x0, x1, y0, y1, w, cell) = (x0 / k, x1 / k, y0 / k, y1 / k, w / k, cell / k);
        // Average into coarse cells, then blend smoothly between them.
        let (nx, ny) = ((x1 - x0).div_ceil(cell), (y1 - y0).div_ceil(cell));
        let mut g = vec![0f32; nx * ny];
        for j in 0..ny {
            for i in 0..nx {
                let (xa, xb) = (x0 + i * cell, (x0 + (i + 1) * cell).min(x1));
                let (ya, yb) = (y0 + j * cell, (y0 + (j + 1) * cell).min(y1));
                let s: u32 = (ya..yb).map(|y| p[y * w + xa..y * w + xb].iter().map(|&v| v as u32).sum::<u32>()).sum();
                g[j * nx + i] = s as f32 / ((xb - xa) * (yb - ya)) as f32;
            }
        }
        for y in y0..y1 {
            let fy = ((y - y0) as f32 / cell as f32 - 0.5).clamp(0.0, (ny - 1) as f32);
            let (j, ty) = (fy as usize, fy.fract());
            let j1 = (j + 1).min(ny - 1);
            for x in x0..x1 {
                let fx = ((x - x0) as f32 / cell as f32 - 0.5).clamp(0.0, (nx - 1) as f32);
                let (i, tx) = (fx as usize, fx.fract());
                let i1 = (i + 1).min(nx - 1);
                let a = g[j * nx + i] * (1.0 - tx) + g[j * nx + i1] * tx;
                let b = g[j1 * nx + i] * (1.0 - tx) + g[j1 * nx + i1] * tx;
                p[y * w + x] = (a * (1.0 - ty) + b * ty).round() as u8;
            }
        }
    }
}
