//! The two ways Windows has of reading the screen. Both hand out a picture only when something changed.
use super::{Area, Shot};
use crate::media::Res;
use std::ffi::c_void;
use std::thread::ThreadId;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HMODULE, RECT};
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::Graphics::Gdi::*;
use windows::core::Interface;

pub trait Reader: Send {
    /// Blocks for at most ~1/fps. False when nothing changed.
    fn next(&mut self, f: &mut dyn FnMut(Shot)) -> Res<bool>;
}

fn why(what: &'static str) -> impl Fn(windows::core::Error) -> String {
    move |e| format!("{what}: {} ({:#010x})", e.message(), e.code().0)
}

struct Pace {
    next: Instant,
    step: Duration,
}
impl Pace {
    fn new(fps: u32) -> Self {
        Pace { next: Instant::now(), step: Duration::from_secs_f64(1.0 / fps.max(1) as f64) }
    }
    fn wait(&mut self) {
        std::thread::sleep(self.next.saturating_duration_since(Instant::now()));
        self.next = (self.next + self.step).max(Instant::now());
    }
}

/// Desktop Duplication: Windows says which parts changed, and only those are copied. Works without a graphics driver
/// as well, where Direct3D runs in software.
pub struct Duplicate {
    dup: IDXGIOutputDuplication,
    cx: ID3D11DeviceContext,
    /// The area as the processor can read it.
    copy: ID3D11Texture2D,
    /// The area, in pixels of its display.
    at: RECT,
    pace: Pace,
    whole: bool,
    /// `copy` holds something that was not handed out yet.
    fresh: bool,
}
// Direct3D objects belong to no thread, and one thread at a time uses these.
unsafe impl Send for Duplicate {}

