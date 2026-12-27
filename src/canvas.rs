//! What a frame is drawn on: main memory, or the graphics card. Both know the same steps.
use crate::capture::Shape;
use crate::gpu::{Gpu, Layer, Pending};
use crate::joins::Turn;
use crate::media::{View, Yuv};
use crate::project::*;
use crate::scale::{RectF, blit};
use crate::text::Sprite;
use crate::{effects, paint};
use std::sync::Arc;

pub enum Canvas {
    Cpu(Yuv),
    Gpu(Arc<Gpu>, Layer),
}
/// A frame that is done, or on its way.
pub enum Shot {
    Done(Yuv),
    Card(Pending),
}
impl Shot {
    /// None when the graphics card failed and the frame has to be drawn again.
    pub fn take(self) -> Option<Yuv> {
        match self {
            Shot::Done(f) => Some(f),
            Shot::Card(p) => p.take(),
        }
    }
}

impl Canvas {
    pub fn new(g: &Option<Arc<Gpu>>, w: usize, h: usize) -> Canvas {
        match g {
            Some(g) => Canvas::Gpu(g.clone(), Layer::new(w, h)),
            None => Canvas::Cpu(Yuv::new(w, h)),
        }
    }
    pub fn start(self) -> Shot {
        match self {
            Canvas::Cpu(f) => Shot::Done(f),
            Canvas::Gpu(g, l) => Shot::Card(g.start(&l)),
        }
    }
    pub fn w(&self) -> usize {
        match self { Canvas::Cpu(f) => f.w, Canvas::Gpu(_, l) => l.w }
    }
    pub fn h(&self) -> usize {
        match self { Canvas::Cpu(f) => f.h, Canvas::Gpu(_, l) => l.h }
    }
    fn all(&self) -> RectF {
        RectF::new(0.0, 0.0, self.w() as f64, self.h() as f64)
    }

    pub fn shadow(&mut self, r: RectF, rad: f64, size: f64, strength: f64) {
        match self {
            Canvas::Cpu(f) => paint::shadow(f, r, rad, size, strength),
            Canvas::Gpu(_, l) => l.shadow(r, rad, size, strength),
        }
    }
    /// A filled rounded rectangle. The processor saves time by leaving out `hole`, which something else will cover.
    pub fn round(&mut self, r: RectF, rad: f64, k: f64, color: [u8; 3], hole: Option<RectF>) {
        match self {
            Canvas::Cpu(f) => {
                let g = RectF::new(r.x - 1.0, r.y - 1.0, r.w + 2.0, r.h + 2.0);
                let cover = |x: f32, y: f32| (0.5 - paint::rounded(x, y, r, rad as f32)).clamp(0.0, 1.0) * k as f32;
                match hole {
                    Some(h) => paint::around(f, g, h, color, cover),
                    None => paint::paint(f, g, color, cover),
                }
            }
            Canvas::Gpu(_, l) => l.round(r, rad, k, color),
        }
    }
    /// A dark rounded rectangle that fades out over `range` from its edge.
    pub fn soft(&mut self, r: RectF, rad: f64, range: f64, k: f64) {
        match self {
            Canvas::Cpu(f) => {
                let g = RectF::new(r.x - range, r.y - range, r.w + 2.0 * range, r.h + 2.0 * range);
                paint::paint(f, g, [0; 3], |x, y| { let e = (1.0 - paint::rounded(x, y, r, rad as f32) / range as f32).clamp(0.0, 1.0); e * e * k as f32 });
            }
            Canvas::Gpu(_, l) => l.soft(r, rad, 0.0, range, k, [0; 3]),
        }
    }
    pub fn glow(&mut self, x: f64, y: f64, r: f64, k: f64, color: [u8; 3]) {
        match self {
            Canvas::Cpu(f) => paint::glow(f, x, y, r, k, color),
            Canvas::Gpu(_, l) => l.round(RectF::new(x - r, y - r, 2.0 * r, 2.0 * r), r, k, color),
        }
    }
    pub fn spotlight(&mut self, area: RectF, x: f64, y: f64, r: f64, k: f64) {
        match self {
            Canvas::Cpu(f) => paint::spotlight(f, area, x, y, r, k),
            Canvas::Gpu(_, l) => l.spotlight(area, x, y, r, k),
        }
    }
    pub fn ring(&mut self, x: f64, y: f64, size: f64, k: f64, filled: bool, color: [u8; 3]) {
        match self {
            Canvas::Cpu(f) => paint::ring(f, x, y, size, k, filled, color),
            Canvas::Gpu(_, l) => l.ring(x, y, size, k, filled, color),
        }
    }
    pub fn dot(&mut self, x: f64, y: f64, r: f64, alpha: f64, color: [u8; 3]) {
        match self {
            Canvas::Cpu(f) => paint::dot(f, x, y, r, alpha, color),
            Canvas::Gpu(_, l) => l.dot(x, y, r, alpha, color),
        }
    }
    pub fn pointer(&mut self, shape: Shape, x: f64, y: f64, size: f64, alpha: f64, light: bool) {
        match self {
            Canvas::Cpu(f) => paint::pointer(f, shape, x, y, size, alpha, light),
            Canvas::Gpu(_, l) => l.pointer(shape, x, y, size, alpha, light),
        }
    }
    #[allow(clippy::too_many_arguments)]
    pub fn shape(&mut self, form: Form, a: (f64, f64), b: (f64, f64), line: f64, fill: bool, grown: f64, fade: f64, color: [u8; 3]) {
        match self {
            Canvas::Cpu(f) => paint::shape(f, form, a, b, line, fill, grown, fade, color),
            Canvas::Gpu(_, l) => l.shape(form, a, b, line, fill, grown, fade, color),
        }
    }
    pub fn sprite(&mut self, s: &Sprite, x: i64, y: i64, opacity: f32) {
        self.sprite_at(s, x, y, 1.0, opacity);
    }
    /// `k` times its size, for short animations.
    pub fn sprite_at(&mut self, s: &Sprite, x: i64, y: i64, k: f64, opacity: f32) {
        if s.w == 0 || s.h == 0 {
            return;
        }
        match self {
            Canvas::Cpu(f) if k == 1.0 => s.draw(f, x, y, opacity),
            Canvas::Cpu(f) => s.scaled(k).draw(f, x, y, opacity),
            Canvas::Gpu(g, l) => l.sprite(s.tex.get_or_init(|| g.small(s.w, s.h, &s.yuva)), x, y, k, opacity as f64),
        }
    }
    /// The `crop` part of a picture so that it fills `to`.
    pub fn video(&mut self, v: &View, crop: RectF, to: RectF, radius: f64, tune: &Tune) {
        match self {
            Canvas::Cpu(f) => {
                let fixed = effects::tuned(v, tune);
                blit(&fixed.as_ref().map_or(*v, |f| f.view()), crop, f, to, radius, true);
            }
            Canvas::Gpu(g, l) => l.picture(&g.planes(v), crop, to, radius, true, tune, &crate::gpu::Keep::All, false),
        }
    }
    /// An out-of-focus copy of a picture over everything.
    pub fn blurred(&mut self, v: &View, amount: f64) {
        let to = self.all();
        let small = crate::render::fog(v, amount, to.w, to.h);
        let from = RectF::new(0.0, 0.0, small.w as f64, small.h as f64);
        match self {
            Canvas::Cpu(f) => blit(&small.view(), from, f, to, 0.0, true),
            Canvas::Gpu(g, l) => l.picture(&g.planes(&small.view()), from, to, 0.0, true, &Tune::default(), &crate::gpu::Keep::All, false),
        }
    }
    pub fn blur(&mut self, r: RectF) {
        match self {
            Canvas::Cpu(f) => crate::render::blur_area(f, r),
            Canvas::Gpu(_, l) => l.blur(r),
        }
    }
    /// Towards black; at 1 nothing changes.
    pub fn darken(&mut self, k: f64) {
        match self {
            Canvas::Cpu(f) => crate::render::darken(f, k),
            Canvas::Gpu(_, l) => l.fill([0; 3], 1.0 - k),
        }
    }

