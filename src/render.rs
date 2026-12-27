//! Draws one finished frame of the project. Preview and export share this code, so they always match.
use crate::canvas::{Canvas, Shot};
use crate::gpu::{self, Gpu, Keep, Planes};
use crate::joins::Turn;
use crate::media::{Decoder, View, Yuv};
use crate::{effects, mouse, paint};
use crate::project::*;
use crate::scale::{RectF, blit};
use crate::text::{Fonts, Sprite, Style, UNSEEN};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex};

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

/// Which file and moment each picture on the graphics card shows.
type Sent = HashMap<Key, (PathBuf, f64, Arc<Planes>)>;

pub struct Renderer {
    slots: HashMap<Key, Slot>,
    warm: Vec<Warm>,
    fonts: Option<Fonts>,
    sprites: HashMap<String, (Sprite, u64)>,
    back: Backdrop,
    person: crate::person::Finder,
    /// Captions, with what they were made from.
    lines: Option<((Vec<Clip>, Vec<(Id, u64, u64)>), Vec<usize>, usize, Vec<crate::captions::Line>)>,
    tick: u64,
    /// Draws on this instead of what the program has settled on.
    only: Option<Option<Arc<Gpu>>>,
    gpu: Option<Arc<Gpu>>,
    /// Pictures that are on the graphics card already.
    sent: Sent,
    /// Export quality scaling.
    pub sharp: bool,
}

/// What is behind everything, kept from frame to frame.
#[derive(Default)]
struct Backdrop {
    base: Option<(String, Yuv, Option<Arc<Planes>>)>,
    /// With the shadow of a picture that is standing still.
    shaded: Option<(String, Option<Yuv>)>,
    photo: Option<(PathBuf, Option<image::RgbImage>)>,
}

/// Where the pictures of a clip go: (area, fill it, corner radius).
type Spot = Option<(RectF, bool, f64)>;

/// The camera inset. While the screen is zoomed in it can shrink towards its corner.
pub fn cam_rect(c: &Clip, fw: f64, fh: f64, zoom: f64) -> RectF {
    let h = c.cam_size * fh;
    let w = if c.cam_shape == Shape::Circle { h } else { h * c.cam.ratio };
    let r = RectF::new(c.cam_pos.0 * fw - w / 2.0, c.cam_pos.1 * fh - h / 2.0, w, h);
    let k = if c.cam.shrink { 1.0 - 0.4 * ((zoom - 1.0) / 0.5).clamp(0.0, 1.0) } else { 1.0 };
    let side = |v: f64| if v > 0.5 { 1.0 } else { 0.0 };
    RectF::new(r.x + (w - w * k) * side(c.cam_pos.0), r.y + (h - h * k) * side(c.cam_pos.1), w * k, h * k)
}

fn spots(p: &Project, c: &Clip, m: &Media, fw: f64, fh: f64, zoom: f64) -> (Spot, Spot) {
    let pad = p.look.padding * fw.min(fh);
    let stage = RectF::new(pad, pad, fw - 2.0 * pad, fh - 2.0 * pad);
    let u = fw.min(fh);
    let radius = p.look.radius * u;
    // A device frame needs its own room around the screen.
    let room = effects::frame_room(p.look.frame).map(|v| v * u);
    let inner = |r: RectF| RectF::new(r.x + room[0], r.y + room[1], r.w - room[0] - room[2], r.h - room[1] - room[3]);
    let edge = effects::frame_corner(p.look.frame, p.look.radius) * u;
    match if m.camera.is_some() { c.layout } else { Layout::Screen } {
        Layout::Screen => (Some((inner(stage), c.fill, edge)), None),
        Layout::Camera => (None, Some((stage, true, radius))),
        Layout::ScreenCam => {
            let b = cam_rect(c, fw, fh, zoom);
            let r = match c.cam_shape {
                Shape::Circle => b.h,
                Shape::Rounded => b.h * c.cam.round,
                Shape::Square => 0.0,
            };
            (Some((inner(stage), c.fill, edge)), Some((b, true, r)))
        }
        Layout::Split => {
            let g = pad * 0.5;
            if fh > fw {
                let hh = stage.h / 2.0 - g / 2.0;
                (Some((inner(RectF { h: hh, ..stage }), true, edge)), Some((RectF { y: stage.y + stage.h - hh, h: hh, ..stage }, true, radius)))
            } else {
                let cw = stage.w * 0.3 - g / 2.0;
                (Some((inner(RectF { w: stage.w * 0.7 - g / 2.0, ..stage }), c.fill, edge)), Some((RectF { x: stage.x + stage.w - cw, w: cw, ..stage }, true, radius)))
            }
        }
    }
}

/// The part of a picture that is used, and where it lands.
fn fitted(sw: f64, sh: f64, crop: [f64; 4], area: RectF, fill: bool) -> (RectF, RectF) {
    let src = RectF::new(crop[0] * sw, crop[1] * sh, sw * (1.0 - crop[0] - crop[2]), sh * (1.0 - crop[1] - crop[3]));
    if fill { (src.fit(area.w / area.h, false), area) } else { (src, area.fit(src.w / src.h, false)) }
}

/// Turns a place in the recorded picture (0..1) into a place on the unzoomed canvas.
fn on_canvas(m: &Media, (src, to): (RectF, RectF), at: [f64; 2]) -> (f64, f64) {
    (to.x + (at[0] * m.size.0 as f64 - src.x) / src.w * to.w, to.y + (at[1] * m.size.1 as f64 - src.y) / src.h * to.h)
}

/// Middle of a view that follows the mouse, in canvas fractions.
fn followed(p: &Project, t: f64, scale: f64) -> Option<(f64, f64)> {
    let (i, start) = p.clip_at(t)?;
    let c = &p.clips[i];
    let m = p.media(c.media)?;
    let track = mouse::get(m.mouse.as_ref()?)?;
    let (fw, fh) = (p.aspect.ratio(), 1.0);
    let (area, fill, _) = spots(p, c, m, fw, fh, 1.0).0?;
    let f = fitted(m.size.0 as f64, m.size.1 as f64, c.crop, area, fill);
    // How much of the recording the view spans, which differs from `scale` with a border or a crop.
    let shown = (f.0.w / m.size.0 as f64 * fw / f.1.w).max(f.0.h / m.size.1 as f64 * fh / f.1.h) / scale;
    let (x, y) = on_canvas(m, f, track.camera(c.src(t - start), 1.0 / shown.min(0.95)));
    Some((x / fw, y / fh))
}

