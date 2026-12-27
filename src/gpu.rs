//! Drawing on the graphics card. A frame is first written down as a list of steps and then drawn in one go.
//! The same steps exist for the processor in `paint`, `effects` and `scale`; `canvas` picks one or the other.
use crate::joins::Turn;
use crate::media::{View, Yuv};
use crate::paint;
use crate::project::*;
use crate::scale::RectF;
use bytemuck::{Pod, Zeroable};
use rayon::prelude::*;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;
use wgpu::TextureFormat as Fmt;

/// One rectangle with a kind; see gpu.wgsl for what the numbers mean to each kind.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Default)]
struct Step {
    bb: [f32; 4],
    color: [f32; 4],
    a: [f32; 4],
    b: [f32; 4],
    c: [f32; 4],
    d: [f32; 4],
    e: [f32; 4],
    kind: [f32; 4],
}

type Key = (u32, u32, Fmt);
type Shelf = Mutex<HashMap<Key, Vec<(wgpu::Texture, wgpu::TextureView)>>>;
/// A texture that goes back on the shelf when nobody needs it any more.
pub struct Tex {
    t: Option<(wgpu::Texture, wgpu::TextureView)>,
    key: Key,
    home: Arc<Shelf>,
}
impl Tex {
    fn view(&self) -> &wgpu::TextureView {
        &self.t.as_ref().unwrap().1
    }
    fn raw(&self) -> &wgpu::Texture {
        &self.t.as_ref().unwrap().0
    }
}
impl Drop for Tex {
    fn drop(&mut self) {
        let mut s = self.home.lock().unwrap();
        // Sizes that went out of use are let go.
        if s.values().map(|v| v.len()).sum::<usize>() > 60 {
            s.clear();
        }
        s.entry(self.key).or_default().push(self.t.take().unwrap());
    }
}
/// A picture in three planes.
pub struct Planes {
    pub w: usize,
    pub h: usize,
    p: [Tex; 3],
}

#[derive(Clone)]
enum Src {
    None,
    Planes(Arc<Planes>, Option<Arc<Tex>>),
    One(Arc<Tex>),
    Layer(Arc<Layer>),
    Two(Arc<Layer>, Arc<Layer>),
    /// This canvas as it is so far.
    Own,
    /// This canvas in coarse cells: corners and cell size.
    Cells([usize; 4], usize),
}
/// A canvas on the graphics card, as the list of steps that make it.
#[derive(Clone)]
pub struct Layer {
    pub w: usize,
    pub h: usize,
    /// Keeps more than 8 bits, for sums of many pictures.
    deep: bool,
    steps: Vec<(Step, Src)>,
}
/// Who stays in a camera picture.
pub enum Keep {
    All,
    Mask(Arc<Tex>),
    Green([u8; 3], f64),
}

fn four(r: RectF) -> [f32; 4] {
    [r.x as f32, r.y as f32, r.w as f32, r.h as f32]
}
fn ink(c: [u8; 3]) -> [f32; 4] {
    let c = paint::yuv(c);
    [c[0] / 255.0, c[1] / 255.0, c[2] / 255.0, 1.0]
}
const DARK: [f32; 4] = [16.0 / 255.0, 128.0 / 255.0, 128.0 / 255.0, 1.0];
fn grow(r: RectF, by: f64) -> RectF {
    RectF::new(r.x - by, r.y - by, r.w + 2.0 * by, r.h + 2.0 * by)
}

