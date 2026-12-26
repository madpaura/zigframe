//! Titles, lower thirds, captions and pictures as ready-to-blend sprites.
use crate::media::Yuv;
use crate::project::TextStyle;
use cosmic_text::*;
use std::path::Path;

/// Straight-alpha picture in the canvas colour space, chroma at full size.
pub struct Sprite {
    pub w: usize,
    pub h: usize,
    pub yuva: Vec<[u8; 4]>,
}
impl Sprite {
    fn from_rgba(w: usize, h: usize, px: impl Iterator<Item = [u8; 4]>) -> Self {
        let yuva = px
            .map(|[r, g, b, a]| {
                let (r, g, b) = (r as f32, g as f32, b as f32);
                let y = 16.0 + 0.18259 * r + 0.61423 * g + 0.06201 * b;
                let u = 128.0 - 0.10064 * r - 0.33857 * g + 0.43922 * b;
                let v = 128.0 + 0.43922 * r - 0.39894 * g - 0.04027 * b;
                [y.round() as u8, u.round() as u8, v.round() as u8, a]
            })
            .collect();
        Sprite { w, h, yuva }
    }
    pub fn image(path: &Path, w: usize) -> Option<Sprite> {
        let i = image::ImageReader::open(path).ok()?.with_guessed_format().ok()?.decode().ok()?;
        let h = (w as f64 * i.height() as f64 / i.width() as f64).round().max(1.0) as u32;
        let i = i.resize_exact(w.max(1) as u32, h, image::imageops::FilterType::CatmullRom).to_rgba8();
        Some(Sprite::from_rgba(i.width() as usize, i.height() as usize, i.pixels().map(|p| p.0)))
    }
    /// Blend with the top-left corner at x, y.
    pub fn draw(&self, d: &mut Yuv, x: i64, y: i64, opacity: f32) {
        let (x, y) = (x & !1, y & !1);
        let o = (opacity.clamp(0.0, 1.0) * 256.0) as u32;
        let (dw, dh) = (d.w as i64, d.h as i64);
        let mix = |d: &mut u8, s: u32, a: u32| *d = ((s * a + *d as u32 * (65280 - a) + 32640) / 65280) as u8;
        for sy in 0.max(-y)..(self.h as i64).min(dh - y) {
            let row = &self.yuva[sy as usize * self.w..][..self.w];
            let at = ((y + sy) * dw) as usize;
            for sx in 0.max(-x)..(self.w as i64).min(dw - x) {
                let p = row[sx as usize];
                if p[3] > 0 {
                    mix(&mut d.y[at + (x + sx) as usize], p[0] as u32, p[3] as u32 * o);
                }
            }
        }
        let (cw, zero) = (dw as usize / 2, [0u8; 4]);
        for sy in (0.max(-y)..(self.h as i64).min(dh - y)).step_by(2) {
            for sx in (0.max(-x)..(self.w as i64).min(dw - x)).step_by(2) {
                let g = |i: i64, j: i64| if i < self.w as i64 && j < self.h as i64 { self.yuva[j as usize * self.w + i as usize] } else { zero };
                let q = [g(sx, sy), g(sx + 1, sy), g(sx, sy + 1), g(sx + 1, sy + 1)];
                let a: u32 = q.iter().map(|p| p[3] as u32).sum();
                if a == 0 {
                    continue;
                }
                let c = |k: usize| q.iter().map(|p| p[k] as u32 * p[3] as u32).sum::<u32>() / a;
                let i = ((y + sy) / 2) as usize * cw + ((x + sx) / 2) as usize;
                mix(&mut d.u[i], c(1), a * o / 4);
                mix(&mut d.v[i], c(2), a * o / 4);
            }
        }
    }
}

