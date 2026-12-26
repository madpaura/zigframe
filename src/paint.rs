//! Shapes drawn straight onto a frame, smooth at any position: pointer, click rings, shadows, outlines.
use crate::capture::Shape;
use crate::media::Yuv;
use crate::project::Form;
use crate::scale::RectF;
use rayon::prelude::*;

pub fn yuv(c: [u8; 3]) -> [f32; 3] {
    let [r, g, b] = c.map(|v| v as f32);
    [16.0 + 0.18259 * r + 0.61423 * g + 0.06201 * b, 128.0 - 0.10064 * r - 0.33857 * g + 0.43922 * b, 128.0 + 0.43922 * r - 0.39894 * g - 0.04027 * b]
}

/// Blends a colour over `bb`, where `cover(x, y)` gives its strength from 0 to 1 at a point.
pub fn paint(d: &mut Yuv, bb: RectF, color: [u8; 3], cover: impl Fn(f32, f32) -> f32 + Sync) {
    let c = yuv(color);
    let even = |v: f64, m: usize| (v.clamp(0.0, m as f64) as usize) & !1;
    let (x0, x1, y0, y1) = (even(bb.x, d.w), even(bb.x + bb.w + 2.0, d.w), even(bb.y, d.h), even(bb.y + bb.h + 2.0, d.h));
    if x1 <= x0 || y1 <= y0 {
        return;
    }
    let w = d.w;
    let row = |line: &mut [u8], c: f32, x0: usize, y: f32, k: f32| {
        for (i, v) in line.iter_mut().enumerate() {
            let a = cover(((x0 + i) as f32 + 0.5) * k, y);
            if a > 0.0 {
                *v = (*v as f32 + (c - *v as f32) * a.min(1.0) + 0.5) as u8;
            }
        }
    };
    let big = (x1 - x0) * (y1 - y0) > 40_000;
    for (p, c, k) in [(&mut d.y, c[0], 1), (&mut d.u, c[1], 2), (&mut d.v, c[2], 2)] {
        let (w, x0, x1, y0, y1) = (w / k, x0 / k, x1 / k, y0 / k, y1 / k);
        let one = |(i, l): (usize, &mut [u8])| row(&mut l[x0..x1], c, x0, ((y0 + i) as f32 + 0.5) * k as f32, k as f32);
        let area = &mut p[y0 * w..y1 * w];
        if big { area.par_chunks_mut(w).enumerate().for_each(one) } else { area.chunks_mut(w).enumerate().for_each(one) }
    }
}

/// Like `paint`, for thin things: `dist` is the distance to the shape, and nothing is drawn further than `reach` from it.
fn paint_near(d: &mut Yuv, bb: RectF, color: [u8; 3], reach: f32, dist: impl Fn(f32, f32) -> f32 + Sync, cover: impl Fn(f32, f32, f32) -> f32 + Sync) {
    let c = yuv(color);
    let even = |v: f64, m: usize| (v.clamp(0.0, m as f64) as usize) & !1;
    let (x0, x1, y0, y1) = (even(bb.x, d.w), even(bb.x + bb.w + 2.0, d.w), even(bb.y, d.h), even(bb.y + bb.h + 2.0, d.h));
    if x1 <= x0 || y1 <= y0 {
        return;
    }
    let w = d.w;
    for (p, c, k) in [(&mut d.y, c[0], 1), (&mut d.u, c[1], 2), (&mut d.v, c[2], 2)] {
        let (w, x0, x1, y0, y1, f) = (w / k, x0 / k, x1 / k, y0 / k, y1 / k, k as f32);
        p[y0 * w..y1 * w].par_chunks_mut(w).with_min_len(32).enumerate().for_each(|(i, l)| {
            let y = ((y0 + i) as f32 + 0.5) * f;
            for (n, part) in l[x0..x1].chunks_mut(16).enumerate() {
                let from = x0 + n * 16;
                // Too far away for any of these sixteen to be touched.
                if dist((from + 8) as f32 * f, y) > reach + 9.0 * f {
                    continue;
                }
                for (j, v) in part.iter_mut().enumerate() {
                    let x = ((from + j) as f32 + 0.5) * f;
                    let e = dist(x, y);
                    if e < reach {
                        let a = cover(e, x, y).clamp(0.0, 1.0);
                        *v = (*v as f32 + (c - *v as f32) * a + 0.5) as u8;
                    }
                }
            }
        });
    }
}

