//! Finds the same spot of a recording in frame after frame, so a blur can stay on it.
//!
//! Rows of a table look much alike, so the look of the spot alone is not enough. The picture around it tells how the
//! page moved since the last frame. The spot itself, compared at full size, confirms that or shows that it went another way.
use crate::media::{Decoder, Res, View};
use crate::project::*;
use crate::render;

/// The brightness of a picture or a part of it.
#[derive(Clone)]
struct Grey {
    w: usize,
    h: usize,
    p: Vec<u8>,
}
/// Two pictures are the same thing up to this part of their contrast. Rows with other words are at 0.8 and more.
const SAME: f64 = 0.5;

impl Grey {
    fn full(v: &View) -> Grey {
        Grey { w: v.w, h: v.h, p: (0..v.h).flat_map(|y| v.data[0][y * v.stride[0]..][..v.w].iter().copied()).collect() }
    }
    fn small(&self) -> Grey {
        let k = self.shrink();
        let (w, h) = (self.w / k, self.h / k);
        let mut p = vec![0u8; w * h];
        for y in 0..h {
            for x in 0..w {
                let s: u32 = (0..k).map(|j| self.p[(y * k + j) * self.w + x * k..][..k].iter().map(|&v| v as u32).sum::<u32>()).sum();
                p[y * w + x] = (s / (k * k) as u32) as u8;
            }
        }
        Grey { w, h, p }
    }
    /// Looking starts in a small copy, which is quick to compare: about 360 lines, so that letters still show.
    fn shrink(&self) -> usize {
        (self.h / 360).max(1)
    }
    /// A part of it; what lies outside the picture is left out by `off`, so it may be anything.
    fn piece(&self, b: Spot) -> Grey {
        let mut p = vec![0u8; b.w * b.h];
        for j in 0..b.h {
            let y = b.y + j as i32;
            let (x0, x1) = (b.x.max(0), (b.x + b.w as i32).min(self.w as i32));
            if y >= 0 && y < self.h as i32 && x1 > x0 {
                p[j * b.w + (x0 - b.x) as usize..][..(x1 - x0) as usize].copy_from_slice(&self.p[y as usize * self.w + x0 as usize..][..(x1 - x0) as usize]);
            }
        }
        Grey { w: b.w, h: b.h, p }
    }
    /// How far its pixels are from their average. Flat pictures count as if they had a little contrast.
    fn contrast(&self) -> f64 {
        let n = self.p.len().max(1) as f64;
        let mean = self.p.iter().map(|&v| v as u64).sum::<u64>() as f64 / n;
        (self.p.iter().map(|&v| (v as f64 - mean).abs()).sum::<f64>() / n).max(1.5)
    }
}
#[derive(Clone, Copy, PartialEq, Debug)]
struct Spot {
    x: i32,
    y: i32,
    w: usize,
    h: usize,
}
impl Spot {
    fn at(self, x: i32, y: i32) -> Spot {
        Spot { x, y, ..self }
    }
    /// How much of it lies in a picture of this size, 0 to 1.
    fn inside(self, w: usize, h: usize) -> f64 {
        let part = |a: i32, n: usize, m: usize| ((a + n as i32).min(m as i32) - a.max(0)).max(0) as f64 / n as f64;
        part(self.x, self.w, w) * part(self.y, self.h, h)
    }
    fn small(self, k: usize) -> Spot {
        let i = k as i32;
        Spot { x: self.x.div_euclid(i), y: self.y.div_euclid(i), w: (self.w / k).max(1), h: (self.h / k).max(1) }
    }
}

