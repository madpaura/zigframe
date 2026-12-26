//! Whole-picture effects: transitions, colour correction, green screen, leaning pictures, device frames.
use crate::canvas::Canvas;
use crate::media::{View, Yuv};
use crate::paint;
use crate::project::*;
use crate::scale::{RectF, blit};
use rayon::prelude::*;

type Planes<'a> = [(&'a mut Vec<u8>, usize); 3];
/// The three planes with how much smaller they are than the picture.
fn planes(f: &mut Yuv) -> Planes<'_> {
    [(&mut f.y, 1), (&mut f.u, 2), (&mut f.v, 2)]
}

/// `k` of b over a.
pub fn mix(a: &mut Yuv, b: &Yuv, k: f64) {
    let m = (k.clamp(0.0, 1.0) * 256.0) as u16;
    for (x, y) in [(&mut a.y, &b.y), (&mut a.u, &b.u), (&mut a.v, &b.v)] {
        x.par_chunks_mut(1 << 16).zip(y.par_chunks(1 << 16)).for_each(|(x, y)| {
            x.iter_mut().zip(y).for_each(|(x, y)| *x = ((*x as u16 * (256 - m) + *y as u16 * m + 128) >> 8) as u8);
        });
    }
}
/// The average of several pictures of one moment.
pub fn average(v: &[Yuv]) -> Yuv {
    let mut o = Yuv::new(v[0].w, v[0].h);
    let n = v.len() as u32;
    let one = |o: &mut Vec<u8>, get: &(dyn Fn(&Yuv) -> &Vec<u8> + Sync)| {
        o.par_chunks_mut(1 << 14).enumerate().for_each(|(i, o)| {
            let from = i << 14;
            let mut sum = vec![n / 2; o.len()];
            for f in v {
                sum.iter_mut().zip(&get(f)[from..]).for_each(|(s, p)| *s += *p as u32);
            }
            o.iter_mut().zip(&sum).for_each(|(o, s)| *o = (s / n) as u8);
        });
    };
    one(&mut o.y, &|f| &f.y);
    one(&mut o.u, &|f| &f.u);
    one(&mut o.v, &|f| &f.v);
    o
}

/// The picture between clip `a` and clip `b`, `k` of the way.
pub fn join(how: Join, a: Yuv, b: Yuv, k: f64) -> Yuv {
    let (w, h) = (a.w as f64, a.h as f64);
    let e = k * k * (3.0 - 2.0 * k);
    let all = RectF::new(0.0, 0.0, w, h);
    let mut a = a;
    match how {
        Join::Cut | Join::Glide => if k < 0.5 { a } else { b },
        Join::Dissolve => {
            mix(&mut a, &b, e);
            a
        }
        Join::Slide => {
            let by = ((w * e / 2.0) as usize) * 2;
            let (aw, bv) = (a.w, [&b.y, &b.u, &b.v]);
            for ((p, k), q) in planes(&mut a).into_iter().zip(bv) {
                let (w, by) = (aw / k, by / k);
                p.par_chunks_mut(w).zip(q.par_chunks(w)).for_each(|(p, q)| {
                    p.copy_within(by.., 0);
                    p[w - by..].copy_from_slice(&q[..by]);
                });
            }
            a
        }
        Join::Wipe => {
            let soft = w * 0.08;
            let edge = e * (w + soft) - soft / 2.0;
            let (aw, bv) = (a.w, [&b.y, &b.u, &b.v]);
            for ((p, k), q) in planes(&mut a).into_iter().zip(bv) {
                let w = aw / k;
                let m: Vec<u16> = (0..w).map(|x| (((edge - (x * k) as f64) / soft + 0.5).clamp(0.0, 1.0) * 256.0) as u16).collect();
                p.par_chunks_mut(w).zip(q.par_chunks(w)).for_each(|(p, q)| {
                    p.iter_mut().zip(q).zip(&m).for_each(|((p, q), m)| *p = ((*p as u16 * (256 - m) + *q as u16 * m + 128) >> 8) as u8);
                });
            }
            a
        }
        Join::Zoom => {
            // Straight through the first picture into the second.
            let near = |f: &Yuv, z: f64| {
                let mut o = Yuv::new(f.w, f.h);
                blit(&f.view(), RectF::new(w * (1.0 - 1.0 / z) / 2.0, h * (1.0 - 1.0 / z) / 2.0, w / z, h / z), &mut o, all, 0.0, false);
                o
            };
            let mut x = near(&a, 1.0 + 1.2 * k * k);
            let y = near(&b, 1.0 + 0.6 * (1.0 - k).powi(2));
            mix(&mut x, &y, ((k - 0.25) * 2.0).clamp(0.0, 1.0));
            x
        }
        Join::Flash => {
            let mut f = if k < 0.5 { a } else { b };
            let m = ((1.0 - (2.0 * k - 1.0).abs()).powf(0.7) * 256.0) as u16;
            for ((p, _), c) in planes(&mut f).into_iter().zip([235u16, 128, 128]) {
                p.par_chunks_mut(1 << 16).for_each(|p| p.iter_mut().for_each(|v| *v = ((*v as u16 * (256 - m) + c * m) >> 8) as u8));
            }
            f
        }
    }
}

