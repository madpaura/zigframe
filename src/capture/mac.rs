//! macOS: ScreenCaptureKit hands over the pictures and the computer's sound.
//! Places on the desktop are in points here, as everywhere in macOS; the pictures have every pixel of the display.
use super::*;
use block2::RcBlock;
use dispatch2::{DispatchQueue, DispatchRetained};
use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::{NSObjectProtocol, ProtocolObject};
use objc2::{AnyThread, ClassType, DefinedClass, MainThreadMarker, define_class, msg_send};
use objc2_app_kit::{NSApplication, NSCursor, NSImage};
use objc2_av_foundation::*;
use objc2_core_audio_types::{AudioBuffer, AudioBufferList};
use objc2_core_foundation::{CFRetained, CGPoint, CGRect, CGSize};
use objc2_core_graphics::*;
use objc2_core_media::{CMBlockBuffer, CMSampleBuffer, CMTime};
use objc2_core_video::*;
use objc2_foundation::{NSArray, NSError, NSObject};
use objc2_screen_capture_kit::*;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Condvar, Mutex, mpsc};
use std::time::{Duration, Instant};

/// Retained system objects that Apple allows on any thread, which the bindings cannot know.
struct Any<T>(T);
unsafe impl<T> Send for Any<T> {}

fn area(r: CGRect) -> Area {
    Area { x: r.origin.x.round() as i32, y: r.origin.y.round() as i32, w: r.size.width.round() as i32, h: r.size.height.round() as i32 }
}
/// The part of `a` that lies on `b`. Unlike `Area::intersect` it keeps odd sizes: displays here are often 1117 points high.
fn cut(a: Area, b: Area) -> Area {
    let (x, y) = (a.x.max(b.x), a.y.max(b.y));
    Area { x, y, w: ((a.x + a.w).min(b.x + b.w) - x).max(0), h: ((a.y + a.h).min(b.y + b.h) - y).max(0) }
}

/// Whether macOS lets us see the screen.
pub fn allowed() -> bool {
    CGPreflightScreenCaptureAccess()
}
/// Brings up the question of macOS, which it asks only once.
fn ask_screen() -> bool {
    static ASKED: AtomicBool = AtomicBool::new(false);
    allowed() || (!ASKED.swap(true, Relaxed) && CGRequestScreenCaptureAccess())
}
const NOT_ALLOWED: &str = "macOS does not let Zigframe see the screen yet. Open System Settings, Privacy & Security, Screen & System Audio Recording, switch Zigframe on, then open Zigframe again";
pub fn open_screen_settings() {
    ask_screen();
    let _ = std::process::Command::new("open").arg("x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture").spawn();
}

#[derive(Clone, Copy, PartialEq)]
pub enum Device {
    Camera,
    Microphone,
}
/// Waits for the answer when macOS has to ask the user first.
pub fn ask_device(d: Device) -> Res<()> {
    let (kind, no) = unsafe {
        match d {
            Device::Camera => (AVMediaTypeVideo, "macOS does not let Zigframe use the camera. Switch it on in System Settings, Privacy & Security, Camera"),
            Device::Microphone => (AVMediaTypeAudio, "macOS does not let Zigframe use the microphone. Switch it on in System Settings, Privacy & Security, Microphone"),
        }
    };
    let Some(kind) = kind else { return Ok(()) };
    let mut s = unsafe { AVCaptureDevice::authorizationStatusForMediaType(kind) };
    if s == AVAuthorizationStatus::NotDetermined {
        let (tx, rx) = mpsc::channel();
        let done = RcBlock::new(move |_: objc2::runtime::Bool| { let _ = tx.send(()); });
        unsafe { AVCaptureDevice::requestAccessForMediaType_completionHandler(kind, &done) };
        let _ = rx.recv();
        s = unsafe { AVCaptureDevice::authorizationStatusForMediaType(kind) };
    }
    if s == AVAuthorizationStatus::Denied || s == AVAuthorizationStatus::Restricted { Err(no.into()) } else { Ok(()) }
}

fn displays() -> Vec<(u32, Area)> {
    let (mut ids, mut n) = ([0u32; 16], 0u32);
    unsafe { CGGetActiveDisplayList(16, ids.as_mut_ptr(), &mut n) };
    // The main display comes first.
    ids[..n as usize].iter().map(|&d| (d, area(CGDisplayBounds(d)))).collect()
}
/// Pixels per point.
fn density(display: u32) -> f64 {
    let m = CGDisplayCopyDisplayMode(display);
    let (px, pt) = (CGDisplayMode::pixel_width(m.as_deref()), CGDisplayMode::width(m.as_deref()));
    if px > 0 && pt > 0 { px as f64 / pt as f64 } else { 1.0 }
}