pub struct Fonts {
    sys: FontSystem,
    cache: SwashCache,
}
impl Fonts {
    pub fn new() -> Self {
        let mut sys = FontSystem::new(); // system fonts cover other scripts and emoji
        sys.db_mut().load_font_data(include_bytes!("../assets/Inter.ttf").to_vec());
        Fonts { sys, cache: SwashCache::new() }
    }
    /// `px` is the letter size. Wraps at `max_w`.
    pub fn sprite(&mut self, text: &str, style: TextStyle, px: f32, max_w: f32, color: [u8; 3], backing: bool) -> Sprite {
        let weight = if style == TextStyle::Caption { Weight::SEMIBOLD } else { Weight::BOLD };
        let mut b = Buffer::new(&mut self.sys, Metrics::new(px, px * 1.22));
        b.set_wrap(Wrap::WordOrGlyph);
        b.set_size(Some(max_w), None);
        let align = if style == TextStyle::LowerThird { Align::Left } else { Align::Center };
        b.set_text(text, &Attrs::new().family(Family::Name("Inter")).weight(weight), Shaping::Advanced, Some(align));
        b.shape_until_scroll(&mut self.sys, false);
        let (mut x0, mut x1, mut hh) = (f32::MAX, 0f32, 0f32);
        for r in b.layout_runs() {
            if let (Some(a), Some(z)) = (r.glyphs.iter().map(|g| g.x).reduce(f32::min), r.glyphs.iter().map(|g| g.x + g.w).reduce(f32::max)) {
                x0 = x0.min(a);
                x1 = x1.max(z);
            }
            hh = hh.max(r.line_top + r.line_height);
        }
        if x1 <= x0 {
            return Sprite { w: 0, h: 0, yuva: vec![] };
        }
        let pad = px * if backing { 0.45 } else { 0.2 };
        let (w, h) = (((x1 - x0 + 2.0 * pad) as usize + 2) & !1, ((hh + 1.3 * pad) as usize + 2) & !1);
        let (ox, oy) = ((pad - x0) as i32, (0.65 * pad) as i32);
        let mut ink = vec![[0u8; 4]; w * h];
        b.draw(&mut self.sys, &mut self.cache, Color::rgb(color[0], color[1], color[2]), |x, y, gw, gh, c| {
            for j in y + oy..y + oy + gh as i32 {
                for i in x + ox..x + ox + gw as i32 {
                    if i >= 0 && j >= 0 && (i as usize) < w && (j as usize) < h && c.a() > ink[j as usize * w + i as usize][3] {
                        ink[j as usize * w + i as usize] = [c.r(), c.g(), c.b(), c.a()];
                    }
                }
            }
        });
        // Under the letters: a rounded plate, or a soft shadow that keeps text readable on anything.
        let mut under = vec![0f32; w * h];
        if backing {
            let r = (px * 0.28).min(h as f32 / 2.0);
            for y in 0..h {
                for x in 0..w {
                    let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
                    let (cx, cy) = (fx.clamp(r, w as f32 - r), fy.clamp(r, h as f32 - r));
                    let d = ((fx - cx).powi(2) + (fy - cy).powi(2)).sqrt();
                    under[y * w + x] = (r + 0.5 - d).clamp(0.0, 1.0) * 0.78;
                }
            }
        } else {
            let r = (px * 0.06).max(1.0) as usize;
            let a: Vec<f32> = ink.iter().map(|p| p[3] as f32 / 255.0).collect();
            under = blur(&blur(&a, w, h, r), w, h, r);
            under.iter_mut().for_each(|v| *v = (*v * 1.3).min(0.7));
        }
        let plate = if backing { [16f32, 18.0, 24.0] } else { [0.0; 3] };
        let px = ink.iter().zip(&under).map(|(p, &u)| {
            let a = p[3] as f32 / 255.0;
            let t = a + u * (1.0 - a);
            if t <= 0.0 {
                return [0; 4];
            }
            let c = |i: usize| ((p[i] as f32 * a + plate[i] * u * (1.0 - a)) / t).round() as u8;
            [c(0), c(1), c(2), (t * 255.0).round() as u8]
        });
        Sprite::from_rgba(w, h, px)
    }
}

fn blur(s: &[f32], w: usize, h: usize, r: usize) -> Vec<f32> {
    let k = (2 * r + 1) as f32;
    let mut t = vec![0f32; w * h];
    for y in 0..h {
        let mut sum = 0.0;
        for x in 0..w + r {
            if x < w {
                sum += s[y * w + x];
            }
            if x > 2 * r {
                sum -= s[y * w + x - 2 * r - 1];
            }
            if x >= r {
                t[y * w + x - r] = sum / k;
            }
        }
    }
    let mut o = vec![0f32; w * h];
    for x in 0..w {
        let mut sum = 0.0;
        for y in 0..h + r {
            if y < h {
                sum += t[y * w + x];
            }
            if y > 2 * r {
                sum -= t[(y - 2 * r - 1) * w + x];
            }
            if y >= r {
                o[(y - r) * w + x] = sum / k;
            }
        }
    }
    o
}
