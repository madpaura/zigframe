//! What happens between two clips. Every effect is a formula that says, for one place of the picture, how much of
//! which clip is seen there and from where. `joins.wgsl` holds the same formulas for the graphics card.
use crate::media::Yuv;
use crate::paint;
use crate::project::*;
use crate::scale::{RectF, blit};
use egui::{Vec2, vec2};
use rayon::prelude::*;
use std::f32::consts::PI;

/// What the panel and the timeline say about an effect.
pub struct About {
    pub how: Join,
    pub name: &'static str,
    /// Where it goes unless told otherwise. None for effects without a direction.
    pub way: Option<Way>,
}
const fn a(how: Join, name: &'static str) -> About {
    About { how, name, way: None }
}
const fn to(how: Join, name: &'static str, way: Way) -> About {
    About { how, name, way: Some(way) }
}
/// Every effect in the order of the panel.
pub const GROUPS: [(&str, &[About]); 6] = [
    ("Soft", &[a(Join::Dissolve, "Dissolve"), a(Join::Blur, "Blur"), a(Join::Black, "Through black"), a(Join::Flash, "Flash"), a(Join::Ink, "Ink"), a(Join::Leak, "Light leak")]),
    (
        "Moves",
        &[to(Join::Slide, "Slide", Way::Left), to(Join::Cover, "Cover", Way::Left), to(Join::Reveal, "Reveal", Way::Left), to(Join::Whip, "Whip pan", Way::Left), to(Join::Drop, "Drop in", Way::Down), to(Join::Slices, "Slices", Way::Left), a(Join::Glide, "Glide")],
    ),
    ("Zooms", &[a(Join::Zoom, "Zoom in"), a(Join::Pull, "Zoom out"), a(Join::Spin, "Spin"), a(Join::Pop, "Pop up"), a(Join::Shrink, "Shrink away")]),
    (
        "Shapes",
        &[to(Join::Wipe, "Wipe", Way::Right), to(Join::Split, "Split", Way::Right), a(Join::Circle, "Circle"), a(Join::Diamond, "Diamond"), a(Join::Clock, "Clock"), to(Join::Blinds, "Blinds", Way::Right), a(Join::Tiles, "Tiles")],
    ),
    ("In space", &[to(Join::Cube, "Cube", Way::Left), to(Join::Flip, "Flip", Way::Left), to(Join::Page, "Page turn", Way::Left), to(Join::Doors, "Doors", Way::Right)]),
    ("Special", &[a(Join::Pixels, "Pixels"), a(Join::Glitch, "Glitch"), a(Join::Ripple, "Ripple"), a(Join::Swirl, "Swirl"), a(Join::Burn, "Film burn")]),
];
pub fn about(how: Join) -> &'static About {
    const CUT: About = a(Join::Cut, "Cut");
    GROUPS.iter().flat_map(|g| g.1).find(|x| x.how == how).unwrap_or(&CUT)
}