/// Where the zoom looks at time t: (scale, view x, view y) in canvas fractions.
pub fn zoom_at(p: &Project, t: f64) -> (f64, f64, f64) {
    let mut best: Option<(f64, f64, f64, f64, bool)> = None;
    for o in &p.overlays {
        if let Kind::Zoom { x, y, scale, follow, .. } = o.kind {
            if t >= o.start && t < o.end() {
                let s = 1.0 + (scale - 1.0) * o.moved(t);
                if best.is_none_or(|b| s > b.0) {
                    best = Some((s, x, y, scale, follow));
                }
            }
        }
    }
    let Some((s, x, y, scale, follow)) = best else { return (1.0, 0.0, 0.0) };
    let (x, y) = if follow { followed(p, t, scale).unwrap_or((x, y)) } else { (x, y) };
    // While zooming in, the view heads straight for its final frame.
    let edge = |v: f64| (v - 0.5 / scale).clamp(0.0, 1.0 - 1.0 / scale);
    let k = if scale > 1.0 { (1.0 - 1.0 / s) / (1.0 - 1.0 / scale) } else { 0.0 };
    // A springy zoom may shoot past its goal, but never past the edge of the picture.
    let most = 1.0 - 1.0 / s.max(1.0);
    (s.max(1.0), (edge(x) * k).clamp(0.0, most), (edge(y) * k).clamp(0.0, most))
}
/// How far the picture leans at time t, in degrees.
fn tilt_at(p: &Project, t: f64) -> (f64, f64) {
    p.overlays.iter().filter(|o| t >= o.start && t < o.end()).fold((0.0, 0.0), |a, o| match o.kind {
        Kind::Zoom { tilt, .. } => { let k = o.moved(t); (a.0 + tilt.0 * k, a.1 + tilt.1 * k) }
        _ => a,
    })
}

/// The transition running at time t: (number of the clip that comes in, how far along, its length).
fn joining(p: &Project, t: f64) -> Option<(usize, f64, f64)> {
    let mut s = 0.0;
    for (i, c) in p.clips.iter().enumerate() {
        if i > 0 && c.join != Join::Cut {
            let d = c.join_len.min(p.clips[i - 1].len()).min(c.len()).max(1e-3);
            let k = (t - s) / d + 0.5;
            if (0.0..1.0).contains(&k) {
                return Some((i, k, d));
            }
        }
        s += c.len();
        if s > t + 3.0 {
            break;
        }
    }
    None
}

/// Something big moves between these two moments, enough for the eye to see it smeared.
fn moving(p: &Project, a: f64, b: f64) -> bool {
    let (x, y) = (zoom_at(p, a), zoom_at(p, b));
    if (x.0 - y.0).abs() + (x.1 - y.1).abs() * x.0 + (x.2 - y.2).abs() * x.0 > 0.004 || tilt_at(p, a) != tilt_at(p, b) {
        return true;
    }
    if joining(p, a).is_some_and(|(i, ..)| p.clips[i].join == Join::Glide) {
        return true;
    }
    let Some((i, s)) = p.clip_at(a) else { return false };
    let c = &p.clips[i];
    let Some(track) = p.media(c.media).and_then(|m| m.mouse.as_ref()).and_then(|f| mouse::get(f)).filter(|_| p.pointer.show) else { return false };
    let (m, n) = (track.at(c.src(a - s), p.pointer.smooth), track.at(c.src(b - s), p.pointer.smooth));
    (m[0] - n[0]).abs() + (m[1] - n[1]).abs() > 0.006
}
fn between(a: RectF, b: RectF, k: f64) -> RectF {
    let f = |a: f64, b: f64| a + (b - a) * k;
    RectF::new(f(a.x, b.x), f(a.y, b.y), f(a.w, b.w), f(a.h, b.h))
}
/// Places on the way from one layout to another. A part that only one of them has grows or shrinks.
fn glide(a: Spot, b: Spot, k: f64) -> Spot {
    let dot = |r: RectF| RectF::new(r.x + r.w / 2.0, r.y + r.h / 2.0, 0.0, 0.0);
    match (a, b) {
        (Some(a), Some(b)) => Some((between(a.0, b.0, k), if k < 0.5 { a.1 } else { b.1 }, a.2 + (b.2 - a.2) * k)),
        (Some(a), None) => Some((between(a.0, dot(a.0), k), a.1, a.2 * (1.0 - k))),
        (None, Some(b)) => Some((between(dot(b.0), b.0, k), b.1, b.2 * k)),
        _ => None,
    }
}

impl Renderer {
    pub fn new(sharp: bool) -> Self {
        Renderer { slots: HashMap::new(), warm: vec![], fonts: None, sprites: HashMap::new(), back: Default::default(), person: Default::default(), lines: None, tick: 0, only: None, gpu: None, sent: HashMap::new(), sharp }
    }
    /// Draws on this graphics card, or on the processor, whatever the settings say.
    pub fn on(gpu: Option<Arc<Gpu>>) -> Self {
        Renderer { only: Some(gpu), ..Self::new(true) }
    }
    /// Which side draws from here on: the processor, or whatever the settings say.
    pub fn choose(&mut self, processor: bool) {
        self.only = processor.then_some(None);
    }

