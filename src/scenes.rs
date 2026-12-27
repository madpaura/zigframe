//! Drawn backgrounds. Each one is a formula, so it is sharp at every size and takes any four colours.
//! Places are measured from the middle in units of the shorter side: a wide picture goes from -0.89 to 0.89 and from -0.5 to 0.5.
use crate::project::Scene;
use rayon::prelude::*;

type V3 = [f32; 3];

/// The scenes that come with the app: name, formula and colours, the first being the ground.
pub const SCENES: [(&str, Scene, [[u8; 3]; 4]); 39] = [
    ("Soft lilac", Scene::Halo, [[255, 255, 255], [190, 160, 236], [255, 206, 240], [214, 226, 255]]),
    ("Soft sky", Scene::Halo, [[252, 253, 255], [150, 200, 255], [214, 206, 255], [190, 240, 250]]),
    ("Warm white", Scene::Halo, [[252, 250, 245], [255, 206, 160], [255, 226, 214], [250, 236, 190]]),
    ("Deep violet", Scene::Halo, [[14, 4, 36], [96, 10, 200], [130, 40, 235], [60, 20, 130]]),
    ("Deep blue", Scene::Halo, [[2, 5, 14], [20, 90, 220], [10, 50, 150], [30, 130, 230]]),
    ("Bright sky", Scene::Halo, [[226, 244, 255], [20, 90, 255], [90, 200, 255], [0, 130, 255]]),
    ("Hot pink", Scene::Halo, [[226, 48, 90], [190, 70, 220], [240, 40, 60], [120, 90, 190]]),
    ("Orbits dark", Scene::Orbits, [[2, 5, 14], [24, 70, 190], [110, 170, 255], [230, 240, 255]]),
    ("Orbits light", Scene::Orbits, [[255, 255, 255], [224, 206, 250], [196, 160, 240], [150, 100, 225]]),
    ("Silk violet", Scene::Silk, [[32, 10, 78], [112, 40, 220], [232, 72, 168], [255, 190, 150]]),
    ("Silk blue", Scene::Silk, [[6, 18, 60], [20, 84, 220], [40, 190, 240], [200, 240, 255]]),
    ("Silk sand", Scene::Silk, [[196, 150, 116], [238, 204, 170], [250, 232, 210], [255, 252, 246]]),
    ("Liquid sunset", Scene::Liquid, [[60, 12, 90], [236, 62, 96], [255, 150, 70], [255, 218, 140]]),
    ("Liquid sea", Scene::Liquid, [[4, 26, 62], [10, 110, 160], [40, 206, 190], [196, 255, 226]]),
    ("Liquid pastel", Scene::Liquid, [[186, 200, 255], [255, 190, 222], [255, 226, 190], [196, 240, 232]]),
    ("Northern lights", Scene::Lights, [[4, 10, 30], [30, 230, 150], [40, 150, 240], [170, 70, 230]]),
    ("Beams", Scene::Beams, [[8, 8, 20], [90, 100, 255], [180, 90, 255], [120, 210, 255]]),
    ("Stage light", Scene::Beams, [[18, 10, 8], [255, 150, 60], [255, 90, 50], [255, 214, 150]]),
    ("City bokeh", Scene::Bokeh, [[14, 10, 34], [255, 150, 70], [240, 70, 140], [90, 130, 255]]),
    ("Horizon blue", Scene::Horizon, [[3, 5, 16], [40, 100, 255], [120, 190, 255], [235, 245, 255]]),
    ("Horizon ember", Scene::Horizon, [[10, 4, 8], [235, 60, 50], [255, 150, 70], [255, 240, 215]]),
    ("Waves dusk", Scene::Waves, [[255, 190, 130], [240, 100, 120], [130, 50, 150], [36, 20, 84]]),
    ("Waves ocean", Scene::Waves, [[190, 236, 246], [60, 170, 220], [24, 90, 176], [8, 34, 92]]),
    ("Waves forest", Scene::Waves, [[236, 242, 200], [130, 190, 130], [40, 120, 104], [10, 48, 56]]),
    ("Dots dark", Scene::Dots, [[12, 13, 20], [26, 26, 44], [140, 150, 190], [120, 90, 255]]),
    ("Dots light", Scene::Dots, [[250, 250, 252], [232, 236, 246], [150, 160, 186], [110, 140, 255]]),
    ("Grid night", Scene::Grid, [[8, 10, 18], [18, 24, 48], [80, 110, 200], [0, 190, 255]]),
    ("Blueprint", Scene::Grid, [[14, 52, 120], [20, 76, 160], [170, 208, 255], [120, 190, 255]]),
    ("Night drive", Scene::Drive, [[18, 6, 48], [255, 60, 160], [255, 180, 60], [40, 220, 255]]),
    ("Mountains at night", Scene::Night, [[8, 14, 44], [62, 78, 168], [150, 130, 214], [255, 248, 226]]),
    ("Mountains at dawn", Scene::Night, [[74, 98, 170], [250, 160, 130], [255, 214, 160], [255, 250, 235]]),
    ("Contours", Scene::Contours, [[14, 24, 30], [18, 48, 54], [90, 200, 170], [240, 190, 90]]),
    ("Contours paper", Scene::Contours, [[246, 240, 228], [236, 226, 208], [186, 150, 110], [220, 110, 60]]),
    ("Grainy peach", Scene::Grain, [[255, 206, 170], [255, 110, 90], [170, 90, 220], [255, 236, 190]]),
    ("Grainy night", Scene::Grain, [[10, 10, 22], [40, 60, 220], [220, 50, 130], [20, 160, 170]]),
    ("Crystal", Scene::Crystal, [[20, 26, 74], [70, 60, 190], [190, 80, 200], [90, 210, 240]]),
    ("Paper rings", Scene::Rings, [[255, 120, 90], [255, 170, 100], [240, 70, 110], [120, 40, 120]]),
    ("Shapes", Scene::Shapes, [[255, 246, 230], [255, 92, 88], [40, 120, 240], [255, 190, 30]]),
    ("Comic dots", Scene::Comic, [[255, 214, 10], [255, 120, 20], [255, 240, 120], [230, 40, 60]]),
];

