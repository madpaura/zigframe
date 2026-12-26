//! Fast high-quality scaling straight into a YUV canvas.
use crate::media::{View, Yuv, band_rows};
use rayon::prelude::*;

unsafe extern "C" {
    fn zr_vrow(rows: *const *const u8, c: *const i16, n: i32, w: i32, o: *mut i16);
    fn zr_hrow(s: *const i16, pos: *const i32, c: *const i16, n: i32, w: i32, o: *mut u8);
}

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct RectF {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}
impl RectF {
    pub fn new(x: f64, y: f64, w: f64, h: f64) -> Self {
        RectF { x, y, w, h }
    }
    /// Largest centred rect with this aspect inside self (or covering it when `fill`).
    pub fn fit(self, aspect: f64, fill: bool) -> RectF {
        let wide = self.w / self.h > aspect;
        let (w, h) = if wide != fill { (self.h * aspect, self.h) } else { (self.w, self.w / aspect) };
        RectF { x: self.x + (self.w - w) / 2.0, y: self.y + (self.h - h) / 2.0, w, h }
    }
}

struct Axis {
    /// First source sample per output sample, absolute (may be out of range; reads clamp).
    pos: Vec<i32>,
    coef: Vec<i16>,
    taps: usize,
}
impl Axis {
    /// Output samples d0..d1 where output coordinate x maps to source (x - dx) * step + sx.
    fn new(d0: usize, d1: usize, dx: f64, step: f64, sx: f64, sharp: bool, horiz: bool) -> Axis {
        let n = d1 - d0;
        let start = (d0 as f64 + 0.5 - dx) * step + sx - 0.5;
        if (step - 1.0).abs() < 1e-9 && (start - start.round()).abs() < 1e-3 {
            let s = start.round() as i32;
            return Axis { pos: (0..n as i32).map(|i| s + i).collect(), coef: vec![4096; n], taps: 1 };
        }
        let r = step.max(1.0);
        let reach = if sharp { 2.0 } else { 1.0 } * r;
        let mut taps = (reach * 2.0).ceil() as usize;
        if horiz {
            taps = if taps <= 4 { 4 } else { taps.next_multiple_of(8) };
        }
        let mut a = Axis { pos: Vec::with_capacity(n), coef: vec![0; n * taps], taps };
        let kernel = |x: f64| {
            let x = x.abs();
            if !sharp {
                (1.0 - x).max(0.0)
            } else if x < 1.0 {
                (1.5 * x - 2.5) * x * x + 1.0
            } else if x < 2.0 {
                ((-0.5 * x + 2.5) * x - 4.0) * x + 2.0
            } else {
                0.0
            }
        };
        let mut w = vec![0f64; taps];
        for i in 0..n {
            let c = start + i as f64 * step;
            let p = (c - taps as f64 / 2.0).floor() as i32 + 1;
            let mut sum = 0.0;
            for (k, w) in w.iter_mut().enumerate() {
                *w = kernel((p + k as i32) as f64 / r - c / r);
                sum += *w;
            }
            let out = &mut a.coef[i * taps..][..taps];
            let (mut tot, mut big) = (0i32, 0);
            for k in 0..taps {
                let v = (w[k] / sum * 4096.0).round() as i32;
                out[k] = v as i16;
                tot += v;
                if w[k] > w[big] {
                    big = k;
                }
            }
            out[big] += (4096 - tot) as i16;
            a.pos.push(p);
        }
        a
    }
}

/// Coverage of a rounded rect at a sample centre, 0..=256.
struct Corners {
    r: RectF,
    rad: f64,
}
impl Corners {
    fn at(&self, x: f64, y: f64) -> u32 {
        let cx = x.clamp(self.r.x + self.rad, self.r.x + self.r.w - self.rad);
        let cy = y.clamp(self.r.y + self.rad, self.r.y + self.r.h - self.rad);
        let d = ((x - cx).powi(2) + (y - cy).powi(2)).sqrt();
        ((self.rad + 0.5 - d).clamp(0.0, 1.0) * 256.0) as u32
    }
}