    fn open<'a>(key: Key, path: &PathBuf, slots: &'a mut HashMap<Key, Slot>, warm: &mut Vec<Warm>, tick: u64) -> Option<&'a mut Decoder> {
        if slots.get(&key).is_some_and(|s| s.path == *path) {
            let s = slots.get_mut(&key)?;
            s.used = tick;
            return s.dec.as_mut();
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
        slots.get_mut(&key)?.dec.as_mut()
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
        for (cam, path) in [(false, m.video.as_ref()), (true, m.cam(c.cam_no))] {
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

    /// The finished frame at time t.
    pub fn frame(&mut self, p: &Project, t: f64, w: usize, h: usize) -> Yuv {
        if let Some(f) = self.start(p, t, w, h).take() {
            return f;
        }
        // The graphics card has given up; the processor always works.
        self.only = Some(None);
        self.start(p, t, w, h).take().unwrap_or_else(|| Yuv::new(w, h))
    }
    /// Begins a frame. A graphics card draws it while the next one is being prepared.
    pub fn start(&mut self, p: &Project, t: f64, w: usize, h: usize) -> Shot {
        self.gpu = self.only.clone().unwrap_or_else(gpu::get);
        // As long as a film camera's shutter is open.
        let open = 0.5 / p.fps.max(1) as f64;
        if p.look.motion_blur && self.sharp && moving(p, t, t + open) {
            const N: usize = 10;
            let v = (0..N).map(|i| self.moment(p, t + open * i as f64 / N as f64, w, h)).collect();
            return Canvas::average(v).start();
        }
        self.moment(p, t, w, h).start()
    }
    fn upload(g: &Gpu, v: &View, key: Key, path: &Path, sent: &mut Sent) -> Arc<Planes> {
        if let Some(s) = sent.get(&key).filter(|s| s.0 == path && s.1 == v.pts && (s.2.w, s.2.h) == (v.w & !1, v.h & !1)) {
            return s.2.clone();
        }
        if sent.len() > 6 {
            sent.clear();
        }
        let p = g.planes(v);
        sent.insert(key, (path.to_path_buf(), v.pts, p.clone()));
        p
    }

    /// One clip at time t with its background, before titles and other things on top.
    fn clip(&mut self, p: &Project, i: usize, t: f64, zoom: (f64, f64, f64), other: Option<(usize, f64)>, w: usize, h: usize) -> Canvas {
        let mut done: Option<Canvas> = None;
        let (fw, fh) = (w as f64, h as f64);
        let (c, start) = (&p.clips[i], p.clip_start(i));
        self.prepare(p, i, start + c.len() - t);
        if let Some(m) = p.media(c.media) {
            // Transitions look a little past the ends of a clip.
            let last = if m.still || c.frozen() { f64::MAX } else { m.duration.max(c.src_out) };
            let inside = t < start + c.len() && t >= start;
            let src_t = c.src(t - start).clamp(0.0, if inside { c.src_out } else { last } - 1e-4);
            let speed = c.rate(t - start);
            let (mut screen, mut cam) = spots(p, c, m, fw, fh, zoom.0);
            let mut inset = c.layout == Layout::ScreenCam;
            if let Some((j, k)) = other {
                if let Some(n) = p.media(p.clips[j].media) {
                    let (a, b) = spots(p, &p.clips[j], n, fw, fh, zoom.0);
                    // Full-size pictures stay below while the camera grows over them.
                    screen = if screen.is_some() && a.is_some() { glide(screen, a, k) } else { screen.or(a) };
                    cam = glide(cam, b, k);
                    inset |= p.clips[j].layout == Layout::ScreenCam;
                }
            }
            let screen = screen.and_then(|s| Some((s, m.video.as_ref()?)));
            let cam = cam.filter(|s| s.0.w > 3.0 && s.0.h > 3.0).and_then(|s| Some((s, m.cam(c.cam_no)?)));
            let moment = t;

            if let Some(((area, fill, r), path)) = screen {
                let tilt = tilt_at(p, t);
                let tilted = tilt.0.abs() + tilt.1.abs() > 0.02;
                // A leaning picture is first drawn flat and whole, large enough to stay sharp; the zoom comes with the lean.
                let big = if tilted { zoom.0.clamp(1.0, 2.0) } else { 1.0 };
                let (w1, h1, view) = (((w as f64 * big) as usize) & !1, ((h as f64 * big) as usize) & !1, zoom);
                let zoom = if tilted { (1.0, 0.0, 0.0) } else { zoom };
                let (fw, fh) = (w1 as f64, h1 as f64);
                let (area, r) = (RectF::new(area.x * big, area.y * big, area.w * big, area.h * big), r * big);
                let u = fw.min(fh);
                let edge = p.look.shadow * u * 0.06;
                let zoomed = |r: RectF| RectF::new((r.x / fw - zoom.1) * zoom.0 * fw, (r.y / fh - zoom.2) * zoom.0 * fh, r.w * zoom.0, r.h * zoom.0);
                let v = Self::open((c.id, false), path, &mut self.slots, &mut self.warm, self.tick).and_then(|d| d.at(src_t));
                let (sw, sh) = v.as_ref().map_or((m.size.0 as f64, m.size.1 as f64), |v| (v.w as f64, v.h as f64));
                let place = fitted(sw, sh, c.crop, area, fill);
                let to = zoomed(if other.is_some() { place.1 } else { snap(place.1) });
                let r = r * zoom.0;
                let whole = effects::frame_rect(p.look.frame, to, u * zoom.0);
                let whole_r = match p.look.frame {
                    Frame::None => r,
                    Frame::Phone => 0.07 * u * zoom.0,
                    Frame::Laptop => 0.022 * u * zoom.0,
                    _ => p.look.radius.max(0.012) * u * zoom.0,
                };
                let mut bare = None;
                // A backdrop that nobody can see is not worth drawing.
                let covered = v.is_some() && r < 0.5 && !tilted && to.x <= 0.0 && to.y <= 0.0 && to.x + to.w >= fw && to.y + to.h >= fh;
                let mut out = match (&v, p.look.kind) {
                    _ if tilted => {
                        let b = match (&v, p.look.kind) {
                            (Some(v), Back::Screen) => {
                                let mut b = Canvas::new(&self.gpu, w, h);
                                b.blurred(v, p.look.blur);
                                b
                            }
                            _ => self.back.draw(&self.gpu, &p.look, moment, w, h, Default::default()),
                        };
                        let mut o = Canvas::new(&self.gpu, w1, h1);
                        o.under(&b);
                        o.shadow(whole, whole_r, edge, 0.6);
                        bare = Some(b);
                        o
                    }
                    _ if covered => Canvas::new(&self.gpu, w, h),
                    (Some(v), Back::Screen) => {
                        let mut o = Canvas::new(&self.gpu, w, h);
                        o.blurred(v, p.look.blur);
                        o.shadow(whole, whole_r, edge * zoom.0, 0.6);
                        o
                    }
                    _ => self.back.draw(&self.gpu, &p.look, moment, w, h, (whole, whole_r, edge * zoom.0)),
                };
                let line = effects::frame(&mut out, p.look.frame, p.look.frame_light, to, u * zoom.0, whole_r);
                if let Some(v) = v {
                    match &mut out {
                        Canvas::Cpu(f) => {
                            let fixed = effects::tuned(&v, &c.tune);
                            blit(&fixed.as_ref().map_or(v, |f| f.view()), place.0, f, to, r, self.sharp);
                        }
                        Canvas::Gpu(g, l) => l.picture(&Self::upload(g, &v, (c.id, false), path, &mut self.sent), place.0, to, r, self.sharp, &c.tune, &Keep::All, false),
                    }
                }
                if let Some(track) = m.mouse.as_ref().and_then(|f| mouse::get(f)) {
                    let at = |at: [f64; 2]| {
                        let (x, y) = on_canvas(m, fitted(m.size.0 as f64, m.size.1 as f64, c.crop, area, fill), at);
                        let r = zoomed(RectF::new(x, y, 0.0, 0.0));
                        (r.x, r.y)
                    };
                    let own = p.pointer.picture.as_ref().filter(|_| p.pointer.arrow == Arrow::Picture && p.pointer.show).cloned();
                    let size = draw_pointer(p, &track, src_t, speed, &mut out, to, zoom.0, own.is_some(), &at);
                    if let (Some(f), Some((x, y, size, alpha))) = (own, size) {
                        let px = (size.round() as usize).max(2);
                        let s = self.sprite(format!("p{}|{px}", f.display()), |_| Sprite::image(&f, px));
                        out.sprite(s, (x - p.pointer.tip.0 * s.w as f64) as i64, (y - p.pointer.tip.1 * s.h as f64) as i64, alpha as f32);
                    }
                }
                if let Some(a) = line.filter(|_| !p.look.address.trim().is_empty()) {
                    let px = (a.h * 0.55) as f32;
                    let ink = if p.look.frame_light { [70, 74, 82] } else { [190, 194, 204] };
                    let s = self.sprite(format!("a{px}{ink:?}{}", p.look.address), |f| {
                        let look = TextLook { bold: false, shadow: false, align: Align::Left, ..Default::default() };
                        Some(f.write(&[(p.look.address.trim(), ink)], &Style { look: &look, px, max_w: a.w as f32 * 0.95, backing: false }))
                    });
                    out.sprite(s, (a.x + a.h * 0.4) as i64, (a.y + (a.h - s.h as f64) / 2.0).round() as i64, 1.0);
                }
                if let Some(back) = bare {
                    // Whatever is fixed to the picture leans with it.
                    self.pinned(p, t, zoom, &mut out);
                    out = Canvas::lean(out, back, whole, edge * 1.2, tilt, view);
                }
                done = Some(out);
            }
            if let Some(((area, _, r), path)) = cam {
                let area = if other.is_some() { area } else { snap(area) };
                let edge = p.look.shadow * fw.min(fh) * 0.06;
                let mut out = done.take().unwrap_or_else(|| self.back.draw(&self.gpu, &p.look, moment, w, h, (area, r, edge)));
                if let Some(v) = Self::open((c.id, true), path, &mut self.slots, &mut self.warm, self.tick).and_then(|d| d.at(src_t)) {
                    let gone = c.cam.behind != Behind::Keep && !c.cam.soften;
                    let cut = (1.0 - 1.0 / c.cam.zoom.max(1.0)) / 2.0;
                    let (from, to) = fitted(v.w as f64, v.h as f64, [cut; 4], area, true);
                    let r = r.min(to.h / 2.0).min(to.w / 2.0);
                    if inset && !gone {
                        let rim = c.cam.border * to.h;
                        out.shadow(to, r + rim, c.cam.shadow * to.h * 0.16, 0.55);
                        if rim > 0.3 {
                            out.round(RectF::new(to.x - rim, to.y - rim, to.w + 2.0 * rim, to.h + 2.0 * rim), r + rim, 1.0, c.cam.border_color, None);
                        }
                    }
                    let mask = (c.cam.behind == Behind::Person).then(|| self.person.mask(c.media << 8 | c.cam_no as u64, &v));
                    // What the room behind the person turns into.
                    let far = (c.cam.behind != Behind::Keep && c.cam.soften).then(|| fog(&v, 0.45, v.w as f64, v.h as f64));
                    match &mut out {
                        Canvas::Gpu(g, l) => {
                            if let Some(f) = far {
                                let (kx, ky) = (f.w as f64 / v.w as f64, f.h as f64 / v.h as f64);
                                let part = RectF::new(from.x * kx, from.y * ky, from.w * kx, from.h * ky);
                                l.picture(&g.planes(&f.view()), part, to, r, true, &Tune::default(), &Keep::All, c.cam.mirror);
                            }
                            let keep = match (c.cam.behind, &mask) {
                                (Behind::Green, _) => Keep::Green(c.cam.green, c.cam.reach),
                                (Behind::Person, Some(m)) => Keep::Mask(g.mask(m)),
                                _ => Keep::All,
                            };
                            l.picture(&Self::upload(g, &v, (c.id, true), path, &mut self.sent), from, to, r, self.sharp, &c.cam.tune, &keep, c.cam.mirror);
                        }
                        Canvas::Cpu(d) => {
                            let mut own = effects::tuned(&v, &c.cam.tune);
                            let mask = if c.cam.behind == Behind::Green { Some(effects::green(own.get_or_insert_with(|| v.to_owned()), c.cam.green, c.cam.reach)) } else { mask };
                            if let (Some(m), Some(f)) = (&mask, far) {
                                let mut wide = Yuv::new(v.w, v.h);
                                let all = |f: &Yuv| RectF::new(0.0, 0.0, f.w as f64, f.h as f64);
                                let to = all(&wide);
                                blit(&f.view(), all(&f), &mut wide, to, 0.0, true);
                                effects::soften_room(own.get_or_insert_with(|| v.to_owned()), m, &wide);
                            }
                            let v = own.as_ref().map_or(v, |f| f.view());
                            let flipped = c.cam.mirror.then(|| mirrored(&v));
                            let v = flipped.as_ref().map_or(v, |f| f.view());
                            let under = gone.then(|| d.clone());
                            blit(&v, from, d, to, r, self.sharp);
                            if let (Some(under), Some(m)) = (under, &mask) {
                                let part = RectF::new(from.x / v.w as f64, from.y / v.h as f64, from.w / v.w as f64, from.h / v.h as f64);
                                effects::cut_out(d, &under, m, to, part, c.cam.mirror);
                            }
                        }
                    }
                }
                done = Some(out);
            }
        }
        let mut out = done.unwrap_or_else(|| self.back.draw(&self.gpu, &p.look, t, w, h, Default::default()));
        let f = [(c.fade_in, t - start), (c.fade_out, start + c.len() - t)].iter().map(|&(d, x)| if d > 0.0 { (x / d).clamp(0.0, 1.0) } else { 1.0 }).fold(1.0, f64::min);
        if f < 1.0 {
            out.darken(f);
        }
        out
    }

    /// Blurs and shapes that belong to a place in the recording.
    fn pinned(&mut self, p: &Project, t: f64, zoom: (f64, f64, f64), out: &mut Canvas) {
        for o in p.overlays.iter().filter(|o| t >= o.start && t < o.end()) {
            if let Kind::Blur { x, y, w, h } = *o.placed(t) {
                let (fw, fh) = (out.w() as f64, out.h() as f64);
                out.blur(RectF::new((x - zoom.1) * zoom.0 * fw, (y - zoom.2) * zoom.0 * fh, w * zoom.0 * fw, h * zoom.0 * fh));
            }
        }
        for o in p.overlays.iter().filter(|o| t >= o.start && t < o.end() && matches!(o.kind, Kind::Shape { pinned: true, .. })) {
            self.shape(o, t, zoom, out);
        }
    }

    /// Arrows, boxes and marks.
    fn shape(&mut self, o: &Overlay, t: f64, zoom: (f64, f64, f64), out: &mut Canvas) {
        let (fw, fh) = (out.w() as f64, out.h() as f64);
        let Kind::Shape { form, x, y, w: sw, h: sh, color, width, fill, n, pinned } = &*o.placed(t) else { return };
        let grown = if o.start > 0.0 || t > 0.4 { ((t - o.start) / 0.4).clamp(0.0, 1.0) } else { 1.0 };
        let grown = 1.0 - (1.0 - grown).powi(3);
        let z = if *pinned { zoom } else { (1.0, 0.0, 0.0) };
        let at = |x: f64, y: f64| ((x - z.1) * z.0 * fw, (y - z.2) * z.0 * fh);
        let ((x0, y0), (x1, y1)) = (at(*x, *y), at(x + sw, y + sh));
        let line = width * fw.min(fh) * z.0;
        let fade = ((o.end() - t) / 0.25).clamp(0.0, 1.0);
        out.shape(*form, (x0, y0), (x1, y1), line, *fill, grown, fade, *color);
        if *form == Form::Step && fade > 0.0 {
            let r = (x1 - x0).abs().min((y1 - y0).abs()) / 2.0 * grown;
            let dark = color.iter().zip([3, 6, 1]).map(|(c, k)| *c as u32 * k).sum::<u32>() > 1500;
            let ink = if dark { [20; 3] } else { [255; 3] };
            let look = TextLook { shadow: false, ..Default::default() };
            let px = (r * 1.15).max(4.0) as f32;
            let s = self.sprite(format!("n{n}{px:.0}{dark}"), |f| Some(f.write(&[(&n.to_string(), ink)], &Style { look: &look, px, max_w: 4000.0, backing: false })));
            out.sprite(s, ((x0 + x1) / 2.0) as i64 - s.w as i64 / 2, ((y0 + y1) / 2.0) as i64 - s.h as i64 / 2, fade as f32);
        }
    }

    fn moment(&mut self, p: &Project, t: f64, w: usize, h: usize) -> Canvas {
        self.tick += 1;
        let (fw, fh) = (w as f64, h as f64);
        let zoom = zoom_at(p, t);
        let mut out = match (joining(p, t), p.clip_at(t).filter(|&(i, s)| t < s + p.clips[i].len())) {
            (Some((i, k, _)), Some((now, _))) if p.clips[i].join == Join::Glide => {
                // Before the cut the old clip is on its way out, after it the new one arrives.
                let e = Ease::Gentle.at(k);
                let (other, far) = if now == i { (i - 1, 1.0 - e) } else { (i, e) };
                self.clip(p, now, t, zoom, Some((other, far)), w, h)
            }
            (Some((i, k, len)), _) => {
                let a = self.clip(p, i - 1, t, zoom, None, w, h);
                let b = self.clip(p, i, t, zoom, None, w, h);
                let c = &p.clips[i];
                let open = if p.look.motion_blur && self.sharp { 0.5 / p.fps.max(1) as f64 / len } else { 0.0 };
                Canvas::join(&Turn { how: c.join, way: c.join_way, k, open }, a, b)
            }
            (_, Some((i, _))) => self.clip(p, i, t, zoom, None, w, h),
            _ => self.back.draw(&self.gpu, &p.look, t, w, h, Default::default()),
        };
        // A leaning picture already carries them.
        let tilt = tilt_at(p, t);
        let flat = tilt.0.abs() + tilt.1.abs() <= 0.02;
        if flat {
            self.pinned(p, t, zoom, &mut out);
        }
        for o in p.overlays.iter().filter(|o| t >= o.start && t < o.end()) {
            let k = o.ease(t, 0.25) as f32;
            match &*o.placed(t) {
                Kind::Image { path, x, y, w: iw, opacity } => {
                    let pw = (iw * fw) as usize;
                    let s = self.sprite(format!("i{}|{pw}", path.display()), |_| Sprite::image(path, pw));
                    out.sprite(s, (x * fw) as i64 - s.w as i64 / 2, (y * fh) as i64 - s.h as i64 / 2, opacity * k);
                }
                Kind::Shape { pinned: false, .. } => self.shape(o, t, zoom, &mut out),
                Kind::Text { text, style, x, y, size, color, backing, look } => {
                    let tag = *style == TextStyle::LowerThird;
                    let px = (size * fw.min(fh)) as f32;
                    let since = t - o.start;
                    let (letters, words) = (text.chars().count(), text.split_whitespace().count());
                    // Letters to show, as a byte position.
                    let seen = match look.anim {
                        Anim::Type => {
                            let each = (o.dur * 0.6 / letters.max(1) as f64).min(0.045);
                            text.char_indices().nth((since / each) as usize + 1).map_or(text.len(), |c| c.0)
                        }
                        Anim::Words => {
                            let each = (o.dur * 0.6 / words.max(1) as f64).min(0.22);
                            let n = (since / each) as usize + 1;
                            text.split_whitespace().nth(n).map_or(text.len(), |w| w.as_ptr() as usize - text.as_ptr() as usize)
                        }
                        _ => text.len(),
                    };
                    let key = format!("t{px}{color:?}{backing}{tag}{look:?}{w}{seen}|{text}");
                    let s = self.sprite(key, |f| {
                        let look = TextLook { align: if tag && look.align == Align::Middle { Align::Left } else { look.align }, ..look.clone() };
                        Some(f.write(&[(&text[..seen], *color), (&text[seen..], UNSEEN)], &Style { look: &look, px, max_w: w as f32 * 0.9, backing: *backing }))
                    });
                    let left = if tag { x * fw } else { x * fw - s.w as f64 / 2.0 };
                    let top = y * fh - s.h as f64 / 2.0;
                    drawn(o.id, [left / fw, top / fh, s.w as f64 / fw, s.h as f64 / fh]);
                    let out_k = ((o.end() - t) / 0.25).clamp(0.0, 1.0) as f32;
                    match look.anim {
                        Anim::None => out.sprite(s, left as i64, top as i64, 1.0),
                        Anim::Fade => out.sprite(s, left as i64, top as i64 + ((1.0 - k) * px * 0.25) as i64, k),
                        Anim::Slide => {
                            let g = (since / 0.45).clamp(0.0, 1.0);
                            let e = (1.0 - g).powi(3);
                            out.sprite(s, (left - e * fw * 0.12) as i64, top as i64, (g * 2.0).min(1.0) as f32 * out_k);
                        }
                        Anim::Pop => {
                            let g = (since / 0.4).clamp(0.0, 1.0);
                            // Shoots a little past its size and settles.
                            let e = 1.0 + 2.2 * (g - 1.0).powi(3) + 1.2 * (g - 1.0).powi(2);
                            if g < 1.0 && s.w > 0 {
                                let z = (0.5 + 0.5 * e).max(0.05);
                                out.sprite_at(s, (left + s.w as f64 * (1.0 - z) / 2.0) as i64, (top + s.h as f64 * (1.0 - z) / 2.0) as i64, z, (g * 3.0).min(1.0) as f32);
                            } else {
                                out.sprite(s, left as i64, top as i64, out_k);
                            }
                        }
                        Anim::Type | Anim::Words => out.sprite(s, left as i64, top as i64, out_k),
                    }
                }
                _ => {}
            }
        }
        if p.keys.show {
            self.keys(p, t, &mut out);
        }
        if p.captions.show {
            self.captions(p, t, &mut out);
        }
        let tick = self.tick;
        self.sprites.retain(|_, s| tick - s.1 < 600);
        out
    }

    /// The shortcut that was just pressed, as key caps.
    fn keys(&mut self, p: &Project, t: f64, out: &mut Canvas) {
        const HOLD: f64 = 1.5;
        let Some((i, start)) = p.clip_at(t) else { return };
        let c = &p.clips[i];
        let Some(l) = p.media(c.media).and_then(|m| m.keys.as_ref()).and_then(|f| crate::keys::get(f)) else { return };
        let src = c.src(t - start);
        let Some((at, keys, n)) = crate::keys::at(&l, src, HOLD * c.rate(t - start).max(0.1)) else { return };
        if at < c.src_in || (p.keys.only_shortcuts && keys.len() < 2) {
            return;
        }
        let since = t - start - c.when(at);
        let fade = ((HOLD - since) / 0.3).clamp(0.0, 1.0);
        // Key caps go down and come back up.
        let push = (1.0 - (since / 0.16).min(1.0)) * 0.10;
        let (fw, fh) = (out.w() as f64, out.h() as f64);
        let k = &p.keys;
        let h = k.size * fw.min(fh) * 1.5;
        let px = (h * 0.44) as f32;
        let (face, side, ink) = if k.light { ([246, 247, 249], [186, 190, 198], [36, 40, 48]) } else { ([56, 60, 72], [18, 20, 26], [244, 245, 248]) };
        let mut names: Vec<String> = keys.iter().map(|k| match *k {
            "Up" => "↑".into(),
            "Down" => "↓".into(),
            "Left" => "←".into(),
            "Right" => "→".into(),
            k => k.to_string(),
        }).collect();
        if n > 1 {
            names.push(format!("×{n}"));
        }
        let look = TextLook { shadow: false, ..Default::default() };
        let cap = |s: &mut Self, name: &str, ink: [u8; 3]| s.sprite(format!("k{px}{ink:?}{name}"), |f| Some(f.write(&[(name, ink)], &Style { look: &look, px, max_w: 4000.0, backing: false }))).w as f64;
        let gap = h * 0.14;
        let widths: Vec<f64> = names.iter().map(|n| (cap(self, n, ink) + h * 0.35).max(h)).collect();
        let total = widths.iter().sum::<f64>() + gap * (names.len() - 1) as f64;
        // Stay clear of the captions.
        let y = if p.captions.show && (k.y - p.captions.y).abs() < 0.1 { p.captions.y - 0.05 - p.captions.size - k.size } else { k.y };
        let mut x = (k.x * fw - total / 2.0).clamp(h * 0.3, (fw - total - h * 0.3).max(h * 0.3));
        let top = (y * fh - h / 2.0 + push * h).clamp(0.0, fh - h * 1.2);
        for (i, name) in names.iter().enumerate() {
            let w = widths[i];
            let count = n > 1 && i + 1 == names.len();
            if !count {
                let r = RectF::new(x, top, w, h);
                let low = RectF { y: r.y + h * (0.10 - push * 0.9), ..r };
                let rad = h * 0.2;
                out.soft(low, rad, h * 0.25, 0.35 * fade);
                out.round(low, rad, fade, side, None);
                out.round(r, rad, fade, face, None);
            }
            let ink = if count { [255; 3] } else { ink };
            cap(self, name, ink);
            let s = self.sprite(format!("k{px}{ink:?}{name}"), |_| None);
            out.sprite(s, (x + (w - s.w as f64) / 2.0).round() as i64, (top + h * 0.03 + (h - s.h as f64) / 2.0).round() as i64, fade as f32);
            x += w + gap;
        }
    }

    fn captions(&mut self, p: &Project, t: f64, out: &mut Canvas) {
        let c = &p.captions;
        let single = c.karaoke == Karaoke::Single;
        let most = if single { 1 } else { c.most };
        // Worked out again only when the cut or the words change.
        let words: Vec<usize> = p.media.iter().map(|m| m.words.as_ref().map_or(0, |w| Arc::as_ptr(w) as usize)).collect();
        let voices: Vec<(Id, u64, u64)> = p.overlays.iter().filter_map(|o| if let Kind::Audio { media, src_in, .. } = o.kind { Some((media, (o.start - src_in).to_bits(), o.end().to_bits())) } else { None }).collect();
        if self.lines.as_ref().is_none_or(|l| l.0.0 != p.clips || l.0.1 != voices || l.1 != words || l.2 != most) {
            self.lines = Some(((p.clips.clone(), voices), words, most, crate::captions::lines(p, most)));
        }
        let lines = &self.lines.as_ref().unwrap().3;
        let i = lines.partition_point(|l| l.a <= t);
        let Some(l) = i.checked_sub(1).map(|i| &lines[i]).filter(|l| t < l.b) else { return };
        // The word being said, or the last one that was.
        let now = l.words.partition_point(|w| w.0 <= t).max(1) - 1;
        let mut spans: Vec<(String, [u8; 3])> = vec![];
        for (k, w) in l.words.iter().enumerate() {
            let col = match c.karaoke {
                Karaoke::Light if k == now => c.accent,
                Karaoke::Grow if k > now => UNSEEN,
                Karaoke::Single => c.accent,
                _ => c.color,
            };
            let gap = spans.last().map_or("", |s| crate::captions::gap(&s.0, &w.2));
            spans.push((format!("{gap}{}", w.2), col));
        }
        let (fw, fh) = (out.w() as f64, out.h() as f64);
        let px = (c.size * fw.min(fh)) as f32;
        let (y, look, backing, start) = (c.y, c.look.clone(), c.backing, l.a);
        let s = self.sprite(format!("c{px}{backing}{look:?}{spans:?}{}", out.w()), |f| {
            let v: Vec<(&str, [u8; 3])> = spans.iter().map(|s| (s.0.as_str(), s.1)).collect();
            Some(f.write(&v, &Style { look: &look, px, max_w: fw as f32 * 0.86, backing }))
        });
        let g = ((t - start) / 0.12).clamp(0.0, 1.0);
        let (cx, cy) = (fw / 2.0, (y * fh).min(fh - s.h as f64 / 2.0));
        if single && g < 1.0 && s.w > 0 {
            let z = 0.8 + 0.2 * g;
            out.sprite_at(s, cx as i64 - (s.w as f64 * z) as i64 / 2, cy as i64 - (s.h as f64 * z) as i64 / 2, z, 1.0);
        } else {
            out.sprite(s, cx as i64 - s.w as i64 / 2, cy as i64 - s.h as i64 / 2, 1.0);
        }
    }

    fn sprite(&mut self, key: String, make: impl FnOnce(&mut Fonts) -> Option<Sprite>) -> &Sprite {
        if !self.sprites.contains_key(&key) {
            let s = make(self.fonts.get_or_insert_with(Fonts::new)).unwrap_or(Sprite { w: 0, h: 0, yuva: vec![], tex: Default::default() });
            self.sprites.insert(key.clone(), (s, 0));
        }
        let e = self.sprites.get_mut(&key).unwrap();
        e.1 = self.tick;
        &e.0
    }
}

impl Backdrop {
    /// The background, with the shadow of the picture at `cast` (place, corner radius, size) on it.
    fn draw(&mut self, gpu: &Option<Arc<Gpu>>, l: &Look, t: f64, w: usize, h: usize, cast: (RectF, f64, f64)) -> Canvas {
        let (r, rad, size) = cast;
        let shadow = size >= 1.0 && r.w > 0.0;
        if l.kind == Back::Moving {
            let mut c = Canvas::new(gpu, w, h);
            match &mut c {
                Canvas::Cpu(f) => *f = effects::drifting(l.colors, t, w, h),
                Canvas::Gpu(_, g) => g.drifting(l.colors, t),
            }
            if shadow {
                c.shadow(r, rad, size, 0.6);
            }
            return c;
        }
        if l.kind == Back::Scene && l.drift && l.scene.moves() {
            // These are soft: a small picture for every frame is enough.
            let k = (216.0 / w.min(h) as f64).min(1.0);
            let (sw, sh) = ((w as f64 * k).round() as usize & !1, (h as f64 * k).round() as usize & !1);
            let mut s = Yuv::default();
            s.load_bgra(&crate::scenes::draw(l.scene, l.scene_colors, t, sw, sh), sw * 4, sw, sh, true);
            let (from, to) = (RectF::new(0.0, 0.0, sw as f64, sh as f64), RectF::new(0.0, 0.0, w as f64, h as f64));
            let mut c = Canvas::new(gpu, w, h);
            match &mut c {
                Canvas::Cpu(f) => blit(&s.view(), from, f, to, 0.0, false),
                Canvas::Gpu(g, d) => d.picture(&g.planes(&s.view()), from, to, 0.0, false, &Tune::default(), &Keep::All, false),
            }
            if shadow {
                c.shadow(r, rad, size, 0.6);
            }
            return c;
        }
        let key = format!("{:?}{}{:?}{:?}{}{:?}{}{:?}{:?}|{w}x{h}", l.kind, l.backdrop, l.colors, l.picture, l.blur, l.glow, l.angle, l.scene, l.scene_colors);
        if self.base.as_ref().is_none_or(|b| b.0 != key) {
            let pic = l.picture.as_ref().filter(|_| l.kind == Back::Picture).and_then(|f| picture(f, l.blur, w, h, &mut self.photo));
            let (a, b) = match l.kind {
                Back::Color => (l.colors[0], l.colors[1]),
                Back::Preset => (BACKDROPS[l.backdrop.min(BACKDROPS.len() - 1)].1, BACKDROPS[l.backdrop.min(BACKDROPS.len() - 1)].2),
                _ => ([24; 3], [24; 3]),
            };
            let turn = if l.kind == Back::Color { l.angle } else { 45.0 };
            let made = pic.unwrap_or_else(|| match l.kind {
                Back::Glow | Back::Picture => glow(l.glow, w, h),
                Back::Scene => {
                    let mut f = Yuv::default();
                    f.load_bgra(&crate::scenes::draw(l.scene, l.scene_colors, 0.0, w, h), w * 4, w, h, true);
                    f
                }
                _ => gradient(a, b, turn, w, h),
            });
            self.base = Some((key.clone(), made, None));
            self.shaded = None;
        }
        let base = self.base.as_mut().unwrap();
        if let Some(g) = gpu {
            let mut d = crate::gpu::Layer::new(w, h);
            let all = RectF::new(0.0, 0.0, base.1.w as f64, base.1.h as f64);
            d.picture(base.2.get_or_insert_with(|| g.planes(&base.1.view())), all, all, 0.0, false, &Tune::default(), &Keep::All, false);
            if shadow {
                d.shadow(r, rad, size, 0.6);
            }
            return Canvas::Gpu(g.clone(), d);
        }
        if !shadow {
            return Canvas::Cpu(base.1.clone());
        }
        // Shadows are kept only once the picture stands still: during a zoom each one is used once.
        let key = format!("{key}{:.1},{:.1},{:.1},{:.1},{rad:.1},{size:.1}", r.x, r.y, r.w, r.h);
        let again = self.shaded.as_ref().is_some_and(|s| s.0 == key);
        if let Some((_, Some(f))) = self.shaded.as_ref().filter(|_| again) {
            return Canvas::Cpu(f.clone());
        }
        let mut f = base.1.clone();
        paint::shadow(&mut f, r, rad, size, 0.6);
        self.shaded = Some((key, again.then(|| f.clone())));
        Canvas::Cpu(f)
    }
}

/// Four colours that flow into each other, a little bent so that it does not look like a table.
fn glow(c: [[u8; 3]; 4], w: usize, h: usize) -> Yuv {
    // Worked out on a coarse grid, and smooth in between.
    const N: usize = 48;
    let soft = |k: f32| k * k * (3.0 - 2.0 * k);
    let grid: Vec<[f32; 3]> = (0..(N + 1) * (N + 1)).map(|i| {
        let (x, y) = ((i % (N + 1)) as f32 / N as f32, (i / (N + 1)) as f32 / N as f32);
        let u = soft((x + 0.16 * (y * 5.1 + 0.6).sin() + 0.05 * (y * 11.0 + x * 4.0).sin()).clamp(0.0, 1.0));
        let v = soft((y + 0.16 * (x * 4.3 + 2.1).sin() + 0.05 * (x * 9.0 - y * 5.0).sin()).clamp(0.0, 1.0));
        std::array::from_fn(|k| {
            let q = |n: usize| (c[n][k] as f32).powf(1.6);
            ((q(0) * (1.0 - u) + q(1) * u) * (1.0 - v) + (q(2) * (1.0 - u) + q(3) * u) * v).powf(1.0 / 1.6)
        })
    }).collect();
    let mut px = vec![0u8; w * h * 4];
    for y in 0..h {
        let fy = y as f32 / h as f32 * N as f32;
        let (j, ty) = (fy as usize, fy.fract());
        for x in 0..w {
            let fx = x as f32 / w as f32 * N as f32;
            let (i, tx) = (fx as usize, fx.fract());
            let at = |i: usize, j: usize| &grid[j * (N + 1) + i];
            let (a, b, c, d) = (at(i, j), at(i + 1, j), at(i, j + 1), at(i + 1, j + 1));
            // A little ordered noise hides banding.
            let n = ((x * 7 + y * 13 + (x ^ y) * 5) % 16) as f32 / 16.0;
            for k in 0..3 {
                let v = (a[k] * (1.0 - tx) + b[k] * tx) * (1.0 - ty) + (c[k] * (1.0 - tx) + d[k] * tx) * ty;
                px[(y * w + x) * 4 + k] = (v + n).min(255.0) as u8;
            }
        }
    }
    let mut f = Yuv::default();
    f.load_bgra(&px, w * 4, w, h, true);
    f
}
/// From one colour to the other along a direction: 0 goes right, 90 goes down.
fn gradient(a: [u8; 3], b: [u8; 3], angle: f64, w: usize, h: usize) -> Yuv {
    let (dy, dx) = (angle.to_radians() as f32).sin_cos();
    let span = dx.abs() + dy.abs();
    let mut px = vec![0u8; w * h * 4];
    for y in 0..h {
        for x in 0..w {
            let t = (((x as f32 / w as f32 - 0.5) * dx + (y as f32 / h as f32 - 0.5) * dy) / span + 0.5).clamp(0.0, 1.0);
            for k in 0..3 {
                // A little ordered noise hides banding.
                let n = ((x * 7 + y * 13 + (x ^ y) * 5) % 16) as f32 / 16.0;
                px[(y * w + x) * 4 + k] = (a[k] as f32 + (b[k] as f32 - a[k] as f32) * t + if a == b { 0.0 } else { n }).min(255.0) as u8;
            }
        }
    }
    let mut f = Yuv::default();
    f.load_bgra(&px, w * 4, w, h, true);
    f
}

/// A picture file that covers the canvas. The decoded file is kept at a modest size for reuse.
fn picture(file: &Path, blur: f64, w: usize, h: usize, photo: &mut Option<(PathBuf, Option<image::RgbImage>)>) -> Option<Yuv> {
    if photo.as_ref().is_none_or(|p| p.0 != file) {
        let i = image::ImageReader::open(file).ok().and_then(|r| r.with_guessed_format().ok()).and_then(|r| r.decode().ok());
        *photo = Some((file.to_path_buf(), i.map(|i| if i.width().max(i.height()) > 3840 { i.thumbnail(3840, 3840) } else { i }.to_rgb8())));
    }
    let i = photo.as_ref()?.1.as_ref()?;
    let (iw, ih) = (i.width() as usize & !1, i.height() as usize & !1);
    if iw < 2 || ih < 2 {
        return None;
    }
    let px: Vec<u8> = i.pixels().flat_map(|p| [p[0], p[1], p[2], 255]).collect();
    let mut f = Yuv::default();
    f.load_bgra(&px, i.width() as usize * 4, iw, ih, true);
    let mut out = Yuv::new(w, h);
    let all = RectF::new(0.0, 0.0, out.w as f64, out.h as f64);
    if blur > 0.01 {
        let small = fog(&f.view(), blur, w as f64, h as f64);
        blit(&small.view(), RectF::new(0.0, 0.0, small.w as f64, small.h as f64), &mut out, all, 0.0, true);
    } else {
        blit(&f.view(), RectF::new(0.0, 0.0, iw as f64, ih as f64).fit(w as f64 / h as f64, false), &mut out, all, 0.0, true);
    }
    Some(out)
}

/// A tiny, soft copy of a picture. Enlarged to w x h it looks out of focus, and it is fast enough for every frame.
pub fn fog(v: &View, amount: f64, w: f64, h: f64) -> Yuv {
    // The number of details left across the long side.
    let n = 200.0 * (0.12f64).powf(amount.clamp(0.0, 1.0));
    let k = n / w.max(h);
    let mut small = Yuv::new((w * k) as usize + 2, (h * k) as usize + 2);
    let to = RectF::new(0.0, 0.0, small.w as f64, small.h as f64);
    blit(v, RectF::new(0.0, 0.0, v.w as f64, v.h as f64).fit(w / h, false), &mut small, to, 0.0, false);
    for (p, w) in [(&mut small.y, small.w), (&mut small.u, small.w / 2), (&mut small.v, small.w / 2)] {
        for _ in 0..2 {
            soften(p, w);
        }
    }
    small
}
fn soften(p: &mut [u8], w: usize) {
    let (h, s) = (p.len() / w, p.to_vec());
    let at = |x: usize, y: usize| s[y * w + x] as u32;
    for y in 0..h {
        let (u, d) = (y.saturating_sub(1), (y + 1).min(h - 1));
        for x in 0..w {
            let (l, r) = (x.saturating_sub(1), (x + 1).min(w - 1));
            p[y * w + x] = ((at(x, y) * 4 + (at(l, y) + at(r, y) + at(x, u) + at(x, d)) * 2 + at(l, u) + at(r, u) + at(l, d) + at(r, d) + 8) / 16) as u8;
        }
    }
}

fn mirrored(v: &View) -> Yuv {
    let mut f = v.to_owned();
    for (p, w) in [(&mut f.y, f.w), (&mut f.u, f.w / 2), (&mut f.v, f.w / 2)] {
        p.chunks_exact_mut(w).for_each(|r| r.reverse());
    }
    f
}

/// The pointer with its click and highlight effects. `at` maps the recording to the canvas.
/// Someone's own pointer picture is left to the caller: returns its place, height and strength.
#[allow(clippy::too_many_arguments)]
fn draw_pointer(p: &Project, track: &mouse::Track, t: f64, speed: f64, out: &mut Canvas, area: RectF, zoom: f64, own: bool, at: &dyn Fn([f64; 2]) -> (f64, f64)) -> Option<(f64, f64, f64, f64)> {
    let s = &p.pointer;
    let m = track.at(t, s.smooth);
    let inside = m.iter().all(|v| (0.0..=1.0).contains(v));
    let (x, y) = at(m);
    let unit = out.w().min(out.h()) as f64 * 0.034 * zoom.sqrt();
    let awake = if s.hide_idle { track.awake(t) } else { 1.0 };
    if inside {
        match s.highlight {
            Highlight::None => {}
            Highlight::Glow => out.glow(x, y, unit * s.size.max(0.6) * 0.95, 0.38 * awake, s.color),
            Highlight::Spotlight => out.spotlight(area, x, y, unit * 5.0, 0.55 * awake),
        }
    }
    if s.click != Click::None {
        let life = 0.5 * speed;
        for (c, pos) in track.clicks.iter().filter(|c| t >= c.0 && t < c.0 + life) {
            let (x, y) = at([pos[0] as f64, pos[1] as f64]);
            out.ring(x, y, unit * s.size.max(0.6) * 1.1, (t - c) / life, s.click == Click::Ripple, s.color);
        }
    }
    if s.show && inside {
        // The pointer dips a little with the button, like a finger on glass.
        let press = if track.down(t) { 0.86 } else { 1.0 };
        let shape = track.shape(t);
        let size = unit * s.size * press;
        if own && shape == crate::capture::Shape::Arrow {
            return Some((x, y, size * 1.2, awake));
        }
        if s.arrow == Arrow::Dot && shape != crate::capture::Shape::Hidden {
            out.dot(x, y, size * 0.36, awake, s.color);
        } else {
            out.pointer(shape, x, y, size, awake, s.arrow == Arrow::Light);
        }
    }
    None
}

/// Where each text was last drawn, as fractions of the picture, so the editor can frame it exactly.
pub static DRAWN: Mutex<Vec<(Id, [f64; 4])>> = Mutex::new(vec![]);
fn drawn(id: Id, r: [f64; 4]) {
    let mut d = DRAWN.lock().unwrap();
    match d.iter_mut().find(|d| d.0 == id) {
        Some(d) => d.1 = r,
        None => d.push((id, r)),
    }
}

/// Whole pixels keep a same-size recording untouched and sharp.
fn snap(r: RectF) -> RectF {
    let s = |v: f64| (v / 2.0).round() * 2.0;
    RectF::new(s(r.x), s(r.y), s(r.w), s(r.h))
}

pub fn darken(f: &mut Yuv, k: f64) {
    let a = (k * 256.0) as i32;
    let table = |c: i32| -> Vec<u8> { (0..256).map(|v| (c + (((v - c) * a) >> 8)).clamp(0, 255) as u8).collect() };
    let (y, c) = (table(16), table(128));
    f.y.iter_mut().for_each(|v| *v = y[*v as usize]);
    f.u.iter_mut().chain(f.v.iter_mut()).for_each(|v| *v = c[*v as usize]);
}

/// Strong enough that passwords and e-mail addresses cannot be read back.
pub fn blur_area(f: &mut Yuv, r: RectF) {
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

/// Between places in a recording (0..1) and places on the unzoomed canvas (0..1).
pub struct Map {
    f: (RectF, RectF),
    size: (f64, f64),
    ratio: f64,
}
impl Map {
    pub fn new(p: &Project, c: &Clip) -> Option<Map> {
        let m = p.media(c.media)?;
        let ratio = p.aspect.ratio();
        let (area, fill, _) = spots(p, c, m, ratio, 1.0, 1.0).0?;
        let size = (m.size.0 as f64, m.size.1 as f64);
        Some(Map { f: fitted(size.0, size.1, c.crop, area, fill), size, ratio })
    }
    pub fn to(&self, x: f64, y: f64) -> (f64, f64) {
        let (s, t) = self.f;
        ((t.x + (x * self.size.0 - s.x) / s.w * t.w) / self.ratio, t.y + (y * self.size.1 - s.y) / s.h * t.h)
    }
    pub fn back(&self, x: f64, y: f64) -> (f64, f64) {
        let (s, t) = self.f;
        ((s.x + (x * self.ratio - t.x) / t.w * s.w) / self.size.0, (s.y + (y - t.y) / t.h * s.h) / self.size.1)
    }
}