type Content = Any<Retained<SCShareableContent>>;
fn ask_content(only_visible: bool, f: impl Fn(Res<Content>) + Send + 'static) {
    let done = RcBlock::new(move |c: *mut SCShareableContent, e: *mut NSError| {
        f(unsafe { Retained::retain(c) }.map(Any).ok_or_else(|| explain(e)));
    });
    unsafe { SCShareableContent::getShareableContentExcludingDesktopWindows_onScreenWindowsOnly_completionHandler(true, only_visible, &done) };
}
fn content(only_visible: bool) -> Res<Retained<SCShareableContent>> {
    let (tx, rx) = mpsc::channel();
    ask_content(only_visible, move |c| drop(tx.send(c)));
    rx.recv_timeout(Duration::from_secs(10)).map_err(|_| "macOS does not answer about the screen".to_string())?.map(|c| c.0)
}
fn explain(e: *mut NSError) -> String {
    match unsafe { e.as_ref() } {
        // SCStreamErrorUserDeclined
        Some(e) if e.code() == -3801 => NOT_ALLOWED.into(),
        Some(e) => e.localizedDescription().to_string(),
        None => "the screen cannot be captured".into(),
    }
}

pub fn targets() -> Targets {
    let monitors: Vec<Monitor> = displays().into_iter().enumerate().map(|(i, (id, area))| Monitor { name: format!("Display {}", i + 1), area, output: Some(id as i32) }).collect();
    let mut t = Targets { monitors, ..Default::default() };
    if !ask_screen() {
        return t;
    }
    let all = t.bounds();
    autoreleasepool(|_| {
        let Ok(c) = content(true) else { return };
        for w in unsafe { c.windows() }.iter() {
            let (title, app, frame, layer) = unsafe { (w.title(), w.owningApplication(), w.frame(), w.windowLayer()) };
            let (Some(title), Some(app)) = (title, app) else { continue };
            let (title, name) = (title.to_string(), unsafe { app.applicationName() }.to_string());
            let area = area(frame).intersect(all);
            // Layer 0 is where ordinary windows live; menus, the Dock and the like are elsewhere.
            if layer == 0 && !title.is_empty() && unsafe { app.processID() } != std::process::id() as i32 && area.w > 60 && area.h > 60 {
                t.windows.push(Window { title: if name.is_empty() || title.contains(&name) { title } else { format!("{name}: {title}") }, area });
            }
        }
    });
    t
}

/// A picture or some sound, straight from the system.
#[derive(Default)]
struct Slot {
    shot: Option<(Any<CFRetained<CVPixelBuffer>>, Instant)>,
    missed: u64,
    ended: Option<String>,
}
#[derive(Default)]
struct Shared {
    slot: Mutex<Slot>,
    ready: Condvar,
    sound: Mutex<Option<Box<dyn FnMut(&[f32]) + Send>>>,
}

define_class!(
    // SAFETY: NSObject asks nothing of its subclasses, and there is no Drop.
    #[unsafe(super(NSObject))]
    #[ivars = Arc<Shared>]
    struct Listener;

    unsafe impl NSObjectProtocol for Listener {}

    unsafe impl SCStreamOutput for Listener {
        #[unsafe(method(stream:didOutputSampleBuffer:ofType:))]
        fn output(&self, _: &SCStream, b: &CMSampleBuffer, kind: SCStreamOutputType) {
            let s = self.ivars();
            if kind == SCStreamOutputType::Audio {
                if let Some(f) = s.sound.lock().unwrap().as_mut() {
                    sound_of(b, f);
                }
            } else if kind == SCStreamOutputType::Screen {
                // Without a picture nothing has changed.
                let Some(p) = (unsafe { b.image_buffer() }) else { return };
                let mut slot = s.slot.lock().unwrap();
                slot.missed += slot.shot.replace((Any(p), Instant::now())).is_some() as u64;
                s.ready.notify_one();
            }
        }
    }

    unsafe impl SCStreamDelegate for Listener {
        #[unsafe(method(stream:didStopWithError:))]
        fn stopped(&self, _: &SCStream, e: &NSError) {
            let s = self.ivars();
            s.slot.lock().unwrap().ended = Some(format!("screen capture ended: {}", e.localizedDescription()));
            s.ready.notify_one();
        }
    }
);

