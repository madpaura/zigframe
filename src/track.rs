//! Finds the same spot of a recording in frame after frame, so a blur can stay on it.
use crate::media::{Decoder, Res, View};
use crate::project::*;
use crate::render;

/// A quarter of the size, which is quick to compare and still shows letters.
struct Small {
    w: usize,
    h: usize,
    p: Vec<u8>,
}
const K: usize = 4;
fn small(v: &View) -> Small {
    let (w, h) = (v.w / K, v.h / K);
    let mut p = vec![0u8; w * h];
    for y in 0..h {
        for x in 0..w {
            let mut s = 0u32;
            for j in 0..K {
                s += v.data[0][(y * K + j) * v.stride[0] + x * K..][..K].iter().map(|&v| v as u32).sum::<u32>();
            }
            p[y * w + x] = (s / (K * K) as u32) as u8;
        }
    }
    Small { w, h, p }
}
/// Average difference between the wanted piece and the picture at x, y. Stops early when it cannot win.
fn off(f: &Small, t: &Small, x: usize, y: usize, best: f64) -> f64 {
    let n = (t.w * t.h) as f64;
    let limit = (best * n) as u64;
    let mut s = 0u64;
    for j in 0..t.h {
        let a = &f.p[(y + j) * f.w + x..][..t.w];
        s += a.iter().zip(&t.p[j * t.w..][..t.w]).map(|(a, b)| a.abs_diff(*b) as u64).sum::<u64>();
        if s > limit {
            break;
        }
    }
    s as f64 / n
}
fn piece(f: &Small, x: usize, y: usize, w: usize, h: usize) -> Small {
    Small { w, h, p: (0..h).flat_map(|j| f.p[(y + j) * f.w + x..][..w].iter().copied()).collect() }
}

/// Stops for the blur `id` from the moment it starts.
pub fn follow(p: &Project, id: Id, progress: &dyn Fn(f64)) -> Res<Vec<[f64; 3]>> {
    let o = p.overlays.iter().find(|o| o.id == id).ok_or("the blur is gone")?;
    let Kind::Blur { w, h, .. } = o.kind else { return Err("only a blur can follow something".into()) };
    let (x, y) = { let mut k = o.placed(o.start + 1e-3).into_owned(); let (x, y) = k.place().unwrap(); (*x, *y) };
    let mut path: Vec<[f64; 3]> = vec![[0.0, x, y]];
    let mut from = (x, y);
    let mut lost = false;
    let mut want: Option<(Small, Small)> = None;
    for (start, c) in p.starts() {
        let (a, b) = (start.max(o.start), (start + c.len()).min(o.end()));
        if b - a < 0.05 {
            continue;
        }
        let Some(m) = p.media(c.media) else { continue };
        let Some(file) = m.video.as_ref().filter(|_| !m.still) else { continue };
        let Some(map) = render::Map::new(p, c) else { continue };
        let (mut dec, _) = Decoder::open(file)?;
        let mut t = a;
        while t < b {
            progress((t - o.start) / o.dur);
            let v = dec.at(c.src(t - start)).ok_or("cannot read the recording")?;
            let f = small(&v);
            // The box in small pixels of the recording, with a little of its surroundings.
            let ((x0, y0), (x1, y1)) = (map.back(from.0, from.1), map.back(from.0 + w, from.1 + h));
            let px = |v: f64, n: usize| (v * n as f64).round();
            let (l, top) = (px(x0, f.w) - 3.0, px(y0, f.h) - 3.0);
            let (tw, th) = (((px(x1, f.w) - px(x0, f.w)) as usize + 6).clamp(8, f.w), ((px(y1, f.h) - px(y0, f.h)) as usize + 6).clamp(8, f.h));
            let clip = |v: f64, most: usize| v.clamp(0.0, most as f64) as usize;
            let (cx, cy) = (clip(l, f.w - tw), clip(top, f.h - th));
            match &mut want {
                None => {
                    let s = piece(&f, cx, cy, tw, th);
                    want = Some((Small { w: tw, h: th, p: s.p.clone() }, s));
                }
                Some((first, last)) if (first.w, first.h) == (tw, th) => {
                    // Scrolling mostly goes up and down, so look further that way.
                    let (rx, ry) = (f.w / 10, f.h / 3);
                    let mut best = (f64::MAX, cx, cy);
                    let mut rank = |s: &Small, x: usize, y: usize| {
                        let d = off(&f, s, x, y, best.0);
                        if d < best.0 {
                            best = (d, x, y);
                        }
                    };
                    rank(last, cx, cy);
                    for y in cy.saturating_sub(ry)..=(cy + ry).min(f.h - th) {
                        rank(last, cx, y);
                    }
                    for y in cy.saturating_sub(ry / 4)..=(cy + ry / 4).min(f.h - th) {
                        for x in cx.saturating_sub(rx)..=(cx + rx).min(f.w - tw) {
                            rank(last, x, y);
                        }
                    }
                    if best.0 < 14.0 {
                        let (nx, ny) = map.to((best.1 as f64 + (px(x0, f.w) - cx as f64)) / f.w as f64, (best.2 as f64 + (px(y0, f.h) - cy as f64)) / f.h as f64);
                        if (best.1, best.2) != (cx, cy) {
                            from = (nx, ny);
                        }
                        // Follow slow changes of the thing itself, as long as it is still the same thing.
                        if off(&f, first, best.1, best.2, f64::MAX) < 10.0 {
                            *last = piece(&f, best.1, best.2, tw, th);
                        }
                    } else {
                        lost = true;
                    }
                }
                _ => {}
            }
            let s = [t - o.start, from.0, from.1];
            // Standing still needs two stops, not hundreds.
            let n = path.len();
            let same = |a: &[f64; 3]| a[1] == s[1] && a[2] == s[2];
            if n >= 2 && same(&path[n - 1]) && same(&path[n - 2]) { path[n - 1] = s } else { path.push(s) }
            t += 1.0 / 15.0;
        }
    }
    if want.is_none() {
        return Err("there is no recording under this blur".into());
    }
    if lost && path.len() < 3 {
        return Err("could not follow it: it changes too much".into());
    }
    Ok(path)
}
