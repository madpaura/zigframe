//! Small pictures of a video for the timeline, made in the background.
use crate::media::{Decoder, Yuv};
use egui::{ColorImage, Context, Rect, TextureHandle, TextureOptions, pos2};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

const H: usize = 72;
const MOST: usize = 240;
const ACROSS: usize = 12;

pub struct Film {
    tex: TextureHandle,
    /// Seconds between two pictures.
    every: f64,
    size: (usize, usize),
    have: Mutex<Vec<bool>>,
}
type Known = Mutex<HashMap<PathBuf, Option<Arc<Film>>>>;
static FILMS: std::sync::LazyLock<Known> = std::sync::LazyLock::new(Default::default);

impl Film {
    /// Width over height of one picture.
    pub fn ratio(&self) -> f32 {
        self.size.0 as f32 / self.size.1 as f32
    }
    /// The picture nearest to `t` seconds that is ready, as a texture and the part of it.
    pub fn at(&self, t: f64) -> Option<(egui::TextureId, Rect)> {
        let have = self.have.lock().unwrap();
        let want = ((t / self.every) as usize).min(have.len() - 1);
        let i = (0..have.len()).flat_map(|d| [want.checked_sub(d), Some(want + d)]).flatten().find(|&i| have.get(i) == Some(&true))?;
        let s = self.tex.resolution_vec2();
        let (w, h) = (self.size.0 as f32, self.size.1 as f32);
        let o = pos2((i % ACROSS) as f32 * w, (i / ACROSS) as f32 * h);
        // Half a pixel inside, so that the neighbours do not shine through.
        Some((self.tex.id(), Rect::from_min_max(pos2((o.x + 0.5) / s.x, (o.y + 0.5) / s.y), pos2((o.x + w - 0.5) / s.x, (o.y + h - 0.5) / s.y))))
    }
}

/// The pictures of a file; None until the first look at it is done, or when it has none.
pub fn get(ctx: &Context, file: &Path, size: (u32, u32), len: f64) -> Option<Arc<Film>> {
    let mut all = FILMS.lock().unwrap();
    if let Some(f) = all.get(file) {
        return f.clone();
    }
    if size.0 == 0 || size.1 == 0 || len <= 0.0 {
        return None;
    }
    let w = ((H as f64 * size.0 as f64 / size.1 as f64) as usize).clamp(24, 200) & !1;
    let n = (len.ceil() as usize).clamp(1, MOST);
    let rows = n.div_ceil(ACROSS);
    let tex = ctx.load_texture("film", ColorImage::filled([w * ACROSS.min(n), H * rows], egui::Color32::TRANSPARENT), TextureOptions::LINEAR);
    let film = Arc::new(Film { tex, every: len / n as f64, size: (w, H), have: Mutex::new(vec![false; n]) });
    all.insert(file.to_path_buf(), Some(film.clone()));
    let (file, ctx, done) = (file.to_path_buf(), ctx.clone(), film.clone());
    std::thread::spawn(move || {
        // One video at a time, so that the preview keeps its processor.
        static ONE: Mutex<()> = Mutex::new(());
        let _turn = ONE.lock();
        let Ok((mut dec, _)) = Decoder::open(&file) else {
            FILMS.lock().unwrap().insert(file, None);
            return;
        };
        // First a few from everywhere, then the ones between them.
        let mut step = n.next_power_of_two();
        while step >= 1 {
            for i in (0..n).step_by(step) {
                if film.have.lock().unwrap()[i] {
                    continue;
                }
                let Some(v) = dec.at((i as f64 + 0.3) * film.every) else { continue };
                let mut small = Yuv::new(w, H);
                crate::scale::fit(&v, &mut small);
                let px = ColorImage::from_rgba_unmultiplied([w, H], &small.to_rgba());
                let mut t = film.tex.clone();
                t.set_partial([(i % ACROSS) * w, (i / ACROSS) * H], px, TextureOptions::LINEAR);
                film.have.lock().unwrap()[i] = true;
                ctx.request_repaint();
            }
            step /= 2;
        }
    });
    Some(done)
}

type Poster = Option<TextureHandle>;
static POSTERS: std::sync::LazyLock<Mutex<HashMap<PathBuf, Poster>>> = std::sync::LazyLock::new(Default::default);

/// One small picture of a video or an image file; None until it is ready, or when there is none.
pub fn poster(ctx: &Context, file: &Path) -> Poster {
    let mut all = POSTERS.lock().unwrap();
    if let Some(p) = all.get(file) {
        return p.clone();
    }
    all.insert(file.to_path_buf(), None);
    let (file, ctx) = (file.to_path_buf(), ctx.clone());
    std::thread::spawn(move || {
        static ONE: Mutex<()> = Mutex::new(());
        let _turn = ONE.lock();
        let Some(i) = small_picture(&file) else { return };
        let t = ctx.load_texture("poster", i, TextureOptions::LINEAR);
        POSTERS.lock().unwrap().insert(file, Some(t));
        ctx.request_repaint();
    });
    None
}
fn small_picture(file: &Path) -> Option<ColorImage> {
    let is = |v: &[&str]| file.extension().is_some_and(|e| v.contains(&e.to_string_lossy().to_lowercase().as_str()));
    if is(&["png", "jpg", "jpeg", "webp", "bmp"]) {
        let i = image::open(file).ok()?.thumbnail(320, 200).to_rgba8();
        return Some(ColorImage::from_rgba_unmultiplied([i.width() as usize, i.height() as usize], &i));
    }
    let (mut dec, info) = Decoder::open(file).ok()?;
    let v = dec.at((info.duration * 0.2).min(2.0))?;
    let k = (v.w as f64 / 320.0).max(v.h as f64 / 200.0).max(1.0);
    let mut small = Yuv::new(((v.w as f64 / k) as usize).max(2) & !1, ((v.h as f64 / k) as usize).max(2) & !1);
    crate::scale::fit(&v, &mut small);
    Some(ColorImage::from_rgba_unmultiplied([small.w, small.h], &small.to_rgba()))
}