/// Hands stereo samples to `f`, whether they come side by side or in two rows.
fn sound_of(b: &CMSampleBuffer, f: &mut dyn FnMut(&[f32])) {
    #[repr(C)]
    struct Two {
        list: AudioBufferList,
        _more: AudioBuffer,
    }
    let mut two: Two = unsafe { std::mem::zeroed() };
    let mut hold: *mut CMBlockBuffer = std::ptr::null_mut();
    let r = unsafe { b.audio_buffer_list_with_retained_block_buffer(std::ptr::null_mut(), &mut two.list, size_of::<Two>(), None, None, 0, &mut hold) };
    let Some(hold) = std::ptr::NonNull::new(hold).filter(|_| r == 0) else { return };
    // Keeps the samples alive until the end of this function.
    let _hold = unsafe { CFRetained::from_raw(hold) };
    let n = (two.list.mNumberBuffers as usize).min(2);
    let bufs = unsafe { std::slice::from_raw_parts(&raw const two.list.mBuffers as *const AudioBuffer, n) };
    let row = |b: &AudioBuffer| -> &[f32] { if b.mData.is_null() { &[] } else { unsafe { std::slice::from_raw_parts(b.mData as *const f32, b.mDataByteSize as usize / 4) } } };
    match bufs {
        [l, r] => f(&row(l).iter().zip(row(r)).flat_map(|(l, r)| [*l, *r]).collect::<Vec<f32>>()),
        [a] if a.mNumberChannels == 2 => f(row(a)),
        [a] => f(&row(a).iter().flat_map(|s| [*s, *s]).collect::<Vec<f32>>()),
        _ => {}
    }
}

/// A capture that runs until it is dropped.
struct Stream {
    s: Retained<SCStream>,
    shared: Arc<Shared>,
    _listener: Retained<Listener>,
    _queue: DispatchRetained<DispatchQueue>,
}
// SAFETY: ScreenCaptureKit may be called from any thread; what the listener shares is behind locks.
unsafe impl Send for Stream {}
impl Stream {
    fn start(filter: &SCContentFilter, conf: &SCStreamConfiguration, sound: Option<Box<dyn FnMut(&[f32]) + Send>>) -> Res<Stream> {
        let audio = sound.is_some();
        let shared = Arc::new(Shared { sound: Mutex::new(sound), ..Default::default() });
        let l = Listener::alloc().set_ivars(shared.clone());
        let l: Retained<Listener> = unsafe { msg_send![super(l), init] };
        let queue = DispatchQueue::new("app.zigframe.capture", None);
        let s = unsafe { SCStream::initWithFilter_configuration_delegate(SCStream::alloc(), filter, conf, Some(ProtocolObject::from_ref(&*l))) };
        let kind = if audio { SCStreamOutputType::Audio } else { SCStreamOutputType::Screen };
        unsafe { s.addStreamOutput_type_sampleHandlerQueue_error(ProtocolObject::from_ref(&*l), kind, Some(&queue)) }.map_err(|e| e.localizedDescription().to_string())?;
        let (tx, rx) = mpsc::channel();
        let done = RcBlock::new(move |e: *mut NSError| drop(tx.send(if e.is_null() { Ok(()) } else { Err(explain(e)) })));
        unsafe { s.startCaptureWithCompletionHandler(Some(&done)) };
        let s = Stream { s, shared, _listener: l, _queue: queue };
        rx.recv_timeout(Duration::from_secs(10)).map_err(|_| "screen capture does not start".to_string())??;
        Ok(s)
    }
}
impl Drop for Stream {
    fn drop(&mut self) {
        let (tx, rx) = mpsc::channel();
        let done = RcBlock::new(move |_: *mut NSError| { let _ = tx.send(()); });
        unsafe { self.s.stopCaptureWithCompletionHandler(Some(&done)) };
        let _ = rx.recv_timeout(Duration::from_secs(2));
    }
}