/// Draw the `crop` part of `src` so it fills `to` on the canvas (which may hang over the edges).
pub fn blit(src: &View, crop: RectF, dst: &mut Yuv, to: RectF, radius: f64, sharp: bool) {
    let even = |v: f64, max: usize| ((v / 2.0).round() * 2.0).clamp(0.0, max as f64) as usize;
    let (x0, x1) = (even(to.x, dst.w), even(to.x + to.w, dst.w));
    let (y0, y1) = (even(to.y, dst.h), even(to.y + to.h, dst.h));
    if x1 <= x0 || y1 <= y0 || crop.w < 1.0 || crop.h < 1.0 {
        return;
    }
    let (sx, sy) = (crop.w / to.w, crop.h / to.h);
    let radius = (radius.min(to.w / 2.0).min(to.h / 2.0) - 1e-6).max(0.0);
    let axes: Vec<(Axis, Axis)> = [1.0, 0.5]
        .iter()
        .map(|&k| {
            let d = |v: usize| (v as f64 * k) as usize;
            (
                Axis::new(d(x0), d(x1), to.x * k, sx, crop.x * k, sharp, true),
                Axis::new(d(y0), d(y1), to.y * k, sy, crop.y * k, sharp, false),
            )
        })
        .collect();
    let (dw, band) = (dst.w, band_rows(dst.h));
    dst.y.par_chunks_mut(dw * band).zip(dst.u.par_chunks_mut(dw / 2 * (band / 2))).zip(dst.v.par_chunks_mut(dw / 2 * (band / 2))).enumerate().for_each(|(i, ((y, u), v))| {
        for (p, plane) in [y, u, v].into_iter().enumerate() {
            let c = (p > 0) as usize;
            let k = 1 << c;
            let (w, top) = (dw / k, i * band / k);
            let (px0, px1, py0, py1) = (x0 / k, x1 / k, y0 / k, y1 / k);
            let (sw, sh) = if c == 1 { (src.w.div_ceil(2), src.h.div_ceil(2)) } else { (src.w, src.h) };
            let round = Corners { r: RectF::new(to.x / k as f64, to.y / k as f64, to.w / k as f64, to.h / k as f64), rad: radius / k as f64 };
            plane_band(src.data[p], src.stride[p], sw, sh, &axes[c].0, &axes[c].1, plane, w, top, (px0, px1, py0, py1), &round);
        }
    });
}

#[allow(clippy::too_many_arguments)]
fn plane_band(src: &[u8], stride: usize, sw: usize, sh: usize, hx: &Axis, vy: &Axis, dst: &mut [u8], w: usize, top: usize, (x0, x1, y0, y1): (usize, usize, usize, usize), round: &Corners) {
    let n = x1 - x0;
    // Source columns this output needs, before clamping to the picture.
    let lo = hx.pos[0].min(hx.pos[n - 1]);
    let hi = hx.pos[n - 1].max(hx.pos[0]) + hx.taps as i32;
    let span = (hi - lo) as usize;
    let (a, b) = (lo.clamp(0, sw as i32 - 1) as usize, hi.clamp(1, sw as i32) as usize);
    let left = (a as i32 - lo) as usize; // padding on the left
    let inside = b.saturating_sub(a).max(1);
    let mut tmp = vec![0i16; span + 16];
    let mut line = vec![0u8; n];
    let pos: Vec<i32> = hx.pos.iter().map(|p| p - lo).collect();
    let mut rows: Vec<*const u8> = vec![std::ptr::null(); vy.taps];
    let end = top + dst.len() / w;
    for y in y0.max(top)..y1.min(end) {
        let i = y - y0;
        let row_at = |k: usize| (vy.pos[i] + k as i32).clamp(0, sh as i32 - 1) as usize * stride;
        let out = &mut dst[(y - top) * w + x0..][..n];
        if hx.taps == 1 && vy.taps == 1 && lo >= 0 && hi <= sw as i32 {
            let s = &src[row_at(0) + a..][..n];
            if round.rad < 0.5 {
                out.copy_from_slice(s);
                continue;
            }
            line.copy_from_slice(s);
        } else {
            for (k, r) in rows.iter_mut().enumerate() {
                *r = src[row_at(k) + a..][..inside].as_ptr();
            }
            unsafe { zr_vrow(rows.as_ptr(), vy.coef[i * vy.taps..].as_ptr(), vy.taps as i32, inside as i32, tmp[left..][..inside].as_mut_ptr()) };
            let (l, r) = (tmp[left], tmp[left + inside - 1]);
            tmp[..left].fill(l);
            tmp[left + inside..].fill(r);
            if hx.taps == 1 {
                for (o, &p) in line.iter_mut().zip(&pos) {
                    *o = ((tmp[p as usize] + 32) >> 6).clamp(0, 255) as u8;
                }
            } else {
                unsafe { zr_hrow(tmp.as_ptr(), pos.as_ptr(), hx.coef.as_ptr(), hx.taps as i32, n as i32, line.as_mut_ptr()) };
            }
        }
        let cy = y as f64 + 0.5;
        let curved = round.rad >= 0.5 && (cy < round.r.y + round.rad || cy > round.r.y + round.r.h - round.rad);
        if !curved {
            out.copy_from_slice(&line);
            continue;
        }
        let edge = (round.rad + 2.0) as usize;
        let (a, b) = if edge * 2 >= n { (n, n) } else { (edge, n - edge) };
        out[a..b].copy_from_slice(&line[a..b]);
        for x in (0..a).chain(b..n) {
            let m = round.at((x0 + x) as f64 + 0.5, cy);
            out[x] = ((line[x] as u32 * m + out[x] as u32 * (256 - m)) >> 8) as u8;
        }
    }
}