impl Scene {
    /// Soft enough to be drawn small for every frame, so it can move.
    pub fn moves(self) -> bool {
        matches!(self, Scene::Halo | Scene::Silk | Scene::Liquid | Scene::Lights | Scene::Beams | Scene::Bokeh)
    }
}

fn mix(a: V3, b: V3, k: f32) -> V3 {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * k)
}
fn add(a: V3, b: V3, k: f32) -> V3 {
    std::array::from_fn(|i| a[i] + b[i] * k)
}
/// Lays light on top without burning out.
fn lit(a: V3, b: V3, k: f32) -> V3 {
    std::array::from_fn(|i| 1.0 - (1.0 - a[i]) * (1.0 - (b[i] * k).clamp(0.0, 1.0)))
}
fn step(a: f32, b: f32, x: f32) -> f32 {
    let k = ((x - a) / (b - a)).clamp(0.0, 1.0);
    k * k * (3.0 - 2.0 * k)
}
/// A number from 0 to 1 that looks like chance, always the same for the same place.
fn dice(x: i32, y: i32, n: u32) -> f32 {
    let mut h = (x as u32).wrapping_mul(0x9E37_79B1) ^ (y as u32).wrapping_mul(0x85EB_CA77) ^ n.wrapping_mul(0xC2B2_AE3D);
    h = (h ^ (h >> 15)).wrapping_mul(0x2C1B_3C6D);
    h = (h ^ (h >> 12)).wrapping_mul(0x297A_2D39);
    ((h ^ (h >> 15)) >> 8) as f32 / 16_777_216.0
}
fn noise(x: f32, y: f32, n: u32) -> f32 {
    let (i, j) = (x.floor(), y.floor());
    let (u, v) = (step(0.0, 1.0, x - i), step(0.0, 1.0, y - j));
    let (i, j) = (i as i32, j as i32);
    let a = dice(i, j, n) * (1.0 - u) + dice(i + 1, j, n) * u;
    let b = dice(i, j + 1, n) * (1.0 - u) + dice(i + 1, j + 1, n) * u;
    a * (1.0 - v) + b * v
}
/// Hills on hills, 0 to 1.
fn rough(x: f32, y: f32, n: u32) -> f32 {
    (0..4).map(|k| { let f = (1 << k) as f32; noise(x * f, y * f, n + k) / f }).sum::<f32>() / 1.875
}
fn far(x: f32, y: f32) -> f32 {
    (x * x + y * y).sqrt()
}
fn stars(x: f32, y: f32, px: f32) -> f32 {
    let cell = 0.045;
    let (i, j) = ((x / cell).floor(), (y / cell).floor());
    let d = |n| dice(i as i32, j as i32, n);
    if d(1) < 0.55 {
        return 0.0;
    }
    let r = 0.0007 + 0.0016 * d(4).powi(4);
    let e = far(x - (i + 0.2 + 0.6 * d(2)) * cell, y - (j + 0.2 + 0.6 * d(3)) * cell);
    // Smaller than a pixel: dimmer instead of missing.
    ((r + px / 2.0 - e) / px).clamp(0.0, 1.0) * (r / px * 2.0).min(1.0) * (0.35 + 0.65 * d(5))
}

