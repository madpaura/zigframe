use super::{Area, Cursor, Monitor, Pacer, Pointer, PointerReader, Res, Screen, Shape, Shot, Targets, Window};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::os::fd::{AsRawFd, IntoRawFd, OwnedFd};
use std::time::{Duration, Instant};
use x11rb::connection::Connection;
use x11rb::protocol::Event;
use x11rb::protocol::{composite::ConnectionExt as _, damage::{ConnectionExt as _, ReportLevel}, randr::ConnectionExt as _, shm, shm::ConnectionExt as _, xfixes::ConnectionExt as _, xproto::{Atom, AtomEnum, ConnectionExt as _, ImageFormat, KeyButMask, MapState, WindowClass}};
use x11rb::rust_connection::RustConnection;

pub fn is_wayland() -> bool {
    std::env::var_os("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty()) || std::env::var("XDG_SESSION_TYPE").is_ok_and(|v| v == "wayland")
}

pub fn targets() -> Targets {
    if is_wayland() {
        return Targets { system_picker: true, ..Default::default() };
    }
    x11_targets().unwrap_or_default()
}

fn x11_targets() -> Result<Targets, Box<dyn std::error::Error>> {
    let (c, n) = x11rb::connect(None)?;
    let s = &c.setup().roots[n];
    let full = Area { x: 0, y: 0, w: s.width_in_pixels as i32, h: s.height_in_pixels as i32 };
    let mut t = Targets::default();
    if let Ok(r) = c.randr_get_monitors(s.root, true)?.reply() {
        for m in r.monitors {
            let name = c.get_atom_name(m.name)?.reply().map(|a| String::from_utf8_lossy(&a.name).into_owned()).unwrap_or_default();
            t.monitors.push(Monitor { name, area: Area { x: m.x as i32, y: m.y as i32, w: m.width as i32, h: m.height as i32 }, output: None });
        }
    }
    if t.monitors.is_empty() {
        t.monitors.push(Monitor { name: "Screen".into(), area: full, output: None });
    }
    let atom = |n: &str| -> Result<Atom, Box<dyn std::error::Error>> { Ok(c.intern_atom(false, n.as_bytes())?.reply()?.atom) };
    let (list, title, utf8) = (atom("_NET_CLIENT_LIST_STACKING")?, atom("_NET_WM_NAME")?, atom("UTF8_STRING")?);
    let ids: Vec<u32> = c.get_property(false, s.root, list, AtomEnum::WINDOW, 0, 1024)?.reply()?.value32().map(|v| v.collect()).unwrap_or_default();
    for id in ids.into_iter().rev() {
        let Ok(a) = c.get_window_attributes(id)?.reply() else { continue };
        if a.map_state != MapState::VIEWABLE {
            continue;
        }
        let name = c.get_property(false, id, title, utf8, 0, 256)?.reply().map(|p| String::from_utf8_lossy(&p.value).into_owned()).unwrap_or_default();
        let (Ok(g), Ok(p)) = (c.get_geometry(id)?.reply(), c.translate_coordinates(id, s.root, 0, 0)?.reply()) else { continue };
        let area = Area { x: p.dst_x as i32, y: p.dst_y as i32, w: g.width as i32, h: g.height as i32 }.intersect(full);
        if !name.is_empty() && name != "Zigframe" && area.w > 60 && area.h > 60 {
            t.windows.push(Window { title: name, area });
        }
    }
    Ok(t)
}

/// Our window, so that the grab knows which one to leave out.
static OWN: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
pub fn set_own_window(id: u32) {
    OWN.store(id, std::sync::atomic::Ordering::Relaxed);
}
/// Whether the recording leaves our own bar out: a compositor keeps the picture of every window,
/// so what lies below the bar can be put back.
pub fn bar_hidden() -> bool {
    static SEEN: Mutex<Option<(std::time::Instant, bool)>> = Mutex::new(None);
    if is_wayland() || OWN.load(std::sync::atomic::Ordering::Relaxed) == 0 {
        return false;
    }
    let mut s = SEEN.lock().unwrap();
    if let Some((at, yes)) = *s {
        if at.elapsed().as_secs() < 2 {
            return yes;
        }
    }
    let ask = || -> Result<bool, Box<dyn std::error::Error>> {
        let (c, n) = x11rb::connect(None)?;
        let r = &c.setup().roots[n];
        let depth = r.root_depth;
        let a = c.intern_atom(false, format!("_NET_WM_CM_S{n}").as_bytes())?.reply()?.atom;
        let owner = c.get_selection_owner(a)?.reply()?.owner;
        Ok(owner != 0 && depth != 30 && c.composite_query_version(0, 4)?.reply().is_ok_and(|v| v.minor_version >= 2))
    };
    let yes = ask().unwrap_or(false);
    *s = Some((std::time::Instant::now(), yes));
    yes
}

/// How the reading of the screen goes, shared by both sides.
#[derive(Default)]
struct Look {
    stop: AtomicBool,
    /// The screen changed without saying so: look at it all the time instead.
    blind: AtomicBool,
    missed: AtomicU64,
    looks: AtomicU64,
    rows: AtomicU64,
    micros: AtomicU64,
    worst: AtomicU64,
}
/// The last picture, the one being converted, the next one, and the one being taken.
const SEGS: usize = 4;
#[derive(Clone, Copy)]
struct Seg {
    id: shm::Seg,
    ptr: *mut u8,
    len: usize,
}
/// Takes the pictures, in a thread of its own, so that the next one is on its way while the last one is converted.
struct X11 {
    c: RustConnection,
    root: u32,
    a: Area,
    cursor: bool,
    seg: [Seg; SEGS],
    cur: usize,
    pacer: Pacer,
    /// Tells when and where the screen changed: the damage object and a region to read it with.
    watch: Option<(u32, u32)>,
    /// The rows of each segment that are out of date.
    stale: [(u16, u16); SEGS],
    look: Arc<Look>,
    /// The wallpaper, when the desktop says where it is.
    wall: Atom,
    clean: bool,
}
unsafe impl Send for X11 {}

fn x11_open(want: Area, fps: u32, cursor: Cursor) -> Result<X11, Box<dyn std::error::Error>> {
    let (c, n) = x11rb::connect(None)?;
    let s = &c.setup().roots[n];
    let (root, depth) = (s.root, s.root_depth);
    if depth != 24 && depth != 30 && depth != 32 {
        return Err("this display depth is not supported".into());
    }
    let a = want.intersect(Area { x: 0, y: 0, w: s.width_in_pixels as i32, h: s.height_in_pixels as i32 });
    if a.w < 16 || a.h < 16 {
        return Err("the capture area is outside the screen".into());
    }
    c.shm_query_version()?.reply()?;
    let cursor = cursor == Cursor::Drawn;
    if cursor {
        c.xfixes_query_version(5, 0)?.reply()?;
    }
    let len = (a.w * a.h * 4) as usize;
    let mk = || -> Result<Seg, Box<dyn std::error::Error>> {
        unsafe {
            let shmid = libc::shmget(libc::IPC_PRIVATE, len, libc::IPC_CREAT | 0o600);
            if shmid < 0 {
                return Err("no shared memory available".into());
            }
            let ptr = libc::shmat(shmid, std::ptr::null(), 0);
            let id = c.generate_id()?;
            let ok = ptr as isize != -1 && c.shm_attach(id, shmid as u32, false)?.check().is_ok();
            libc::shmctl(shmid, libc::IPC_RMID, std::ptr::null_mut());
            if !ok {
                return Err("the display does not support shared-memory capture".into());
            }
            Ok(Seg { id, ptr: ptr as *mut u8, len })
        }
    };
    let seg = [mk()?, mk()?, mk()?, mk()?];
    let wall = c.intern_atom(false, b"_XROOTPMAP_ID")?.reply()?.atom;
    let clean = bar_hidden() && c.composite_query_version(0, 4)?.reply().is_ok();
    // A pointer that is drawn into the picture moves without changing the screen.
    let watch = if cursor || std::env::var_os("ZIGFRAME_GRAB").is_some_and(|v| v == "always") { None } else { watch(&c, root).ok() };
    Ok(X11 { c, root, a, cursor, seg, cur: 0, pacer: Pacer::new(fps), watch, stale: [(0, a.h as u16); SEGS], look: Default::default(), wall, clean })
}
fn watch(c: &RustConnection, root: u32) -> Result<(u32, u32), Box<dyn std::error::Error>> {
    c.xfixes_query_version(5, 0)?.reply()?;
    c.damage_query_version(1, 1)?.reply()?;
    let (d, region) = (c.generate_id()?, c.generate_id()?);
    c.xfixes_create_region(region, &[])?.check()?;
    c.damage_create(d, root, ReportLevel::NON_EMPTY)?.check()?;
    Ok((d, region))
}
impl X11 {
    /// Puts back what our bar covers: the wallpaper and every other window there, from the lowest up.
    fn remove_bar(&mut self) -> Result<(), Box<dyn std::error::Error>> {
        let Some(bar) = super::bar() else { return Ok(()) };
        // One pixel more on each side, and only what is in the picture.
        let r = Area { x: bar.x - 1, y: bar.y - 1, w: bar.w + 2, h: bar.h + 2 };
        let (x0, y0) = (r.x.max(self.a.x), r.y.max(self.a.y));
        let (x1, y1) = ((r.x + r.w).min(self.a.x + self.a.w), (r.y + r.h).min(self.a.y + self.a.h));
        if x1 <= x0 || y1 <= y0 {
            return Ok(());
        }
        let (w, h) = ((x1 - x0) as usize, (y1 - y0) as usize);
        let own = OWN.load(std::sync::atomic::Ordering::Relaxed);
        let kids = self.c.query_tree(self.root)?.reply()?.children;
        let asked: Vec<_> = kids.iter().map(|&k| (k, self.c.get_window_attributes(k), self.c.get_geometry(k))).collect();
        let mut out = vec![0u8; w * h * 4];
        let mut lay = |g: (i32, i32, i32, i32), pix: u32, c: &RustConnection| -> Option<()> {
            let (l, t) = (x0.max(g.0), y0.max(g.1));
            let (rr, b) = (x1.min(g.0 + g.2), y1.min(g.1 + g.3));
            if rr <= l || b <= t {
                return None;
            }
            let i = c.get_image(ImageFormat::Z_PIXMAP, pix, (l - g.0) as i16, (t - g.1) as i16, (rr - l) as u16, (b - t) as u16, !0).ok()?.reply().ok()?;
            let n = (rr - l) as usize * 4;
            for (row, line) in i.data.chunks_exact(n).enumerate() {
                let o = ((t - y0) as usize + row) * w * 4 + (l - x0) as usize * 4;
                let to = &mut out[o..o + n];
                if i.depth == 32 {
                    for (d, s) in to.chunks_exact_mut(4).zip(line.chunks_exact(4)) {
                        let ia = 255 - s[3] as u32;
                        for k in 0..3 {
                            d[k] = (s[k] as u32 + (d[k] as u32 * ia + 127) / 255).min(255) as u8;
                        }
                    }
                } else {
                    to.copy_from_slice(line);
                }
            }
            Some(())
        };
        let wall = self.c.get_property(false, self.root, self.wall, AtomEnum::PIXMAP, 0, 1)?.reply()?.value32().and_then(|mut v| v.next());
        if let Some(p) = wall.filter(|p| *p != 0) {
            if let Ok(g) = self.c.get_geometry(p)?.reply() {
                lay((0, 0, g.width as i32, g.height as i32), p, &self.c);
            }
        }
        for (k, attr, geo) in asked {
            let (Ok(attr), Ok(geo)) = (attr?.reply(), geo?.reply()) else { continue };
            let g = (geo.x as i32, geo.y as i32, geo.width as i32 + geo.border_width as i32 * 2, geo.height as i32 + geo.border_width as i32 * 2);
            let apart = g.0 >= x1 || g.1 >= y1 || g.0 + g.2 <= x0 || g.1 + g.3 <= y0;
            if apart || attr.map_state != MapState::VIEWABLE || attr.class != WindowClass::INPUT_OUTPUT || self.ours(k, own) {
                continue;
            }
            let pix = self.c.generate_id()?;
            if self.c.composite_name_window_pixmap(k, pix)?.check().is_ok() {
                lay(g, pix, &self.c);
                self.c.free_pixmap(pix)?;
            }
        }
        let s = &self.seg[self.cur];
        let buf = unsafe { std::slice::from_raw_parts_mut(s.ptr, s.len) };
        for (row, line) in out.chunks_exact(w * 4).enumerate() {
            let o = (((y0 - self.a.y) as usize + row) * self.a.w as usize + (x0 - self.a.x) as usize) * 4;
            buf[o..o + w * 4].copy_from_slice(line);
        }
        Ok(())
    }
    /// Whether this is our window, or the frame that the window manager put around it.
    fn ours(&self, top: u32, own: u32) -> bool {
        let mut w = own;
        for _ in 0..6 {
            if w == top {
                return true;
            }
            match self.c.query_tree(w).ok().and_then(|r| r.reply().ok()) {
                Some(t) if t.parent != self.root && t.parent != 0 => w = t.parent,
                _ => return false,
            }
        }
        false
    }
    fn draw_cursor(&mut self) -> Option<()> {
        let k = self.c.xfixes_get_cursor_image().ok()?.reply().ok()?;
        let (w, h) = (k.width as i32, k.height as i32);
        let (x0, y0) = (k.x as i32 - k.xhot as i32 - self.a.x, k.y as i32 - k.yhot as i32 - self.a.y);
        let s = &self.seg[self.cur];
        let buf = unsafe { std::slice::from_raw_parts_mut(s.ptr, s.len) };
        for y in 0..h {
            for x in 0..w {
                let (dx, dy) = (x0 + x, y0 + y);
                if dx < 0 || dy < 0 || dx >= self.a.w || dy >= self.a.h {
                    continue;
                }
                let p = k.cursor_image[(y * w + x) as usize].to_le_bytes(); // premultiplied BGRA
                let o = &mut buf[((dy * self.a.w + dx) * 4) as usize..][..4];
                let ia = 255 - p[3] as u32;
                for i in 0..3 {
                    o[i] = (p[i] as u32 + (o[i] as u32 * ia + 127) / 255).min(255) as u8;
                }
            }
        }
        Some(())
    }
}
/// A second connection, so reading the mouse never waits for a screen grab.
fn x11_pointer(a: Area) -> Result<PointerReader, Box<dyn std::error::Error>> {
    let (c, n) = x11rb::connect(None)?;
    let root = c.setup().roots[n].root;
    c.xfixes_query_version(5, 0)?.reply()?;
    let (mut n, mut shape) = (0u32, Shape::Arrow);
    Ok(Box::new(move || {
        let p = c.query_pointer(root).ok()?.reply().ok()?;
        if n % 4 == 0 {
            if let Ok(k) = c.xfixes_get_cursor_image_and_name().ok()?.reply() {
                shape = classify(&String::from_utf8_lossy(&k.name), k.width as usize, k.height as usize, k.xhot as usize, &k.cursor_image);
            }
        }
        n = n.wrapping_add(1);
        let down = u16::from(p.mask) & u16::from(KeyButMask::BUTTON1 | KeyButMask::BUTTON2 | KeyButMask::BUTTON3) != 0;
        Some(Pointer { x: (p.root_x as i32 - a.x) as f64 / a.w as f64, y: (p.root_y as i32 - a.y) as f64 / a.h as f64, shape, down })
    }))
}
/// Which keys are held, by the names printed on them. None on Wayland, which keeps the keyboard private.
pub fn keys() -> Option<crate::keys::KeyReader> {
    if is_wayland() {
        return None;
    }
    x11_keys().ok()
}
fn x11_keys() -> Result<crate::keys::KeyReader, Box<dyn std::error::Error>> {
    let (c, _) = x11rb::connect(None)?;
    let (lo, hi) = (c.setup().min_keycode, c.setup().max_keycode);
    let m = c.get_keyboard_mapping(lo, hi - lo + 1)?.reply()?;
    let n = m.keysyms_per_keycode as usize;
    let syms: Vec<u32> = m.keysyms.chunks(n.max(1)).map(|k| k[0]).collect();
    Ok(Box::new(move || {
        let k = c.query_keymap().ok()?.reply().ok()?.keys;
        let mut h = crate::keys::Held::default();
        for code in lo as usize..=hi as usize {
            if k[code / 8] >> (code % 8) & 1 == 0 {
                continue;
            }
            match syms[code - lo as usize] {
                0xffe1 | 0xffe2 => h.shift = true,
                0xffe3 | 0xffe4 => h.ctrl = true,
                0xffe7..=0xffea => h.alt = true,
                0xffeb | 0xffec => h.logo = true,
                s => h.keys.extend(key_name(s)),
            }
        }
        Some(h)
    }))
}
fn key_name(s: u32) -> Option<String> {
    Some(match s {
        0x21..=0x7e => char::from(s as u8).to_ascii_uppercase().to_string(),
        0x20 => "Space".into(),
        0xff0d | 0xff8d => "Enter".into(),
        0xff09 => "Tab".into(),
        0xff1b => "Esc".into(),
        0xff08 => "Backspace".into(),
        0xffff => "Delete".into(),
        0xff50 => "Home".into(),
        0xff51 => "Left".into(),
        0xff52 => "Up".into(),
        0xff53 => "Right".into(),
        0xff54 => "Down".into(),
        0xff55 => "Page Up".into(),
        0xff56 => "Page Down".into(),
        0xff57 => "End".into(),
        0xff63 => "Insert".into(),
        0xff61 => "Print".into(),
        0xff67 => "Menu".into(),
        0xffbe..=0xffc9 => format!("F{}", s - 0xffbd),
        _ => return None,
    })
}
/// Themes name their cursors; when one does not, its outline tells a text cursor from an arrow.
fn classify(name: &str, w: usize, h: usize, xhot: usize, argb: &[u32]) -> Shape {
    match name {
        "xterm" | "text" | "ibeam" => return Shape::Text,
        "hand" | "hand1" | "hand2" | "pointer" | "pointing_hand" => return Shape::Hand,
        "" => {}
        _ => return Shape::Arrow,
    }
    let ink = |x: usize, y: usize| argb.get(y * w + x).is_some_and(|p| p >> 24 > 100);
    let xs: Vec<usize> = (0..w).filter(|&x| (0..h).any(|y| ink(x, y))).collect();
    let tall = (0..h).filter(|&y| (0..w).any(|x| ink(x, y))).count();
    let (Some(&a), Some(&b)) = (xs.first(), xs.last()) else { return Shape::Hidden };
    let wide = b - a + 1;
    if w * h <= 1 {
        Shape::Hidden
    } else if wide * 2 <= tall + 1 && xhot > a && xhot < b {
        Shape::Text
    } else {
        Shape::Arrow
    }
}
impl X11 {
    /// Whether the screen changed. Waits for that at most this long.
    fn changed(&mut self, wait: Duration) -> Res<bool> {
        let Some((d, region)) = self.watch else { return Ok(true) };
        let lost = |_| "the display does not answer any more".to_string();
        let end = Instant::now() + wait;
        let mut any = false;
        loop {
            while let Some(e) = self.c.poll_for_event().map_err(lost)? {
                any |= matches!(e, Event::DamageNotify(_));
            }
            let left = end.saturating_duration_since(Instant::now());
            if any || left.is_zero() {
                break;
            }
            let mut p = libc::pollfd { fd: self.c.stream().as_raw_fd(), events: libc::POLLIN, revents: 0 };
            unsafe { libc::poll(&mut p, 1, left.as_millis().max(1) as i32) };
        }
        if any {
            let ask = || -> Result<_, Box<dyn std::error::Error>> {
                self.c.damage_subtract(d, 0u32, region)?;
                Ok(self.c.xfixes_fetch_region(region)?.reply()?.extents)
            };
            let e = ask().map_err(|e| e.to_string())?;
            let row = |y: i32| (y - self.a.y).clamp(0, self.a.h) as u16;
            let (top, end) = (row(e.y as i32), row(e.y as i32 + e.height as i32));
            let aside = e.x as i32 >= self.a.x + self.a.w || e.x as i32 + e.width as i32 <= self.a.x;
            if top >= end || aside {
                return Ok(false);
            }
            for s in &mut self.stale {
                *s = if s.0 >= s.1 { (top, end) } else { (s.0.min(top), s.1.max(end)) };
            }
        }
        Ok(any)
    }
    /// Reads the screen into this segment. None when it was told to stop. The flag says that nothing had announced a change.
    fn grab(&mut self, into: usize) -> Res<Option<(Instant, bool)>> {
        self.cur = into;
        self.pacer.wait();
        let (mut quiet, since) = (false, Instant::now());
        if self.watch.is_some() && self.look.blind.load(Relaxed) {
            self.watch = None;
        }
        while !self.changed(Duration::from_millis(50))? {
            if self.look.stop.load(Relaxed) {
                return Ok(None);
            }
            // Now and then a look at everything, in case a change goes unannounced.
            if since.elapsed() > Duration::from_secs(1) {
                quiet = true;
                break;
            }
        }
        let a = self.a;
        let (mut top, mut end) = self.stale[into];
        if quiet || self.watch.is_none() {
            (top, end) = (0, a.h as u16);
        } else if let Some(b) = super::bar().filter(|_| self.clean) {
            // What the bar covers is put together anew each time.
            let row = |y: i32| (y - a.y).clamp(0, a.h) as u16;
            (top, end) = (top.min(row(b.y - 1)), end.max(row(b.y + b.h + 1)));
        }
        self.stale[into] = (0, 0);
        let at = Instant::now();
        if top < end {
            let from = top as u32 * a.w as u32 * 4;
            self.c
                .shm_get_image(self.root, a.x as i16, a.y as i16 + top as i16, a.w as u16, end - top, !0, ImageFormat::Z_PIXMAP.into(), self.seg[into].id, from)
                .map_err(|e| e.to_string())?
                .reply()
                .map_err(|_| "the screen changed size; recording stopped".to_string())?;
        }
        let took = at.elapsed().as_micros() as u64;
        self.look.looks.fetch_add(1, Relaxed);
        self.look.rows.fetch_add((end - top.min(end)) as u64, Relaxed);
        self.look.micros.fetch_add(took, Relaxed);
        self.look.worst.fetch_max(took, Relaxed);
        if self.clean {
            let _ = self.remove_bar();
        }
        if self.cursor {
            self.draw_cursor();
        }
        if quiet && self.changed(Duration::ZERO)? {
            quiet = false;
        }
        Ok(Some((at, quiet)))
    }
}

/// The side that hands the pictures on.
struct Grabs {
    a: Area,
    seg: [Seg; SEGS],
    full: Option<Receiver<Res<(usize, Instant, bool)>>>,
    free: Option<Sender<usize>>,
    /// The last picture that was different, to compare with.
    last: Option<usize>,
    taken: Option<Instant>,
    /// How often the screen changed without saying so.
    silent: u32,
    look: Arc<Look>,
    thread: Option<std::thread::JoinHandle<()>>,
}
// The memory belongs to the thread, which lives longer than this side reads from it.
unsafe impl Send for Grabs {}
impl Grabs {
    fn new(mut x: X11, fps: u32) -> Self {
        let (a, seg, look) = (x.a, x.seg, x.look.clone());
        let step = Duration::from_secs_f64(1.0 / fps as f64);
        let (free, empty) = std::sync::mpsc::channel();
        let (tx, full) = std::sync::mpsc::sync_channel(1);
        for i in 0..SEGS {
            let _ = free.send(i);
        }
        let thread = std::thread::spawn(move || {
            let mut last: Option<Instant> = None;
            while let Ok(i) = empty.recv() {
                // Work on the last picture that went on for longer than a picture is shown.
                if let Some(t) = last {
                    x.look.missed.fetch_add((t.elapsed().as_secs_f64() / step.as_secs_f64()) as u64, Relaxed);
                }
                let r = match x.grab(i) {
                    Ok(None) => break,
                    Ok(Some((at, quiet))) => {
                        last = Some(at);
                        Ok((i, at, quiet))
                    }
                    Err(e) => Err(e),
                };
                let end = r.is_err();
                if tx.send(r).is_err() || end {
                    break;
                }
            }
        });
        Grabs { a, seg, full: Some(full), free: Some(free), last: None, taken: None, silent: 0, look, thread: Some(thread) }
    }
    fn give_back(&self, i: usize) {
        if let Some(f) = &self.free {
            let _ = f.send(i);
        }
    }
}
impl Screen for Grabs {
    fn pointer(&mut self) -> Option<PointerReader> {
        x11_pointer(self.a).ok()
    }
    fn next(&mut self, f: &mut dyn FnMut(Shot)) -> Res<bool> {
        let gone = || "the screen cannot be read any more".to_string();
        let (i, at, quiet) = match self.full.as_ref().ok_or_else(gone)?.recv_timeout(Duration::from_millis(100)) {
            Ok(r) => r?,
            Err(RecvTimeoutError::Timeout) => return Ok(false),
            Err(_) => return Err(gone()),
        };
        self.taken = Some(at);
        // Only the segments that this side holds are read, and the thread does not write to those.
        let s = |i: usize| unsafe { std::slice::from_raw_parts(self.seg[i].ptr as *const u8, self.seg[i].len) };
        let now = s(i);
        if self.last.is_some_and(|l| s(l) == now) {
            self.give_back(i);
            return Ok(false);
        }
        if quiet && self.last.is_some() {
            self.silent += 1;
            self.look.blind.store(self.silent > 1, Relaxed);
        }
        f(Shot { w: self.a.w as usize, h: self.a.h as usize, data: now, stride: self.a.w as usize * 4, rgb: false });
        if let Some(l) = self.last.replace(i) {
            self.give_back(l);
        }
        Ok(true)
    }
    fn taken(&self) -> Option<Instant> {
        self.taken
    }
    fn missed(&self) -> u64 {
        self.look.missed.load(Relaxed)
    }
    fn report(&self) -> String {
        let l = &self.look;
        let n = l.looks.load(Relaxed).max(1);
        format!("looked {n} times, {} of {} rows and {:.1} ms on average, {:.1} ms at worst{}", l.rows.load(Relaxed) / n, self.a.h, l.micros.load(Relaxed) as f64 / 1e3 / n as f64, l.worst.load(Relaxed) as f64 / 1e3, if l.blind.load(Relaxed) { ", changes unannounced" } else { "" })
    }
}
impl Drop for Grabs {
    fn drop(&mut self) {
        self.look.stop.store(true, Relaxed);
        (self.full, self.free) = (None, None);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}
impl Drop for X11 {
    fn drop(&mut self) {
        for s in &self.seg {
            let _ = self.c.shm_detach(s.id);
            unsafe { libc::shmdt(s.ptr as *const _) };
        }
        let _ = self.c.flush();
    }
}

#[repr(C)]
struct RawPw(libc::c_void);
unsafe extern "C" {
    fn zr_pw_open(fd: i32, node: u32, fps: i32) -> *mut RawPw;
    fn zr_pw_acquire(p: *mut RawPw, timeout: i32, data: *mut *const u8, w: *mut i32, h: *mut i32, rgb: *mut i32) -> i32;
    fn zr_pw_release(p: *mut RawPw);
    /// 0 when no pointer data ever came, 1 visible, 2 hidden. Position in fractions of the picture.
    fn zr_pw_pointer(p: *mut RawPw, x: *mut f64, y: *mut f64, text: *mut i32) -> i32;
    fn zr_pw_close(p: *mut RawPw);
}
struct Portal {
    pw: *mut RawPw,
    fps: u32,
    last: std::time::Instant,
    got: bool,
    side: bool,
    pointer: Arc<Mutex<Option<Pointer>>>,
    _alive: tokio::sync::oneshot::Sender<()>,
}
unsafe impl Send for Portal {}
impl Portal {
    fn read_pointer(&self) {
        if self.side {
            let (mut x, mut y, mut text) = (0.0, 0.0, 0);
            let k = unsafe { zr_pw_pointer(self.pw, &mut x, &mut y, &mut text) };
            if k > 0 {
                let shape = if k == 2 { Shape::Hidden } else if text != 0 { Shape::Text } else { Shape::Arrow };
                *self.pointer.lock().unwrap() = Some(Pointer { x, y, shape, down: false });
            }
        }
    }
}
impl Screen for Portal {
    /// Wayland tells where the pointer is, but keeps clicks private.
    fn pointer(&mut self) -> Option<PointerReader> {
        let p = self.pointer.clone();
        self.side.then(|| Box::new(move || *p.lock().unwrap()) as PointerReader)
    }
    fn next(&mut self, f: &mut dyn FnMut(Shot)) -> Res<bool> {
        // Compositors may deliver faster than asked for (a 144 Hz panel): hold to the chosen rate.
        let step = std::time::Duration::from_secs_f64(0.9 / self.fps as f64);
        if let Some(d) = step.checked_sub(self.last.elapsed()) {
            std::thread::sleep(d);
        }
        let (mut p, mut w, mut h, mut rgb) = (std::ptr::null(), 0, 0, 0);
        let r = unsafe { zr_pw_acquire(self.pw, 200, &mut p, &mut w, &mut h, &mut rgb) };
        if r != 1 {
            self.read_pointer();
        }
        match r {
            1 => {
                self.last = std::time::Instant::now();
                self.got = true;
                let (w, h) = (w as usize, h as usize);
                f(Shot { w, h, data: unsafe { std::slice::from_raw_parts(p, w * h * 4) }, stride: w * 4, rgb: rgb != 0 });
                unsafe { zr_pw_release(self.pw) };
                self.read_pointer();
                Ok(true)
            }
            0 if !self.got && self.last.elapsed().as_secs() > 8 => Err("the desktop did not send any picture".into()),
            0 => Ok(false),
            _ => Err("screen sharing was stopped".into()),
        }
    }
}
impl Drop for Portal {
    fn drop(&mut self) {
        unsafe { zr_pw_close(self.pw) }
    }
}

fn portal_open(fps: u32, cursor: Cursor, token: Option<String>, save: &mut dyn FnMut(String)) -> Res<Portal> {
    use ashpd::desktop::{PersistMode, screencast::*};
    let (tx, rx) = std::sync::mpsc::channel::<Res<(OwnedFd, u32, Option<String>, bool)>>();
    let (alive, dead) = tokio::sync::oneshot::channel::<()>();
    // The portal session lives as long as this thread; dropping `alive` ends it.
    std::thread::spawn(move || {
        let Ok(rt) = tokio::runtime::Builder::new_current_thread().enable_all().build() else { return };
        rt.block_on(async move {
            let go = async {
                let p = Screencast::new().await?;
                let s = p.create_session(Default::default()).await?;
                let modes = p.available_cursor_modes().await.unwrap_or(CursorMode::EMBEDDED);
                let side = cursor == Cursor::Separate && modes.contains(CursorMode::METADATA);
                let mode = if side { CursorMode::METADATA } else if modes.contains(CursorMode::EMBEDDED) { CursorMode::EMBEDDED } else { CursorMode::HIDDEN };
                let mut o = SelectSourcesOptions::default().set_cursor_mode(mode).set_sources(SourceType::MONITOR | SourceType::WINDOW).set_persist_mode(PersistMode::ExplicitlyRevoked);
                if let Some(t) = &token {
                    o = o.set_restore_token(t.as_str());
                }
                p.select_sources(&s, o).await?.response()?;
                let r = p.start(&s, None, Default::default()).await?.response()?;
                let node = r.streams().first().map(|s| s.pipe_wire_node_id()).ok_or(ashpd::Error::NoResponse)?;
                let fd = p.open_pipe_wire_remote(&s, Default::default()).await?;
                Ok::<_, ashpd::Error>((fd, node, r.restore_token().map(String::from), s, side))
            };
            match go.await {
                Ok((fd, node, tok, s, side)) => {
                    let _ = tx.send(Ok((fd, node, tok, side)));
                    let _ = dead.await;
                    let _ = s.close().await;
                }
                Err(ashpd::Error::Response(_)) => drop(tx.send(Err("screen sharing was cancelled".into()))),
                Err(e) => drop(tx.send(Err(format!("the desktop's screen sharing service failed: {e}")))),
            }
        });
    });
    let (fd, node, tok, side) = rx.recv().map_err(|_| "screen sharing failed".to_string())??;
    if let Some(t) = tok {
        save(t);
    }
    debug_assert!(fd.as_raw_fd() >= 0);
    let pw = unsafe { zr_pw_open(fd.into_raw_fd(), node, fps as i32) };
    if pw.is_null() {
        return Err("could not connect to PipeWire".into());
    }
    Ok(Portal { pw, fps, last: std::time::Instant::now(), got: false, side, pointer: Default::default(), _alive: alive })
}

/// `area` is ignored on Wayland, where the desktop asks what to share.
pub fn open(area: Area, _monitors: &[Monitor], fps: u32, cursor: Cursor, token: Option<String>, save: &mut dyn FnMut(String)) -> Res<Box<dyn Screen>> {
    if is_wayland() {
        return Ok(Box::new(portal_open(fps, cursor, token, save)?));
    }
    x11_open(area, fps, cursor).map(|x| Box::new(Grabs::new(x, fps)) as Box<dyn Screen>).map_err(|e| e.to_string())
}

pub fn cameras() -> Vec<(String, String)> {
    let mut v = vec![];
    for i in 0..32 {
        let dev = format!("/dev/video{i}");
        if !std::path::Path::new(&dev).exists() {
            continue;
        }
        // Many webcams expose extra metadata nodes; only index 0 carries pictures.
        let sys = format!("/sys/class/video4linux/video{i}");
        if std::fs::read_to_string(format!("{sys}/index")).is_ok_and(|s| s.trim() != "0") {
            continue;
        }
        let name = std::fs::read_to_string(format!("{sys}/name")).map(|s| s.trim().to_string()).unwrap_or(dev.clone());
        v.push((dev, name));
    }
    v
}
/// (format, url, option sets to try in order)
pub fn camera_input(id: &str) -> (&'static str, String, Vec<&'static str>) {
    ("v4l2", id.into(), vec!["input_format=mjpeg:video_size=1280x720:framerate=30", "video_size=1280x720:framerate=30", "video_size=640x480", ""])
}