impl Layer {
    pub fn new(w: usize, h: usize) -> Layer {
        Layer { w: (w & !1).max(2), h: (h & !1).max(2), deep: false, steps: vec![] }
    }
    fn all(&self) -> RectF {
        RectF::new(0.0, 0.0, self.w as f64, self.h as f64)
    }
    fn put(&mut self, kind: u32, r: RectF, mut s: Step, src: Src) {
        let (x0, y0) = (r.x.floor().clamp(0.0, self.w as f64), r.y.floor().clamp(0.0, self.h as f64));
        let (x1, y1) = ((r.x + r.w).ceil().clamp(0.0, self.w as f64), (r.y + r.h).ceil().clamp(0.0, self.h as f64));
        if x1 > x0 && y1 > y0 {
            s.bb = [x0 as f32, y0 as f32, (x1 - x0) as f32, (y1 - y0) as f32];
            s.kind = [kind as f32, self.w as f32, self.h as f32, 0.0];
            self.steps.push((s, src));
        }
    }
    pub fn fill(&mut self, color: [u8; 3], k: f64) {
        self.put(0, self.all(), Step { color: ink(color), a: [k as f32, 0.0, 0.0, 0.0], ..Default::default() }, Src::None);
    }
    /// A filled rounded rectangle.
    pub fn round(&mut self, r: RectF, rad: f64, k: f64, color: [u8; 3]) {
        self.put(1, grow(r, 1.0), Step { color: ink(color), a: four(r), b: [rad as f32, k as f32, 0.0, 0.0], ..Default::default() }, Src::None);
    }
    /// A rounded rectangle that fades out over `range`, starting `off` inside its edge.
    pub fn soft(&mut self, r: RectF, rad: f64, off: f64, range: f64, k: f64, color: [u8; 3]) {
        self.put(2, grow(r, range - off + 1.0), Step { color: ink(color), a: four(r), b: [rad as f32, off as f32, range as f32, k as f32], ..Default::default() }, Src::None);
    }
    pub fn shadow(&mut self, r: RectF, rad: f64, size: f64, strength: f64) {
        if size >= 1.0 && strength > 0.0 {
            self.soft(RectF { y: r.y + size * 0.25, ..r }, rad + size * 0.4, size * 0.3, size * 1.3, strength, [0; 3]);
        }
    }
    pub fn ring(&mut self, x: f64, y: f64, size: f64, k: f64, filled: bool, color: [u8; 3]) {
        let r = size * (0.25 + 0.75 * (1.0 - (1.0 - k).powi(3)));
        let s = Step { color: ink(color), a: [x as f32, y as f32, r as f32, (size * 0.10) as f32], b: [(1.0 - k) as f32, filled as u32 as f32, 0.0, 0.0], ..Default::default() };
        self.put(3, grow(RectF::new(x, y, 0.0, 0.0), size + 2.0), s, Src::None);
    }
    pub fn spotlight(&mut self, area: RectF, x: f64, y: f64, r: f64, k: f64) {
        self.put(4, area, Step { color: DARK, a: [x as f32, y as f32, r as f32, k as f32], ..Default::default() }, Src::None);
    }
    #[allow(clippy::too_many_arguments)]
    pub fn shape(&mut self, form: Form, a: (f64, f64), b: (f64, f64), line: f64, fill: bool, grown: f64, fade: f64, color: [u8; 3]) {
        if grown <= 0.0 || fade <= 0.0 {
            return;
        }
        let (f, w) = (fade as f32, line.max(1.0));
        let r = RectF::new(a.0.min(b.0), a.1.min(b.1), (b.0 - a.0).abs(), (b.1 - a.1).abs());
        let bb = grow(r, line * 4.0 + 4.0);
        match form {
            Form::Arrow | Form::Line => {
                let q = (a.0 + (b.0 - a.0) * grown, a.1 + (b.1 - a.1) * grown);
                let long = ((q.0 - a.0).powi(2) + (q.1 - a.1).powi(2)).sqrt().max(0.01);
                let u = ((q.0 - a.0) / long, (q.1 - a.1) / long);
                let head = (w * 4.2).min(long);
                let tip = form == Form::Arrow;
                let end = if tip { (q.0 - u.0 * head * 0.8, q.1 - u.1 * head * 0.8) } else { q };
                for halo in [1.0, 0.0] {
                    let s = Step {
                        color: if halo > 0.0 { DARK } else { ink(color) },
                        a: [a.0 as f32, a.1 as f32, end.0 as f32, end.1 as f32],
                        b: [q.0 as f32, q.1 as f32, u.0 as f32, u.1 as f32],
                        c: [w as f32, head as f32, tip as u32 as f32, f],
                        d: [halo, 0.0, 0.0, 0.0],
                        ..Default::default()
                    };
                    self.put(5, bb, s, Src::None);
                }
            }
            Form::Box | Form::Ellipse => {
                for part in [2.0, 1.0, 0.0] {
                    if part == 2.0 && !fill {
                        continue;
                    }
                    let s = Step { color: if part == 1.0 { DARK } else { ink(color) }, a: four(r), b: [w as f32, grown as f32, f, (form == Form::Box) as u32 as f32], c: [part, 0.0, 0.0, 0.0], ..Default::default() };
                    self.put(6, bb, s, Src::None);
                }
            }
            Form::Marker => {
                let area = RectF { w: r.w * grown, ..r };
                self.put(13, area, Step { color: ink(color), a: four(area), b: [(r.h * 0.12) as f32, f, 0.0, 0.0], ..Default::default() }, Src::Own);
            }
            Form::Step => {
                let rad = r.w.min(r.h) / 2.0 * grown;
                let disc = |rad: f64| grow(RectF::new(r.x + r.w / 2.0, r.y + r.h / 2.0, 0.0, 0.0), rad);
                let d = disc(rad);
                self.soft(RectF { y: d.y + rad * 0.12, ..d }, rad, 0.0, rad * 0.5, 0.4 * fade, [0; 3]);
                self.round(d, rad, fade, [255; 3]);
                self.round(disc(rad * 0.88), rad * 0.88, fade, color);
            }
        }
    }
    pub fn dot(&mut self, x: f64, y: f64, r: f64, alpha: f64, color: [u8; 3]) {
        let disc = |x: f64, y: f64, r: f64| RectF::new(x - r, y - r, 2.0 * r, 2.0 * r);
        self.soft(disc(x, y + 0.08 * r, r), r, 0.5 * r, r, 0.7 * alpha, [0; 3]);
        self.round(disc(x, y, r), r, alpha, [255; 3]);
        self.round(disc(x, y, r * 0.8), r * 0.8, alpha, color);
    }
    pub fn pointer(&mut self, shape: crate::capture::Shape, x: f64, y: f64, size: f64, alpha: f64, light: bool) {
        use crate::capture::Shape;
        if shape == Shape::Hidden || alpha <= 0.0 {
            return;
        }
        let rim = if shape == Shape::Text { 0.03 } else { 0.045 };
        let n = match shape { Shape::Text => 1.0, Shape::Hand => 2.0, _ => 0.0 };
        let bb = RectF::new(x - 0.4 * size, y - 0.6 * size, 1.2 * size + 2.0, 1.9 * size + 2.0);
        let (edge, body) = if light || shape == Shape::Hand { ([25; 3], [255; 3]) } else { ([255; 3], [12; 3]) };
        for (part, c, rim) in [(0.0, [0; 3], rim), (1.0, edge, rim), (2.0, body, 0.0)] {
            self.put(8, bb, Step { color: ink(c), a: [x as f32, y as f32, size as f32, n], b: [part, rim, alpha as f32, 0.0], ..Default::default() }, Src::None);
        }
    }
    /// Text or a small picture with straight alpha, `k` times its size.
    pub fn sprite(&mut self, t: &Arc<Tex>, x: i64, y: i64, k: f64, opacity: f64) {
        let (x, y) = ((x & !1) as f64, (y & !1) as f64);
        let (w, h) = if k == 1.0 { (t.key.0 as f64, t.key.1 as f64) } else { ((t.key.0 as f64 * k).floor(), (t.key.1 as f64 * k).floor()) };
        self.put(9, RectF::new(x, y, w, h), Step { a: [x as f32, y as f32, k as f32, opacity.clamp(0.0, 1.0) as f32], ..Default::default() }, Src::One(t.clone()));
    }
    /// The `crop` part of a picture so that it fills `to`.
    #[allow(clippy::too_many_arguments)]
    pub fn picture(&mut self, p: &Arc<Planes>, crop: RectF, to: RectF, radius: f64, sharp: bool, tune: &Tune, keep: &Keep, flip: bool) {
        let even = |v: f64, max: usize| ((v / 2.0).round() * 2.0).clamp(0.0, max as f64);
        let (x0, x1) = (even(to.x, self.w), even(to.x + to.w, self.w));
        let (y0, y1) = (even(to.y, self.h), even(to.y + to.h, self.h));
        if x1 <= x0 || y1 <= y0 || crop.w < 1.0 || crop.h < 1.0 {
            return;
        }
        let radius = radius.min(to.w / 2.0).min(to.h / 2.0).max(0.0);
        let b = |v: bool| v as u32 as f32;
        let (e, mask) = match keep {
            Keep::All => ([0.0; 4], None),
            Keep::Mask(m) => ([0.0, 0.0, 0.0, 1.0], Some(m.clone())),
            Keep::Green(c, reach) => { let c = ink(*c); ([c[1] - DARK[1], c[2] - DARK[2], *reach as f32, 2.0], None) }
        };
        let s = Step { a: four(crop), b: four(to), c: [radius as f32, b(sharp), 1.0, b(flip)], d: [tune.light as f32, tune.contrast as f32, tune.colour as f32, tune.warmth as f32], e, ..Default::default() };
        self.put(10, RectF::new(x0, y0, x1 - x0, y1 - y0), s, Src::Planes(p.clone(), mask));
    }
    /// Another canvas over this one.
    pub fn layer(&mut self, l: Layer, from: RectF, to: RectF, k: f64) {
        self.put(11, to, Step { a: four(from), b: four(to), c: [k as f32, 0.0, 0.0, 0.0], ..Default::default() }, Src::Layer(Arc::new(l)));
    }
    /// The average of several pictures of one moment.
    pub fn average(v: Vec<Layer>) -> Layer {
        let mut o = Layer { deep: true, ..Layer::new(v[0].w, v[0].h) };
        for (i, l) in v.into_iter().enumerate() {
            o.layer(l, o.all(), o.all(), 1.0 / (i + 1) as f64);
        }
        o
    }
    /// The picture between two clips; the same as `effects::join`.
    pub fn join(turn: &Turn, a: Layer, b: Layer) -> Layer {
        let (all, k) = (a.all(), turn.k);
        match turn.how {
            Join::Cut | Join::Glide => if k < 0.5 { a } else { b },
            Join::Dissolve => {
                let mut o = a;
                o.layer(b, all, all, k * k * (3.0 - 2.0 * k));
                o
            }
            Join::Flash => {
                let mut o = if k < 0.5 { a } else { b };
                o.fill([255; 3], (1.0 - (2.0 * k - 1.0).abs()).powf(0.7));
                o
            }
            _ => {
                let p = turn.plan(a.w, a.h);
                let mut o = Layer::new(a.w / p.less, a.h / p.less);
                let small = |l: Layer| {
                    if p.less == 1 {
                        return l;
                    }
                    let mut s = Layer::new(o.w, o.h);
                    s.layer(l, all, s.all(), 1.0);
                    s
                };
                let pair = Src::Two(Arc::new(small(a)), Arc::new(small(b)));
                let light = |c: [f32; 3]| [c[0], c[1], c[2], 1.0];
                let s = Step { a: [p.id as f32, p.k, p.px, p.open], b: [p.dir.x, p.dir.y, p.half.x, p.half.y], c: [p.taps as f32, 0.0, 0.0, 0.0], d: light(p.glow[0]), e: light(p.glow[1]), ..Default::default() };
                o.put(18, o.all(), s, pair);
                if p.less == 1 {
                    return o;
                }
                let mut big = Layer::new(all.w as usize, all.h as usize);
                big.layer(o.clone(), o.all(), all, 1.0);
                big
            }
        }
    }
    /// Leans the part of `flat` inside `r` in space over this canvas; see `effects::lean`.
    pub fn lean(&mut self, flat: Layer, r: RectF, margin: f64, tilt: (f64, f64), view: (f64, f64, f64)) {
        let m = crate::effects::lean_back((flat.w as f64, flat.h as f64), self.w as f64, r, tilt, view);
        let row = |r: [f64; 3]| [r[0] as f32, r[1] as f32, r[2] as f32, 0.0];
        let s = Step { a: row(m[0]), b: row(m[1]), c: row(m[2]), d: four(r), e: [margin.max(1.5) as f32, 0.0, 0.0, 0.0], ..Default::default() };
        self.put(12, self.all(), s, Src::Layer(Arc::new(flat)));
    }
    /// Strong enough that passwords cannot be read back; the cells of `render::blur_area`.
    pub fn blur(&mut self, r: RectF) {
        let c = |v: f64, m: usize| v.clamp(0.0, m as f64) as usize & !1;
        let (x0, x1, y0, y1) = (c(r.x, self.w), c(r.x + r.w, self.w), c(r.y, self.h), c(r.y + r.h, self.h));
        if x1 <= x0 + 2 || y1 <= y0 + 2 {
            return;
        }
        let cell = (self.h / 36).max(8) & !1;
        let at = RectF::new(x0 as f64, y0 as f64, (x1 - x0) as f64, (y1 - y0) as f64);
        self.put(15, at, Step { a: four(at), b: [cell as f32, 0.0, 0.0, 0.0], ..Default::default() }, Src::Cells([x0, y0, x1, y1], cell));
    }
    pub fn drifting(&mut self, c: [[u8; 3]; 2], t: f64) {
        let (a, b) = (ink(c[0]), ink(c[1]));
        let glow = [a[0] + (230.0 / 255.0 - a[0]) * 0.35, (a[1] + b[1]) / 2.0, (a[2] + b[2]) / 2.0, 1.0];
        let turn = |s: f64, p: f64, far: f64| (0.5 + (t * s + p).sin() * 0.5 * far) as f32;
        let d = [turn(0.31, 0.0, 1.1), turn(0.23, 1.0, 1.1), turn(0.19, 2.5, 1.3), turn(0.29, 4.0, 1.2)];
        self.put(16, self.all(), Step { a, b, c: glow, d, ..Default::default() }, Src::None);
    }
    fn count(&self) -> usize {
        self.steps.iter().map(|(_, s)| 1 + match s { Src::Layer(l) => l.count(), Src::Two(a, b) => a.count() + b.count(), Src::Cells(..) => 1, _ => 0 }).sum()
    }
}

