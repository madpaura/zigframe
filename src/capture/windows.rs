use super::*;
use crate::media::{Decoder, Picture};
use ::windows::Win32::Foundation::{HWND, LPARAM, RECT};
use ::windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute};
use ::windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1};
use ::windows::Win32::Graphics::Gdi::{EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO, MONITORINFOEXW};
use ::windows::Win32::UI::WindowsAndMessaging::*;
use ::windows::core::BOOL;

use ::windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON, VK_MBUTTON, VK_RBUTTON};

fn area(r: RECT) -> Area {
    Area { x: r.left, y: r.top, w: r.right - r.left, h: r.bottom - r.top }
}

/// Device name -> duplication index on the first adapter, which is what the capture filter uses.
fn dxgi_outputs() -> Vec<(String, i32)> {
    let mut v = vec![];
    unsafe {
        let Ok(f) = CreateDXGIFactory1::<IDXGIFactory1>() else { return v };
        let Ok(a) = f.EnumAdapters1(0) else { return v };
        let mut i = 0;
        while let Ok(o) = a.EnumOutputs(i) {
            if let Ok(d) = o.GetDesc() {
                v.push((wide(&d.DeviceName), i as i32));
            }
            i += 1;
        }
    }
    v
}
fn wide(s: &[u16]) -> String {
    String::from_utf16_lossy(&s[..s.iter().position(|&c| c == 0).unwrap_or(s.len())])
}

pub fn targets() -> Targets {
    unsafe extern "system" fn mon(h: HMONITOR, _: HDC, _: *mut RECT, p: LPARAM) -> BOOL {
        let v = unsafe { &mut *(p.0 as *mut Vec<(String, Area, bool)>) };
        let mut i = MONITORINFOEXW::default();
        i.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
        if unsafe { GetMonitorInfoW(h, &mut i as *mut _ as *mut MONITORINFO) }.as_bool() {
            v.push((wide(&i.szDevice), area(i.monitorInfo.rcMonitor), i.monitorInfo.dwFlags & 1 != 0));
        }
        true.into()
    }
    unsafe extern "system" fn win(h: HWND, p: LPARAM) -> BOOL {
        let v = unsafe { &mut *(p.0 as *mut Vec<Window>) };
        unsafe {
            if !IsWindowVisible(h).as_bool() || IsIconic(h).as_bool() {
                return true.into();
            }
            let mut cloaked = 0u32;
            let _ = DwmGetWindowAttribute(h, DWMWA_CLOAKED, &mut cloaked as *mut _ as *mut _, 4);
            let mut t = [0u16; 256];
            let n = GetWindowTextW(h, &mut t);
            let mut r = RECT::default();
            if DwmGetWindowAttribute(h, DWMWA_EXTENDED_FRAME_BOUNDS, &mut r as *mut _ as *mut _, size_of::<RECT>() as u32).is_err() {
                let _ = GetWindowRect(h, &mut r);
            }
            let title = String::from_utf16_lossy(&t[..n.max(0) as usize]);
            if cloaked == 0 && !title.is_empty() && title != "Zigframe" && title != "Program Manager" && r.right - r.left > 60 && r.bottom - r.top > 60 {
                v.push(Window { title, area: area(r) });
            }
        }
        true.into()
    }
    let (mut ms, mut ws) = (Vec::<(String, Area, bool)>::new(), Vec::<Window>::new());
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(mon), LPARAM(&mut ms as *mut _ as isize));
        let _ = EnumWindows(Some(win), LPARAM(&mut ws as *mut _ as isize));
    }
    ms.sort_by_key(|m| !m.2);
    let outs = dxgi_outputs();
    let monitors: Vec<Monitor> = ms
        .into_iter()
        .enumerate()
        .map(|(i, (dev, area, _))| Monitor { name: format!("Display {}", i + 1), area, output: outs.iter().find(|o| o.0 == dev).map(|o| o.1) })
        .collect();
    let mut t = Targets { monitors, windows: ws, system_picker: false };
    let b = t.bounds();
    for w in &mut t.windows {
        w.area = w.area.intersect(b);
    }
    t.windows.retain(|w| w.area.w > 60 && w.area.h > 60);
    t
}