/// Everything on a display except our own window, the notes and the pens. Drawings on the screen stay in.
/// The numbers tell whether anything about that has changed.
fn filter(c: &SCShareableContent, display: u32) -> Res<(Retained<SCContentFilter>, Vec<i64>)> {
    let d = unsafe { c.displays() }.iter().find(|d| unsafe { d.displayID() } == display).ok_or("this display is gone")?;
    let me = std::process::id() as i32;
    let (mut out, mut keep, mut seen) = (vec![], vec![], vec![]);
    let (mut pids, windows) = (vec![me], unsafe { c.windows() });
    for w in windows.iter() {
        let (title, app) = unsafe { (w.title(), w.owningApplication()) };
        let (Some(title), Some(app)) = (title, app) else { continue };
        match title.to_string().as_str() {
            "Zigframe notes" => pids.push(unsafe { app.processID() }),
            "Zigframe drawing" => {
                // All of that program is left out, but for the drawing itself.
                pids.push(unsafe { app.processID() });
                seen.push(-(unsafe { w.windowID() } as i64));
                keep.push(w);
            }
            _ => {}
        }
    }
    for a in unsafe { c.applications() }.iter() {
        let pid = unsafe { a.processID() };
        if pids.contains(&pid) {
            seen.push(pid as i64);
            out.push(a);
        }
    }
    seen.sort();
    let (out, keep) = (NSArray::from_retained_slice(&out), NSArray::from_retained_slice(&keep));
    let f = unsafe { SCContentFilter::initWithDisplay_excludingApplications_exceptingWindows(SCContentFilter::alloc(), &d, &out, &keep) };
    Ok((f, seen))
}

/// The notes or a drawing were just opened, so the recording has to sort its windows again.
static HELPER: Mutex<Option<Instant>> = Mutex::new(None);
pub fn helper_opened() {
    *HELPER.lock().unwrap() = Some(Instant::now());
}

struct Grab {
    stream: Stream,
    display: u32,
    area: Area,
    side: bool,
    wait: Duration,
    taken: Option<Instant>,
    seen: Arc<Mutex<Vec<i64>>>,
    sorted: Instant,
}
impl Grab {
    /// New windows of ours are found for a few seconds after one was opened.
    fn sort(&mut self) {
        if self.sorted.elapsed() < Duration::from_millis(300) || !HELPER.lock().unwrap().is_some_and(|t| t.elapsed().as_secs() < 6) {
            return;
        }
        self.sorted = Instant::now();
        let (s, seen, display) = (Any(self.stream.s.clone()), self.seen.clone(), self.display);
        ask_content(false, move |c| {
            let s = &s;
            let Ok((f, now)) = c.and_then(|c| filter(&c.0, display)) else { return };
            let mut old = seen.lock().unwrap();
            if *old != now {
                *old = now;
                unsafe { s.0.updateContentFilter_completionHandler(&f, None) };
            }
        });
    }
}
impl Screen for Grab {
    fn pointer(&mut self) -> Option<PointerReader> {
        self.side.then(|| pointer_reader(self.area))
    }
    fn next(&mut self, f: &mut dyn FnMut(Shot)) -> Res<bool> {
        self.sort();
        let shared = &self.stream.shared;
        let (mut slot, _) = shared.ready.wait_timeout_while(shared.slot.lock().unwrap(), self.wait, |s| s.shot.is_none() && s.ended.is_none()).unwrap();
        if let Some(e) = &slot.ended {
            return Err(e.clone());
        }
        let Some((p, at)) = slot.shot.take() else { return Ok(false) };
        drop(slot);
        let p = p.0;
        unsafe {
            if CVPixelBufferLockBaseAddress(&p, CVPixelBufferLockFlags::ReadOnly) != 0 {
                return Ok(false);
            }
            let (w, h, stride, data) = (CVPixelBufferGetWidth(&p), CVPixelBufferGetHeight(&p), CVPixelBufferGetBytesPerRow(&p), CVPixelBufferGetBaseAddress(&p));
            if !data.is_null() && w > 0 && h > 0 {
                f(Shot { w, h, data: std::slice::from_raw_parts(data as *const u8, stride * (h - 1) + w * 4), stride, rgb: false });
            }
            CVPixelBufferUnlockBaseAddress(&p, CVPixelBufferLockFlags::ReadOnly);
        }
        self.taken = Some(at);
        Ok(true)
    }
    fn taken(&self) -> Option<Instant> {
        self.taken
    }
    fn missed(&self) -> u64 {
        self.stream.shared.slot.lock().unwrap().missed
    }
}