/// Colour correction. None when there is nothing to correct.
pub fn tuned(v: &View, t: &Tune) -> Option<Yuv> {
    if *t == Tune::default() {
        return None;
    }
    let mut f = v.to_owned();
    let light: Vec<u8> = (0..256)
        .map(|i| {
            let x = ((i as f64 - 16.0) / 219.0).clamp(0.0, 1.0);
            // Brightness bends the middle and leaves black and white alone.
            let x = x.powf(2f64.powf(-t.light));
            let s = x * x * (3.0 - 2.0 * x);
            let x = if t.contrast >= 0.0 { x + (s - x) * t.contrast * 1.4 } else { 0.5 + (x - 0.5) * (1.0 + 0.7 * t.contrast) };
            (16.0 + 219.0 * x.clamp(0.0, 1.0)).round() as u8
        })
        .collect();
    let strong = if t.colour >= 0.0 { 1.0 + t.colour } else { 1.0 + t.colour };
    let tint = |by: f64| -> Vec<u8> { (0..256).map(|i| (128.0 + (i as f64 - 128.0) * strong + by).round().clamp(16.0, 240.0) as u8).collect() };
    let (u, w) = (tint(-14.0 * t.warmth), tint(12.0 * t.warmth));
    for ((p, _), l) in planes(&mut f).into_iter().zip([&light, &u, &w]) {
        p.par_chunks_mut(1 << 16).for_each(|p| p.iter_mut().for_each(|v| *v = l[*v as usize]));
    }
    Some(f)
}

/// How much of the person is at each place, 0 to 255, at its own size.
pub struct Mask {
    pub w: usize,
    pub h: usize,
    pub a: Vec<u8>,
}
impl Mask {
    /// Read between the points, `x` and `y` from 0 to 1.
    #[inline]
    fn at(&self, x: f32, y: f32) -> f32 {
        let fx = (x * self.w as f32 - 0.5).clamp(0.0, (self.w - 1) as f32);
        let fy = (y * self.h as f32 - 0.5).clamp(0.0, (self.h - 1) as f32);
        let (i, j) = (fx as usize, fy as usize);
        let (tx, ty) = (fx - i as f32, fy - j as f32);
        let (i1, j1) = ((i + 1).min(self.w - 1), (j + 1).min(self.h - 1));
        let g = |i: usize, j: usize| self.a[j * self.w + i] as f32;
        let a = g(i, j) * (1.0 - tx) + g(i1, j) * tx;
        let b = g(i, j1) * (1.0 - tx) + g(i1, j1) * tx;
        (a * (1.0 - ty) + b * ty) / 255.0
    }
}

/// Everything that is not the colour of the wall. Also takes the wall's glow off the person.
pub fn green(f: &mut Yuv, wall: [u8; 3], reach: f64) -> Mask {
    let c = paint::yuv(wall);
    let (cu, cv) = (c[1] - 128.0, c[2] - 128.0);
    let strong = (cu * cu + cv * cv).sqrt().max(8.0);
    let (du, dv) = (cu / strong, cv / strong);
    let (w, h) = (f.w / 2, f.h / 2);
    // Everything around the wall's hue counts, whatever its brightness.
    let (from, to) = (strong * (1.0 - reach as f32) * 0.55, strong * (1.0 - reach as f32 * 0.6));
    // Camera noise is judged over a small square, or it would shine through as specks.
    let calm = |p: &[u8]| {
        let mut o = vec![0u8; w * h];
        o.par_chunks_mut(w).enumerate().for_each(|(y, o)| {
            let rows = [y.saturating_sub(1), y, (y + 1).min(h - 1)].map(|y| &p[y * w..][..w]);
            for x in 0..w {
                let (l, r) = (x.saturating_sub(1), (x + 1).min(w - 1));
                o[x] = (rows.iter().map(|q| q[l] as u32 + q[x] as u32 + q[r] as u32).sum::<u32>() / 9) as u8;
            }
        });
        o
    };
    let (cu, cv) = (calm(&f.u), calm(&f.v));
    let mut a = vec![0u8; w * h];
    a.par_chunks_mut(w).zip(cu.par_chunks(w).zip(cv.par_chunks(w))).zip(f.u.par_chunks_mut(w)).zip(f.v.par_chunks_mut(w)).for_each(|(((a, (cu, cv)), u), v)| {
        for i in 0..w {
            let (x, y) = (cu[i] as f32 - 128.0, cv[i] as f32 - 128.0);
            let along = x * du + y * dv;
            let across = (x * dv - y * du).abs();
            let wall = along - across * 1.2;
            let keep = 1.0 - (wall - from) / (to - from).max(1.0);
            a[i] = (((keep - 0.12) / 0.76).clamp(0.0, 1.0) * 255.0) as u8;
            let spill = along.max(0.0) * 0.8;
            if spill > 0.0 {
                u[i] = (u[i] as f32 - spill * du) as u8;
                v[i] = (v[i] as f32 - spill * dv) as u8;
            }
        }
    });
    Mask { w, h, a }
}