/// One moment of one transition.
#[derive(Clone, Copy, Debug)]
pub struct Turn {
    pub how: Join,
    pub way: Option<Way>,
    /// How far along, from 0 to 1.
    pub k: f64,
    /// How much of the transition passes while the shutter is open. Zero for a sharp picture.
    pub open: f64,
}
/// The numbers that both sides work with. Lengths are in heights of the picture, places are counted from its middle.
#[derive(Clone, Copy)]
pub struct Plan {
    pub id: u32,
    pub k: f32,
    /// The direction of movement, which the formulas see as "to the right".
    pub dir: Vec2,
    /// Half the size of the picture, along and across the movement.
    pub half: Vec2,
    /// The size of a pixel.
    pub px: f32,
    pub taps: u32,
    pub open: f32,
    /// Wide blurs are drawn this many times smaller.
    pub less: usize,
    /// Fire and light, as Y, U, V.
    pub glow: [[f32; 3]; 2],
}
impl Turn {
    pub fn new(how: Join, k: f64) -> Turn {
        Turn { how, way: None, k, open: 0.0 }
    }
    pub fn plan(&self, w: usize, h: usize) -> Plan {
        let k = self.k.clamp(0.0, 1.0) as f32;
        let dir = match self.way.or(about(self.how).way).unwrap_or(Way::Right) {
            Way::Left => vec2(-1.0, 0.0),
            Way::Right => vec2(1.0, 0.0),
            Way::Up => vec2(0.0, -1.0),
            Way::Down => vec2(0.0, 1.0),
        };
        let wide = w as f32 / h as f32 / 2.0;
        let half = if dir.y == 0.0 { vec2(wide, 0.5) } else { vec2(0.5, wide) };
        // Fast moves are always smeared; they would flicker otherwise.
        let (open, taps) = match self.how {
            Join::Whip => (0.09, 16),
            Join::Spin => (0.07, 10),
            Join::Pull | Join::Zoom => (0.05f32.max(self.open as f32), 8),
            _ if self.open > 0.0 && moves(self.how) => {
                // As many as it takes to leave no steps of more than a few pixels.
                let far = 6.0 * k * (1.0 - k) * self.open as f32 * wide * 2.0 * h as f32;
                (self.open as f32, if self.how == Join::Drop { 8 } else { (far / 3.0).ceil().clamp(1.0, 8.0) as u32 })
            }
            _ => (0.0, 1),
        };
        // How far something moves meanwhile, in pixels.
        let far = h as f32
            * match self.how {
                Join::Blur => blur_size(k) * 0.35,
                Join::Whip => (hard(k + 0.02) - hard(k - 0.02)) / 0.04 * open * half.x * 6.0 / taps as f32 * 2.0,
                Join::Spin => 15.0 * k.min(1.0 - k).powi(2) * open / taps as f32 * half.length() * 1.5,
                _ => 0.0,
            };
        let less = if far > 12.0 { 4 } else if far > 4.0 { 2 } else { 1 };
        Plan { id: self.how as u32, k, dir, half, px: less as f32 / h as f32, taps, open, less, glow: [[255, 122, 30], [255, 226, 170]].map(|c| paint::yuv(c).map(|v| v / 255.0)) }
    }
}
/// Transitions in which a picture travels.
pub fn moves(how: Join) -> bool {
    matches!(how, Join::Slide | Join::Cover | Join::Reveal | Join::Whip | Join::Drop | Join::Slices | Join::Zoom | Join::Pull | Join::Spin | Join::Cube | Join::Flip | Join::Doors)
}