/// Average difference between `t`, cut out at `home`, and the picture `f` at x, y. Only what was visible then and is
/// visible now counts, and at least a third must be. Large pieces are compared in some of their rows.
fn off(f: &Grey, t: &Grey, home: Spot, x: i32, y: i32, from: (usize, usize)) -> f64 {
    let (w, h) = (t.w as i32, t.h as i32);
    let x0 = 0.max(-x).max(-home.x);
    let x1 = w.min(f.w as i32 - x).min(from.0 as i32 - home.x);
    let y0 = 0.max(-y).max(-home.y);
    let y1 = h.min(f.h as i32 - y).min(from.1 as i32 - home.y);
    if x1 <= x0 || y1 <= y0 || (x1 - x0) as i64 * (y1 - y0) as i64 * 3 < w as i64 * h as i64 {
        return f64::MAX;
    }
    let n = (x1 - x0) as usize;
    let (mut s, mut rows) = (0u64, 0);
    for j in (y0..y1).step_by((t.h / 40).max(1)) {
        let a = &f.p[(y + j) as usize * f.w + (x + x0) as usize..][..n];
        let b = &t.p[j as usize * t.w + x0 as usize..][..n];
        s += a.iter().zip(b).map(|(a, b)| a.abs_diff(*b) as u32).sum::<u32>() as u64;
        rows += 1;
    }
    s as f64 / (n * rows) as f64
}

/// Sums from the top left corner, to know at once how lively any part of a picture is.
struct Sums {
    w: usize,
    v: Vec<(u32, u64)>,
}
impl Sums {
    fn new(f: &Grey) -> Sums {
        let w = f.w + 1;
        let mut v = vec![(0, 0); w * (f.h + 1)];
        for y in 0..f.h {
            let (mut a, mut b) = (0, 0);
            for x in 0..f.w {
                let p = f.p[y * f.w + x] as u32;
                a += p;
                b += (p * p) as u64;
                let up = v[y * w + x + 1];
                v[(y + 1) * w + x + 1] = (up.0 + a, up.1 + b);
            }
        }
        Sums { w, v }
    }
    /// Standard deviation of the part that lies in the picture.
    fn spread(&self, s: Spot) -> f64 {
        let (w, h) = (self.w as i32 - 1, (self.v.len() / self.w) as i32 - 1);
        let (x0, x1) = (s.x.clamp(0, w) as usize, (s.x + s.w as i32).clamp(0, w) as usize);
        let (y0, y1) = (s.y.clamp(0, h) as usize, (s.y + s.h as i32).clamp(0, h) as usize);
        let n = ((x1 - x0) * (y1 - y0)).max(1) as f64;
        let c = |x: usize, y: usize| self.v[y * self.w + x];
        let (a, b, c, d) = (c(x1, y1), c(x0, y1), c(x1, y0), c(x0, y0));
        let (sum, sq) = ((a.0 + d.0 - b.0 - c.0) as f64, (a.1 + d.1 - b.1 - c.1) as f64);
        (sq / n - (sum / n).powi(2)).max(0.0).sqrt()
    }
}