/// The colour at one place, as light. `px` is the size of a pixel, `half` the place of the lower right corner.
fn at(s: Scene, c: &[V3; 4], x: f32, y: f32, t: f32, px: f32, half: (f32, f32)) -> V3 {
    let line = |d: f32, w: f32| ((w / 2.0 + px / 2.0 - d.abs()) / px).clamp(0.0, 1.0) * (w / px).min(1.0);
    match s {
        Scene::Halo => {
            // Light that comes in from the edges and leaves the middle calm.
            let mut o = c[0];
            for (i, (cx, cy, r)) in [(1.0, -0.85, 0.60), (-1.0, 0.90, 0.56), (-0.95, -1.0, 0.40), (0.90, 1.1, 0.44)].into_iter().enumerate() {
                let n = i as f32;
                let (cx, cy) = (cx * half.0 + 0.14 * (t * 0.17 + n * 1.9).sin(), cy * half.1 + 0.10 * (t * 0.21 + n * 2.7).cos());
                let d = far(x - cx, y - cy) / r;
                o = mix(o, c[1 + i % 3], (-d * d * 1.3).exp() * 0.92);
            }
            o
        }
        Scene::Orbits => {
            let dark = c[0][0] + c[0][1] + c[0][2] < 1.0;
            let d = far(x, y);
            let mut o = mix(c[0], c[1], 0.85 * (-((d - 0.62) / 0.34).powi(2)).exp());
            let glow = |o: V3, tint: V3, k: f32| if dark { lit(o, tint, k) } else { mix(o, tint, k.min(1.0)) };
            for (i, r) in [0.46, 0.60, 0.76, 0.94].into_iter().enumerate() {
                // Each ring shines on one side and fades on the other.
                let turn = 0.5 + 0.5 * (y.atan2(x) - [2.5, -0.7, 0.6, -2.4][i]).cos();
                let k = 0.12 + 0.88 * turn * turn;
                o = glow(o, c[2], 0.42 * k * (-(d - r).abs() * 38.0).exp());
                o = glow(o, c[3], k * line(d - r, 0.0026));
            }
            for (a, r, size) in [(2.75, 0.76, 0.052), (-0.52, 0.76, 0.036), (0.42, 0.94, 0.060), (-2.62, 0.94, 0.030), (0.70, 0.60, 0.020)] {
                let (cx, cy) = (r * f32::cos(a), r * f32::sin(a));
                let e = far(x - cx, y - cy);
                o = glow(o, c[2], 0.55 * (-(e - size).max(0.0) * 24.0).exp());
                let ball = mix(c[2], c[1], step(-1.0, 1.0, (y - cy) / size));
                o = mix(o, ball, ((size - e) / px + 0.5).clamp(0.0, 1.0));
                o = glow(o, c[3], 0.8 * line(e - size, 0.0024));
            }
            o
        }
        Scene::Silk => {
            let (u, v) = (x * 0.80 + y * 0.60, y * 0.80 - x * 0.60);
            let bend = u + 0.20 * (v * 2.6 + t * 0.11).sin() + 0.07 * (v * 6.1 - t * 0.07 + 1.0).sin();
            let fold = 0.5 + 0.5 * (bend * 8.5 + 1.3 * (v * 1.9 + bend * 2.0 + t * 0.09).sin() + t * 0.10).sin();
            let wide = 0.5 + 0.5 * (bend * 2.3 + v * 1.4 - t * 0.05).sin();
            let o = mix(c[0], mix(c[1], c[2], wide), 0.12 + 0.88 * fold.powf(1.4));
            let o = lit(o, c[3], fold.powi(9) * (0.20 + 0.55 * wide));
            mix(o, c[0], 0.45 * (1.0 - fold).powi(6))
        }
        Scene::Liquid => {
            let (mut u, mut v) = (x * 1.7 + 3.0, y * 1.7 + 1.0);
            for i in 1..5 {
                let f = i as f32;
                u += 0.62 / f * (f * 1.7 * v + t * 0.10 + 0.8 * f).sin();
                v += 0.62 / f * (f * 1.5 * u - t * 0.08 + 1.9 * f).cos();
            }
            let (a, b) = (0.5 + 0.5 * (u + v).sin(), 0.5 + 0.5 * (u * 1.3 - v * 0.8 + 1.0).sin());
            let o = mix(mix(c[0], c[1], step(0.05, 0.85, a)), c[2], step(0.45, 1.0, b) * 0.9);
            mix(o, c[3], step(0.72, 1.0, a * b) * 0.8)
        }
        Scene::Lights => {
            let mut o = mix(c[0], mix(c[0], c[2], 0.35), step(-0.2, half.1, y));
            for i in 0..3 {
                let n = i as f32;
                let mid = 0.30 - n * 0.23 + 0.10 * (x * 2.1 + n * 2.1 + t * 0.13).sin() + 0.035 * (x * 6.3 - n + t * 0.19).sin();
                let up = mid - y;
                let band = if up < 0.0 { (up * 26.0).exp() } else { (-up * 4.2).exp() };
                let ray = 0.45 + 0.75 * noise(x * 13.0 + n * 9.0 + 0.6 * (y * 3.0).sin() + t * 0.12, t * 0.16 + n * 5.0, 7);
                let tint = mix(c[1 + i], c[1 + (i + 1) % 3], step(0.0, 0.42, up));
                o = lit(o, tint, band * ray * (0.80 - 0.13 * n));
            }
            o
        }
        Scene::Beams => {
            let mut o = c[0];
            for i in 0..3 {
                let n = i as f32;
                let (sx, sy) = ([-0.75, 0.70, 0.05][i] * half.0, -half.1 - 0.30);
                let turn = (x - sx).atan2(y - sy) + [-0.42, 0.40, 0.0][i] + 0.05 * (t * 0.13 + n * 2.0).sin();
                let fan = (-turn * turn * 9.0).exp();
                let ray = noise(turn * 11.0 + n * 7.0 + t * 0.05, t * 0.11 + n * 3.0, 11).powi(2) * 0.9 + 0.30;
                let d = far(x - sx, y - sy);
                o = lit(o, c[1 + i], fan * ray * (1.25 - 0.62 * d).max(0.10));
            }
            o
        }
        Scene::Bokeh => {
            let glow = mix(c[0], c[2], 0.30 * step(-half.1, half.1, y));
            let mut o = lit(glow, c[3], 0.25 * (-far(x + 0.5 * half.0, y + 0.3) * 2.2).exp());
            for layer in 0..3 {
                let cell = [0.17, 0.27, 0.42][layer];
                let (u, v) = (x + layer as f32 * 0.37, y + t * [0.006, 0.010, 0.015][layer]);
                let (i, j) = ((u / cell).floor() as i32, (v / cell).floor() as i32);
                for (di, dj) in (-1..2).flat_map(|a| (-1..2).map(move |b| (a, b))) {
                    let (a, b) = (i + di, j + dj);
                    let d = |n: u32| dice(a, b, n + layer as u32 * 10);
                    if d(1) < 0.42 {
                        continue;
                    }
                    let r = cell * (0.20 + 0.28 * d(2));
                    let e = far(u - (a as f32 + d(3)) * cell, v - (b as f32 + d(4)) * cell) / r;
                    let soft = [0.10, 0.18, 0.34][layer];
                    let k = (1.0 - step(1.0 - soft, 1.0 + soft, e)) * (0.65 + 0.35 * e.min(1.0).powi(4));
                    let beat = 0.75 + 0.25 * (t * (0.3 + 0.4 * d(6)) + d(7) * 6.3).sin();
                    o = lit(o, c[1 + ((d(5) * 2.999) as usize)], k * beat * [0.55, 0.36, 0.22][layer]);
                }
            }
            o
        }
        Scene::Horizon => {
            // The edge of a planet, just above where a recording ends.
            let r = 1.35;
            let d = far(x, y - (r - half.1 + 0.075)) - r;
            let side = (-(x / half.0).powi(2) * 1.1).exp();
            let mut o = add(c[0], [1.0; 3], stars(x, y, px) * step(0.0, 0.25, d) * 0.8);
            if d > 0.0 {
                o = lit(o, c[1], (-d * 7.0).exp() * (0.35 + 0.65 * side));
                o = lit(o, c[2], (-d * 26.0).exp() * (0.30 + 0.70 * side));
            } else {
                o = mix(c[0], c[1], 0.62 * (d * 7.5).exp() * (0.40 + 0.60 * side));
                o = lit(o, c[2], (d * 34.0).exp() * (0.25 + 0.75 * side) * 0.8);
            }
            lit(o, c[3], (-(d / 0.0045).powi(2)).exp() * (0.35 + 0.65 * side) + 0.35 * (-d.abs() * 90.0).exp() * side)
        }
        Scene::Waves => {
            let tone = |k: f32| { let k = k.clamp(0.0, 1.0) * 2.999; mix(c[k as usize], c[(k as usize + 1).min(3)], k.fract()) };
            let mut o = mix(tone(0.0), tone(0.16), step(-half.1, half.1, y));
            const N: usize = 7;
            for i in 0..N {
                let n = i as f32;
                let mid = half.1 * (-0.72 + 1.56 * n / (N - 1) as f32);
                let edge = mid + 0.085 * (x * (1.7 + 0.23 * n) + n * 2.4).sin() + 0.030 * (x * (4.1 - 0.3 * n) + n * 1.3).sin();
                let d = y - edge;
                if d < -0.09 {
                    continue;
                }
                // Each sheet throws a shadow on the one behind it.
                let shade = 0.30 * step(-0.09, 0.0, d);
                o = mix(o, [0.0; 3], shade * (1.0 - step(-px, px, d)));
                let own = tone((n + 1.0 + (d * 1.7).clamp(-0.4, 0.8) - 0.4) / N as f32);
                let own = lit(own, [1.0; 3], 0.10 * (-d.max(0.0) * 42.0).exp());
                o = mix(o, own, ((d + px / 2.0) / px).clamp(0.0, 1.0));
            }
            o
        }
        Scene::Dots => {
            let k = step(-1.0, 1.0, x / half.0 * 0.6 + y / half.1 * 0.6);
            let near = (-far(x - 0.80 * half.0, y + 0.85 * half.1) * 2.1).exp() + (-far(x + 0.85 * half.0, y - 0.85 * half.1) * 2.1).exp();
            let o = mix(mix(c[0], c[1], k), c[3], 0.30 * near);
            let cell = 0.032;
            let e = far((x / cell - (x / cell).round()) * cell, (y / cell - (y / cell).round()) * cell);
            let r = 0.0026 + 0.0026 * near;
            mix(o, mix(c[2], c[3], (near * 1.3).min(1.0)), ((r + px / 2.0 - e) / px).clamp(0.0, 1.0) * (0.42 + 0.58 * near).min(1.0))
        }
        Scene::Grid => {
            let near = (-far(x + 0.80 * half.0, y + 0.90 * half.1) * 1.9).exp() + 0.8 * (-far(x - 0.90 * half.0, y - 0.80 * half.1) * 2.1).exp();
            let o = mix(mix(c[0], c[1], step(-half.1, half.1, y)), c[3], 0.24 * near);
            let on = |cell: f32, w: f32| {
                let q = |v: f32| (v / cell - (v / cell).round()) * cell;
                line(q(x), w).max(line(q(y), w))
            };
            let ink = mix(c[2], c[3], near.min(1.0));
            let o = mix(o, ink, on(0.025, 0.0009) * (0.10 + 0.25 * near).min(0.5));
            let o = mix(o, ink, on(0.125, 0.0016) * (0.26 + 0.60 * near).min(0.9));
            // Little crosses of light where the thick lines meet.
            let q = |v: f32| (v / 0.125 - (v / 0.125).round()) * 0.125;
            let (a, b) = (q(x), q(y));
            let cross = (line(a, 0.0032) * step(0.012, 0.010, b.abs())).max(line(b, 0.0032) * step(0.012, 0.010, a.abs()));
            mix(o, ink, cross * (0.35 + 0.65 * near).min(1.0))
        }
        Scene::Drive => {
            let floor = 0.16;
            if y < floor {
                let k = step(-half.1, floor, y);
                let mut o = mix(c[0], mix(c[0], c[1], 0.62), k * k);
                o = lit(o, [1.0; 3], stars(x, y, px) * (1.0 - k) * 0.9);
                let (r, d) = (0.47, far(x, y - 0.02));
                o = lit(o, c[1], 0.45 * (-(d - r).max(0.0) * 6.0).exp());
                // The sun, cut into stripes towards the ground.
                let low = (y + 0.10) / 0.26;
                let gap = low > 0.0 && ((low * 6.0).fract() < 0.12 + 0.45 * low);
                if !gap {
                    o = mix(o, mix(c[2], c[1], step(-0.42, 0.14, y)), ((r - d) / px + 0.5).clamp(0.0, 1.0));
                }
                // Hills on both sides.
                let side = step(0.30 * half.0, half.0, x.abs());
                let top = floor - side * (0.05 + 0.30 * rough(x * 3.0 + 20.0, 0.0, 3)) - 0.004;
                let hill = ((y - top) / px + 0.5).clamp(0.0, 1.0);
                o = mix(o, mix(c[0], c[1], 0.10 * step(top, floor, y)), hill);
                return lit(o, c[3], line(y - top, 0.0030) * step(0.0, 0.1, side) * 0.9 + 0.25 * (-(y - top).abs() * 60.0).exp() * side);
            }
            let z = (y - floor).max(1e-4);
            let depth = 0.16 / z;
            let (u, v) = (x * depth * 3.0 + 0.5, depth * 2.6);
            // How much one pixel covers there decides how soft a line is.
            let l = |q: f32, w: f32| { let e = (q - q.round()).abs(); (1.0 - step(0.012, 0.012 + w, e)) * (0.03 / (0.012 + w)).min(1.0) };
            let g = l(u, depth * 3.0 * px * 1.5 + 0.008).max(l(v, 0.416 / (z * z) * px * 1.5 + 0.008));
            let o = mix(mix(c[0], c[1], 0.42), c[0], step(0.0, 0.16, z));
            let o = lit(o, c[1], 0.8 * (-z * 34.0).exp());
            lit(o, c[3], g * step(0.0, 0.05, z) * 0.95)
        }
        Scene::Night => {
            let k = ((y + half.1) / (2.0 * half.1)).clamp(0.0, 1.0);
            let mut o = if k < 0.5 { mix(c[0], c[1], step(0.0, 0.5, k)) } else { mix(c[1], c[2], step(0.5, 0.95, k)) };
            o = lit(o, c[3], stars(x, y, px) * (1.0 - step(0.15, 0.60, k)));
            let e = far(x - 0.80 * half.0, y + 0.74 * half.1);
            o = lit(o, c[3], 0.40 * (-(e - 0.05).max(0.0) * 9.0).exp());
            o = mix(o, c[3], ((0.052 - e) / px + 0.5).clamp(0.0, 1.0));
            for i in 0..4 {
                let n = i as f32;
                let sharp = 1.0 - (rough(x * (1.1 + 0.55 * n) + 13.0 * n + 4.0, 0.0, 21 + i as u32) * 2.0 - 1.0).abs();
                let top = half.1 * (0.20 + 0.24 * n) - (0.40 - 0.07 * n) * (sharp - 0.45);
                let own = mix(mix(c[2], c[1], 0.55), mix(c[0], [0.0; 3], 0.45), (n + 0.6) / 3.6);
                // Mist lies between the ridges.
                let own = mix(own, c[2], 0.22 * step(0.0, 0.32, y - top) * (1.0 - n / 3.5));
                o = mix(o, own, ((y - top) / px + 0.5).clamp(0.0, 1.0));
            }
            o
        }
        Scene::Contours => {
            let h = |x: f32, y: f32| noise(x * 2.3 + 5.0, y * 2.3 + 9.0, 31) * 0.75 + noise(x * 5.1, y * 5.1, 32) * 0.25;
            let v = h(x, y);
            let o = mix(c[0], c[1], v);
            let e = 0.002;
            let slope = (far(h(x + e, y) - v, h(x, y + e) - v) / e).max(0.05);
            let ring = |every: f32, w: f32| line((v / every - (v / every).round()) * every / slope, w);
            let o = mix(o, c[2], ring(0.030, 0.0013) * 0.50);
            mix(o, c[3], ring(0.150, 0.0024) * 0.90)
        }
        Scene::Grain => {
            let blob = |cx: f32, cy: f32, r: f32| (-(far(x - cx * half.0, y - cy * half.1) / r).powi(2)).exp();
            let mut o = mix(c[0], c[1], blob(0.95, -0.7, 0.62));
            o = mix(o, c[2], blob(-0.9, 0.95, 0.60));
            o = mix(o, c[3], blob(-0.45, -1.05, 0.42) * 0.8);
            o = mix(o, c[1], blob(0.45, 1.15, 0.36) * 0.6);
            // Speckles of one size at every resolution.
            let q = 1080.0;
            let g = noise(x * q * 0.55, y * q * 0.55, 41) - 0.5;
            std::array::from_fn(|i| { let r = o[i].max(0.0).sqrt(); (r + g * 0.17 * (0.35 + 0.65 * (1.0 - (2.0 * r - 1.0).abs()))).max(0.0).powi(2) })
        }
        Scene::Crystal => {
            // Triangles between points that are pushed off a regular grid.
            let cell = 0.20;
            let (gx, gy) = (x / cell + 40.0, y / cell + 40.0);
            let p = |i: i32, j: i32| (i as f32 + 0.72 * (dice(i, j, 51) - 0.5), j as f32 + 0.72 * (dice(i, j, 52) - 0.5));
            let (i0, j0) = (gx.floor() as i32, gy.floor() as i32);
            for (i, j) in (-1..2).flat_map(|a| (-1..2).map(move |b| (i0 + a, j0 + b))) {
                let (a, b, d, e) = (p(i, j), p(i + 1, j), p(i, j + 1), p(i + 1, j + 1));
                for (n, tri) in [[a, b, d], [b, e, d]].into_iter().enumerate() {
                    let side = |p: (f32, f32), q: (f32, f32)| (q.0 - p.0) * (gy - p.1) - (q.1 - p.1) * (gx - p.0);
                    let s = [side(tri[0], tri[1]), side(tri[1], tri[2]), side(tri[2], tri[0])];
                    if s.iter().all(|v| *v >= 0.0) {
                        let (mx, my) = ((tri[0].0 + tri[1].0 + tri[2].0) / 3.0, (tri[0].1 + tri[1].1 + tri[2].1) / 3.0);
                        let (u, v) = (((mx - 40.0) * cell / half.0 + 1.0) / 2.0, ((my - 40.0) * cell / half.1 + 1.0) / 2.0);
                        let (u, v) = (u.clamp(0.0, 1.0), v.clamp(0.0, 1.0));
                        let o = mix(mix(c[0], c[1], u), mix(c[2], c[3], u), v * 0.85);
                        let k = dice(i * 2 + n as i32, j, 53) + 0.25 * (gx - mx + my - gy);
                        return if k > 0.5 { lit(o, [1.0; 3], (k - 0.5) * 0.36) } else { mix(o, [0.0; 3], (0.5 - k) * 0.75) };
                    }
                }
            }
            c[0]
        }
        Scene::Rings => {
            let d = far(x - 0.92 * half.0, y - 0.95 * half.1);
            let every = 0.165;
            let tone = |n: f32| { let k = (n / 11.0).clamp(0.0, 1.0) * 2.999; mix(c[k as usize], c[(k as usize + 1).min(3)], k.fract()) };
            let n = (d / every).floor();
            let k = d / every - n;
            // The inner sheet lies on top and darkens the next one along its edge.
            let own = mix(tone(n), [0.0; 3], 0.34 * (-k * every * 34.0).exp());
            let own = lit(own, [1.0; 3], 0.10 * step(0.93, 1.0, k));
            mix(own, mix(tone(n + 1.0), [0.0; 3], 0.34), ((k - 1.0) * every / px + 0.5).clamp(0.0, 1.0))
        }
        Scene::Shapes => {
            let cell = 0.165;
            let (i, j) = ((x / cell).floor() as i32, (y / cell).floor() as i32);
            let mut o = c[0];
            for (a, b) in (-1..2).flat_map(|a| (-1..2).map(move |b| (i + a, j + b))) {
                let d = |n: u32| dice(a, b, 60 + n);
                let r = cell * (0.13 + 0.12 * d(1));
                let (u, v) = (x - (a as f32 + 0.30 + 0.40 * d(2)) * cell, y - (b as f32 + 0.30 + 0.40 * d(3)) * cell);
                let (sin, cos) = (d(4) * 6.283).sin_cos();
                let (u, v) = (u * cos + v * sin, v * cos - u * sin);
                let thick = r * 0.34;
                // How far outside the shape.
                let e = match (d(5) * 6.999) as u32 {
                    0 => far(u, v) - r * 0.8,
                    1 => (far(u, v) - r * 0.8).abs() - thick / 2.0,
                    2 => (v - r * 0.5).max(u.abs() * 0.866 - v * 0.5 - r * 0.5),
                    3 => (u.abs().max(v.abs()) - r * 0.7).abs() - thick / 2.0,
                    4 => (u.abs() - thick / 2.0).max(v.abs() - r).min((v.abs() - thick / 2.0).max(u.abs() - r)),
                    5 => far((u.abs() - r * 0.9).max(0.0), v) - thick / 2.0,
                    _ => ((v - r * 0.32 * (u / r * 5.0).sin()).abs() * 0.6 - thick * 0.36).max(u.abs() - r * 1.35),
                };
                o = mix(o, c[1 + (d(6) * 2.999) as usize], (0.5 - e / px).clamp(0.0, 1.0));
            }
            o
        }
        Scene::Comic => {
            // Rays from the middle, and dots that grow towards two corners.
            let ray = (y.atan2(x) / std::f32::consts::TAU * 28.0).rem_euclid(1.0);
            let soft = (px * 28.0 / 6.283 / far(x, y).max(0.02)).min(0.5);
            let on = step(0.0, soft, ray) * (1.0 - step(0.5, 0.5 + soft, ray));
            let o = mix(c[0], c[2], on * 0.75);
            let cell = 0.034;
            let (u, v) = ((x + y) * 0.7071 / cell, (y - x) * 0.7071 / cell);
            let e = far(u - u.round(), v - v.round()) * cell;
            let k = (x / half.0 * 0.5 + y / half.1 * 0.5).abs() * (if x / half.0 + y / half.1 > 0.0 { 1.0 } else { 0.92 });
            let r = cell * 0.74 * step(0.30, 1.10, k);
            let ink = if x / half.0 + y / half.1 > 0.0 { c[3] } else { c[1] };
            mix(o, ink, if r < px * 0.2 { 0.0 } else { ((r - e) / px + 0.5).clamp(0.0, 1.0) })
        }
    }
}