pub struct Gpu {
    dev: wgpu::Device,
    queue: wgpu::Queue,
    pipes: HashMap<Fmt, wgpu::RenderPipeline>,
    group: wgpu::BindGroupLayout,
    smooth: wgpu::Sampler,
    blank: wgpu::TextureView,
    shelf: Arc<Shelf>,
    /// Buffers for finished frames.
    out: Arc<Mutex<Vec<wgpu::Buffer>>>,
    /// Set for good when the card or its driver gives up.
    bad: Arc<AtomicBool>,
    pub name: String,
}
/// A frame that is still being drawn.
pub struct Pending {
    g: Arc<Gpu>,
    buf: Option<wgpu::Buffer>,
    rx: Receiver<bool>,
    at: wgpu::SubmissionIndex,
    w: usize,
    h: usize,
}
const DEEP: Fmt = Fmt::Rgba16Float;
const NORMAL: Fmt = Fmt::Rgba8Unorm;
const BYTE: Fmt = Fmt::R8Unorm;

/// Software that only pretends to be a graphics card is slower than our own code. Tests may ask for it.
pub fn pretend_allowed() -> bool {
    std::env::var_os("ZIGFRAME_GPU").is_some_and(|v| v == "software")
}

/// Every card that may do, the strongest first.
fn cards() -> Vec<wgpu::Adapter> {
    let backends = if cfg!(windows) { wgpu::Backends::DX12 | wgpu::Backends::VULKAN } else if cfg!(target_os = "macos") { wgpu::Backends::METAL } else { wgpu::Backends::VULKAN };
    let ins = wgpu::Instance::new(wgpu::InstanceDescriptor { backends, flags: wgpu::InstanceFlags::empty(), ..wgpu::InstanceDescriptor::new_without_display_handle() });
    let mut all = pollster::block_on(ins.enumerate_adapters(backends));
    all.retain(|a| a.get_info().device_type != wgpu::DeviceType::Cpu || pretend_allowed());
    all.sort_by_key(|a| {
        let i = a.get_info();
        let kind = match i.device_type { wgpu::DeviceType::DiscreteGpu => 0, wgpu::DeviceType::IntegratedGpu => 1, wgpu::DeviceType::VirtualGpu => 2, _ => 3 };
        (kind, i.backend != wgpu::Backend::Vulkan)
    });
    all
}
/// Name, interface and driver: another driver makes it another card.
fn id(a: &wgpu::Adapter) -> String {
    let i = a.get_info();
    format!("{}|{:?}|{} {}", i.name, i.backend, i.driver, i.driver_info).replace(['\t', '\n', '\r'], " ")
}
pub fn plain(id: &str) -> &str {
    id.split('|').next().unwrap_or(id)
}
pub fn list() -> Vec<String> {
    cards().iter().map(id).collect()
}
pub fn open(card: &str) -> Result<Arc<Gpu>, String> {
    let a = cards().into_iter().find(|a| id(a) == card).ok_or("the graphics card is gone")?;
    Gpu::with(&a).map(Arc::new)
}