pub fn open(want: Area, _monitors: &[Monitor], fps: u32, cursor: Cursor, _token: Option<String>, _save: &mut dyn FnMut(String)) -> Res<Box<dyn Screen>> {
    if !ask_screen() {
        return Err(NOT_ALLOWED.into());
    }
    // One display at a time: the one that shows most of it.
    let (display, screen) = displays().into_iter().max_by_key(|d| { let a = cut(want, d.1); a.w as i64 * a.h as i64 }).ok_or("no display")?;
    let a = cut(want, screen);
    if a.w < 16 || a.h < 16 {
        return Err("the capture area is outside the screen".into());
    }
    autoreleasepool(|_| {
        let (f, seen) = filter(&*content(false)?, display)?;
        let k = density(display);
        let px = |n: i32| (n as f64 * k).round() as usize & !1;
        let c = unsafe { SCStreamConfiguration::new() };
        unsafe {
            c.setSourceRect(CGRect { origin: CGPoint { x: (a.x - screen.x) as f64, y: (a.y - screen.y) as f64 }, size: CGSize { width: px(a.w) as f64 / k, height: px(a.h) as f64 / k } });
            c.setWidth(px(a.w));
            c.setHeight(px(a.h));
            c.setPixelFormat(kCVPixelFormatType_32BGRA);
            c.setColorSpaceName(kCGColorSpaceSRGB);
            c.setMinimumFrameInterval(CMTime::new(1, fps as i32));
            c.setQueueDepth(6);
            c.setShowsCursor(cursor == Cursor::Drawn);
        }
        let stream = Stream::start(&f, &c, None)?;
        Ok(Box::new(Grab { stream, display, area: a, side: cursor == Cursor::Separate, wait: Duration::from_secs_f64(1.0 / fps as f64), taken: None, seen: Arc::new(Mutex::new(seen)), sorted: Instant::now() }) as Box<dyn Screen>)
    })
}

/// What the computer plays, at 48 kHz in stereo, until `stop`.
pub fn computer_sound(feed: Box<dyn FnMut(&[f32]) + Send>, stop: &AtomicBool) -> Res<()> {
    if !ask_screen() {
        return Err(NOT_ALLOWED.into());
    }
    let stream = autoreleasepool(|_| {
        let (f, _) = filter(&*content(false)?, CGMainDisplayID())?;
        let c = unsafe { SCStreamConfiguration::new() };
        unsafe {
            // Pictures cannot be switched off, so they are tiny and rare.
            c.setWidth(2);
            c.setHeight(2);
            c.setMinimumFrameInterval(CMTime::new(10, 1));
            c.setCapturesAudio(true);
            c.setSampleRate(48000);
            c.setChannelCount(2);
            c.setExcludesCurrentProcessAudio(true);
        }
        Stream::start(&f, &c, Some(feed))
    })?;
    while !stop.load(Relaxed) {
        std::thread::park_timeout(Duration::from_millis(500));
        if let Some(e) = &stream.shared.slot.lock().unwrap().ended {
            return Err(e.clone());
        }
    }
    Ok(())
}

fn pointer_reader(a: Area) -> PointerReader {
    // macOS gives no names, so the pointers are told apart by the size of their picture and the place of the tip.
    // Outside an app with a window, macOS has no pointers to show and answers with nothing at all.
    fn look(c: Option<Retained<NSCursor>>) -> Option<[i32; 4]> {
        let c = c?;
        let i: Option<Retained<NSImage>> = unsafe { msg_send![&*c, image] };
        let (s, h) = (i?.size(), c.hotSpot());
        Some([s.width, s.height, h.x, h.y].map(|v| (v * 4.0).round() as i32))
    }
    if let Some(m) = MainThreadMarker::new() {
        NSApplication::sharedApplication(m);
    }
    let mut known = vec![];
    let (mut n, mut shape) = (0u32, Shape::Arrow);
    Box::new(move || {
        autoreleasepool(|_| {
            // Its shape costs more to ask for than its place.
            if n % 6 == 0 {
                if known.is_empty() {
                    let (text, hand) = unsafe { (msg_send![NSCursor::class(), IBeamCursor], msg_send![NSCursor::class(), pointingHandCursor]) };
                    known.extend([(look(text), Shape::Text), (look(hand), Shape::Hand)].into_iter().filter_map(|(l, s)| Some((l?, s))));
                }
                #[allow(deprecated)]
                let now = look(NSCursor::currentSystemCursor());
                shape = now.and_then(|l| known.iter().find(|k| k.0 == l).map(|k| k.1)).unwrap_or(Shape::Arrow);
            }
            n = n.wrapping_add(1);
            let at = CGEvent::location(Some(&*CGEvent::new(None)?));
            let down = [CGMouseButton::Left, CGMouseButton::Right, CGMouseButton::Center].iter().any(|b| CGEventSource::button_state(CGEventSourceStateID::CombinedSessionState, *b));
            Some(Pointer { x: (at.x - a.x as f64) / a.w as f64, y: (at.y - a.y as f64) / a.h as f64, shape, down })
        })
    })
}