/// The scene as rows of R, G, B, 255.
pub fn draw(s: Scene, colors: [[u8; 3]; 4], t: f64, w: usize, h: usize) -> Vec<u8> {
    let u = w.min(h) as f32;
    let half = (w as f32 / u / 2.0, h as f32 / u / 2.0);
    // Colours are mixed as light, which keeps the middle between two of them bright.
    let c = colors.map(|c| c.map(|v| (v as f32 / 255.0).powi(2)));
    let mut px = vec![255u8; w * h * 4];
    px.par_chunks_mut(w * 4).enumerate().for_each(|(j, row)| {
        for (i, o) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let (x, y) = ((i as f32 + 0.5) / u - half.0, (j as f32 + 0.5) / u - half.1);
            let v = at(s, &c, x, y, t as f32, 1.0 / u, half);
            // A little noise hides steps in soft colours.
            let n = dice(i as i32, j as i32, 99);
            for k in 0..3 {
                o[k] = (v[k].clamp(0.0, 1.0).sqrt() * 255.0 + n).min(255.0) as u8;
            }
        }
    });
    px
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn scenes_fill_every_shape_and_size() {
        for (n, s, c) in SCENES {
            let mean = |p: &[u8]| -> V3 { std::array::from_fn(|k| p.chunks(4).map(|c| c[k] as f32).sum::<f32>() / (p.len() / 4) as f32) };
            let (a, b) = (draw(s, c, 0.0, 192, 108), draw(s, c, 0.0, 768, 432));
            let (ma, mb) = (mean(&a), mean(&b));
            // The small picture in the panel shows what the video gets.
            assert!((0..3).all(|k| (ma[k] - mb[k]).abs() < 8.0), "{n}: {ma:?} {mb:?}");
            let range = |k: usize| b.chunks(4).fold((255, 0), |r: (u8, u8), c| (r.0.min(c[k]), r.1.max(c[k])));
            assert!((0..3).any(|k| range(k).1 - range(k).0 > 25), "{n} is flat");
            assert_eq!(draw(s, c, 3.0, 108, 192).len(), 108 * 192 * 4);
            // Moving ones go on gently: no jump from one frame to the next.
            if s.moves() {
                let (p, q) = (draw(s, c, 60.0, 192, 108), draw(s, c, 60.0 + 1.0 / 30.0, 192, 108));
                let most = p.iter().zip(&q).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
                assert!(most <= 12, "{n} jumps by {most}");
                assert_ne!(p, draw(s, c, 64.0, 192, 108));
            }
        }
    }
}
