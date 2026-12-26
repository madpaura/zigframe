use super::{Area, Monitor, Pacer, Res, Screen, Shot, Targets, Window};
use std::os::fd::{AsRawFd, IntoRawFd, OwnedFd};
use x11rb::connection::Connection;
use x11rb::protocol::{randr::ConnectionExt as _, shm, shm::ConnectionExt as _, xfixes::ConnectionExt as _, xproto::{Atom, AtomEnum, ConnectionExt as _, ImageFormat, MapState}};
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
        if !name.is_empty() && name != "Zipreel" && area.w > 60 && area.h > 60 {
            t.windows.push(Window { title: name, area });
        }
    }
    Ok(t)
}

struct Seg {
    id: shm::Seg,
    ptr: *mut u8,
    len: usize,
}
struct X11 {
    c: RustConnection,
    root: u32,
    a: Area,
    cursor: bool,
    seg: [Seg; 2],
    cur: usize,
    first: bool,
    pacer: Pacer,
}
unsafe impl Send for X11 {}

fn x11_open(want: Area, fps: u32, cursor: bool) -> Result<X11, Box<dyn std::error::Error>> {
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
    if cursor {
        c.xfixes_query_version(5, 0)?.reply()?;
    }
    let len = (a.w * a.h * 4) as usize;
    let mut mk = || -> Result<Seg, Box<dyn std::error::Error>> {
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
    let seg = [mk()?, mk()?];
    Ok(X11 { c, root, a, cursor, seg, cur: 0, first: true, pacer: Pacer::new(fps) })
}
impl X11 {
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
impl Screen for X11 {
    fn next(&mut self, f: &mut dyn FnMut(Shot)) -> Res<bool> {
        self.pacer.wait();
        let (a, id) = (self.a, self.seg[self.cur].id);
        self.c
            .shm_get_image(self.root, a.x as i16, a.y as i16, a.w as u16, a.h as u16, !0, ImageFormat::Z_PIXMAP.into(), id, 0)
            .map_err(|e| e.to_string())?
            .reply()
            .map_err(|_| "the screen changed size; recording stopped".to_string())?;
        if self.cursor {
            self.draw_cursor();
        }
        let s = |i: usize| unsafe { std::slice::from_raw_parts(self.seg[i].ptr, self.seg[i].len) };
        let (now, before) = (s(self.cur), s(1 - self.cur));
        if !self.first && now == before {
            return Ok(false);
        }
        self.first = false;
        f(Shot { w: a.w as usize, h: a.h as usize, data: now, stride: a.w as usize * 4, rgb: false });
        self.cur = 1 - self.cur;
        Ok(true)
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
    fn zr_pw_close(p: *mut RawPw);
}
struct Portal {
    pw: *mut RawPw,
    fps: u32,
    last: std::time::Instant,
    got: bool,
    _alive: tokio::sync::oneshot::Sender<()>,
}
unsafe impl Send for Portal {}
impl Screen for Portal {
    fn next(&mut self, f: &mut dyn FnMut(Shot)) -> Res<bool> {
        // Compositors may deliver faster than asked for (a 144 Hz panel): hold to the chosen rate.
        let step = std::time::Duration::from_secs_f64(0.9 / self.fps as f64);
        if let Some(d) = step.checked_sub(self.last.elapsed()) {
            std::thread::sleep(d);
        }
        let (mut p, mut w, mut h, mut rgb) = (std::ptr::null(), 0, 0, 0);
        match unsafe { zr_pw_acquire(self.pw, 200, &mut p, &mut w, &mut h, &mut rgb) } {
            1 => {
                self.last = std::time::Instant::now();
                self.got = true;
                let (w, h) = (w as usize, h as usize);
                f(Shot { w, h, data: unsafe { std::slice::from_raw_parts(p, w * h * 4) }, stride: w * 4, rgb: rgb != 0 });
                unsafe { zr_pw_release(self.pw) };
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

fn portal_open(fps: u32, cursor: bool, token: Option<String>, save: &mut dyn FnMut(String)) -> Res<Portal> {
    use ashpd::desktop::{PersistMode, screencast::*};
    let (tx, rx) = std::sync::mpsc::channel::<Res<(OwnedFd, u32, Option<String>)>>();
    let (alive, dead) = tokio::sync::oneshot::channel::<()>();
    // The portal session lives as long as this thread; dropping `alive` ends it.
    std::thread::spawn(move || {
        let Ok(rt) = tokio::runtime::Builder::new_current_thread().enable_all().build() else { return };
        rt.block_on(async move {
            let go = async {
                let p = Screencast::new().await?;
                let s = p.create_session(Default::default()).await?;
                let modes = p.available_cursor_modes().await.unwrap_or(CursorMode::EMBEDDED);
                let mode = if cursor && modes.contains(CursorMode::EMBEDDED) { CursorMode::EMBEDDED } else { CursorMode::HIDDEN };
                let mut o = SelectSourcesOptions::default().set_cursor_mode(mode).set_sources(SourceType::MONITOR | SourceType::WINDOW).set_persist_mode(PersistMode::ExplicitlyRevoked);
                if let Some(t) = &token {
                    o = o.set_restore_token(t.as_str());
                }
                p.select_sources(&s, o).await?.response()?;
                let r = p.start(&s, None, Default::default()).await?.response()?;
                let node = r.streams().first().map(|s| s.pipe_wire_node_id()).ok_or(ashpd::Error::NoResponse)?;
                let fd = p.open_pipe_wire_remote(&s, Default::default()).await?;
                Ok::<_, ashpd::Error>((fd, node, r.restore_token().map(String::from), s))
            };
            match go.await {
                Ok((fd, node, tok, s)) => {
                    let _ = tx.send(Ok((fd, node, tok)));
                    let _ = dead.await;
                    let _ = s.close().await;
                }
                Err(ashpd::Error::Response(_)) => drop(tx.send(Err("screen sharing was cancelled".into()))),
                Err(e) => drop(tx.send(Err(format!("the desktop's screen sharing service failed: {e}")))),
            }
        });
    });
    let (fd, node, tok) = rx.recv().map_err(|_| "screen sharing failed".to_string())??;
    if let Some(t) = tok {
        save(t);
    }
    debug_assert!(fd.as_raw_fd() >= 0);
    let pw = unsafe { zr_pw_open(fd.into_raw_fd(), node, fps as i32) };
    if pw.is_null() {
        return Err("could not connect to PipeWire".into());
    }
    Ok(Portal { pw, fps, last: std::time::Instant::now(), got: false, _alive: alive })
}

/// `area` is ignored on Wayland, where the desktop asks what to share.
pub fn open(area: Area, _monitors: &[Monitor], fps: u32, cursor: bool, token: Option<String>, save: &mut dyn FnMut(String)) -> Res<Box<dyn Screen>> {
    if is_wayland() {
        return Ok(Box::new(portal_open(fps, cursor, token, save)?));
    }
    x11_open(area, fps, cursor).map(|x| Box::new(x) as Box<dyn Screen>).map_err(|e| e.to_string())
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