/// Puts `under` back wherever the mask is empty. `area` is where the picture went, `src` the part of it that was used.
pub fn cut_out(d: &mut Yuv, under: &Yuv, m: &Mask, area: RectF, src: RectF, flip: bool) {
    let even = |v: f64, m: usize| (v.clamp(0.0, m as f64) as usize) & !1;
    let (x0, x1, y0, y1) = (even(area.x, d.w), even(area.x + area.w + 1.0, d.w), even(area.y, d.h), even(area.y + area.h + 1.0, d.h));
    let dw = d.w;
    for ((p, k), q) in planes(d).into_iter().zip([&under.y, &under.u, &under.v]) {
        let (w, x0, x1) = (dw / k, x0 / k, x1 / k);
        p.par_chunks_mut(w).zip(q.par_chunks(w)).enumerate().take(y1 / k).skip(y0 / k).for_each(|(y, (p, q))| {
            let v = ((((y as f64 + 0.5) * k as f64 - area.y) / area.h) * src.h + src.y) as f32;
            for x in x0..x1 {
                let u = ((((x as f64 + 0.5) * k as f64 - area.x) / area.w) * src.w + src.x) as f32;
                let a = m.at(if flip { 1.0 - u } else { u }, v);
                if a < 0.999 {
                    p[x] = (q[x] as f32 + (p[x] as f32 - q[x] as f32) * a + 0.5) as u8;
                }
            }
        });
    }
}

/// Blurs what is behind the person, in place.
pub fn soften_room(f: &mut Yuv, m: &Mask, blurred: &Yuv) {
    let all = RectF::new(0.0, 0.0, f.w as f64, f.h as f64);
    cut_out(f, blurred, m, all, RectF::new(0.0, 0.0, 1.0, 1.0), false);
}