/// Something to look for: a cut-out in both sizes.
struct Want {
    big: Grey,
    small: Grey,
    home: Spot,
    contrast: f64,
    /// Size of the picture it is from, and how much smaller the small one is.
    of: (usize, usize),
    k: usize,
}
impl Want {
    fn new(f: &Grey, s: &Grey, home: Spot) -> Want {
        let (big, k) = (f.piece(home), f.shrink());
        Want { contrast: big.contrast(), big, small: s.piece(home.small(k)), home, of: (f.w, f.h), k }
    }
    /// Difference at full size, as a part of the contrast.
    fn miss(&self, f: &Grey, x: i32, y: i32) -> f64 {
        off(f, &self.big, self.home, x, y, self.of) / self.contrast
    }
    /// The likeliest places near x, y in the small picture, best first. Reaches: sideways, up and down for the
    /// nearby area, and for straight scrolling. At least the part `least` of it must be in the picture.
    fn look(&self, s: &Grey, sums: &Sums, x: i32, y: i32, reach: (i32, i32, i32), least: f64, most: usize) -> Vec<(i32, i32)> {
        let k = self.k as i32;
        let (cx, cy) = (x.div_euclid(k), y.div_euclid(k));
        let home = self.home.small(self.k);
        let mine = Sums::new(&self.small).spread(Spot { x: 0, y: 0, ..home });
        let mut all = vec![];
        let mut rank = |x: i32, y: i32| {
            let d = off(s, &self.small, home, x, y, (self.of.0 / self.k, self.of.1 / self.k));
            if d < f64::MAX && home.at(x, y).inside(s.w, s.h) >= least {
                // Empty places are near to everything, so what counts is the difference beside the contrast of both.
                // Between equals the nearest wins.
                all.push((d / (mine + sums.spread(home.at(x, y)) + 1.0) + ((x - cx).abs() + (y - cy).abs()) as f64 * 1e-5, x, y));
            }
        };
        for dy in -reach.2..=reach.2 {
            if dy.abs() > reach.1 {
                rank(cx, cy + dy);
            } else {
                for dx in -reach.0..=reach.0 {
                    rank(cx + dx, cy + dy);
                }
            }
        }
        all.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
        let mut top: Vec<(i32, i32)> = vec![];
        for (_, x, y) in all {
            if top.iter().all(|t| (t.0 - x).abs() > 1 || (t.1 - y).abs() > 1) {
                top.push((x, y));
                if top.len() == most {
                    break;
                }
            }
        }
        top.iter().map(|t| (t.0 * k + x.rem_euclid(k), t.1 * k + y.rem_euclid(k))).collect()
    }
    /// The exact place around x, y and the difference there.
    fn exact(&self, f: &Grey, x: i32, y: i32) -> (f64, i32, i32) {
        let r = self.k as i32 + 1;
        let mut best = (self.miss(f, x, y), x, y);
        for dy in -r..=r {
            for dx in -r..=r {
                let d = self.miss(f, x + dx, y + dy);
                if d < best.0 {
                    best = (d, x + dx, y + dy);
                }
            }
        }
        // An empty place is not half a match: both sides need the contrast.
        let there = f.piece(self.home.at(best.1, best.2)).contrast();
        if self.home.at(best.1, best.2).inside(f.w, f.h) > 0.999 && there < self.contrast {
            best.0 *= 2.0 * self.contrast / (self.contrast + there);
        }
        best
    }
}