/// Which keys are held, by their names on a US keyboard.
pub fn keys() -> Option<crate::keys::KeyReader> {
    const NAMES: &[(u16, &str)] = &[
        (0, "A"), (1, "S"), (2, "D"), (3, "F"), (4, "H"), (5, "G"), (6, "Z"), (7, "X"), (8, "C"), (9, "V"), (11, "B"), (12, "Q"), (13, "W"), (14, "E"), (15, "R"), (16, "Y"), (17, "T"),
        (18, "1"), (19, "2"), (20, "3"), (21, "4"), (22, "6"), (23, "5"), (24, "="), (25, "9"), (26, "7"), (27, "-"), (28, "8"), (29, "0"), (30, "]"), (31, "O"), (32, "U"), (33, "["), (34, "I"), (35, "P"),
        (36, "Enter"), (37, "L"), (38, "J"), (39, "'"), (40, "K"), (41, ";"), (42, "\\"), (43, ","), (44, "/"), (45, "N"), (46, "M"), (47, "."), (48, "Tab"), (49, "Space"), (50, "`"), (51, "Backspace"), (53, "Esc"),
        (76, "Enter"), (96, "F5"), (97, "F6"), (98, "F7"), (99, "F3"), (100, "F8"), (101, "F9"), (103, "F11"), (109, "F10"), (111, "F12"), (115, "Home"), (116, "Page Up"), (117, "Delete"), (118, "F4"), (119, "End"),
        (120, "F2"), (121, "Page Down"), (122, "F1"), (123, "Left"), (124, "Right"), (125, "Down"), (126, "Up"), (69, "+"), (78, "-"), (75, "/"), (67, "*"), (65, "."), (81, "="), (110, "Menu"),
    ];
    let on = |k: u16| CGEventSource::key_state(CGEventSourceStateID::CombinedSessionState, k);
    Some(Box::new(move || {
        Some(crate::keys::Held { ctrl: on(59) || on(62), alt: on(58) || on(61), shift: on(56) || on(60), logo: on(55) || on(54), keys: NAMES.iter().filter(|k| on(k.0)).map(|k| k.1.to_string()).collect() })
    }))
}

/// In the order FFmpeg counts them (libavdevice/avfoundation.m), because it wants a number.
fn camera_list() -> Vec<(String, String)> {
    autoreleasepool(|_| unsafe {
        #[allow(deprecated)]
        let kinds = NSArray::from_slice(&[AVCaptureDeviceTypeBuiltInWideAngleCamera, AVCaptureDeviceTypeDeskViewCamera, AVCaptureDeviceTypeExternalUnknown]);
        let s = AVCaptureDeviceDiscoverySession::discoverySessionWithDeviceTypes_mediaType_position(&kinds, AVMediaTypeVideo, AVCaptureDevicePosition::Unspecified);
        s.devices().iter().map(|d| (d.uniqueID().to_string(), d.localizedName().to_string())).collect()
    })
}
pub fn cameras() -> Vec<(String, String)> {
    camera_list()
}
pub fn camera_input(id: &str) -> (&'static str, String, Vec<&'static str>) {
    let i = camera_list().iter().position(|c| c.0 == id);
    let size = ["video_size=1280x720:framerate=30:pixel_format=nv12", "video_size=1920x1080:framerate=30:pixel_format=nv12", "video_size=640x480:framerate=30:pixel_format=nv12", "framerate=30:pixel_format=nv12", "framerate=60:pixel_format=nv12"];
    // No such camera: "none" makes FFmpeg fail instead of taking another one.
    ("avfoundation", i.map_or("none".into(), |i| i.to_string()), size.to_vec())
}

/// Whether the recording leaves our own bar out: the capture is told to skip our windows.
pub fn bar_hidden() -> bool {
    true
}