/// The way back from a place on the finished picture to one on the flat picture, as three rows:
/// the first two divided by the third give the place. The picture leans in space, and `view` looks at it.
pub fn lean_back((w, h): (f64, f64), out_w: f64, r: RectF, (ax, ay): (f64, f64), view: (f64, f64, f64)) -> [[f64; 3]; 3] {
    let (cx, cy) = (r.x + r.w / 2.0, r.y + r.h / 2.0);
    let far = w.max(h) * 1.6;
    let ((sa, ca), (sb, cb)) = (ax.to_radians().sin_cos(), ay.to_radians().sin_cos());
    // Two directions in space that span the leaning picture, and the one it faces.
    let ex = [ca, 0.0, -sa];
    let ey = [sa * sb, cb, ca * sb];
    let n = [ex[1] * ey[2] - ex[2] * ey[1], ex[2] * ey[0] - ex[0] * ey[2], ex[0] * ey[1] - ex[1] * ey[0]];
    // A line of sight through (x, y, far) from the eye, for x and y in finished pixels.
    let step = w / out_w / view.0;
    let sight = |d: [f64; 3]| [d[0] * step, d[1] * step, d[0] * (view.1 * w - cx) + d[1] * (view.2 * h - cy) + d[2] * far];
    let (low, a, b) = (sight(n), sight(ex), sight(ey));
    // The picture's plane goes through (0, 0, far).
    let place = |a: [f64; 3], e: f64, c: f64| [0, 1, 2].map(|i| n[2] * far * a[i] + (c - far * e) * low[i]);
    [place(a, ex[2], cx), place(b, ey[2], cy), low]
}
/// Leans the part of the picture inside `r` in space: sideways and backwards, in degrees, then looks at it through `view`.
/// `flat` has the picture on its background, `back` has the background alone and may be smaller.
pub fn lean(flat: &Yuv, back: &Yuv, r: RectF, margin: f64, tilt: (f64, f64), view: (f64, f64, f64)) -> Yuv {
    let m = lean_back((flat.w as f64, flat.h as f64), back.w as f64, r, tilt, view);
    let out = |x: f64, y: f64| {
        let [a, b, c] = m.map(|r| r[0] * x + r[1] * y + r[2]);
        (a / c, b / c)
    };
    let mut o = back.clone();
    let soft = margin.max(1.5);
    let ow = o.w;
    for ((p, k), s) in planes(&mut o).into_iter().zip([&flat.y, &flat.u, &flat.v]) {
        let pw = flat.w / k;
        let ph = s.len() / pw;
        let kf = k as f64;
        p.par_chunks_mut(ow / k).enumerate().for_each(|(y, p)| {
            for (x, v) in p.iter_mut().enumerate() {
                let (sx, sy) = out((x as f64 + 0.5) * kf, (y as f64 + 0.5) * kf);
                let gap = (r.x - sx).max(sx - r.x - r.w).max(r.y - sy).max(sy - r.y - r.h);
                let a = (1.0 - gap / soft).clamp(0.0, 1.0);
                if a <= 0.0 {
                    continue;
                }
                let (fx, fy) = ((sx / kf - 0.5).clamp(0.0, (pw - 1) as f64), (sy / kf - 0.5).clamp(0.0, (ph - 1) as f64));
                let (i, j) = (fx as usize, fy as usize);
                let (tx, ty) = ((fx - i as f64) as f32, (fy - j as f64) as f32);
                let (i1, j1) = ((i + 1).min(pw - 1), (j + 1).min(ph - 1));
                let g = |i: usize, j: usize| s[j * pw + i] as f32;
                let c = (g(i, j) * (1.0 - tx) + g(i1, j) * tx) * (1.0 - ty) + (g(i, j1) * (1.0 - tx) + g(i1, j1) * tx) * ty;
                *v = (*v as f32 + (c - *v as f32) * a as f32 + 0.5) as u8;
            }
        });
    }
    o
}

/// Room a frame needs around the screen: left, top, right, bottom, as fractions of the canvas' short side.
pub fn frame_room(f: Frame) -> [f64; 4] {
    match f {
        Frame::None => [0.0; 4],
        Frame::Window => [0.002, 0.045, 0.002, 0.002],
        Frame::Browser => [0.002, 0.085, 0.002, 0.002],
        Frame::Laptop => [0.10, 0.025, 0.10, 0.075],
        Frame::Phone => [0.022, 0.022, 0.022, 0.022],
    }
}
/// Corner radius the frame wants for the screen, as a fraction of the short side.
pub fn frame_corner(f: Frame, r: f64) -> f64 {
    match f {
        Frame::None => r,
        Frame::Window | Frame::Browser => 0.0,
        Frame::Laptop => 0.006,
        Frame::Phone => 0.05,
    }
}
/// Outside of the whole device around a screen at `r`. `u` is the short side, zoomed.
pub fn frame_rect(f: Frame, r: RectF, u: f64) -> RectF {
    let m = frame_room(f).map(|v| v * u);
    if f == Frame::Laptop {
        // The keyboard is wider than the lid, but casts its own small shadow.
        let b = 0.025 * u;
        return RectF::new(r.x - b, r.y - b, r.w + 2.0 * b, r.h + 2.0 * b);
    }
    RectF::new(r.x - m[0], r.y - m[1], r.w + m[0] + m[2], r.h + m[1] + m[3])
}
/// Draws the frame; the screen itself comes on top. Returns where an address goes, if the frame has one.
pub fn frame(d: &mut Canvas, f: Frame, light: bool, r: RectF, u: f64, corner: f64) -> Option<RectF> {
    let o = frame_rect(f, r, u);
    let (bar, line, field) = if light { ([232, 234, 238], [205, 208, 214], [255, 255, 255]) } else { ([44, 47, 54], [70, 74, 84], [28, 30, 36]) };
    let fill = |d: &mut Canvas, r: RectF, rad: f64, c: [u8; 3]| d.round(r, rad, 1.0, c, None);
    // The large parts leave out the screen, which comes on top of them.
    let hole = { let k = (corner * 0.3).ceil() + 2.0; RectF::new(r.x + k, r.y + k, r.w - 2.0 * k, r.h - 2.0 * k) };
    let shell = |d: &mut Canvas, r: RectF, rad: f64, c: [u8; 3]| d.round(r, rad, 1.0, c, Some(hole));
    match f {
        Frame::None => None,
        Frame::Window | Frame::Browser => {
            shell(d, o, corner.max(0.008 * u), line);
            shell(d, RectF::new(o.x + 0.0015 * u, o.y + 0.0015 * u, o.w - 0.003 * u, o.h - 0.003 * u), corner.max(0.008 * u), bar);
            let (cy, s) = (o.y + 0.0225 * u, 0.0065 * u);
            for (i, c) in [[255, 95, 87], [254, 188, 46], [40, 200, 64]].into_iter().enumerate() {
                let cx = o.x + (0.026 + 0.022 * i as f64) * u;
                fill(d, RectF::new(cx - s, cy - s, 2.0 * s, 2.0 * s), s, c);
            }
            if f != Frame::Browser {
                return None;
            }
            let a = RectF::new(o.x + 0.02 * u, o.y + 0.045 * u, o.w - 0.04 * u, 0.030 * u);
            fill(d, a, a.h / 2.0, field);
            Some(a)
        }
        Frame::Laptop => {
            let low = o.y + o.h;
            let base = RectF::new(o.x - 0.075 * u, low - 0.002 * u, o.w + 0.15 * u, 0.034 * u);
            shell(d, o, 0.022 * u, if light { [60, 62, 66] } else { [18, 19, 22] });
            fill(d, base, 0.017 * u, if light { [176, 180, 186] } else { [92, 96, 104] });
            fill(d, RectF { h: base.h * 0.45, ..base }, 0.004 * u, if light { [214, 217, 222] } else { [128, 132, 140] });
            let n = 0.12 * u;
            fill(d, RectF::new(base.x + base.w / 2.0 - n / 2.0, base.y, n, 0.008 * u), 0.004 * u, if light { [186, 190, 196] } else { [100, 104, 112] });
            None
        }
        Frame::Phone => {
            shell(d, RectF::new(o.x - 0.003 * u, o.y - 0.003 * u, o.w + 0.006 * u, o.h + 0.006 * u), 0.073 * u, if light { [200, 204, 210] } else { [96, 100, 108] });
            shell(d, o, 0.07 * u, [12, 12, 14]);
            None
        }
    }
}