/// Keeps one spot of one recording.
struct Tracker {
    first: Want,
    last: Want,
    /// The frame before, and where the spot was in it.
    before: Option<(Grey, Grey)>,
    at: Spot,
    /// Not seen since the last cut, so it can be anywhere.
    lost: bool,
}
impl Tracker {
    fn new(f: Grey, at: Spot) -> Tracker {
        let s = f.small();
        Tracker { first: Want::new(&f, &s, at), last: Want::new(&f, &s, at), before: Some((f, s)), at, lost: false }
    }
    fn miss(&self, f: &Grey, x: i32, y: i32) -> (f64, i32, i32) {
        let (a, b) = (self.first.exact(f, x, y), self.last.exact(f, x, y));
        if b.0 < a.0 { b } else { a }
    }
    /// How far the picture around the spot moved since the frame before.
    fn drift(&self, f: &Grey, s: &Grey, sums: &Sums) -> Option<(i32, i32)> {
        let (bf, bs) = self.before.as_ref()?;
        let (w, h) = ((self.at.w * 3).max(f.w * 2 / 5).min(f.w), (self.at.h * 3).max(f.h * 2 / 5).min(f.h));
        let around = |a: i32, n: usize, wide: usize, all: usize| (a + n as i32 / 2 - wide as i32 / 2).clamp(0, (all - wide) as i32);
        let home = Spot { x: around(self.at.x, self.at.w, w, f.w), y: around(self.at.y, self.at.h, h, f.h), w, h };
        let want = Want::new(bf, bs, home);
        let still = want.miss(f, home.x, home.y);
        if still < 0.02 {
            return Some((0, 0));
        }
        let best = want.look(s, sums, home.x, home.y, (s.w as i32 / 16, s.h as i32 / 16, s.h as i32 / 3), 0.0, 8).into_iter().map(|(x, y)| want.exact(f, x, y)).min_by(|a, b| a.0.total_cmp(&b.0))?;
        if still <= best.0 + 0.01 {
            return (still < SAME).then_some((0, 0));
        }
        (best.0 < SAME).then_some((best.1 - home.x, best.2 - home.y))
    }
    /// Whether something alike was there before, so that this is only another row with the same words.
    fn copy(&self, x: i32, y: i32, go: (i32, i32)) -> bool {
        let Some((f, _)) = &self.before else { return false };
        [(x, y), (x - go.0, y - go.1)].into_iter().any(|(x, y)| {
            let d = self.miss(f, x, y);
            let away = (d.1 - self.at.x).abs().max((d.2 - self.at.y).abs());
            d.0 < SAME && away as usize > self.at.h / 2
        })
    }
    /// Goes to the next frame. False when neither the spot nor its surroundings can be found.
    fn step(&mut self, f: Grey) -> bool {
        let s = f.small();
        let sums = Sums::new(&s);
        let drift = self.drift(&f, &s, &sums);
        let go = drift.unwrap_or((0, 0));
        let guess = self.at.at(self.at.x + go.0, self.at.y + go.1);
        let here = self.miss(&f, guess.x, guess.y);
        // Out of the picture there is nothing to compare, and something alike elsewhere is not it.
        let gone = guess.inside(f.w, f.h) < 0.4;
        let mut found = (here.0 < SAME).then_some(here);
        // The surroundings are believed unless the spot is clearly not where they say.
        if found.is_none() && !(gone && drift.is_some()) {
            let reach = if self.lost { (s.w as i32, s.h as i32, s.h as i32) } else { (s.w as i32 / 10, s.h as i32 / 12, s.h as i32 / 3) };
            let mut spots = self.first.look(&s, &sums, guess.x, guess.y, reach, 0.75, 12);
            spots.extend(self.last.look(&s, &sums, guess.x, guess.y, reach, 0.75, 12));
            let best = spots.into_iter().map(|(x, y)| self.miss(&f, x, y)).min_by(|a, b| a.0.total_cmp(&b.0));
            found = best.filter(|b| b.0 < SAME && !self.copy(b.1, b.2, go));
        }
        let ok = found.is_some() || drift.is_some();
        self.lost &= found.is_none();
        self.at = match found {
            Some((_, x, y)) => self.at.at(x, y),
            None => guess,
        };
        // Follow slow changes of the thing itself, as long as it is still the same thing.
        if found.is_some() && self.at.inside(f.w, f.h) > 0.999 && self.first.miss(&f, self.at.x, self.at.y) < SAME {
            self.last = Want::new(&f, &s, self.at);
        }
        self.before = Some((f, s));
        ok
    }
}

