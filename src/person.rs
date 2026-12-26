//! Finds the person in a camera picture, with MediaPipe's small selfie segmentation network.
//! `assets/person.bin` is made by `scripts/person-model.py`.
use crate::effects::Mask;
use crate::media::View;
use crate::project::Id;
use rayon::prelude::*;

const W: usize = 256;
const H: usize = 144;

struct Step {
    kind: u32,
    a: usize,
    b: usize,
    out: usize,
    weights: Vec<f32>,
    bias: Vec<f32>,
    size: usize,
    stride: usize,
    depth: usize,
}
/// Rows of pixels, all channels of one pixel together.
#[derive(Default, Clone)]
struct Sheet {
    w: usize,
    h: usize,
    c: usize,
    v: Vec<f32>,
}
impl Sheet {
    fn shape(&mut self, w: usize, h: usize, c: usize) {
        (self.w, self.h, self.c) = (w, h, c);
        self.v.resize(w * h * c, 0.0);
    }
}

fn half(b: [u8; 2]) -> f32 {
    let x = u16::from_le_bytes(b) as u32;
    let (e, m) = (x >> 10 & 31, x & 1023);
    let v = if e == 0 { m as f32 / (1 << 24) as f32 } else { f32::from_bits((e + 112) << 23 | m << 13) };
    if x >> 15 == 1 { -v } else { v }
}

struct Net {
    steps: Vec<Step>,
    slots: Vec<Sheet>,
}
impl Net {
    fn new() -> Net {
        let raw: &[u8] = include_bytes!("../assets/person.bin");
        let int = |i: usize| u32::from_le_bytes(raw[i..i + 4].try_into().unwrap()) as usize;
        let (n, slots) = (int(4), int(8));
        let base = 12 + n * 40;
        let take = |at: usize, n: usize| raw[base + at * 2..][..n * 2].as_chunks::<2>().0.iter().map(|b| half(*b)).collect::<Vec<f32>>();
        let mut deep = vec![0; slots];
        deep[0] = 3;
        let steps = (0..n)
            .map(|i| {
                let g = |k: usize| int(12 + i * 40 + k * 4);
                let (kind, a, out, size, depth) = (g(0) as u32, g(1), g(3), g(6), g(9));
                let count = match kind {
                    0 | 9 => size * size * deep[a] * depth,
                    1 => size * size * depth,
                    _ => 0,
                };
                deep[out] = if count > 0 { depth } else { deep[a] };
                let mut weights = take(g(4), count);
                if kind == 0 {
                    // From output, place, input to place, input, output.
                    let (many, k) = (weights.len() / depth, weights);
                    weights = (0..k.len()).map(|j| k[(j % depth) * many + j / depth]).collect();
                }
                Step { kind, a, b: g(2), out, weights, bias: if count > 0 { take(g(5), depth) } else { vec![] }, size, stride: g(8), depth }
            })
            .collect();
        Net { steps, slots: vec![Sheet::default(); slots] }
    }
    fn run(&mut self) -> &Sheet {
        for s in &self.steps {
            let mut o = std::mem::take(&mut self.slots[s.out]);
            step(s, &self.slots[s.a], &self.slots[s.b], &mut o);
            self.slots[s.out] = o;
        }
        &self.slots[self.steps.last().unwrap().out]
    }
}