/// Letterboxed copy of the whole picture.
pub fn fit(src: &View, dst: &mut Yuv) {
    let to = RectF::new(0.0, 0.0, dst.w as f64, dst.h as f64).fit(src.w as f64 / src.h as f64, false);
    blit(src, RectF::new(0.0, 0.0, src.w as f64, src.h as f64), dst, to, 0.0, true);
}

#[cfg(test)]
mod tests {
    use super::*;
    fn ramp(w: usize, h: usize) -> Yuv {
        let mut f = Yuv::new(w, h);
        for y in 0..h {
            for x in 0..w {
                f.y[y * w + x] = (16 + (x * 100 / w) + (y * 100 / h)) as u8;
            }
        }
        f
    }
    #[test]
    fn scaling_keeps_the_picture() {
        let s = ramp(640, 360);
        for (w, h) in [(320, 180), (1280, 720), (640, 360), (500, 282), (100, 56)] {
            for sharp in [false, true] {
                let mut d = Yuv::new(w, h);
                blit(&s.view(), RectF::new(0.0, 0.0, 640.0, 360.0), &mut d, RectF::new(0.0, 0.0, w as f64, h as f64), 0.0, sharp);
                for (x, y) in [(3, 3), (w / 2, h / 2), (w - 4, h - 4), (w / 3, h - 5)] {
                    let want = 16.0 + x as f64 / w as f64 * 100.0 + y as f64 / h as f64 * 100.0;
                    let got = d.y[y * w + x] as f64;
                    assert!((got - want).abs() < 3.0, "{w}x{h} sharp={sharp} at {x},{y}: {got} vs {want}");
                }
                assert!(d.u.iter().all(|&u| u == 128));
            }
        }
    }
    #[test]
    fn overhang_and_corners() {
        // Every size of round picture, odd chroma widths included.
        let s = ramp(640, 360);
        for d in 4..90 {
            let mut c = Yuv::new(100, 100);
            blit(&s.view(), RectF::new(0.0, 0.0, 360.0, 360.0), &mut c, RectF::new(3.0, 3.0, d as f64, d as f64), d as f64, false);
        }
        let s = ramp(640, 360);
        let mut d = Yuv::new(200, 200);
        blit(&s.view(), RectF::new(0.0, 0.0, 640.0, 360.0), &mut d, RectF::new(-300.0, -100.0, 900.0, 500.0), 0.0, true);
        assert!(d.y.iter().all(|&y| y > 16));
        let mut d = Yuv::new(200, 200);
        blit(&s.view(), RectF::new(100.0, 0.0, 360.0, 360.0), &mut d, RectF::new(50.0, 50.0, 100.0, 100.0), 50.0, true);
        assert_eq!(d.y[52 * 200 + 52], 16, "corner is clipped");
        assert!(d.y[100 * 200 + 100] > 60, "centre is drawn");
        assert_eq!(d.y[20 * 200 + 100], 16, "outside untouched");
    }
}