/// Distance to the edge of a rounded rectangle, negative inside.
#[inline]
pub fn rounded(x: f32, y: f32, r: RectF, rad: f32) -> f32 {
    let (hw, hh) = (r.w as f32 / 2.0, r.h as f32 / 2.0);
    let rad = rad.min(hw).min(hh);
    let qx = (x - r.x as f32 - hw).abs() - hw + rad;
    let qy = (y - r.y as f32 - hh).abs() - hh + rad;
    (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt() + qx.max(qy).min(0.0) - rad
}
fn grow(r: RectF, by: f64) -> RectF {
    RectF::new(r.x - by, r.y - by, r.w + 2.0 * by, r.h + 2.0 * by)
}

/// Soft shadow around a picture that will be drawn over it. `size` is how far it spreads.
pub fn shadow(d: &mut Yuv, r: RectF, rad: f64, size: f64, strength: f64) {
    if size < 1.0 || strength <= 0.0 {
        return;
    }
    let cast = RectF { y: r.y + size * 0.25, ..r };
    let all = grow(cast, size);
    let cover = |x: f32, y: f32| {
        let k = (1.0 - (rounded(x, y, cast, (rad + size * 0.4) as f32) + size as f32 * 0.3) / (size as f32 * 1.3)).clamp(0.0, 1.0);
        k * k * strength as f32
    };
    // Skip the middle, which the picture covers anyway.
    let hole = (rad.min(r.w / 2.0).min(r.h / 2.0) * 0.3).ceil() + 2.0;
    around(d, all, grow(r, -hole), [0; 3], cover);
}
/// Paints `all` but leaves out `inner`, where something else goes on top.
pub fn around(d: &mut Yuv, all: RectF, inner: RectF, color: [u8; 3], cover: impl Fn(f32, f32) -> f32 + Sync) {
    let (b, right) = (all.y + all.h, all.x + all.w);
    let even = |v: f64| (v / 2.0).floor() * 2.0;
    let (top, low, left, far) = (even(inner.y), even(inner.y + inner.h), even(inner.x), even(inner.x + inner.w));
    if low <= top || far <= left {
        return paint(d, all, color, cover);
    }
    // Bands meet exactly, or a seam would be painted twice.
    let mut band = |x0: f64, y0: f64, x1: f64, y1: f64| {
        if x1 > x0 && y1 > y0 {
            paint(d, RectF::new(x0, y0, x1 - x0 - 2.0, y1 - y0 - 2.0), color, &cover);
        }
    };
    let (x0, y0, x1, y1) = (even(all.x), even(all.y), even(right) + 2.0, even(b) + 2.0);
    band(x0, y0, x1, top);
    band(x0, low, x1, y1);
    band(x0, top, left, low);
    band(far, top, x1, low);
}

/// A filled plate behind a picture, slightly larger than it: its visible rim is the outline.
pub fn plate(d: &mut Yuv, r: RectF, rad: f64, rim: f64, color: [u8; 3]) {
    let b = grow(r, rim);
    paint(d, grow(b, 1.0), color, |x, y| 0.5 - rounded(x, y, b, (rad + rim) as f32));
}

/// Click feedback, `k` runs from 0 to 1.
pub fn ring(d: &mut Yuv, x: f64, y: f64, size: f64, k: f64, filled: bool, color: [u8; 3]) {
    let out = 1.0 - (1.0 - k).powi(3);
    let r = (size * (0.25 + 0.75 * out)) as f32;
    let (fade, thick) = ((1.0 - k) as f32, (size * 0.10) as f32);
    paint(d, RectF::new(x - size - 2.0, y - size - 2.0, 2.0 * size + 4.0, 2.0 * size + 4.0), color, |px, py| {
        let e = ((px - x as f32).powi(2) + (py - y as f32).powi(2)).sqrt() - r;
        let rim = (0.5 + thick / 2.0 - (e + thick / 2.0).abs()).clamp(0.0, 1.0);
        let body = if filled { (0.5 - e).clamp(0.0, 1.0) * 0.45 } else { 0.0 };
        rim.max(body) * fade
    });
}
/// A steady coloured disc under the pointer.
pub fn glow(d: &mut Yuv, x: f64, y: f64, r: f64, strength: f64, color: [u8; 3]) {
    paint(d, RectF::new(x - r - 1.0, y - r - 1.0, 2.0 * r + 2.0, 2.0 * r + 2.0), color, |px, py| {
        (r as f32 + 0.5 - ((px - x as f32).powi(2) + (py - y as f32).powi(2)).sqrt()).clamp(0.0, 1.0) * strength as f32
    });
}
/// Darkens everything in `area` except the surroundings of a point.
pub fn spotlight(d: &mut Yuv, area: RectF, x: f64, y: f64, r: f64, strength: f64) {
    let even = |v: f64, m: usize| (v.clamp(0.0, m as f64) as usize) & !1;
    let (x0, x1, y0, y1) = (even(area.x, d.w), even(area.x + area.w + 1.0, d.w), even(area.y, d.h), even(area.y + area.h + 1.0, d.h));
    if x1 <= x0 || y1 <= y0 {
        return;
    }
    let (x, y, r, w) = (x as f32, y as f32, r as f32, d.w);
    let far = r * 1.25;
    for (p, c, k) in [(&mut d.y, 16.0, 1), (&mut d.u, 128.0, 2), (&mut d.v, 128.0, 2)] {
        let (w, x0, x1, kf) = (w / k, x0 / k, x1 / k, k as f32);
        // Away from the light the darkening is the same everywhere, which is most of the picture.
        let (keep, add) = (((1.0 - strength) * 256.0) as u32, (c * strength * 256.0) as u32 + 128);
        p[y0 / k * w..y1 / k * w].par_chunks_mut(w * 16).enumerate().for_each(|(i, rows)| {
            for (j, l) in rows.chunks_mut(w).enumerate() {
                let dy = ((y0 / k + i * 16 + j) as f32 + 0.5) * kf - y;
                let half = (far * far - dy * dy).max(0.0).sqrt();
                let a = (((x - half) / kf) as usize).clamp(x0, x1);
                let b = (((x + half) / kf).max(0.0) as usize + 1).clamp(a, x1);
                let flat = |v: &mut [u8]| v.iter_mut().for_each(|v| *v = ((*v as u32 * keep + add) >> 8) as u8);
                flat(&mut l[x0..a]);
                flat(&mut l[b..x1]);
                for (n, v) in l[a..b].iter_mut().enumerate() {
                    let dx = ((a + n) as f32 + 0.5) * kf - x;
                    let e = (((dx * dx + dy * dy).sqrt() / r - 1.0) / 0.25).clamp(0.0, 1.0) * strength as f32;
                    *v = (*v as f32 + (c as f32 - *v as f32) * e + 0.5) as u8;
                }
            }
        });
    }
}

/// Arrows, boxes and marks. `grown` runs from 0 to 1 while the shape is being drawn.
#[allow(clippy::too_many_arguments)]
pub fn shape(d: &mut Yuv, form: Form, a: (f64, f64), b: (f64, f64), line: f64, fill: bool, grown: f64, fade: f64, color: [u8; 3]) {
    if grown <= 0.0 || fade <= 0.0 {
        return;
    }
    let (g, f, w) = (grown as f32, fade as f32, line.max(1.0) as f32);
    let r = RectF::new(a.0.min(b.0), a.1.min(b.1), (b.0 - a.0).abs(), (b.1 - a.1).abs());
    let pad = line * 4.0 + 4.0;
    let bb = RectF::new(r.x - pad, r.y - pad, r.w + 2.0 * pad, r.h + 2.0 * pad);
    // A dark halo keeps thin lines readable on any picture.
    let halo = |e: f32| { let k = (1.0 - e / (w * 0.9 + 1.5)).clamp(0.0, 1.0); k * k * 0.32 };
    let wide = w * 0.9 + 1.5;
    let edge = |e: f32| (0.5 - e).clamp(0.0, 1.0);
    match form {
        Form::Arrow | Form::Line => {
            let (p, q) = ([a.0 as f32, a.1 as f32], [(a.0 + (b.0 - a.0) * grown) as f32, (a.1 + (b.1 - a.1) * grown) as f32]);
            let long = ((q[0] - p[0]).powi(2) + (q[1] - p[1]).powi(2)).sqrt().max(0.01);
            let u = [(q[0] - p[0]) / long, (q[1] - p[1]) / long];
            let head = (w * 4.2).min(long);
            let tri = [q, [q[0] - u[0] * head - u[1] * head * 0.52, q[1] - u[1] * head + u[0] * head * 0.52], [q[0] - u[0] * head + u[1] * head * 0.52, q[1] - u[1] * head - u[0] * head * 0.52]];
            let end = if form == Form::Arrow { [q[0] - u[0] * head * 0.8, q[1] - u[1] * head * 0.8] } else { q };
            let dist = |x: f32, y: f32| {
                let e = capsule(x, y, p, end, w / 2.0);
                if form == Form::Arrow { e.min(polygon(&tri, x, y) - w * 0.12) } else { e }
            };
            paint_near(d, bb, [0; 3], wide, dist, |e, _, _| halo(e) * f);
            paint_near(d, bb, color, 0.5, dist, |e, _, _| edge(e) * f);
        }
        Form::Box | Form::Ellipse => {
            let (cx, cy, rx, ry) = ((r.x + r.w / 2.0) as f32, (r.y + r.h / 2.0) as f32, (r.w / 2.0).max(1.0) as f32, (r.h / 2.0).max(1.0) as f32);
            let rad = w * 1.6;
            let dist = |x: f32, y: f32| {
                if form == Form::Box {
                    return rounded(x, y, r, rad);
                }
                let (px, py) = (x - cx, y - cy);
                let k0 = ((px / rx).powi(2) + (py / ry).powi(2)).sqrt();
                let k1 = ((px / (rx * rx)).powi(2) + (py / (ry * ry)).powi(2)).sqrt();
                if k1 < 1e-6 { -rx.min(ry) } else { k0 * (k0 - 1.0) / k1 }
            };
            // The outline is drawn around like a pen would.
            let shown = |x: f32, y: f32| {
                let turn = ((y - cy) / ry).atan2((x - cx) / rx) / std::f32::consts::TAU + 0.625;
                if g >= 1.0 || turn.fract() <= g { f } else { 0.0 }
            };
            let rim = |x: f32, y: f32| dist(x, y).abs() - w / 2.0;
            if fill {
                paint(d, bb, color, |x, y| edge(dist(x, y)) * 0.28 * f * g);
            }
            paint_near(d, bb, [0; 3], wide, rim, |e, x, y| halo(e) * shown(x, y));
            paint_near(d, bb, color, 0.5, rim, |e, x, y| edge(e) * shown(x, y));
        }
        Form::Marker => {
            // Ink that lets dark text show through: it multiplies instead of covering.
            let area = RectF { w: r.w * grown, ..r };
            let c = yuv(color);
            let even = |v: f64, m: usize| (v.clamp(0.0, m as f64) as usize) & !1;
            let (x0, x1, y0, y1) = (even(area.x, d.w), even(area.x + area.w + 1.0, d.w), even(area.y, d.h), even(area.y + area.h + 1.0, d.h));
            let rad = (r.h * 0.12) as f32;
            let w = d.w;
            // Dark pictures need a pen that glows, light ones a pen that lets the letters stay dark.
            let (mut sum, mut n) = (0, 1);
            for y in (y0..y1).step_by(7) {
                for v in d.y[y * w + x0..y * w + x1].iter().step_by(7) {
                    sum += *v as usize;
                    n += 1;
                }
            }
            let low = if sum / n < 90 { 0.32 } else { 0.0 };
            for y in (y0..y1).step_by(2) {
                for x in (x0..x1).step_by(2) {
                    let k = edge(rounded(x as f32 + 1.0, y as f32 + 1.0, area, rad)) * 0.85 * f;
                    if k <= 0.0 {
                        continue;
                    }
                    let mut light = 0.0;
                    for j in 0..2 {
                        for i in 0..2 {
                            let v = &mut d.y[(y + j) * w + x + i];
                            let l = (*v as f32 - 16.0).max(0.0) / 219.0;
                            light += l / 4.0;
                            let to = 16.0 + (c[0] - 16.0) * (low + (1.0 - low) * l);
                            *v = (*v as f32 + (to - *v as f32) * k + 0.5) as u8;
                        }
                    }
                    let at = y / 2 * (w / 2) + x / 2;
                    let k = k * (0.45 + 0.55 * light.max(low));
                    d.u[at] = (d.u[at] as f32 + (c[1] - d.u[at] as f32) * k + 0.5) as u8;
                    d.v[at] = (d.v[at] as f32 + (c[2] - d.v[at] as f32) * k + 0.5) as u8;
                }
            }
        }
        Form::Step => {
            let (cx, cy, rad) = ((r.x + r.w / 2.0) as f32, (r.y + r.h / 2.0) as f32, (r.w.min(r.h) / 2.0) as f32 * g);
            let dist = |x: f32, y: f32| ((x - cx).powi(2) + (y - cy).powi(2)).sqrt() - rad;
            paint(d, bb, [0; 3], |x, y| { let k = (1.0 - dist(x, y - rad * 0.12) / (rad * 0.5)).clamp(0.0, 1.0); k * k * 0.4 * f });
            paint(d, bb, [255; 3], |x, y| edge(dist(x, y)) * f);
            paint(d, bb, color, |x, y| edge(dist(x, y) + rad * 0.12) * f);
        }
    }
}

const ARROW: [[f32; 2]; 7] = [[0.0, 0.0], [0.0, 0.80], [0.185, 0.635], [0.31, 0.925], [0.435, 0.87], [0.31, 0.59], [0.555, 0.565]];

fn polygon(p: &[[f32; 2]], x: f32, y: f32) -> f32 {
    let (mut d, mut s) = (f32::MAX, 1.0);
    let mut j = p.len() - 1;
    for i in 0..p.len() {
        let e = [p[j][0] - p[i][0], p[j][1] - p[i][1]];
        let w = [x - p[i][0], y - p[i][1]];
        let k = ((w[0] * e[0] + w[1] * e[1]) / (e[0] * e[0] + e[1] * e[1])).clamp(0.0, 1.0);
        d = d.min((w[0] - e[0] * k).powi(2) + (w[1] - e[1] * k).powi(2));
        let c = [y >= p[i][1], y < p[j][1], e[0] * w[1] > e[1] * w[0]];
        if c == [true; 3] || c == [false; 3] {
            s = -s;
        }
        j = i;
    }
    s * d.sqrt()
}
fn capsule(x: f32, y: f32, a: [f32; 2], b: [f32; 2], r: f32) -> f32 {
    let e = [b[0] - a[0], b[1] - a[1]];
    let w = [x - a[0], y - a[1]];
    let k = ((w[0] * e[0] + w[1] * e[1]) / (e[0] * e[0] + e[1] * e[1])).clamp(0.0, 1.0);
    ((w[0] - e[0] * k).powi(2) + (w[1] - e[1] * k).powi(2)).sqrt() - r
}
/// Distance to a pointer one unit tall with its hot spot at 0, 0.
fn outline(shape: Shape, x: f32, y: f32) -> f32 {
    match shape {
        Shape::Text => {
            let bar = capsule(x, y, [0.0, -0.36], [0.0, 0.36], 0.018);
            let serif = |s: f32| capsule(x, y, [-0.09, s * 0.42], [0.0, s * 0.37], 0.018).min(capsule(x, y, [0.09, s * 0.42], [0.0, s * 0.37], 0.018));
            bar.min(serif(1.0)).min(serif(-1.0))
        }
        Shape::Hand => {
            let f = |x0: f32, y0: f32| capsule(x, y, [x0, y0], [x0, 0.55], 0.068);
            f(0.0, 0.07).min(f(0.145, 0.33)).min(f(0.285, 0.36)).min(f(0.42, 0.41))
                .min(capsule(x, y, [-0.17, 0.47], [0.02, 0.70], 0.066))
                .min(rounded(x, y, RectF::new(-0.07, 0.48, 0.558, 0.42), 0.16))
        }
        _ => polygon(&ARROW, x, y),
    }
}

/// A plain round pointer.
pub fn dot(d: &mut Yuv, x: f64, y: f64, r: f64, alpha: f64, color: [u8; 3]) {
    let a = alpha as f32;
    let bb = RectF::new(x - r * 1.6, y - r * 1.6, 3.2 * r, 3.3 * r);
    let far = |px: f32, py: f32| ((px - x as f32).powi(2) + (py - y as f32).powi(2)).sqrt();
    paint(d, bb, [0; 3], |px, py| { let k = (1.5 - far(px, py - 0.08 * r as f32) / r as f32).clamp(0.0, 1.0); k * k * 0.7 * a });
    paint(d, bb, [255; 3], |px, py| (r as f32 + 0.5 - far(px, py)).clamp(0.0, 1.0) * a);
    paint(d, bb, color, |px, py| (r as f32 * 0.8 + 0.5 - far(px, py)).clamp(0.0, 1.0) * a);
}
/// `size` is the pointer's height in pixels.
pub fn pointer(d: &mut Yuv, shape: Shape, x: f64, y: f64, size: f64, alpha: f64, light: bool) {
    if shape == Shape::Hidden || alpha <= 0.0 {
        return;
    }
    let s = size as f32;
    let (ox, oy) = (x as f32, y as f32);
    let rim = if shape == Shape::Text { 0.03 } else { 0.045 };
    let bb = RectF::new(x - 0.4 * size, y - 0.6 * size, 1.2 * size, 1.9 * size);
    let a = alpha as f32;
    let dist = |px: f32, py: f32| outline(shape, (px - ox) / s, (py - oy) / s);
    let soft = 0.11;
    paint(d, bb, [0; 3], |px, py| {
        let k = (1.0 - (dist(px, py - 0.045 * s) - rim) / soft).clamp(0.0, 1.0);
        k * k * 0.35 * a
    });
    // The hand is white with a dark edge, the others dark with a white edge.
    let (edge, body) = if light || shape == Shape::Hand { ([25; 3], [255; 3]) } else { ([255; 3], [12; 3]) };
    paint(d, bb, edge, |px, py| (0.5 - (dist(px, py) - rim) * s).clamp(0.0, 1.0) * a);
    paint(d, bb, body, |px, py| (0.5 - dist(px, py) * s).clamp(0.0, 1.0) * a);
}