    // Whole canvases. All of them come from one renderer, so they are always of one kind.
    /// Another canvas, enlarged to cover this one.
    pub fn under(&mut self, back: &Canvas) {
        let (from, to) = (back.all(), self.all());
        match (self, back) {
            (Canvas::Cpu(f), Canvas::Cpu(b)) => blit(&b.view(), from, f, to, 0.0, false),
            (Canvas::Gpu(_, l), Canvas::Gpu(_, b)) => l.layer(b.clone(), from, to, 1.0),
            _ => {}
        }
    }
    pub fn lean(flat: Canvas, back: Canvas, r: RectF, margin: f64, tilt: (f64, f64), view: (f64, f64, f64)) -> Canvas {
        match (flat, back) {
            (Canvas::Cpu(f), Canvas::Cpu(b)) => Canvas::Cpu(effects::lean(&f, &b, r, margin, tilt, view)),
            (Canvas::Gpu(_, f), Canvas::Gpu(g, mut b)) => {
                b.lean(f, r, margin, tilt, view);
                Canvas::Gpu(g, b)
            }
            (_, b) => b,
        }
    }
    pub fn join(turn: &Turn, a: Canvas, b: Canvas) -> Canvas {
        match (a, b) {
            (Canvas::Cpu(a), Canvas::Cpu(b)) => Canvas::Cpu(effects::join(turn, a, b)),
            (Canvas::Gpu(g, a), Canvas::Gpu(_, b)) => Canvas::Gpu(g, Layer::join(turn, a, b)),
            (a, _) => a,
        }
    }
    pub fn average(v: Vec<Canvas>) -> Canvas {
        let (mut cpu, mut gpu, mut card) = (vec![], vec![], None);
        for c in v {
            match c {
                Canvas::Cpu(f) => cpu.push(f),
                Canvas::Gpu(g, l) => {
                    gpu.push(l);
                    card = Some(g);
                }
            }
        }
        match card {
            Some(g) => Canvas::Gpu(g, Layer::average(gpu)),
            None => Canvas::Cpu(effects::average(&cpu)),
        }
    }
}
