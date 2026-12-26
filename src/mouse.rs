//! The recorded pointer: smoothing, clicks, and a camera that follows it.
//! Everything is worked out ahead for the whole recording, so any frame can be drawn on its own.
use crate::capture::Shape;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

/// Positions per second.
const RATE: f64 = 120.0;
type Path2 = Arc<Vec<[f32; 2]>>;

struct Point {
    t: f64,
    p: [f32; 2],
    shape: Shape,
    down: bool,
}
pub struct Track {
    points: Vec<Point>,
    /// Time and place of every button press.
    pub clicks: Vec<(f64, [f32; 2])>,
    raw: Vec<[f32; 2]>,
    /// When the pointer last moved or clicked, per position.
    active: Vec<f32>,
    smooth: Mutex<HashMap<u32, Path2>>,
    cameras: Mutex<HashMap<u32, Path2>>,
}

impl Track {
    fn parse(s: &str) -> Option<Track> {
        let mut points: Vec<Point> = vec![];
        for l in s.lines() {
            let mut w = l.split(' ');
            // A crash can leave half a line at the end.
            let (Some(t), Some(x), Some(y), Some(k), Some(b)) = (w.next(), w.next(), w.next(), w.next(), w.next()) else { continue };
            let (Ok(t), Ok(x), Ok(y)) = (t.parse::<f64>(), x.parse::<f32>(), y.parse::<f32>()) else { continue };
            let shape = match k {
                "t" => Shape::Text,
                "h" => Shape::Hand,
                "-" => Shape::Hidden,
                _ => Shape::Arrow,
            };
            let t = t / 1000.0;
            if points.last().is_none_or(|p| t >= p.t) && x.is_finite() && y.is_finite() {
                points.push(Point { t, p: [x, y], shape, down: b == "1" });
            }
        }
        let end = points.last()?.t;
        let n = (end * RATE) as usize + 2;
        let (mut raw, mut active) = (Vec::with_capacity(n), Vec::with_capacity(n));
        let mut i = 0;
        for k in 0..n {
            let t = k as f64 / RATE;
            while i + 1 < points.len() && points[i + 1].t <= t {
                i += 1;
            }
            let (a, b) = (&points[i], points.get(i + 1));
            // Only changes are written: after a gap the pointer stood still until just before the next line.
            let p = match b {
                Some(b) if t > a.t => {
                    let from = a.t.max(b.t - 0.02);
                    let k = ((t - from) / (b.t - from).max(1e-6)).clamp(0.0, 1.0) as f32;
                    [a.p[0] + (b.p[0] - a.p[0]) * k, a.p[1] + (b.p[1] - a.p[1]) * k]
                }
                _ => a.p,
            };
            raw.push(p);
            active.push(a.t.min(t) as f32);
        }
        let clicks = points.windows(2).filter(|w| w[1].down && !w[0].down).map(|w| (w[1].t, w[1].p)).collect();
        Some(Track { points, clicks, raw, active, smooth: Default::default(), cameras: Default::default() })
    }

    fn grid(v: &[[f32; 2]], t: f64) -> [f64; 2] {
        let x = (t * RATE).clamp(0.0, (v.len() - 1) as f64);
        let (i, k) = (x as usize, x.fract());
        let (a, b) = (v[i], v[(i + 1).min(v.len() - 1)]);
        [a[0] as f64 + (b[0] - a[0]) as f64 * k, a[1] as f64 + (b[1] - a[1]) as f64 * k]
    }

    /// Hand jitter removed without delay, but exact at the moment of a click.
    pub fn at(&self, t: f64, smoothing: f64) -> [f64; 2] {
        let key = (smoothing * 100.0).round() as u32;
        if key == 0 {
            return Self::grid(&self.raw, t);
        }
        let path = self.smooth.lock().unwrap().entry(key).or_insert_with(|| Arc::new(self.smoothed((key as f64 / 100.0 * 0.11 * RATE) as usize))).clone();
        Self::grid(&path, t)
    }
    fn smoothed(&self, r: usize) -> Vec<[f32; 2]> {
        let mut v = self.raw.clone();
        for _ in 0..3 {
            v = box_blur(&v, r);
        }
        let reach = (0.25 * RATE) as i64;
        for (t, _) in &self.clicks {
            let c = (t * RATE).round() as i64;
            for i in (c - reach).max(0)..=(c + reach).min(v.len() as i64 - 1) {
                let k = 1.0 - (i - c).abs() as f32 / reach as f32;
                let k = k * k * (3.0 - 2.0 * k);
                for a in 0..2 {
                    v[i as usize][a] += (self.raw[i as usize][a] - v[i as usize][a]) * k;
                }
            }
        }
        v
    }