/// Everything the card runs, with the numbers of the transitions filled in.
fn program() -> String {
    let mut s = format!("{}\n{}", include_str!("gpu.wgsl"), include_str!("joins.wgsl"));
    for x in crate::joins::GROUPS.iter().flat_map(|g| g.1) {
        s += &format!("const {}_ = {}u;\n", format!("{:?}", x.how).to_uppercase(), x.how as u32);
    }
    s
}

struct Run<'a> {
    enc: &'a mut wgpu::CommandEncoder,
    steps: Vec<Step>,
    buf: &'a wgpu::Buffer,
}

impl Gpu {
    fn with(a: &wgpu::Adapter) -> Result<Gpu, String> {
        let most = a.limits().max_texture_dimension_2d;
        if most < 8192 {
            return Err("the graphics card is too old".into());
        }
        let limits = wgpu::Limits { max_texture_dimension_2d: most.min(16384), ..wgpu::Limits::default() };
        let d = wgpu::DeviceDescriptor { required_limits: limits, memory_hints: wgpu::MemoryHints::MemoryUsage, ..Default::default() };
        let (dev, queue) = pollster::block_on(a.request_device(&d)).map_err(|e| e.to_string())?;
        let bad = Arc::new(AtomicBool::new(false));
        let (b1, b2) = (bad.clone(), bad.clone());
        dev.on_uncaptured_error(Arc::new(move |e: wgpu::Error| {
            if !b1.swap(true, Relaxed) {
                eprintln!("zigframe: graphics card: {e}");
            }
        }));
        dev.set_device_lost_callback(move |_, _| b2.store(true, Relaxed));
        let code = dev.create_shader_module(wgpu::ShaderModuleDescriptor { label: None, source: wgpu::ShaderSource::Wgsl(program().into()) });
        let tex = |n| wgpu::BindGroupLayoutEntry {
            binding: n,
            visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
            ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false },
            count: None,
        };
        let sam = wgpu::BindGroupLayoutEntry { binding: 4, visibility: wgpu::ShaderStages::VERTEX_FRAGMENT, ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering), count: None };
        let group = dev.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: None, entries: &[tex(0), tex(1), tex(2), tex(3), sam] });
        let layout = dev.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: None, bind_group_layouts: &[Some(&group)], immediate_size: 0 });
        let attrs: Vec<wgpu::VertexAttribute> = (0..8).map(|i| wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x4, offset: i * 16, shader_location: i as u32 }).collect();
        let over = wgpu::BlendComponent { src_factor: wgpu::BlendFactor::One, dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha, operation: wgpu::BlendOperation::Add };
        let pipe = |f: Fmt| {
            let p = dev.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: None,
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: &code,
                    entry_point: Some("vs"),
                    compilation_options: Default::default(),
                    buffers: &[Some(wgpu::VertexBufferLayout { array_stride: 128, step_mode: wgpu::VertexStepMode::Instance, attributes: &attrs })],
                },
                primitive: wgpu::PrimitiveState { topology: wgpu::PrimitiveTopology::TriangleStrip, ..Default::default() },
                depth_stencil: None,
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &code,
                    entry_point: Some("fs"),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState { format: f, blend: (f != BYTE).then_some(wgpu::BlendState { color: over, alpha: over }), write_mask: wgpu::ColorWrites::ALL })],
                }),
                multiview_mask: None,
                cache: None,
            });
            (f, p)
        };
        let pipes = [pipe(NORMAL), pipe(DEEP), pipe(BYTE)].into_iter().collect();
        let smooth = dev.create_sampler(&wgpu::SamplerDescriptor { mag_filter: wgpu::FilterMode::Linear, min_filter: wgpu::FilterMode::Linear, ..Default::default() });
        let blank = Self::fresh(&dev, (1, 1, BYTE)).1;
        let i = a.get_info();
        let g = Gpu { dev, queue, pipes, group, smooth, blank, shelf: Default::default(), out: Default::default(), bad, name: i.name };
        if g.bad.load(Relaxed) { Err("the graphics card cannot run the effects".into()) } else { Ok(g) }
    }
    #[cfg(test)]
    pub fn lose(&self) {
        self.dev.destroy();
    }
    pub fn ok(&self) -> bool {
        !self.bad.load(Relaxed)
    }

    fn fresh(dev: &wgpu::Device, (w, h, format): Key) -> (wgpu::Texture, wgpu::TextureView) {
        use wgpu::TextureUsages as U;
        let t = dev.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: U::TEXTURE_BINDING | U::RENDER_ATTACHMENT | U::COPY_SRC | U::COPY_DST,
            view_formats: &[],
        });
        let v = t.create_view(&Default::default());
        (t, v)
    }
    fn tex(&self, key: Key) -> Tex {
        let old = self.shelf.lock().unwrap().get_mut(&key).and_then(|v| v.pop());
        Tex { t: Some(old.unwrap_or_else(|| Self::fresh(&self.dev, key))), key, home: self.shelf.clone() }
    }
    /// Sends one plane of bytes over.
    fn send(&self, data: &[u8], stride: usize, w: usize, h: usize, format: Fmt) -> Tex {
        let t = self.tex((w as u32, h as u32, format));
        let size = wgpu::Extent3d { width: w as u32, height: h as u32, depth_or_array_layers: 1 };
        self.queue.write_texture(t.raw().as_image_copy(), data, wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(stride as u32), rows_per_image: None }, size);
        t
    }
    pub fn planes(&self, v: &View) -> Arc<Planes> {
        let (w, h) = (v.w & !1, v.h & !1);
        let p = [0, 1, 2].map(|i| {
            let k = if i == 0 { 1 } else { 2 };
            self.send(v.data[i], v.stride[i], w / k, h / k, BYTE)
        });
        Arc::new(Planes { w, h, p })
    }
    pub fn mask(&self, m: &crate::effects::Mask) -> Arc<Tex> {
        Arc::new(self.send(&m.a, m.w, m.w, m.h, BYTE))
    }
    /// Text and small pictures, as Y, U, V and how solid.
    pub fn small(&self, w: usize, h: usize, yuva: &[[u8; 4]]) -> Arc<Tex> {
        Arc::new(self.send(bytemuck::cast_slice(yuva), w * 4, w, h, NORMAL))
    }

    fn bind(&self, t: [&wgpu::TextureView; 4]) -> wgpu::BindGroup {
        let e = |n: u32| wgpu::BindGroupEntry { binding: n, resource: wgpu::BindingResource::TextureView(t[n as usize]) };
        let s = wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::Sampler(&self.smooth) };
        self.dev.create_bind_group(&wgpu::BindGroupDescriptor { label: None, layout: &self.group, entries: &[e(0), e(1), e(2), e(3), s] })
    }
    fn pass(&self, r: &mut Run, to: &Tex, first: bool) -> wgpu::RenderPass<'static> {
        let c = |v: f32| v as f64;
        let clear = wgpu::Color { r: c(DARK[0]), g: c(DARK[1]), b: c(DARK[2]), a: 1.0 };
        let ops = wgpu::Operations { load: if first { wgpu::LoadOp::Clear(clear) } else { wgpu::LoadOp::Load }, store: wgpu::StoreOp::Store };
        let mut p = r
            .enc
            .begin_render_pass(&wgpu::RenderPassDescriptor { color_attachments: &[Some(wgpu::RenderPassColorAttachment { view: to.view(), depth_slice: None, resolve_target: None, ops })], ..Default::default() })
            .forget_lifetime();
        p.set_pipeline(&self.pipes[&to.key.2]);
        p.set_vertex_buffer(0, r.buf.slice(..));
        p
    }
    fn draw(r: &mut Run, p: &mut wgpu::RenderPass, group: &wgpu::BindGroup, s: Step) {
        let n = r.steps.len() as u32;
        r.steps.push(s);
        p.set_bind_group(0, group, &[]);
        p.draw(0..4, n..n + 1);
    }
    fn run(&self, l: &Layer, r: &mut Run) -> Tex {
        let to = self.tex((l.w as u32, l.h as u32, if l.deep { DEEP } else { NORMAL }));
        let none = self.bind([&self.blank; 4]);
        let mut pass: Option<wgpu::RenderPass> = None;
        let mut first = true;
        let copy = |r: &mut Run| {
            let t = self.tex(to.key);
            r.enc.copy_texture_to_texture(to.raw().as_image_copy(), t.raw().as_image_copy(), to.raw().size());
            t
        };
        for (s, src) in &l.steps {
            let mut other = None;
            // Whatever another picture is needed for has to be ready before this one goes on.
            let ready = match src {
                Src::Layer(_) | Src::Two(..) | Src::Own | Src::Cells(..) => {
                    if first && !matches!(src, Src::Layer(_) | Src::Two(..)) {
                        drop(self.pass(r, &to, true));
                        first = false;
                    }
                    pass = None;
                    match src {
                        Src::Layer(l) => Some(self.run(l, r)),
                        Src::Two(a, b) => {
                            let a = self.run(a, r);
                            other = Some(self.run(b, r));
                            Some(a)
                        }
                        Src::Own => Some(copy(r)),
                        Src::Cells(c, cell) => {
                            let own = copy(r);
                            let (nx, ny) = ((c[2] - c[0]).div_ceil(*cell), (c[3] - c[1]).div_ceil(*cell));
                            let grid = self.tex((nx as u32, ny as u32, NORMAL));
                            let g = self.bind([own.view(), &self.blank, &self.blank, &self.blank]);
                            let s = Step { bb: [0.0, 0.0, nx as f32, ny as f32], a: c.map(|v| v as f32), b: [*cell as f32, 0.0, 0.0, 0.0], kind: [14.0, nx as f32, ny as f32, 0.0], ..Default::default() };
                            let mut p = self.pass(r, &grid, true);
                            Self::draw(r, &mut p, &g, s);
                            Some(grid)
                        }
                        _ => None,
                    }
                }
                _ => None,
            };
            let b = &self.blank;
            let group = match src {
                Src::Planes(p, m) => Some(self.bind([p.p[0].view(), p.p[1].view(), p.p[2].view(), m.as_ref().map_or(b, |m| m.view())])),
                Src::One(t) => Some(self.bind([t.view(), b, b, b])),
                _ => ready.as_ref().map(|t| self.bind([t.view(), other.as_ref().map_or(b, |t| t.view()), b, b])),
            };
            if pass.is_none() {
                pass = Some(self.pass(r, &to, std::mem::take(&mut first)));
            }
            Self::draw(r, pass.as_mut().unwrap(), group.as_ref().unwrap_or(&none), *s);
        }
        if first {
            drop(self.pass(r, &to, true));
        }
        to
    }

    /// Draws a finished list of steps and starts bringing the result back.
    pub fn start(self: &Arc<Self>, l: &Layer) -> Pending {
        let mut enc = self.dev.create_command_encoder(&Default::default());
        let buf = self.dev.create_buffer(&wgpu::BufferDescriptor { label: None, size: (l.count() as u64 + 1) * 128, usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let mut r = Run { enc: &mut enc, steps: vec![], buf: &buf };
        let t = self.run(l, &mut r);
        let (w, h) = (l.w as u32, l.h as u32 / 2 * 3);
        let flat = self.tex((w, h, BYTE));
        {
            let g = self.bind([t.view(), &self.blank, &self.blank, &self.blank]);
            let mut p = self.pass(&mut r, &flat, true);
            Self::draw(&mut r, &mut p, &g, Step { bb: [0.0, 0.0, w as f32, h as f32], kind: [17.0, w as f32, h as f32, 0.0], ..Default::default() });
        }
        self.queue.write_buffer(&buf, 0, bytemuck::cast_slice(&r.steps));
        let row = w.next_multiple_of(256);
        let size = row as u64 * h as u64;
        let old = { let mut o = self.out.lock().unwrap(); o.iter().position(|b| b.size() == size).map(|i| o.swap_remove(i)) };
        let back = old.unwrap_or_else(|| self.dev.create_buffer(&wgpu::BufferDescriptor { label: None, size, usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false }));
        enc.copy_texture_to_buffer(flat.raw().as_image_copy(), wgpu::TexelCopyBufferInfo { buffer: &back, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: None } }, flat.raw().size());
        let at = self.queue.submit([enc.finish()]);
        let (tx, rx) = std::sync::mpsc::channel();
        back.slice(..).map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r.is_ok());
        });
        Pending { g: self.clone(), buf: Some(back), rx, at, w: l.w, h: l.h }
    }
}
impl Pending {
    /// Waits for the frame. None when the graphics card has failed.
    pub fn take(mut self) -> Option<Yuv> {
        let g = &self.g;
        let r = (|| {
            g.dev.poll(wgpu::PollType::Wait { submission_index: Some(self.at.clone()), timeout: Some(Duration::from_secs(10)) }).ok()?;
            if !self.rx.recv_timeout(Duration::from_secs(1)).ok()? || !g.ok() {
                return None;
            }
            let buf = self.buf.take()?;
            let (w, h) = (self.w, self.h);
            let mut f = Yuv { w, h, y: Vec::with_capacity(w * h), u: Vec::with_capacity(w * h / 4), v: Vec::with_capacity(w * h / 4) };
            {
                let m = buf.slice(..).get_mapped_range().ok()?;
                let row = w.next_multiple_of(256);
                let (top, low) = m.split_at(row * h);
                let gather = |src: &[u8], from: usize, n: usize, rows: usize, to: &mut Vec<u8>| {
                    to.resize(n * rows, 0);
                    to.par_chunks_mut(n * 64).zip(src.par_chunks(row * 64)).for_each(|(t, s)| {
                        t.chunks_mut(n).zip(s.chunks(row)).for_each(|(t, s)| t.copy_from_slice(&s[from..from + n]));
                    });
                };
                gather(top, 0, w, h, &mut f.y);
                gather(low, 0, w / 2, h / 2, &mut f.u);
                gather(low, w / 2, w / 2, h / 2, &mut f.v);
            }
            buf.unmap();
            let mut o = g.out.lock().unwrap();
            o.truncate(7);
            o.push(buf);
            Some(f)
        })();
        if r.is_none() {
            g.bad.store(true, Relaxed);
        }
        r
    }
}

static CARD: OnceLock<Mutex<Option<Arc<Gpu>>>> = OnceLock::new();
fn card() -> &'static Mutex<Option<Arc<Gpu>>> {
    CARD.get_or_init(Default::default)
}
/// The graphics card everything is drawn with, once it has proved itself.
pub fn get() -> Option<Arc<Gpu>> {
    card().lock().unwrap().clone().filter(|g| g.ok())
}
pub fn set(g: Option<Arc<Gpu>>) {
    *card().lock().unwrap() = g;
}