impl Duplicate {
    pub fn open(a: Area, fps: u32) -> Res<Self> {
        unsafe {
            let f: IDXGIFactory1 = CreateDXGIFactory1().map_err(why("no DXGI"))?;
            for i in 0.. {
                let Ok(card) = f.EnumAdapters1(i) else { break };
                for k in 0.. {
                    let Ok(out) = card.EnumOutputs(k) else { break };
                    let d = out.GetDesc().map_err(why("no description of the display"))?;
                    let c = d.DesktopCoordinates;
                    if d.AttachedToDesktop.as_bool() && a.x >= c.left && a.y >= c.top && a.x + a.w <= c.right && a.y + a.h <= c.bottom {
                        return Self::on(&card, &out, d, a, fps);
                    }
                }
            }
        }
        Err("the area is not on one display".into())
    }
    unsafe fn on(card: &IDXGIAdapter1, out: &IDXGIOutput, d: DXGI_OUTPUT_DESC, a: Area, fps: u32) -> Res<Self> {
        if ![DXGI_MODE_ROTATION_UNSPECIFIED, DXGI_MODE_ROTATION_IDENTITY].contains(&d.Rotation) {
            return Err("the display is turned".into());
        }
        let c = d.DesktopCoordinates;
        unsafe {
            let (mut dev, mut cx) = (None, None);
            let levels = [D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_10_1, D3D_FEATURE_LEVEL_10_0, D3D_FEATURE_LEVEL_9_3];
            D3D11CreateDevice(card, D3D_DRIVER_TYPE_UNKNOWN, HMODULE::default(), D3D11_CREATE_DEVICE_BGRA_SUPPORT, Some(&levels), D3D11_SDK_VERSION, Some(&mut dev), None, Some(&mut cx))
                .map_err(why("no Direct3D device"))?;
            let (dev, cx): (ID3D11Device, ID3D11DeviceContext) = dev.zip(cx).ok_or("no Direct3D device")?;
            let dup = out.cast::<IDXGIOutput1>().and_then(|o| o.DuplicateOutput(&dev)).map_err(why("cannot duplicate the display"))?;
            let m = dup.GetDesc().ModeDesc;
            if (m.Width as i32, m.Height as i32) != (c.right - c.left, c.bottom - c.top) {
                return Err(format!("the display has {}x{} pixels but says {}x{}", m.Width, m.Height, c.right - c.left, c.bottom - c.top));
            }
            let t = D3D11_TEXTURE2D_DESC {
                Width: a.w as u32,
                Height: a.h as u32,
                MipLevels: 1,
                ArraySize: 1,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Usage: D3D11_USAGE_STAGING,
                BindFlags: 0,
                CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                MiscFlags: 0,
            };
            let mut copy = None;
            dev.CreateTexture2D(&t, None, Some(&mut copy)).map_err(why("no memory for the picture"))?;
            let (x, y) = (a.x - c.left, a.y - c.top);
            let at = RECT { left: x, top: y, right: x + a.w, bottom: y + a.h };
            let mut s = Duplicate { dup, cx, copy: copy.ok_or("no memory for the picture")?, at, pace: Pace::new(fps), whole: true, fresh: false };
            // The first picture shows that it works. It comes at once, also from a screen that stands still.
            let t = Instant::now();
            while !s.fresh {
                if t.elapsed().as_secs() >= 2 {
                    return Err("the display gives no picture".into());
                }
                s.fetch(100)?;
            }
            Ok(s)
        }
    }
    /// Takes what changed since the last time.
    fn fetch(&mut self, wait: u32) -> Res<()> {
        unsafe {
            let (mut info, mut res) = (DXGI_OUTDUPL_FRAME_INFO::default(), None);
            match self.dup.AcquireNextFrame(wait, &mut info, &mut res) {
                Ok(()) => {}
                Err(e) if e.code() == DXGI_ERROR_WAIT_TIMEOUT => return Ok(()),
                Err(e) => return Err(why("the display was taken away")(e)),
            }
            // Without a present time only the pointer moved.
            let r = if info.LastPresentTime == 0 { Ok(()) } else { self.take(&info, res) };
            self.dup.ReleaseFrame().map_err(why("the display was taken away"))?;
            r
        }
    }
    unsafe fn take(&mut self, info: &DXGI_OUTDUPL_FRAME_INFO, res: Option<IDXGIResource>) -> Res<()> {
        let from: ID3D11Texture2D = res.ok_or("no picture")?.cast().map_err(why("no picture"))?;
        let parts = if self.whole { None } else { unsafe { self.changed(info.TotalMetadataBufferSize) } };
        for r in parts.unwrap_or_else(|| vec![self.at]) {
            let (l, t) = (r.left.max(self.at.left), r.top.max(self.at.top));
            let (e, b) = (r.right.min(self.at.right), r.bottom.min(self.at.bottom));
            if l >= e || t >= b {
                continue;
            }
            let part = D3D11_BOX { left: l as u32, top: t as u32, front: 0, right: e as u32, bottom: b as u32, back: 1 };
            unsafe { self.cx.CopySubresourceRegion(&self.copy, 0, (l - self.at.left) as u32, (t - self.at.top) as u32, 0, &from, 0, Some(&part)) };
            self.fresh = true;
        }
        self.whole = false;
        Ok(())
    }
    /// The parts that changed or moved. None when Windows does not say.
    unsafe fn changed(&self, bytes: u32) -> Option<Vec<RECT>> {
        if bytes == 0 {
            return None;
        }
        let mut n = 0;
        let mut moves = vec![DXGI_OUTDUPL_MOVE_RECT::default(); bytes as usize / size_of::<DXGI_OUTDUPL_MOVE_RECT>() + 1];
        unsafe { self.dup.GetFrameMoveRects((moves.len() * size_of::<DXGI_OUTDUPL_MOVE_RECT>()) as u32, moves.as_mut_ptr(), &mut n) }.ok()?;
        moves.truncate(n as usize / size_of::<DXGI_OUTDUPL_MOVE_RECT>());
        let mut dirty = vec![RECT::default(); bytes as usize / size_of::<RECT>() + 1];
        unsafe { self.dup.GetFrameDirtyRects((dirty.len() * size_of::<RECT>()) as u32, dirty.as_mut_ptr(), &mut n) }.ok()?;
        dirty.truncate(n as usize / size_of::<RECT>());
        dirty.extend(moves.iter().map(|m| m.DestinationRect));
        Some(dirty)
    }
}
impl Reader for Duplicate {
    fn next(&mut self, f: &mut dyn FnMut(Shot)) -> Res<bool> {
        self.pace.wait();
        self.fetch(self.pace.step.as_millis() as u32)?;
        if !std::mem::take(&mut self.fresh) {
            return Ok(false);
        }
        let (w, h) = ((self.at.right - self.at.left) as usize, (self.at.bottom - self.at.top) as usize);
        unsafe {
            let mut m = D3D11_MAPPED_SUBRESOURCE::default();
            self.cx.Map(&self.copy, 0, D3D11_MAP_READ, 0, Some(&mut m)).map_err(why("cannot read the picture"))?;
            let stride = m.RowPitch as usize;
            f(Shot { w, h, data: std::slice::from_raw_parts(m.pData as *const u8, stride * (h - 1) + w * 4), stride, rgb: false });
            self.cx.Unmap(&self.copy, 0);
        }
        Ok(true)
    }
}