type C = [f32; 3];
const BLACK: C = [16.0 / 255.0, 128.0 / 255.0, 128.0 / 255.0];
#[inline]
fn mix(a: C, b: C, k: f32) -> C {
    [a[0] + (b[0] - a[0]) * k, a[1] + (b[1] - a[1]) * k, a[2] + (b[2] - a[2]) * k]
}
/// One picture lying on another; only what is seen is worked out.
#[inline]
fn over(low: &impl Fn() -> C, high: &impl Fn() -> C, m: f32) -> C {
    if m <= 0.0 { low() } else if m >= 1.0 { high() } else { mix(low(), high(), m) }
}
#[inline]
fn dim(c: C, l: f32) -> C {
    mix(BLACK, c, l)
}
fn lerp(a: f32, b: f32, k: f32) -> f32 {
    a + (b - a) * k
}
fn unit(x: f32) -> f32 {
    x.clamp(0.0, 1.0)
}
fn soft(x: f32) -> f32 {
    x * x * (3.0 - 2.0 * x)
}
fn step(a: f32, b: f32, x: f32) -> f32 {
    soft(unit((x - a) / (b - a)))
}
/// Slow, very fast, slow.
fn hard(k: f32) -> f32 {
    if k < 0.5 { 8.0 * k * k * k * k } else { 1.0 - 8.0 * (1.0 - k).powi(4) }
}
fn blur_size(k: f32) -> f32 {
    0.07 * (PI * k).sin()
}
fn hash(x: i32, y: i32) -> f32 {
    let mut h = (x as u32).wrapping_mul(374761393).wrapping_add((y as u32).wrapping_mul(668265263));
    h = (h ^ (h >> 13)).wrapping_mul(1274126177);
    h ^= h >> 16;
    (h & 0xffffff) as f32 / 16777216.0
}
fn cloud(p: Vec2) -> f32 {
    let i = p.floor();
    let f = p - i;
    let (x, y) = (i.x as i32, i.y as i32);
    let s = vec2(soft(f.x), soft(f.y));
    lerp(lerp(hash(x, y), hash(x + 1, y), s.x), lerp(hash(x, y + 1), hash(x + 1, y + 1), s.x), s.y)
}
/// Uneven patches, from 0 to 1.
fn patches(p: Vec2) -> f32 {
    let n = cloud(p * 3.0 + vec2(7.0, 3.0)) * 0.55 + cloud(p * 7.0 + vec2(1.0, 9.0)) * 0.3 + cloud(p * 17.0) * 0.15;
    unit((n - 0.18) / 0.64)
}
/// Back into the picture, as if there were mirrors at its edges.
fn fold(x: f32, h: f32) -> f32 {
    let m = (x + h).rem_euclid(4.0 * h);
    if m > 2.0 * h { 3.0 * h - m } else { m - h }
}
fn turned(q: Vec2, (s, c): (f32, f32)) -> Vec2 {
    vec2(q.x * c - q.y * s, q.x * s + q.y * c)
}
/// What is the same for the whole picture at one moment, so that it is worked out once.
struct Now {
    k: f32,
    e: f32,
    up: f32,
    hard: f32,
    /// Sine and cosine of the angles that an effect needs.
    turns: [(f32, f32); 2],
    disc: [Vec2; 24],
}
/// How the edge of a turning page leans.
const LEAN: f32 = -0.28;
impl Now {
    fn new(how: Join, k: f32) -> Now {
        let (e, j) = (soft(k), 1.0 - k);
        let turns = match how {
            Join::Spin => [-5.0 * k * k * k, 5.0 * j * j * j],
            Join::Cube => [e * PI / 2.0, (e - 1.0) * PI / 2.0],
            Join::Flip => [PI * (e - (e >= 0.5) as u32 as f32); 2],
            Join::Page => [LEAN, -LEAN],
            _ => [0.0; 2],
        };
        let disc = std::array::from_fn(|i| ((i as f32 + 0.5) / 24.0).sqrt() * vec2((i as f32 * 2.399963).cos(), (i as f32 * 2.399963).sin()));
        Now { k, e, up: (PI * k).sin(), hard: hard(k), turns: turns.map(f32::sin_cos), disc }
    }
}
impl Plan {
    /// 1 inside, 0 outside, with a smooth edge a pixel wide. `d` is how far inside.
    #[inline]
    fn edge(&self, d: f32) -> f32 {
        unit(d / self.px + 0.5)
    }
    fn inside(&self, s: Vec2) -> f32 {
        self.edge((self.half.x - s.x.abs()).min(self.half.y - s.y.abs()))
    }
    fn mirror(&self, s: Vec2) -> Vec2 {
        vec2(fold(s.x, self.half.x), fold(s.y, self.half.y))
    }
    /// The place on a side of a turning body that is seen at q, and how much light falls on it. `off` is its distance
    /// from the axis.
    fn face(&self, q: Vec2, (sin, cos): (f32, f32), off: f32, away: f32) -> Option<(Vec2, f32)> {
        const EYE: f32 = 2.2;
        let (nx, nz) = (sin, -cos);
        let r = q.x * nx + EYE * nz;
        let t = (off + (EYE + off + away) * nz) / r;
        (nz < -1e-3 && r < 0.0 && t > 0.0).then(|| (vec2(-q.x * t * nz + (EYE * t - EYE - off - away) * nx, q.y * t), -nz))
    }