/// Soft patches of colour that drift around.
pub fn drifting(c: [[u8; 3]; 2], t: f64, w: usize, h: usize) -> Yuv {
    let k = 24.0 / w.min(h) as f64;
    let mut s = Yuv::new((w as f64 * k) as usize + 2, (h as f64 * k) as usize + 2);
    let (a, b) = (paint::yuv(c[0]), paint::yuv(c[1]));
    let (sw, sh) = (s.w as f64, s.h as f64);
    // A light and a dark relative keep it from looking flat.
    let glow = [a[0] + (230.0 - a[0]) * 0.35, (a[1] + b[1]) / 2.0, (a[2] + b[2]) / 2.0];
    let at = |x: f64, y: f64| {
        let turn = |s: f64, p: f64| (t * s + p).sin() * 0.5;
        let near = |cx: f64, cy: f64, r: f64| (-((x - cx).powi(2) + (y - cy).powi(2)) / (r * r)).exp() as f32;
        let k1 = near(0.5 + turn(0.31, 0.0) * 1.1, 0.5 + turn(0.23, 1.0) * 1.1, 0.5);
        let k2 = near(0.5 + turn(0.19, 2.5) * 1.3, 0.5 + turn(0.29, 4.0) * 1.2, 0.35) * 0.55;
        let mut o = [0f32; 3];
        for i in 0..3 {
            o[i] = a[i] + (b[i] - a[i]) * k1;
            o[i] += (glow[i] - o[i]) * k2;
        }
        o
    };
    for y in 0..s.h {
        for x in 0..s.w {
            s.y[y * s.w + x] = at((x as f64 + 0.5) / sw, (y as f64 + 0.5) / sh)[0] as u8;
        }
    }
    let cw = s.w / 2;
    for y in 0..s.h / 2 {
        for x in 0..cw {
            let c = at((x as f64 + 0.5) / cw as f64, (y as f64 + 0.5) / (sh / 2.0));
            (s.u[y * cw + x], s.v[y * cw + x]) = (c[1] as u8, c[2] as u8);
        }
    }
    let mut o = Yuv::new(w, h);
    blit(&s.view(), RectF::new(1.0, 1.0, sw - 2.0, sh - 2.0), &mut o, RectF::new(0.0, 0.0, w as f64, h as f64), 0.0, false);
    o
}