/// Copies the desktop the way every Windows can, all of it each time.
pub struct Copy {
    at: Area,
    pace: Pace,
    /// Windows takes these away when the thread that made them ends, so each thread makes its own.
    own: Option<(ThreadId, [Canvas; 2])>,
    /// Which of the two holds the last picture; none before the first.
    last: Option<usize>,
}
struct Canvas {
    dc: HDC,
    map: HBITMAP,
    bits: *mut u8,
}
unsafe impl Send for Copy {}
impl Canvas {
    fn new(a: Area) -> Res<Self> {
        let mut i = BITMAPINFO::default();
        // A negative height puts the first row at the top.
        i.bmiHeader = BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: a.w, biHeight: -a.h, biPlanes: 1, biBitCount: 32, biCompression: BI_RGB.0, ..Default::default() };
        unsafe {
            let mut bits: *mut c_void = std::ptr::null_mut();
            let map = CreateDIBSection(None, &i, DIB_RGB_COLORS, &mut bits, None, 0).map_err(why("no memory for the picture"))?;
            let dc = CreateCompatibleDC(None);
            SelectObject(dc, map.into());
            Ok(Canvas { dc, map, bits: bits as *mut u8 })
        }
    }
}
impl Drop for Canvas {
    fn drop(&mut self) {
        unsafe {
            let _ = DeleteDC(self.dc);
            let _ = DeleteObject(self.map.into());
        }
    }
}
impl Copy {
    pub fn open(at: Area, fps: u32) -> Self {
        Copy { at, pace: Pace::new(fps), own: None, last: None }
    }
}
impl Reader for Copy {
    fn next(&mut self, f: &mut dyn FnMut(Shot)) -> Res<bool> {
        self.pace.wait();
        let (me, a) = (std::thread::current().id(), self.at);
        if self.own.as_ref().is_none_or(|o| o.0 != me) {
            self.own = Some((me, [Canvas::new(a)?, Canvas::new(a)?]));
            self.last = None;
        }
        let both = &self.own.as_ref().unwrap().1;
        let to = self.last.map_or(0, |l| 1 - l);
        unsafe {
            let screen = GetDC(None);
            let r = BitBlt(both[to].dc, 0, 0, a.w, a.h, Some(screen), a.x, a.y, SRCCOPY).map_err(why("cannot copy the screen"));
            ReleaseDC(None, screen);
            r?;
            let _ = GdiFlush();
        }
        let n = (a.w * a.h * 4) as usize;
        let read = |i: usize| unsafe { std::slice::from_raw_parts(both[i].bits as *const u8, n) };
        if self.last.is_some_and(|l| read(l) == read(to)) {
            return Ok(false);
        }
        self.last = Some(to);
        f(Shot { w: a.w as usize, h: a.h as usize, data: read(to), stride: a.w as usize * 4, rgb: false });
        Ok(true)
    }
}