struct Grab {
    d: Decoder,
    prev: Vec<u8>,
    area: Area,
    side: bool,
}
fn pointer_reader(a: Area) -> PointerReader {
    // Handles as numbers: a raw handle cannot move to another thread.
    let known = [(IDC_IBEAM, Shape::Text), (IDC_HAND, Shape::Hand)].map(|(id, s)| (unsafe { LoadCursorW(None, id) }.map(|c| c.0 as usize).unwrap_or(0), s));
    Box::new(move || {
        let mut i = CURSORINFO { cbSize: size_of::<CURSORINFO>() as u32, ..Default::default() };
        unsafe { GetCursorInfo(&mut i) }.ok()?;
        let shape = if i.flags != CURSOR_SHOWING { Shape::Hidden } else { known.iter().find(|k| k.0 != 0 && k.0 == i.hCursor.0 as usize).map_or(Shape::Arrow, |k| k.1) };
        let down = [VK_LBUTTON, VK_RBUTTON, VK_MBUTTON].iter().any(|k| unsafe { GetAsyncKeyState(k.0 as i32) } < 0);
        Some(Pointer { x: (i.ptScreenPos.x - a.x) as f64 / a.w as f64, y: (i.ptScreenPos.y - a.y) as f64 / a.h as f64, shape, down })
    })
}
/// Which keys are held, by the names printed on them.
pub fn keys() -> Option<crate::keys::KeyReader> {
    use ::windows::Win32::UI::Input::KeyboardAndMouse::{MAPVK_VK_TO_CHAR, MapVirtualKeyW};
    let name = |k: u32| -> Option<String> {
        Some(match k {
            0x30..=0x39 | 0x41..=0x5a => char::from(k as u8).to_string(),
            0x60..=0x69 => (k - 0x60).to_string(),
            0x70..=0x7b => format!("F{}", k - 0x6f),
            0x20 => "Space".into(),
            0x0d => "Enter".into(),
            0x09 => "Tab".into(),
            0x1b => "Esc".into(),
            0x08 => "Backspace".into(),
            0x2e => "Delete".into(),
            0x24 => "Home".into(),
            0x23 => "End".into(),
            0x21 => "Page Up".into(),
            0x22 => "Page Down".into(),
            0x25 => "Left".into(),
            0x26 => "Up".into(),
            0x27 => "Right".into(),
            0x28 => "Down".into(),
            0x2d => "Insert".into(),
            0x2c => "Print".into(),
            0x5d => "Menu".into(),
            0xba..=0xe2 => char::from_u32(unsafe { MapVirtualKeyW(k, MAPVK_VK_TO_CHAR) } & 0x7fff).filter(|c| !c.is_control())?.to_string(),
            _ => return None,
        })
    };
    let names: Vec<(i32, String)> = (8..0xe3).filter_map(|k| Some((k as i32, name(k)?))).collect();
    Some(Box::new(move || {
        let on = |k: i32| unsafe { GetAsyncKeyState(k) } < 0;
        // The right Alt key types signs on many keyboards, and Windows reports it as Ctrl and Alt together.
        let signs = on(0xa5);
        Some(crate::keys::Held {
            ctrl: on(0x11) && !signs,
            alt: on(0x12) && !signs,
            shift: on(0x10),
            logo: on(0x5b) || on(0x5c),
            keys: names.iter().filter(|k| on(k.0)).map(|k| k.1.clone()).collect(),
        })
    }))
}
impl Screen for Grab {
    fn pointer(&mut self) -> Option<PointerReader> {
        self.side.then(|| pointer_reader(self.area))
    }
    fn next(&mut self, f: &mut dyn FnMut(Shot)) -> Res<bool> {
        match self.d.next()? {
            Some(Picture::Bgra { w, h, data, stride }) => {
                if self.prev == data {
                    return Ok(false);
                }
                self.prev.clear();
                self.prev.extend_from_slice(data);
                f(Shot { w, h, data, stride, rgb: false });
                Ok(true)
            }
            Some(_) => Err("unexpected screen format".into()),
            None => Err("screen capture ended".into()),
        }
    }
}

pub fn open(want: Area, monitors: &[Monitor], fps: u32, cursor: Cursor, _token: Option<String>, _save: &mut dyn FnMut(String)) -> Res<Box<dyn Screen>> {
    let (side, cursor) = (cursor == Cursor::Separate, cursor == Cursor::Drawn);
    let all = Targets { monitors: monitors.to_vec(), ..Default::default() }.bounds();
    let a = want.intersect(all);
    if a.w < 16 || a.h < 16 {
        return Err("the capture area is outside the screen".into());
    }
    // Fast path: the GPU hands over the desktop image. Needs the area to sit on one display.
    for m in monitors {
        if let Some(o) = m.output.filter(|_| m.area.intersect(a) == a) {
            if let Ok(mut d) = Decoder::desktop(o, fps, [a.x - m.area.x, a.y - m.area.y, a.w, a.h], cursor) {
                if matches!(d.next(), Ok(Some(Picture::Bgra { .. }))) {
                    return Ok(Box::new(Grab { d, prev: vec![], area: a, side }));
                }
            }
        }
    }
    let o = format!("framerate={fps}:draw_mouse={}:offset_x={}:offset_y={}:video_size={}x{}", cursor as i32, a.x, a.y, a.w, a.h);
    let (d, _) = Decoder::device("gdigrab", "desktop", &o)?;
    Ok(Box::new(Grab { d, prev: vec![], area: a, side }))
}

pub fn cameras() -> Vec<(String, String)> {
    crate::media::list_devices("dshow").into_iter().filter(|d| d.0).map(|d| (d.1, d.2)).collect()
}
pub fn camera_input(id: &str) -> (&'static str, String, Vec<&'static str>) {
    // rtbufsize keeps a slow moment from dropping webcam frames.
    ("dshow", format!("video={id}"), vec!["video_size=1280x720:framerate=30:rtbufsize=128M", "video_size=640x480:framerate=30:rtbufsize=64M", "rtbufsize=64M"])
}

/// Whether the recording leaves our own bar out. Windows does that for every window that asks for it.
pub fn bar_hidden() -> bool {
    true
}