    fn point(&self, t: f64) -> &Point {
        &self.points[self.points.partition_point(|p| p.t <= t).saturating_sub(1)]
    }
    pub fn shape(&self, t: f64) -> Shape {
        self.point(t).shape
    }
    pub fn down(&self, t: f64) -> bool {
        self.point(t).down
    }
    /// 0 after the pointer rested for a while, 1 while in use.
    pub fn awake(&self, t: f64) -> f64 {
        let at = |t: f64| self.active[((t * RATE).max(0.0) as usize).min(self.active.len() - 1)] as f64;
        let rest = 1.0 - ((t - at(t) - 2.0) / 0.3).clamp(0.0, 1.0);
        // Come back a moment before it moves again.
        let next = at(t + 0.25);
        let wake = if next > t { 1.0 - ((next - t) / 0.25).clamp(0.0, 1.0) } else { 0.0 };
        rest.max(wake)
    }

    /// Centre of a view that shows 1/zoom of the picture and keeps the pointer inside it.
    /// It rests while the pointer stays near the middle, and glides after it otherwise.
    pub fn camera(&self, t: f64, zoom: f64) -> [f64; 2] {
        let key = (zoom * 20.0).round().max(21.0) as u32;
        let path = self.cameras.lock().unwrap().entry(key).or_insert_with(|| Arc::new(self.film(key as f64 / 20.0))).clone();
        Self::grid(&path, t)
    }
    fn film(&self, zoom: f64) -> Vec<[f32; 2]> {
        let half = 0.5 / zoom;
        let (rest, dt, w) = (half * 0.45, 1.0 / RATE, 5.5);
        let inside = |v: f64| v.clamp(half, 1.0 - half);
        let ahead = (0.3 * RATE) as usize;
        let goal = self.smoothed((0.08 * RATE) as usize);
        let mut c = [inside(goal[0][0] as f64), inside(goal[0][1] as f64)];
        let mut to = c;
        let mut v = [0f64; 2];
        (0..goal.len())
            .map(|i| {
                let m = goal[(i + ahead).min(goal.len() - 1)];
                for a in 0..2 {
                    let m = (m[a] as f64).clamp(0.0, 1.0);
                    to[a] = inside(to[a].clamp(m - rest, m + rest));
                    // Critically damped spring: fast, and it never overshoots.
                    v[a] += (w * w * (to[a] - c[a]) - 2.0 * w * v[a]) * dt;
                    c[a] += v[a] * dt;
                }
                [c[0] as f32, c[1] as f32]
            })
            .collect()
    }
}

fn box_blur(v: &[[f32; 2]], r: usize) -> Vec<[f32; 2]> {
    let n = v.len() as i64;
    let r = r as i64;
    let get = |i: i64| v[i.clamp(0, n - 1) as usize];
    let mut s = [0f64; 2];
    for i in -r..=r {
        (s[0], s[1]) = (s[0] + get(i)[0] as f64, s[1] + get(i)[1] as f64);
    }
    let k = 1.0 / (2 * r + 1) as f64;
    (0..n)
        .map(|i| {
            let o = [(s[0] * k) as f32, (s[1] * k) as f32];
            for a in 0..2 {
                s[a] += get(i + r + 1)[a] as f64 - get(i - r)[a] as f64;
            }
            o
        })
        .collect()
}

/// Opens (or reuses) a recorded pointer path.
pub fn get(p: &Path) -> Option<Arc<Track>> {
    static S: OnceLock<Mutex<HashMap<PathBuf, Option<Arc<Track>>>>> = OnceLock::new();
    let mut s = S.get_or_init(Default::default).lock().unwrap();
    s.entry(p.to_path_buf()).or_insert_with(|| std::fs::read_to_string(p).ok().and_then(|s| Track::parse(&s)).map(Arc::new)).clone()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn demo() -> Track {
        // Rest at the left, move to the right within half a second, click there.
        let mut s = String::from("0 0.2 0.5 a 0\n");
        for i in 0..=50 {
            s += &format!("{} {:.4} 0.5 a 0\n", 2000 + i * 10, 0.2 + 0.6 * i as f64 / 50.0);
        }
        s += "3000 0.8 0.5 h 1\n3080 0.8 0.5 h 0\n9000 0.8 0.5 a 0\n90";
        Track::parse(&s).unwrap()
    }
    #[test]
    fn path_and_clicks() {
        let t = demo();
        assert_eq!(t.clicks.len(), 1);
        assert!((t.at(1.9, 0.0)[0] - 0.2).abs() < 1e-3, "stands still before moving");
        assert!((t.at(2.25, 0.0)[0] - 0.5).abs() < 0.02);
        assert!((t.at(3.0, 1.0)[0] - 0.8).abs() < 1e-3, "smoothing is exact at a click");
        assert_eq!((t.shape(3.5), t.down(3.04), t.down(3.2)), (Shape::Hand, true, false));
        assert!(t.awake(3.2) == 1.0 && t.awake(6.0) == 0.0 && t.awake(8.99) > 0.9);
    }
    #[test]
    fn camera_keeps_the_pointer_in_view() {
        let t = demo();
        for i in 0..900 {
            let s = i as f64 / 100.0;
            let (c, m) = (t.camera(s, 2.0)[0], t.at(s, 0.0)[0]);
            assert!((0.249..=0.751).contains(&c), "view leaves the picture at {s}: {c}");
            assert!((c - m).abs() < 0.25, "pointer out of view at {s}: {c} {m}");
        }
    }
}