fn step(s: &Step, a: &Sheet, b: &Sheet, o: &mut Sheet) {
    let each = |o: &mut Sheet, f: fn(f32) -> f32| {
        o.shape(a.w, a.h, a.c);
        o.v.iter_mut().zip(&a.v).for_each(|(o, a)| *o = f(*a));
    };
    match s.kind {
        0 | 1 => {
            o.shape(a.w.div_ceil(s.stride), a.h.div_ceil(s.stride), s.depth);
            // The edge that is missing is split over both sides, the larger half last.
            let edge = |n: usize, m: usize| ((m - 1) * s.stride + s.size).saturating_sub(n) / 2;
            let (ex, ey) = (edge(a.w, o.w), edge(a.h, o.h));
            let (w, c, d) = (o.w, a.c, s.depth);
            let row = |y: usize, o: &mut [f32]| {
                for x in 0..w {
                    let o = &mut o[x * d..][..d];
                    o.copy_from_slice(&s.bias);
                    for j in 0..s.size {
                        let Some(v) = (y * s.stride + j).checked_sub(ey).filter(|v| *v < a.h) else { continue };
                        for i in 0..s.size {
                            let Some(u) = (x * s.stride + i).checked_sub(ex).filter(|u| *u < a.w) else { continue };
                            let p = &a.v[(v * a.w + u) * c..][..c];
                            let at = j * s.size + i;
                            if s.kind == 1 {
                                for ((o, p), k) in o.iter_mut().zip(p).zip(&s.weights[at * d..][..d]) {
                                    *o += p * k;
                                }
                            } else {
                                for (p, k) in p.iter().zip(s.weights[at * c * d..].chunks_exact(d)) {
                                    if *p != 0.0 {
                                        for (o, k) in o.iter_mut().zip(k) {
                                            *o += p * k;
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            };
            if o.v.len() > 20_000 {
                o.v.par_chunks_mut(w * d).with_min_len(16).enumerate().for_each(|(y, o)| row(y, o));
            } else {
                o.v.chunks_mut(w * d).enumerate().for_each(|(y, o)| row(y, o));
            }
        }
        2 => each(o, |v| v.max(0.0)),
        3 => each(o, |v| v * (v + 3.0).clamp(0.0, 6.0) / 6.0),
        4 => each(o, |v| 1.0 / (1.0 + (-v).exp())),
        5 => {
            o.shape(1, 1, a.c);
            o.v.fill(0.0);
            for p in a.v.chunks_exact(a.c) {
                o.v.iter_mut().zip(p).for_each(|(o, p)| *o += p);
            }
            let n = 1.0 / (a.w * a.h) as f32;
            o.v.iter_mut().for_each(|v| *v *= n);
        }
        6 | 7 => {
            o.shape(a.w, a.h, a.c);
            if s.kind == 7 {
                o.v.iter_mut().zip(&a.v).zip(&b.v).for_each(|((o, a), b)| *o = a + b);
            } else {
                // One factor for each channel.
                for (o, a) in o.v.chunks_exact_mut(a.c).zip(a.v.chunks_exact(a.c)) {
                    o.iter_mut().zip(a).zip(&b.v).for_each(|((o, a), b)| *o = a * b);
                }
            }
        }
        8 => {
            o.shape(a.w * 2, a.h * 2, a.c);
            let near = |x: usize, n: usize| {
                let f = ((x as f32 + 0.5) / 2.0 - 0.5).max(0.0);
                (f as usize, (f as usize + 1).min(n - 1), f.fract())
            };
            let (w, c) = (o.w, a.c);
            o.v.chunks_mut(w * c).enumerate().for_each(|(y, o)| {
                let (y0, y1, ty) = near(y, a.h);
                for (x, o) in o.chunks_exact_mut(c).enumerate() {
                    let (x0, x1, tx) = near(x, a.w);
                    let g = |x: usize, y: usize| &a.v[(y * a.w + x) * c..][..c];
                    let (p, q, r, s) = (g(x0, y0), g(x1, y0), g(x0, y1), g(x1, y1));
                    for i in 0..c {
                        let (t, b) = (p[i] + (q[i] - p[i]) * tx, r[i] + (s[i] - r[i]) * tx);
                        o[i] = t + (b - t) * ty;
                    }
                }
            });
        }
        _ => {
            // Every pixel becomes a square of two by two.
            o.shape(a.w * 2, a.h * 2, 1);
            let w = o.w;
            o.v.chunks_mut(w).enumerate().for_each(|(y, o)| {
                for (x, o) in o.iter_mut().enumerate() {
                    let p = &a.v[(y / 2 * a.w + x / 2) * a.c..][..a.c];
                    let k = &s.weights[(y % 2 * 2 + x % 2) * a.c..][..a.c];
                    *o = s.bias[0] + p.iter().zip(k).map(|(p, k)| p * k).sum::<f32>();
                }
            });
        }
    }
}

/// Averages over a square of nine by nine.
fn smooth(v: &[f32]) -> Vec<f32> {
    const R: usize = 4;
    let mut a = vec![0f32; W * H];
    for y in 0..H {
        let row = &v[y * W..][..W];
        for x in 0..W {
            let s = &row[x.saturating_sub(R)..(x + R + 1).min(W)];
            a[y * W + x] = s.iter().sum::<f32>() / s.len() as f32;
        }
    }
    let mut o = vec![0f32; W * H];
    o.par_chunks_mut(W).with_min_len(16).enumerate().for_each(|(y, o)| {
        let rows = y.saturating_sub(R)..(y + R + 1).min(H);
        let n = 1.0 / rows.len() as f32;
        for r in rows {
            o.iter_mut().zip(&a[r * W..][..W]).for_each(|(o, a)| *o += a * n);
        }
    });
    o
}

/// Takes the rough answer to half the size of the picture, with its edges on the edges in the picture (a guided filter).
fn fine(m: &[f32], v: &View) -> Mask {
    let spot = |i: usize, n: usize, m: usize| (((i as f64 + 0.5) / m as f64 * n as f64) as usize).min(n - 1);
    let luma = |x: usize, y: usize| v.data[0][y * v.stride[0] + x] as f32 / 255.0;
    let xs: Vec<usize> = (0..W).map(|x| spot(x, v.w, W)).collect();
    let mut l = vec![0f32; W * H];
    for (y, l) in l.chunks_mut(W).enumerate() {
        let y = spot(y, v.h, H);
        for (l, &x) in l.iter_mut().zip(&xs) {
            *l = (luma(x, y) + luma((x + 1).min(v.w - 1), y) + luma(x, (y + 1).min(v.h - 1)) + luma((x + 1).min(v.w - 1), (y + 1).min(v.h - 1))) / 4.0;
        }
    }
    let times = |a: &[f32], b: &[f32]| a.iter().zip(b).map(|(a, b)| a * b).collect::<Vec<_>>();
    let (sl, sm, sll, slm) = (smooth(&l), smooth(m), smooth(&times(&l, &l)), smooth(&times(&l, m)));
    // Around every point the answer is `k` times the brightness, plus `c`.
    let k: Vec<f32> = (0..W * H).map(|i| (slm[i] - sl[i] * sm[i]) / (sll[i] - sl[i] * sl[i] + 0.002)).collect();
    let c: Vec<f32> = (0..W * H).map(|i| sm[i] - k[i] * sl[i]).collect();
    let (k, c) = (smooth(&k), smooth(&c));
    let (w, h) = (v.w / 2, v.h / 2);
    let near = |i: usize, n: usize, m: usize| {
        let f = ((i as f32 + 0.5) / n as f32 * m as f32 - 0.5).clamp(0.0, (m - 1) as f32);
        (f as usize, (f as usize + 1).min(m - 1), f.fract())
    };
    let xs: Vec<_> = (0..w).map(|x| near(x, w, W)).collect();
    let mut a = vec![0u8; w * h];
    a.par_chunks_mut(w).with_min_len(16).enumerate().for_each(|(y, o)| {
        let (y0, y1, ty) = near(y, h, H);
        let line = |v: &[f32]| (0..W).map(|x| v[y0 * W + x] + (v[y1 * W + x] - v[y0 * W + x]) * ty).collect::<Vec<_>>();
        let (k, c, m) = (line(&k), line(&c), line(m));
        let rows = [&v.data[0][y * 2 * v.stride[0]..][..w * 2], &v.data[0][(y * 2 + 1) * v.stride[0]..][..w * 2]];
        for (x, o) in o.iter_mut().enumerate() {
            let (x0, x1, tx) = xs[x];
            let at = |v: &[f32]| v[x0] + (v[x1] - v[x0]) * tx;
            let l = (rows[0][x * 2] as f32 + rows[0][x * 2 + 1] as f32 + rows[1][x * 2] as f32 + rows[1][x * 2 + 1] as f32) / 1020.0;
            // Only near the edge, inside and outside are certain.
            let m = at(&m);
            let g = at(&k) * l + at(&c);
            let unsure = ((0.5 - (m - 0.5).abs()) * 6.0).clamp(0.0, 1.0);
            let far = (at(&c) + at(&k) * 0.5 - m).abs();
            let g = m + (g - m) * unsure.max((1.0 - far).clamp(0.0, 1.0) * 0.6);
            // A steeper edge hides the halo of the old room.
            *o = (((g - 0.35) / 0.45).clamp(0.0, 1.0) * 255.0) as u8;
        }
    });
    Mask { w, h, a }
}

#[derive(Default)]
pub struct Finder {
    net: Option<Net>,
    /// The last answer: which camera, when, and how much of a person is at each point.
    last: Option<(Id, f64, Vec<f32>)>,
}
impl Finder {
    pub fn mask(&mut self, id: Id, v: &View) -> Mask {
        if self.last.as_ref().is_none_or(|l| l.0 != id || l.1 != v.pts) {
            self.look(id, v);
        }
        fine(&self.last.as_ref().unwrap().2, v)
    }
    fn look(&mut self, id: Id, v: &View) {
        let net = self.net.get_or_insert_with(Net::new);
        let p = &mut net.slots[0];
        p.shape(W, H, 3);
        // Average over the pixels that fall in one point, up to four each way.
        let spots = |n: usize, m: usize| {
            let k = (n / m).clamp(1, 4);
            (0..m * k).map(|i| (((i as f64 + 0.5) / (m * k) as f64 * n as f64) as usize).min(n - 1)).collect::<Vec<_>>()
        };
        let (xs, ys) = (spots(v.w, W), spots(v.h, H));
        let (kx, ky) = (xs.len() / W, ys.len() / H);
        p.v.par_chunks_mut(W * 3).with_min_len(32).enumerate().for_each(|(y, o)| {
            let y = &ys[y * ky..][..ky];
            for (x, o) in o.chunks_exact_mut(3).enumerate() {
                let x = &xs[x * kx..][..kx];
                let mut sum = [0u32; 3];
                for &y in y {
                    for &x in x {
                        sum[0] += v.data[0][y * v.stride[0] + x] as u32;
                    }
                    let (x, y) = (x[kx / 2] / 2, y / 2);
                    sum[1] += v.data[1][y * v.stride[1] + x] as u32;
                    sum[2] += v.data[2][y * v.stride[2] + x] as u32;
                }
                let l = (sum[0] as f32 / (kx * ky) as f32 - 16.0) * 1.1644;
                let (cu, cv) = (sum[1] as f32 / ky as f32 - 128.0, sum[2] as f32 / ky as f32 - 128.0);
                let rgb = [l + 1.7927 * cv, l - 0.2132 * cu - 0.5329 * cv, l + 2.1124 * cu];
                for (o, c) in o.iter_mut().zip(rgb) {
                    *o = (c / 255.0).clamp(0.0, 1.0);
                }
            }
        });
        let mut m = net.run().v.clone();
        // The picture just before calms the edge down, except where something really moved.
        if let Some(l) = self.last.as_ref().filter(|l| l.0 == id && (0.0..0.1).contains(&(v.pts - l.1))) {
            for (m, l) in m.iter_mut().zip(&l.2) {
                let keep = 0.6 * (1.0 - (*m - l).abs() * 1.5).max(0.0);
                *m += (l - *m) * keep;
            }
        }
        self.last = Some((id, v.pts, m));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// `PERSON=picture.rgb` (256 x 144) writes what the network answers, to compare with the original.
    #[test]
    fn network_runs() {
        let mut n = Net::new();
        n.slots[0].shape(W, H, 3);
        let file = std::env::var("PERSON").ok();
        if let Some(f) = &file {
            for (o, b) in n.slots[0].v.iter_mut().zip(std::fs::read(f).unwrap()) {
                *o = b as f32 / 255.0;
            }
        }
        let best = (0..12).map(|_| { let t = std::time::Instant::now(); n.run(); t.elapsed() }).min();
        let m = n.run();
        assert!(m.v.len() == W * H && m.v.iter().all(|v| (0.0..=1.0).contains(v)));
        if let Some(f) = file {
            println!("{:?}", best.unwrap());
            std::fs::write(f + ".out", m.v.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<_>>()).unwrap();
        }
    }
}
