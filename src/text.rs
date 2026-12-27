//! Titles, lower thirds, captions and pictures as ready-to-blend sprites.
use crate::media::Yuv;
use crate::project::TextLook;
use cosmic_text::*;
use std::path::Path;

/// Straight-alpha picture in the canvas colour space, chroma at full size.
pub struct Sprite {
    pub w: usize,
    pub h: usize,
    pub yuva: Vec<[u8; 4]>,
    /// The same on the graphics card.
    pub tex: std::sync::OnceLock<std::sync::Arc<crate::gpu::Tex>>,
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
        Sprite { w, h, yuva, tex: Default::default() }
    }
    pub fn image(path: &Path, w: usize) -> Option<Sprite> {
        let i = image::ImageReader::open(path).ok()?.with_guessed_format().ok()?.decode().ok()?;
        let h = (w as f64 * i.height() as f64 / i.width() as f64).round().max(1.0) as u32;
        let i = i.resize_exact(w.max(1) as u32, h, image::imageops::FilterType::CatmullRom).to_rgba8();
        Some(Sprite::from_rgba(i.width() as usize, i.height() as usize, i.pixels().map(|p| p.0)))
    }
    /// A copy at another size, for short animations.
    pub fn scaled(&self, k: f64) -> Sprite {
        let (w, h) = (((self.w as f64 * k) as usize).max(1), ((self.h as f64 * k) as usize).max(1));
        let mut yuva = Vec::with_capacity(w * h);
        for y in 0..h {
            let fy = ((y as f64 + 0.5) / k - 0.5).clamp(0.0, (self.h - 1) as f64);
            let (j, ty) = (fy as usize, fy.fract());
            for x in 0..w {
                let fx = ((x as f64 + 0.5) / k - 0.5).clamp(0.0, (self.w - 1) as f64);
                let (i, tx) = (fx as usize, fx.fract());
                let (i1, j1) = ((i + 1).min(self.w - 1), (j + 1).min(self.h - 1));
                let q = [(i, j, (1.0 - tx) * (1.0 - ty)), (i1, j, tx * (1.0 - ty)), (i, j1, (1.0 - tx) * ty), (i1, j1, tx * ty)].map(|(i, j, a)| (self.yuva[j * self.w + i], a));
                let a: f64 = q.iter().map(|(p, k)| p[3] as f64 * k).sum();
                let c = |n: usize| if a > 0.0 { (q.iter().map(|(p, k)| p[n] as f64 * p[3] as f64 * k).sum::<f64>() / a) as u8 } else { 0 };
                yuva.push([c(0), c(1), c(2), a as u8]);
            }
        }
        Sprite { w, h, yuva, tex: Default::default() }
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

/// Ready to use in every copy of Zigframe.
pub const FONTS: [&str; 7] = ["Inter", "Poppins", "Anton", "Bebas Neue", "Playfair Display", "Caveat", "JetBrains Mono"];

/// How to write something.
pub struct Style<'a> {
    pub look: &'a TextLook,
    /// Letter size and the width to wrap at, in pixels.
    pub px: f32,
    pub max_w: f32,
    pub backing: bool,
}
/// Marks letters that keep their place but are not shown yet.
pub const UNSEEN: [u8; 3] = [1, 2, 3];

