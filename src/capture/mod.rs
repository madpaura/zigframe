//! Screen sources. Each backend hands packed 32-bit frames to a callback, only when something changed.
use crate::media::Res;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
pub use linux::*;
#[cfg(target_os = "macos")]
mod mac;
#[cfg(target_os = "macos")]
pub use mac::*;
#[cfg(any(windows, test))]
mod steady;
#[cfg(windows)]
mod desk;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::*;

#[derive(Clone, Copy, Debug, PartialEq, Default, serde::Serialize, serde::Deserialize)]
pub struct Area {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}
impl Area {
    pub fn intersect(self, o: Area) -> Area {
        let (x, y) = (self.x.max(o.x), self.y.max(o.y));
        let (r, b) = ((self.x + self.w).min(o.x + o.w), (self.y + self.h).min(o.y + o.h));
        Area { x, y, w: ((r - x).max(0)) & !1, h: ((b - y).max(0)) & !1 }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Monitor {
    pub name: String,
    pub area: Area,
    /// GPU duplication output (Windows) or display number (macOS).
    pub output: Option<i32>,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Window {
    pub title: String,
    pub area: Area,
}
#[derive(Clone, Debug, Default)]
pub struct Targets {
    pub monitors: Vec<Monitor>,
    pub windows: Vec<Window>,
    /// The desktop shows its own picker (Wayland), so the lists are empty.
    pub system_picker: bool,
}
impl Targets {
    pub fn bounds(&self) -> Area {
        let mut it = self.monitors.iter().map(|m| m.area);
        let Some(f) = it.next() else { return Area::default() };
        it.fold(f, |a, b| {
            let (x, y) = (a.x.min(b.x), a.y.min(b.y));
            Area { x, y, w: (a.x + a.w).max(b.x + b.w) - x, h: (a.y + a.h).max(b.y + b.h) - y }
        })
    }
}

/// egui points to the unit of `Area`: pixels, except on macOS, where the desktop itself is measured in points.
pub fn desktop_scale(ctx: &egui::Context) -> f32 {
    if cfg!(target_os = "macos") { ctx.zoom_factor() } else { ctx.pixels_per_point() }
}

/// The bar with the recording controls, in desktop pixels, while it is on the screen.
static BAR: std::sync::Mutex<(bool, Area)> = std::sync::Mutex::new((false, Area { x: 0, y: 0, w: 0, h: 0 }));
pub fn show_bar(on: bool) {
    BAR.lock().unwrap().0 = on;
}
pub fn set_bar_rect(a: Area) {
    BAR.lock().unwrap().1 = a;
}
pub fn bar() -> Option<Area> {
    let b = *BAR.lock().unwrap();
    Some(b.1).filter(|a| b.0 && a.w > 0)
}

#[derive(Clone, Copy, Debug)]
pub struct Shot<'a> {
    pub w: usize,
    pub h: usize,
    pub data: &'a [u8],
    pub stride: usize,
    pub rgb: bool,
}

/// What to do with the mouse pointer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Cursor {
    /// Part of the picture.
    #[cfg_attr(windows, allow(dead_code))]
    Drawn,
    /// Left out of the picture and reported on the side, so it can be styled later.
    Separate,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shape {
    Arrow,
    Text,
    Hand,
    Hidden,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pointer {
    /// Fractions of the captured picture; outside 0..1 when the mouse is elsewhere.
    pub x: f64,
    pub y: f64,
    pub shape: Shape,
    pub down: bool,
}
/// Reads the pointer from its own thread.
pub type PointerReader = Box<dyn FnMut() -> Option<Pointer> + Send>;

pub trait Screen: Send {
    /// Only for `Cursor::Separate`. None when the pointer had to be drawn into the picture after all.
    fn pointer(&mut self) -> Option<PointerReader> {
        None
    }
    /// Blocks for at most ~1/fps. Returns false when nothing changed.
    fn next(&mut self, f: &mut dyn FnMut(Shot)) -> Res<bool>;
    /// When the last picture was taken, if that is known.
    fn taken(&self) -> Option<std::time::Instant> {
        None
    }
    /// Pictures that could not be taken in time so far.
    fn missed(&self) -> u64 {
        0
    }
    /// How reading the screen went, for `zigframe record`.
    fn report(&self) -> String {
        String::new()
    }
}

/// Keeps a steady capture rhythm without drifting.
#[cfg(target_os = "linux")]
pub struct Pacer {
    next: std::time::Instant,
    step: std::time::Duration,
}
#[cfg(target_os = "linux")]
impl Pacer {
    pub fn new(fps: u32) -> Self {
        Pacer { next: std::time::Instant::now(), step: std::time::Duration::from_secs_f64(1.0 / fps as f64) }
    }
    pub fn wait(&mut self) {
        let now = std::time::Instant::now();
        if self.next > now {
            std::thread::sleep(self.next - now);
        } else if now - self.next > self.step * 3 {
            self.next = now;
        }
        self.next += self.step;
    }
}