    /// The picture at q. `get(false, …)` is the old clip and `get(true, …)` the new one; both hold their edge outside.
    fn at(&self, how: Join, now: &Now, q: Vec2, get: &impl Fn(bool, Vec2) -> C) -> C {
        let (a, b) = (|s| get(false, s), |s| get(true, s));
        let Vec2 { x: hx, y: hy } = self.half;
        let Now { k, e, up, .. } = *now;
        let along = |x: f32| vec2(q.x + x, q.y);
        // Most places show only one of the clips, and the other one is not looked at.
        let both = |x: Vec2, y: Vec2, m: f32| if m <= 0.0 { a(x) } else if m >= 1.0 { b(y) } else { mix(a(x), b(y), m) };
        match how {
            Join::Cut | Join::Glide | Join::Dissolve | Join::Flash => both(q, q, e),
            Join::Black => if k < 0.5 { dim(a(q), 1.0 - soft(2.0 * k)) } else { dim(b(q), soft(2.0 * k - 1.0)) },
            Join::Blur => {
                let r = blur_size(k);
                let (mut x, mut y) = ([0.0; 3], [0.0; 3]);
                let m = unit(k * 2.0 - 0.5);
                for i in 0..24 {
                    let s = q + r * now.disc[i];
                    if m < 1.0 {
                        let c = a(s);
                        (0..3).for_each(|n| x[n] += c[n] / 24.0);
                    }
                    if m > 0.0 {
                        let c = b(s);
                        (0..3).for_each(|n| y[n] += c[n] / 24.0);
                    }
                }
                mix(x, y, m)
            }
            Join::Ink => both(q, q, step(0.0, 1.0, (e * 1.2 - patches(q)) / 0.2)),
            Join::Burn => {
                let d = e * 1.5 - 0.25 - patches(q);
                let c = dim(if d < 0.0 { a(q) } else { b(q) }, if d < 0.0 { unit(1.0 - step(-0.16, -0.03, d) * 0.85) } else { 1.0 });
                let heat = (-(d / 0.045).powi(2)).exp() * step(0.0, 0.08, k) * step(1.0, 0.92, k);
                mix(mix(c, self.glow[0], unit(heat * 1.3)), self.glow[1], unit(heat * 2.0 - 1.1))
            }
            Join::Leak => {
                let c = both(q, q, step(0.3, 0.7, k));
                let t = up;
                let spot = |x: f32, y: f32, r: f32| (-(q - vec2(x, y)).length_sq() / (r * r)).exp();
                let g = t * (spot(lerp(-hx * 1.3, hx * 0.9, k), -0.25, 0.6) * 0.95 + spot(lerp(hx * 1.2, -hx * 0.3, k), 0.4, 0.45) * 0.65);
                mix(mix(c, self.glow[0], unit(g * 0.95)), self.glow[1], unit(g * 1.5 - 0.5))
            }
            Join::Slide => {
                let s = 2.0 * hx * e;
                both(along(-s), along(2.0 * hx - s), self.edge(s - hx - q.x))
            }
            Join::Cover => {
                let d = q.x + hx - 2.0 * hx * e;
                let shade = 1.0 - 0.3 * e - 0.45 * (-d.max(0.0) / 0.09).exp() * unit(k * 12.0);
                over(&|| dim(a(along(-0.3 * hx * e)), shade), &|| b(along(2.0 * hx * (1.0 - e))), self.edge(-d))
            }
            Join::Reveal => {
                let d = q.x + hx - 2.0 * hx * e;
                let shade = 0.7 + 0.3 * e - 0.45 * (-(-d).max(0.0) / 0.09).exp() * unit((1.0 - k) * 12.0);
                over(&|| dim(b(q), shade), &|| a(along(-2.0 * hx * e)), self.edge(d))
            }
            Join::Whip => {
                // The old clip, its mirror picture, the mirror picture of the new clip, the new clip.
                let x = q.x + hx - 6.0 * hx * now.hard;
                let n = (x / (2.0 * hx)).floor().clamp(-3.0, 0.0);
                let s = x - n * 2.0 * hx - hx;
                get(n < -1.5, vec2(if n == -1.0 || n == -2.0 { -s } else { s }, q.y))
            }
            Join::Drop => {
                let t = k * 2.75;
                let y = if t < 1.0 { t * t } else if t < 2.0 { (t - 1.5) * (t - 1.5) + 0.75 } else if t < 2.5 { (t - 2.25) * (t - 2.25) + 0.9375 } else { (t - 2.625) * (t - 2.625) + 0.984375 };
                let high = 2.0 * hx * (1.0 - y);
                over(&|| dim(a(q), 1.0 - 0.5 * unit(k * 3.0)), &|| b(along(high)), self.edge(hx - high - q.x))
            }
            Join::Slices => {
                let n = ((q.y + hy) / (2.0 * hy) * 6.0).floor().clamp(0.0, 5.0);
                let t = soft(unit(k * 1.35 - n * 0.07));
                let s = vec2(q.x - if n as i32 % 2 == 0 { 2.0 } else { -2.0 } * hx * t, q.y);
                over(&|| dim(b(q), 0.6 + 0.4 * e), &|| a(s), self.edge(hx - s.x.abs()))
            }
            Join::Zoom => both(q / (1.0 + 1.6 * k * k), q / (1.0 + 0.8 * (1.0 - k) * (1.0 - k)), step(0.3, 0.7, k)),
            Join::Pull => both(self.mirror(q * (1.0 + 1.6 * k * k)), self.mirror(q / (1.0 + 1.6 * (1.0 - k) * (1.0 - k))), step(0.35, 0.65, k)),
            Join::Spin => {
                let z = 1.0 + 0.5 * up;
                both(self.mirror(turned(q, now.turns[0]) / z), self.mirror(turned(q, now.turns[1]) / z), step(0.42, 0.58, k))
            }
            Join::Pop | Join::Shrink => {
                let grow = how == Join::Pop;
                let t = if grow { k - 1.0 } else { k };
                let z = if grow { 1.0 + 2.5 * t * t * t + 1.5 * t * t } else { 1.0 - 2.5 * t * t * t + 1.5 * t * t };
                let z = z.max(1e-3);
                let s = q / z;
                // Rounded corners that vanish at full size.
                let r = 0.06 * unit((1.0 - z) * 6.0);
                let g = vec2(s.x.abs() - hx + r, s.y.abs() - hy + r);
                let d = (g.max(Vec2::ZERO).length() + g.x.max(g.y).min(0.0) - r) * z;
                let shade = 1.0 - 0.4 * (-d.max(0.0) / 0.06).exp() * unit((1.0 - z) * 8.0);
                let low = || if grow { dim(a(q), 1.0 - 0.45 * unit(k * 3.0)) } else { dim(b(q), 1.0 - 0.45 * unit(3.0 - k * 3.0)) };
                over(&|| dim(low(), shade), &|| get(grow, s), self.edge(-d))
            }
            Join::Wipe => {
                let w = 0.16 * hx;
                both(q, q, unit((e * (2.0 * hx + w) - w / 2.0 - hx - q.x) / w + 0.5))
            }
            Join::Split => both(q, q, self.edge(hx * e * 1.01 - q.x.abs())),
            Join::Circle => both(q, q, self.edge(self.half.length() * e * 1.01 - q.length())),
            Join::Diamond => both(q, q, self.edge(((hx + hy) * e * 1.01 - q.x.abs() - q.y.abs()) * 0.7071)),
            Join::Clock => {
                let turn = (q.x.atan2(-q.y) / (2.0 * PI) + 1.0).fract();
                both(q, q, self.edge((e * 1.01 - turn) * 2.0 * PI * q.length().max(self.px)))
            }
            Join::Blinds => {
                let x = (q.x + hx) / (2.0 * hx) * 8.0;
                let n = x.floor().clamp(0.0, 7.0);
                let t = soft(unit(k * 1.5 - n * 0.07));
                both(q, q, self.edge((t * 1.02 - (x - n)) * hx / 4.0))
            }
            Join::Tiles => {
                let c = (q * 6.0).floor();
                let f = q * 6.0 - c - vec2(0.5, 0.5);
                let t = soft(unit(k * 1.8 - hash(c.x as i32, c.y as i32) * 0.8));
                both(q, q, self.edge((t * 0.52 - f.x.abs().max(f.y.abs())) / 6.0))
            }
            Join::Doors => {
                let s = hx * e;
                over(&|| dim(b(q / (1.25 - 0.25 * e)), 0.45 + 0.55 * e), &|| a(vec2(q.x - q.x.signum() * s, q.y)), self.edge(q.x.abs() - s))
            }
            Join::Cube => {
                let away = 0.55 * up;
                let mut c = BLACK;
                for (new, angle) in [(false, now.turns[0]), (true, now.turns[1])] {
                    if let Some((s, l)) = self.face(q, angle, hx, away) {
                        c = mix(c, dim(get(new, s), 0.35 + 0.65 * l), self.inside(s));
                    }
                }
                c
            }
            Join::Flip => {
                let new = e >= 0.5;
                match self.face(q, now.turns[0], 0.0, 0.7 * up) {
                    Some((s, l)) => mix(BLACK, dim(get(new, s), 0.4 + 0.6 * l), self.inside(s)),
                    None => BLACK,
                }
            }
            Join::Page => {
                const R: f32 = 0.11;
                let [lean, back_] = now.turns;
                let p = turned(q, back_);
                let wide = hx * lean.1 + hy * lean.0.abs();
                let c = lerp(-wide - R, wide + R + 0.35, e);
                // From the unrolled page back to the picture.
                let from = |x: f32| turned(vec2(x, p.y), lean);
                let back = |s: Vec2, l: f32| dim(mix(a(s), [0.86, BLACK[1], BLACK[2]], 0.82), l);
                let d = c - p.x;
                let bare = |far: f32| dim(b(q), 1.0 - 0.5 * (-far.max(0.0) / 0.12).exp());
                if d > R {
                    return bare(d - R);
                }
                if d < 0.0 {
                    let s = from(c + d - PI * R);
                    let on = self.inside(s);
                    // The page that has rolled over throws a shadow on what still lies flat.
                    let far = (s.x.abs() - hx).max(s.y.abs() - hy).max(0.0);
                    return mix(dim(a(q), 1.0 - 0.4 * (-far / 0.07).exp()), back(s, 0.94), on);
                }
                let t = (d / R).asin();
                let (up, low) = (from(c - R * (PI - t)), from(c - R * t));
                let under = mix(bare(0.0), dim(a(low), 1.0 - 0.45 * (d / R)), self.inside(low));
                mix(under, back(up, 0.94 - 0.4 * (d / R).powi(2)), self.inside(up))
            }
            Join::Pixels => {
                let size = 0.09 * up;
                let new = step(0.35, 0.65, k);
                if size < 3.0 * self.px {
                    return both(q, q, new);
                }
                let mut c = [0.0; 3];
                for i in 0..4 {
                    let s = ((q / size).floor() + vec2(0.25, 0.25) + vec2((i & 1) as f32, (i >> 1) as f32) * 0.5) * size;
                    let m = both(s, s, new);
                    (0..3).for_each(|n| c[n] += m[n] / 4.0);
                }
                c
            }
            Join::Glitch => {
                let slot = (k * 14.0).floor() as i32;
                let t = up;
                let band = (q.y * 22.0 + hash(slot, 5) * 3.0).floor() as i32;
                let wild = hash(band, slot * 3 + 1);
                let push = if wild > 0.55 { (hash(band, slot * 3 + 2) - 0.5) * 0.5 * t } else { 0.0 };
                let new = hash(band / 3 + 40, slot * 3 + 3) < step(0.15, 0.85, k);
                let s = along(push);
                // The colours come loose from the picture.
                let (light, tint) = (get(new, s), get(new, s + vec2(0.03 * t * (0.4 + wild), 0.0)));
                let line = 1.0 - 0.25 * t * (((q.y * 90.0).floor() as i32) & 1) as f32;
                [BLACK[0] + (light[0] - BLACK[0]) * line, tint[1], tint[2]]
            }
            Join::Ripple => {
                let d = q.length().max(1e-4);
                let s = self.mirror(q + q / d * (d * 38.0 - k * 22.0).sin() * 0.035 * up);
                both(s, s, step(0.2, 0.8, k))
            }
            Join::Swirl => {
                let near = unit(1.0 - q.length() / self.half.length());
                let s = self.mirror(turned(q, (up * up * 4.5 * near * near).sin_cos()));
                both(s, s, step(0.3, 0.7, k))
            }
        }
    }
    /// The moments to draw while the shutter is open.
    fn moments(&self, how: Join) -> Vec<Now> {
        (0..self.taps).map(|i| Now::new(how, unit(self.k + ((i as f32 + 0.5) / self.taps as f32 - 0.5) * self.open))).collect()
    }
    /// All of them together.
    #[inline]
    fn seen(&self, how: Join, moments: &[Now], q: Vec2, get: &impl Fn(bool, Vec2) -> C) -> C {
        if let [one] = moments {
            return self.at(how, one, q, get);
        }
        let mut c = [0.0; 3];
        for m in moments {
            let v = self.at(how, m, q, get);
            (0..3).for_each(|n| c[n] += v[n]);
        }
        c.map(|v| v / moments.len() as f32)
    }
}