/// Stops for the blur `id` from the moment it starts, and the first time in the video when it lost sight of the thing.
pub fn follow(p: &Project, id: Id, progress: &dyn Fn(f64)) -> Res<(Vec<[f64; 3]>, Option<f64>)> {
    let mut lost = None;
    let o = p.overlays.iter().find(|o| o.id == id).ok_or("the blur is gone")?;
    let Kind::Blur { w, h, .. } = o.kind else { return Err("only a blur can follow something".into()) };
    let (x, y) = { let mut k = o.placed(o.start + 1e-3).into_owned(); let (x, y) = k.place().unwrap(); (*x, *y) };
    let mut path: Vec<[f64; 3]> = vec![[0.0, x, y]];
    let mut from = (x, y);
    let (mut frames, mut found) = (0, 0);
    let mut tracker: Option<Tracker> = None;
    let fps = p.fps.clamp(24, 60) as f64;
    for (start, c) in p.starts() {
        let (a, b) = (start.max(o.start), (start + c.len()).min(o.end()));
        if b - a < 0.05 {
            continue;
        }
        let Some(m) = p.media(c.media) else { continue };
        let Some(file) = m.video.as_ref().filter(|_| !m.still) else { continue };
        let Some(map) = render::Map::new(p, c) else { continue };
        let (mut dec, _) = Decoder::open(file)?;
        if let Some(t) = &mut tracker {
            t.before = None;
            t.lost = true;
        }
        // The place in the recording, whose pixels it moves by, and what is left over when it starts between two of them.
        let mut rest = None;
        let mut t = a;
        while t < b {
            progress((t - o.start) / o.dur);
            let Some(v) = dec.at(c.src(t - start)) else {
                if path.len() > 1 { break }
                return Err("cannot read the recording".into());
            };
            let f = Grey::full(&v);
            let (fw, fh) = (f.w as f64, f.h as f64);
            let ((x0, y0), (x1, y1)) = (map.back(from.0, from.1), map.back(from.0 + w, from.1 + h));
            let (px, py) = (x0 * fw, y0 * fh);
            let size = ((((x1 - x0) * fw).round() as usize).clamp(8, f.w), (((y1 - y0) * fh).round() as usize).clamp(8, f.h));
            let r = *rest.get_or_insert((px - px.round(), py - py.round()));
            match &mut tracker {
                Some(k) if (k.at.w, k.at.h) == size && k.first.of == (f.w, f.h) => {
                    if k.before.is_none() {
                        k.at = k.at.at(px.round() as i32, py.round() as i32);
                    }
                    let was = k.at;
                    let cut = k.before.is_none();
                    frames += 1;
                    if k.step(f) {
                        found += 1;
                    } else {
                        lost.get_or_insert(t);
                    }
                    if k.at != was || cut {
                        from = map.to((k.at.x as f64 + r.0) / fw, (k.at.y as f64 + r.1) / fh);
                    }
                }
                // The first frame, or a clip that shows the recording in another size.
                k => *k = Some(Tracker::new(f, Spot { x: px.round() as i32, y: py.round() as i32, w: size.0, h: size.1 })),
            }
            let s = [t - o.start, from.0, from.1];
            // Standing still needs two stops, not hundreds.
            let n = path.len();
            let same = |a: &[f64; 3]| a[1] == s[1] && a[2] == s[2];
            if n >= 2 && same(&path[n - 1]) && same(&path[n - 2]) { path[n - 1] = s } else { path.push(s) }
            // The moments that are drawn, so that nothing lies between two stops.
            t = ((t * fps + 1e-6).floor() + 1.0) / fps;
        }
    }
    match tracker {
        None => Err("there is no recording under this blur".into()),
        Some(_) if found == 0 && frames > 0 => Err("could not follow it: it changes too much".into()),
        _ => Ok((path, lost)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const W: usize = 960;
    const H: usize = 540;
    fn dice(seed: u64) -> u64 {
        let mut z = seed.wrapping_add(0x9e3779b97f4a7c15).wrapping_mul(0xbf58476d1ce4e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
        z ^ (z >> 31)
    }
    /// Strokes that look like small dark letters, always the same for the same word.
    fn word(f: &mut Grey, word: u64, x: i32, y: i32, letters: i32) {
        for l in 0..letters {
            for (i, bit) in (0..15).map(|i| (i, dice(word * 31 + l as u64) >> i & 1)) {
                for (a, b) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                    let (px, py) = (x + l * 8 + i % 3 * 2 + a, y + i / 3 * 2 + b);
                    if bit == 1 && (0..W as i32).contains(&px) && (0..H as i32).contains(&py) {
                        f.p[py as usize * W + px as usize] = 40;
                    }
                }
            }
        }
    }
    /// A table scrolled up by `s`, beside a menu that stands still. The third column says the same in every row.
    fn page(s: i32, t: u64) -> Grey {
        let mut f = Grey { w: W, h: H, p: (0..W * H).map(|i| 246 + (dice(i as u64 * 7 + t) % 5) as u8).collect() };
        for r in 0..60 {
            let y = 60 + r * 26 - s;
            word(&mut f, r as u64, 180, y, 14);
            word(&mut f, 1000 + r as u64, 420, y, 18);
            word(&mut f, 5, 700, y, 6);
        }
        for r in 0..10 {
            word(&mut f, 500 + r, 20, 40 + r as i32 * 30, 10);
        }
        f
    }
    fn row(r: i32, x: i32, w: usize) -> Spot {
        Spot { x, y: 54 + r * 26, w, h: 22 }
    }
    /// Scrolls along the stops and expects the spot to go with the page.
    fn scroll(at: Spot, stops: &[i32]) {
        let mut k = Tracker::new(page(stops[0], 0), at);
        for (i, s) in stops.iter().enumerate().skip(1) {
            k.step(page(*s, i as u64));
            assert_eq!((k.at.x, k.at.y), (at.x, at.y - (s - stops[0])), "stop {i}");
        }
    }

    #[test]
    fn one_row_of_a_table() {
        let stops = [0, 0, 3, 11, 26, 52, 91, 140, 205, 230, 233, 233, 180, 60, 0];
        scroll(row(9, 410, 170), &stops);
        // The same words in every row: only the surroundings can tell.
        scroll(row(9, 690, 70), &stops);
    }
    #[test]
    fn out_of_the_picture_and_back() {
        scroll(row(2, 410, 170), &[0, 20, 50, 90, 140, 200, 280, 340, 340, 280, 220, 150, 100, 60, 10, 0]);
        scroll(row(2, 690, 70), &[0, 20, 50, 90, 140, 200, 280, 340, 340, 280, 220, 150, 100, 60, 10, 0]);
    }
    #[test]
    fn stands_still_beside_a_scrolling_page() {
        let at = Spot { x: 14, y: 124, w: 100, h: 22 };
        let mut k = Tracker::new(page(0, 0), at);
        for s in 1..12 {
            k.step(page(s * 17, s as u64));
            assert_eq!(k.at, at);
        }
    }
    #[test]
    fn moves_over_a_page_that_stands_still() {
        let draw = |x: i32, y: i32, t| {
            let mut f = page(0, t);
            for j in y - 10..y + 60 {
                f.p[j as usize * W + x as usize - 10..][..200].fill(225);
            }
            word(&mut f, 900, x, y, 20);
            word(&mut f, 901, x, y + 30, 20);
            f
        };
        let mut k = Tracker::new(draw(300, 200, 0), Spot { x: 295, y: 195, w: 170, h: 22 });
        for i in 1..14 {
            k.step(draw(300 + i * 13, 200 + i * 9, i as u64));
            assert_eq!((k.at.x, k.at.y), (295 + i * 13, 195 + i * 9));
        }
    }
    #[test]
    fn found_again_after_a_cut() {
        let at = row(12, 410, 170);
        let mut k = Tracker::new(page(0, 0), at);
        k.before = None;
        k.lost = true;
        k.step(page(300, 1));
        assert_eq!((k.at.x, k.at.y), (at.x, at.y - 300));
    }
    #[test]
    fn changes_while_it_moves() {
        // The mouse lights up the row and the words are replaced on the way.
        let mut k = Tracker::new(page(0, 0), row(9, 410, 170));
        for i in 1..14 {
            let mut f = page(i * 15, i as u64);
            let y = 54 + 9 * 26 - i * 15;
            for j in y..y + 22 {
                f.p[j as usize * W + 410..][..170].iter_mut().for_each(|p| *p = p.saturating_sub(12));
                if i > 6 {
                    f.p[j as usize * W + 410..][..170].fill(230);
                }
            }
            k.step(f);
            assert_eq!((k.at.x, k.at.y), (410, y), "stop {i}");
        }
    }
}