pub struct Fonts {
    sys: FontSystem,
    cache: SwashCache,
}
impl Fonts {
    pub fn new() -> Self {
        let mut sys = FontSystem::new(); // system fonts cover other scripts and emoji
        for f in [
            &include_bytes!("../assets/Inter.ttf")[..],
            include_bytes!("../assets/fonts/Poppins-Bold.ttf"),
            include_bytes!("../assets/fonts/Anton.ttf"),
            include_bytes!("../assets/fonts/BebasNeue.ttf"),
            include_bytes!("../assets/fonts/PlayfairDisplay.ttf"),
            include_bytes!("../assets/fonts/Caveat.ttf"),
            include_bytes!("../assets/fonts/JetBrainsMono.ttf"),
        ] {
            sys.db_mut().load_font_data(f.to_vec());
        }
        Fonts { sys, cache: SwashCache::new() }
    }
    /// Every font family on this computer, the built-in ones first.
    pub fn families() -> Vec<String> {
        let f = Fonts::new();
        let mut v: Vec<String> = f.sys.db().faces().flat_map(|f| f.families.first().map(|f| f.0.clone())).filter(|n| !FONTS.contains(&n.as_str()) && !n.starts_with('.')).collect();
        v.sort_by_key(|n| n.to_lowercase());
        v.dedup();
        FONTS.iter().map(|s| s.to_string()).chain(v).collect()
    }
    /// A font on this computer that has this letter: its name, file and number inside the file.
    pub fn with(&mut self, c: char) -> Option<(String, Vec<u8>, u32)> {
        let mut b = Buffer::new(&mut self.sys, Metrics::new(20.0, 24.0));
        b.set_rich_text([(c.to_string().as_str(), Attrs::new())], &Attrs::new(), Shaping::Advanced, None);
        b.shape_until_scroll(&mut self.sys, false);
        let id = b.layout_runs().flat_map(|r| r.glyphs.iter().filter(|g| g.glyph_id != 0).map(|g| g.font_id).collect::<Vec<_>>()).next()?;
        let name = self.sys.db().face(id)?.post_script_name.clone();
        self.sys.db().with_face_data(id, |d, n| (name, d.to_vec(), n))
    }
    /// Text in one or more colours.
    pub fn write(&mut self, spans: &[(&str, [u8; 3])], s: &Style) -> Sprite {
        let l = s.look;
        let px = s.px;
        // Families with a single weight are asked for exactly that one, or another font would step in.
        let mut have: Vec<u16> = self.sys.db().faces().filter(|f| f.families.iter().any(|n| n.0 == l.font)).map(|f| f.weight.0).collect();
        have.sort_unstable();
        have.dedup();
        let variable = matches!(l.font.as_str(), "Inter" | "Caveat" | "Playfair Display" | "JetBrains Mono");
        let want = if l.bold { 700 } else { 400 };
        let weight = if variable || have.is_empty() { want } else { *have.iter().min_by_key(|w| w.abs_diff(want)).unwrap() };
        let mut b = Buffer::new(&mut self.sys, Metrics::new(px, px * 1.22));
        b.set_wrap(Wrap::WordOrGlyph);
        b.set_size(Some(s.max_w), None);
        let align = match l.align {
            crate::project::Align::Left => Align::Left,
            crate::project::Align::Middle => Align::Center,
            crate::project::Align::Right => Align::Right,
        };
        let base = Attrs::new().family(Family::Name(&l.font)).weight(Weight(weight)).style(if l.italic { cosmic_text::Style::Italic } else { cosmic_text::Style::Normal });
        let upper: Vec<String> = spans.iter().map(|s| if l.upper { s.0.to_uppercase() } else { s.0.to_string() }).collect();
        let rich = upper.iter().zip(spans).map(|(t, (_, c))| (t.as_str(), base.clone().color(Color::rgb(c[0], c[1], c[2]))));
        b.set_rich_text(rich, &base, Shaping::Advanced, Some(align));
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
            return Sprite { w: 0, h: 0, yuva: vec![], tex: Default::default() };
        }
        let rim = l.outline as f32 * px;
        let pad = px * if s.backing { 0.45 } else { 0.2 } + rim;
        let (w, h) = (((x1 - x0 + 2.0 * pad) as usize + 2) & !1, ((hh + 1.3 * pad) as usize + 2) & !1);
        let (ox, oy) = ((pad - x0) as i32, (0.65 * pad) as i32);
        let mut ink = vec![[0u8; 4]; w * h];
        let unseen = Color::rgb(UNSEEN[0], UNSEEN[1], UNSEEN[2]);
        for run in b.layout_runs() {
            for g in run.glyphs.iter().filter(|g| g.color_opt != Some(unseen)) {
                let at = g.physical((0.0, run.line_y), 1.0);
                self.cache.with_pixels(&mut self.sys, at.cache_key, g.color_opt.unwrap_or(Color::rgb(255, 255, 255)), |x, y, c| {
                    let (i, j) = (at.x + x + ox, at.y + y + oy);
                    if i >= 0 && j >= 0 && (i as usize) < w && (j as usize) < h && c.a() > ink[j as usize * w + i as usize][3] {
                        ink[j as usize * w + i as usize] = [c.r(), c.g(), c.b(), c.a()];
                    }
                });
            }
        }
        // From the back: plate or soft shadow, outline, letters.
        let mut px4: Vec<[f32; 4]> = vec![[0.0; 4]; w * h];
        let alpha = |g: f32| ink.iter().map(move |p| p[3] as f32 / 255.0 * g).collect::<Vec<f32>>();
        let over = |d: &mut [f32; 4], c: [f32; 3], a: f32| {
            let t = a + d[3] * (1.0 - a);
            if t > 0.0 {
                for k in 0..3 {
                    d[k] = (c[k] * a + d[k] * d[3] * (1.0 - a)) / t;
                }
                d[3] = t;
            }
        };
        if s.backing {
            let r = (px * 0.28).min(h as f32 / 2.0);
            let c = l.plate.map(|v| v as f32);
            for y in 0..h {
                for x in 0..w {
                    let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
                    let (cx, cy) = (fx.clamp(r, w as f32 - r), fy.clamp(r, h as f32 - r));
                    let d = ((fx - cx).powi(2) + (fy - cy).powi(2)).sqrt();
                    over(&mut px4[y * w + x], c, (r + 0.5 - d).clamp(0.0, 1.0) * l.plate_alpha as f32);
                }
            }
        } else if l.shadow {
            let r = ((px * 0.06 + rim) as usize).max(1);
            for (d, v) in px4.iter_mut().zip(blur(&blur(&alpha(1.0), w, h, r), w, h, r)) {
                over(d, [0.0; 3], (v * 1.3).min(0.7));
            }
        }
        if rim >= 0.5 {
            let c = l.outline_color.map(|v| v as f32);
            for (d, v) in px4.iter_mut().zip(spread(&alpha(1.0), w, h, rim)) {
                over(d, c, v);
            }
        }
        for (d, p) in px4.iter_mut().zip(&ink) {
            over(d, [p[0] as f32, p[1] as f32, p[2] as f32], p[3] as f32 / 255.0);
        }
        Sprite::from_rgba(w, h, px4.iter().map(|p| [p[0].round() as u8, p[1].round() as u8, p[2].round() as u8, (p[3] * 255.0).round() as u8]))
    }
}

/// Grows a shape by `r` pixels with a smooth edge.
fn spread(s: &[f32], w: usize, h: usize, r: f32) -> Vec<f32> {
    let n = r.ceil() as i32;
    let mut disc = vec![];
    for y in -n..=n {
        for x in -n..=n {
            let k = (r + 0.5 - ((x * x + y * y) as f32).sqrt()).clamp(0.0, 1.0);
            // The rim and the middle are enough: letters are thicker than a pixel.
            if k > 0.0 && (k < 1.0 || (x * x + y * y) as f32 > (r - 1.6).max(0.0).powi(2) || (x % 3 == 0 && y % 3 == 0)) {
                disc.push((x, y, k));
            }
        }
    }
    let mut o = vec![0f32; w * h];
    for y in 0..h as i32 {
        for x in 0..w as i32 {
            let v = s[y as usize * w + x as usize];
            if v < 0.02 {
                continue;
            }
            for &(dx, dy, k) in &disc {
                let (i, j) = (x + dx, y + dy);
                if i >= 0 && j >= 0 && i < w as i32 && j < h as i32 {
                    let d = &mut o[j as usize * w + i as usize];
                    *d = d.max(v * k);
                }
            }
        }
    }
    o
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