/// Reads between four neighbours; outside, the edge goes on.
#[inline]
fn read(p: &[u8], w: usize, h: usize, x: f32, y: f32) -> f32 {
    let (x, y) = ((x - 0.5).clamp(0.0, (w - 1) as f32), (y - 0.5).clamp(0.0, (h - 1) as f32));
    let (i, j) = (x as usize, y as usize);
    let (u, v) = (x - i as f32, y - j as f32);
    let (i1, j1) = ((i + 1).min(w - 1), (j + 1).min(h - 1) * w);
    let j = j * w;
    let g = |n: usize| p[n] as f32;
    lerp(lerp(g(j + i), g(j + i1), u), lerp(g(j1 + i), g(j1 + i1), u), v) / 255.0
}

/// Draws one moment on the processor.
pub fn draw(turn: &Turn, a: Yuv, b: Yuv) -> Yuv {
    let (w, h) = (a.w, a.h);
    let p = turn.plan(w, h);
    if p.less > 1 {
        let all = |f: &Yuv| RectF::new(0.0, 0.0, f.w as f64, f.h as f64);
        let small = |f: &Yuv| {
            let mut o = Yuv::new((w / p.less).max(2) & !1, (h / p.less).max(2) & !1);
            let to = all(&o);
            blit(&f.view(), all(f), &mut o, to, 0.0, false);
            o
        };
        let (x, y) = rayon::join(|| small(&a), || small(&b));
        let s = paint_all(turn.how, &p, &x, &y);
        let mut o = Yuv::new(w, h);
        let to = all(&o);
        blit(&s.view(), all(&s), &mut o, to, 0.0, false);
        return o;
    }
    paint_all(turn.how, &p, &a, &b)
}
fn paint_all(how: Join, p: &Plan, a: &Yuv, b: &Yuv) -> Yuv {
    let (w, h) = (a.w, a.h);
    let mut o = Yuv::new(w, h);
    let moments = p.moments(how);
    let (tall, mid) = (h as f32, vec2(w as f32, h as f32) / 2.0);
    let (dx, dy) = (p.dir.x, p.dir.y);
    // From pixels to the formulas and back.
    let place = |x: f32, y: f32| {
        let q = (vec2(x, y) - mid) / tall;
        vec2(q.x * dx + q.y * dy, q.y * dx - q.x * dy)
    };
    let back = |s: Vec2| vec2(s.x * dx - s.y * dy, s.x * dy + s.y * dx) * tall + mid;
    let byte = |v: f32| (v * 255.0 + 0.5) as u8;
    let light = |new: bool, s: Vec2| {
        let s = back(s);
        [read(if new { &b.y } else { &a.y }, w, h, s.x, s.y), 0.0, 0.0]
    };
    let tint = |new: bool, s: Vec2| {
        let s = back(s) / 2.0;
        let f = if new { b } else { a };
        [0.0, read(&f.u, w / 2, h / 2, s.x, s.y), read(&f.v, w / 2, h / 2, s.x, s.y)]
    };
    o.y.par_chunks_mut(w).enumerate().for_each(|(j, row)| {
        for (i, v) in row.iter_mut().enumerate() {
            *v = byte(p.seen(how, &moments, place(i as f32 + 0.5, j as f32 + 0.5), &light)[0]);
        }
    });
    o.u.par_chunks_mut(w / 2).zip(o.v.par_chunks_mut(w / 2)).enumerate().for_each(|(j, (u, v))| {
        for (i, (u, v)) in u.iter_mut().zip(v).enumerate() {
            let c = p.seen(how, &moments, place(i as f32 * 2.0 + 1.0, j as f32 * 2.0 + 1.0), &tint);
            (*u, *v) = (byte(c[1]), byte(c[2]));
        }
    });
    o
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two pictures that look nothing alike.
    pub fn pair(w: usize, h: usize) -> (Yuv, Yuv) {
        let (mut a, mut b) = (Yuv::new(w, h), Yuv::new(w, h));
        for y in 0..h {
            for x in 0..w {
                a.y[y * w + x] = (40 + x * 90 / w + if (x / 16 + y / 16) % 2 == 0 { 40 } else { 0 }) as u8;
                b.y[y * w + x] = (235 - y * 90 / h - if x / 24 % 2 == 0 { 30 } else { 0 }) as u8;
            }
        }
        (a.u.fill(170), a.v.fill(90), b.u.fill(90), b.v.fill(170));
        (a, b)
    }
    fn every() -> impl Iterator<Item = &'static About> {
        GROUPS.iter().flat_map(|g| g.1).filter(|x| x.how != Join::Glide)
    }

    #[test]
    fn begins_with_the_old_clip_and_ends_with_the_new_one() {
        let (a, b) = pair(320, 180);
        for x in every() {
            for way in if x.way.is_some() { vec![Way::Left, Way::Right, Way::Up, Way::Down] } else { vec![Way::Right] } {
                let at = |k| crate::effects::join(&Turn { how: x.how, way: Some(way), k, open: 0.0 }, a.clone(), b.clone());
                let (first, last) = (at(0.0).likeness(&a), at(1.0).likeness(&b));
                assert!(first > 30.0 && last > 30.0, "{} {way:?}: {first:.1} dB at the start, {last:.1} dB at the end", x.name);
                let half = at(0.5);
                assert!(half.likeness(&a) < 30.0 && half.likeness(&b) < 30.0, "{} {way:?} does nothing half way", x.name);
            }
        }
    }
    #[test]
    fn the_graphics_card_draws_the_same() {
        let Some(g) = crate::gpu::get().or_else(|| crate::gpu::open(crate::gpu::list().first()?).ok()) else { return };
        let (a, b) = pair(640, 360);
        for x in every() {
            for k in [0.08, 0.3, 0.5, 0.7, 0.92] {
                let t = Turn { how: x.how, way: None, k, open: 0.03 };
                let on = |g: Option<std::sync::Arc<crate::gpu::Gpu>>| {
                    let full = RectF::new(0.0, 0.0, 640.0, 360.0);
                    let [p, q] = [&a, &b].map(|f| {
                        let mut c = crate::canvas::Canvas::new(&g, 640, 360);
                        c.video(&f.view(), full, full, 0.0, &Tune::default());
                        c
                    });
                    crate::canvas::Canvas::join(&t, p, q).start().take().unwrap()
                };
                let near = on(None).likeness(&on(Some(g.clone())));
                assert!(near > 36.0, "{} at {k}: {near:.1} dB", x.name);
            }
        }
    }
}
