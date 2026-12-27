//! Recording: screen, camera, microphone and computer sound, each to its own file, on one clock.
use crate::audio::{self, Input};
use crate::capture::{self, Area};
use crate::media::*;
use crossbeam_channel::{Receiver, Sender, TrySendError, bounded};
use serde::{Deserialize, Serialize};
use std::fs::File;
use std::io::{BufWriter, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// Recording time. Stands still while paused, so every track pauses together.
pub struct Clock(Mutex<(Instant, Duration, bool)>);
impl Clock {
    fn new() -> Self {
        Clock(Mutex::new((Instant::now(), Duration::ZERO, false)))
    }
    pub fn now(&self) -> f64 {
        let c = self.0.lock().unwrap();
        (if c.2 { c.1 } else { c.1 + c.0.elapsed() }).as_secs_f64()
    }
    pub fn paused(&self) -> bool {
        self.0.lock().unwrap().2
    }
    pub fn pause(&self, p: bool) {
        let mut c = self.0.lock().unwrap();
        if p && !c.2 {
            let run = c.0.elapsed();
            c.1 += run;
        }
        c.0 = Instant::now();
        c.2 = p;
    }
}

/// What a finished recording folder contains.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Manifest {
    pub duration: f64,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub camera: Option<(u32, u32)>,
    /// Cameras besides the first one.
    #[serde(default)]
    pub more_cameras: usize,
    pub mic: bool,
    pub system: bool,
    /// `mouse.txt` holds the pointer's path, and the picture does not show it.
    #[serde(default)]
    pub mouse: bool,
    #[serde(default = "yes")]
    pub show_mouse: bool,
    /// `keys.txt` holds the shortcuts that were pressed.
    #[serde(default)]
    pub keys: bool,
    /// Trim suggestion: the moment the user came back to Zigframe to press stop.
    pub good_until: Option<f64>,
}

fn yes() -> bool {
    true
}

struct Wav {
    f: BufWriter<File>,
    frames: u64,
    clock: Arc<Clock>,
    synced: Instant,
}
impl Wav {
    fn create(p: &Path, clock: Arc<Clock>) -> std::io::Result<Self> {
        let mut f = BufWriter::with_capacity(1 << 16, File::create(p)?);
        f.write_all(&wav_header(0))?;
        Ok(Wav { f, frames: 0, clock, synced: Instant::now() })
    }
    fn silence(&mut self, n: u64) -> std::io::Result<()> {
        for _ in 0..n {
            self.f.write_all(&[0; 4])?;
        }
        self.frames += n;
        Ok(())
    }
    fn push(&mut self, s: &[f32]) -> std::io::Result<()> {
        if self.clock.paused() {
            return Ok(());
        }
        // Stay locked to the recording clock: devices start late, go quiet, or drift.
        let n = s.len() as u64 / 2;
        let due = (self.clock.now() * audio::RATE as f64) as u64;
        let slack = audio::RATE as u64 / 12;
        let end = self.frames + n;
        if end + slack < due {
            self.silence(due - end)?;
        } else if end > due + slack {
            return Ok(());
        }
        let mut b = [0u8; 4096];
        for c in s.chunks(2048) {
            for (o, x) in b.chunks_exact_mut(2).zip(c) {
                o.copy_from_slice(&((x.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes());
            }
            self.f.write_all(&b[..c.len() * 2])?;
        }
        self.frames += n;
        if self.synced.elapsed().as_secs() >= 1 {
            self.f.flush()?;
            self.synced = Instant::now();
        }
        Ok(())
    }
    fn finish(mut self, len: f64) -> std::io::Result<()> {
        let want = (len * audio::RATE as f64) as u64;
        self.silence(want.saturating_sub(self.frames))?;
        self.f.seek(SeekFrom::Start(0))?;
        self.f.write_all(&wav_header(self.frames * 4))?;
        self.f.flush()
    }
}
pub fn wav_header(bytes: u64) -> [u8; 44] {
    let b = bytes.min(u32::MAX as u64 - 64) as u32;
    let mut h = [0u8; 44];
    h[..4].copy_from_slice(b"RIFF");
    h[4..8].copy_from_slice(&(b + 36).to_le_bytes());
    h[8..16].copy_from_slice(b"WAVEfmt ");
    for (at, v) in [(16, 16u32), (20, 1 | 2 << 16), (24, 48000), (28, 192000), (32, 4 | 16 << 16)] {
        h[at..at + 4].copy_from_slice(&v.to_le_bytes());
    }
    h[36..40].copy_from_slice(b"data");
    h[40..44].copy_from_slice(&b.to_le_bytes());
    h
}

/// Encoder thread fed through a small queue with recycled buffers.
struct VideoSink {
    tx: Sender<(Yuv, i64)>,
    pool: Receiver<Yuv>,
    thread: JoinHandle<Res<()>>,
}
impl VideoSink {
    fn open(path: &Path, w: usize, h: usize, fps: u32, codec: &Codec) -> Res<(Self, Codec)> {
        let try_open = |c: &Codec| Encoder::open(path, &EncOpts { w, h, fps, realtime: true, crf: 17, effort: 0, bitrate: None, audio: None, codec: c });
        let (mut enc, used) = match try_open(codec) {
            Ok(e) => (e, codec.clone()),
            Err(_) if codec.is_gpu() => (try_open(&Codec::cpu())?, Codec::cpu()),
            Err(e) => return Err(e),
        };
        let (tx, rx) = bounded::<(Yuv, i64)>(6);
        let (back, pool) = bounded(8);
        let thread = std::thread::spawn(move || {
            for (f, pts) in rx {
                enc.video(&f, pts)?;
                let _ = back.try_send(f);
            }
            enc.finish()
        });
        Ok((VideoSink { tx, pool, thread }, used))
    }
    fn finish(self) -> Res<()> {
        drop(self.tx);
        self.thread.join().map_err(|_| "encoder crashed".to_string())?
    }
}

/// Webcam reader: always provides a preview, and records while a sink is set.
pub struct Camera {
    pub latest: Arc<Mutex<Option<Arc<Yuv>>>>,
    pub error: Arc<Mutex<Option<String>>>,
    size: Arc<Mutex<Option<(usize, usize)>>>,
    rec: Arc<Mutex<Option<(VideoSink, Arc<Clock>)>>>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}
impl Camera {
    pub fn open(id: &str, wake: impl Fn() + Send + 'static) -> Camera {
        let mut c = Camera { latest: Default::default(), error: Default::default(), size: Default::default(), rec: Default::default(), stop: Default::default(), thread: None };
        let (latest, error, size, rec, stop) = (c.latest.clone(), c.error.clone(), c.size.clone(), c.rec.clone(), c.stop.clone());
        let (f, url, opts) = capture::camera_input(id);
        let t = std::thread::spawn(move || {
            #[cfg(target_os = "macos")]
            if let Err(e) = capture::ask_device(capture::Device::Camera) {
                *error.lock().unwrap() = Some(e);
                return wake();
            }
            let mut dev = Err("no camera".to_string());
            for o in opts {
                dev = Decoder::device(f, &url, o);
                if dev.is_ok() || stop.load(Relaxed) {
                    break;
                }
            }
            let mut d = match dev {
                Ok((d, _)) => d,
                Err(_) => {
                    *error.lock().unwrap() = Some("Camera is busy or unavailable".into());
                    return wake();
                }
            };
            while !stop.load(Relaxed) {
                match d.next() {
                    Ok(Some(Picture::Yuv(v))) => {
                        let y = v.to_owned();
                        *size.lock().unwrap() = Some((y.w, y.h));
                        if let Some((s, clock)) = rec.lock().unwrap().as_ref() {
                            if !clock.paused() {
                                let _ = s.tx.try_send((y.clone(), (clock.now() * 1000.0) as i64));
                            }
                        }
                        *latest.lock().unwrap() = Some(Arc::new(y));
                        wake();
                    }
                    Ok(_) => {}
                    Err(_) => {
                        *error.lock().unwrap() = Some("Camera was disconnected".into());
                        return wake();
                    }
                }
            }
        });
        c.thread = Some(t);
        c
    }
    fn start(&self, path: &Path, clock: Arc<Clock>, codec: &Codec) -> Res<(u32, u32)> {
        // Give a camera that was only just switched on a moment to deliver its first picture.
        let t = Instant::now();
        while self.size.lock().unwrap().is_none() && t.elapsed().as_secs() < 3 && self.error.lock().unwrap().is_none() {
            std::thread::sleep(Duration::from_millis(20));
        }
        let (w, h) = self.size.lock().unwrap().ok_or("the camera is not sending pictures")?;
        let (s, _) = VideoSink::open(path, w, h, 30, codec)?;
        *self.rec.lock().unwrap() = Some((s, clock));
        Ok((w as u32, h as u32))
    }
    fn finish(&self) -> Res<()> {
        let s = self.rec.lock().unwrap().take();
        s.map_or(Ok(()), |(s, _)| s.finish())
    }
}
impl Drop for Camera {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Every file a recording can have.
pub fn files() -> impl Iterator<Item = String> {
    ["screen.mkv", "mic.wav", "system.wav", "mouse.txt", "keys.txt", "recording.json"].into_iter().map(String::from).chain((0..9).map(camera_file))
}
/// The first camera has the plain name.
pub fn camera_file(i: usize) -> String {
    if i == 0 { "camera.mkv".into() } else { format!("camera{}.mkv", i + 1) }
}

pub struct Setup {
    pub dir: PathBuf,
    pub area: Area,
    pub monitors: Vec<capture::Monitor>,
    pub fps: u32,
    pub cursor: bool,
    /// Write down shortcuts.
    pub keys: bool,
    pub codec: Codec,
    pub portal_token: Option<String>,
}
#[derive(Default)]
pub struct Stats {
    pub captured: AtomicU64,
    pub dropped: AtomicU64,
    /// Total microseconds spent grabbing and converting.
    pub busy_us: AtomicU64,
    pub report: Mutex<String>,
}
pub struct Recording {
    pub dir: PathBuf,
    pub clock: Arc<Clock>,
    pub stats: Arc<Stats>,
    pub codec: Codec,
    pub portal_token: Option<String>,
    pub error: Arc<Mutex<Option<String>>>,
    fps: u32,
    size: (usize, usize),
    cam: Option<(u32, u32)>,
    more_cameras: usize,
    /// Someone who wants the picture that is on the screen now.
    snap: Arc<Mutex<Option<std::sync::mpsc::Sender<Yuv>>>>,
    stop: Arc<AtomicBool>,
    screen: JoinHandle<Res<()>>,
    mic: Option<Arc<Mutex<Option<Wav>>>>,
    system: Option<Arc<Mutex<Option<Wav>>>>,
    mouse: Option<JoinHandle<()>>,
    show_mouse: bool,
    keys: Option<JoinHandle<()>>,
}

fn attach(i: &Input, path: &Path, clock: &Arc<Clock>, err: &Arc<Mutex<Option<String>>>) -> Res<Arc<Mutex<Option<Wav>>>> {
    let w = Wav::create(path, clock.clone()).map_err(|e| format!("cannot write the recording: {e}"))?;
    let w = Arc::new(Mutex::new(Some(w)));
    let (w2, err) = (w.clone(), err.clone());
    i.set_sink(Some(Box::new(move |s| {
        if let Some(w) = w2.lock().unwrap().as_mut() {
            if w.push(s).is_err() {
                *err.lock().unwrap() = Some("Could not write sound: is the disk full?".into());
            }
        }
    })));
    Ok(w)
}

/// Writes "milliseconds x y shape button" whenever the pointer changes.
fn follow_mouse(mut read: capture::PointerReader, area: Area, path: &Path, clock: Arc<Clock>, stop: Arc<AtomicBool>) -> Res<JoinHandle<()>> {
    let mut f = BufWriter::new(File::create(path).map_err(|e| format!("cannot write the recording: {e}"))?);
    Ok(std::thread::spawn(move || {
        let (mut last, mut synced) = (None, Instant::now());
        while !stop.load(Relaxed) {
            if !clock.paused() {
                // Pressing pause or stop on our own bar is not part of the video.
                let p = read().map(|q| {
                    let (x, y) = (area.x + (q.x * area.w as f64) as i32, area.y + (q.y * area.h as f64) as i32);
                    match capture::bar() {
                        Some(b) if capture::bar_hidden() && x >= b.x && x < b.x + b.w && y >= b.y && y < b.y + b.h => capture::Pointer { shape: capture::Shape::Hidden, down: false, ..q },
                        _ => q,
                    }
                });
                if let Some(q) = p.filter(|_| p != last) {
                    let shape = match q.shape {
                        capture::Shape::Arrow => 'a',
                        capture::Shape::Text => 't',
                        capture::Shape::Hand => 'h',
                        capture::Shape::Hidden => '-',
                    };
                    let _ = writeln!(f, "{} {:.5} {:.5} {shape} {}", (clock.now() * 1000.0) as u64, q.x, q.y, q.down as u8);
                    last = p;
                }
            }
            if synced.elapsed().as_secs() >= 1 {
                let _ = f.flush();
                synced = Instant::now();
            }
            std::thread::sleep(Duration::from_millis(8));
        }
        let _ = f.flush();
    }))
}

/// Writes "milliseconds shortcut" for every shortcut and special key.
fn follow_keys(mut read: crate::keys::KeyReader, path: &Path, clock: Arc<Clock>, stop: Arc<AtomicBool>) -> Res<JoinHandle<()>> {
    let mut f = File::create(path).map_err(|e| format!("cannot write the recording: {e}"))?;
    Ok(std::thread::spawn(move || {
        let mut w = crate::keys::Watch::default();
        while !stop.load(Relaxed) {
            if let Some(h) = read() {
                let new = w.see(&h);
                if !clock.paused() {
                    for k in new {
                        let _ = writeln!(f, "{} {k}", (clock.now() * 1000.0) as u64);
                    }
                }
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }))
}

/// A voice being recorded in the editor.
pub struct Take {
    pub clock: Arc<Clock>,
    pub path: PathBuf,
    input: Input,
    wav: Arc<Mutex<Option<Wav>>>,
    error: Arc<Mutex<Option<String>>>,
}
impl Take {
    pub fn start(mic: &str, path: &Path) -> Res<Take> {
        if let Some(d) = path.parent() {
            std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
        }
        let input = Input::open(mic, false);
        input.wait_live(Duration::from_secs(3));
        if let Some(e) = input.error() {
            return Err(e);
        }
        let (clock, error) = (Arc::new(Clock::new()), Arc::default());
        let wav = attach(&input, path, &clock, &error)?;
        Ok(Take { clock, path: path.to_path_buf(), input, wav, error })
    }
    pub fn level(&self) -> f32 {
        self.input.level()
    }
    /// Returns the length.
    pub fn finish(self) -> Res<f64> {
        self.clock.pause(true);
        self.input.set_sink(None);
        let len = self.clock.now();
        if let Some(w) = self.wav.lock().unwrap().take() {
            w.finish(len).map_err(|e| format!("could not finish the sound: {e}"))?;
        }
        match self.error.lock().unwrap().take() {
            Some(e) => Err(e),
            None => Ok(len),
        }
    }
}

impl Recording {
    /// Blocks while the desktop's picker is open (Wayland); call from a worker thread.
    pub fn start(s: Setup, mic: Option<&Input>, system: Option<&Input>, cameras: &[Arc<Camera>]) -> Res<Recording> {
        std::fs::create_dir_all(&s.dir).map_err(|e| format!("cannot create {}: {e}", s.dir.display()))?;
        let r = Self::start_in(&s, mic, system, cameras);
        if r.is_err() {
            // Nothing was recorded: leave no half-made folder behind.
            for f in files() {
                let _ = std::fs::remove_file(s.dir.join(f));
            }
            let _ = std::fs::remove_dir(&s.dir);
        }
        r
    }
    fn start_in(s: &Setup, mic: Option<&Input>, system: Option<&Input>, cameras: &[Arc<Camera>]) -> Res<Recording> {
        let mut token = None;
        let mut src = capture::open(s.area, &s.monitors, s.fps, capture::Cursor::Separate, s.portal_token.clone(), &mut |t| token = Some(t))?;
        if let Some(m) = mic {
            m.wait_live(Duration::from_secs(3));
        }
        if let Some(m) = system {
            // Windows sends nothing while the computer is quiet, so do not wait long.
            m.wait_live(Duration::from_millis(if cfg!(windows) { 200 } else { 3000 }));
        }
        // First frame decides the size.
        let mut first = Yuv::default();
        let t0 = Instant::now();
        while first.w == 0 {
            src.next(&mut |f| first.load_bgra(f.data, f.stride, f.w, f.h, f.rgb))?;
            if t0.elapsed().as_secs() > 10 {
                return Err("no picture from the screen".into());
            }
        }
        let size = (first.w, first.h);
        let (sink, codec) = VideoSink::open(&s.dir.join("screen.mkv"), size.0, size.1, s.fps, &s.codec)?;
        let clock = Arc::new(Clock::new());
        clock.pause(true);
        let error: Arc<Mutex<Option<String>>> = Default::default();
        let mut sizes = vec![];
        for (i, c) in cameras.iter().enumerate() {
            sizes.push(c.start(&s.dir.join(camera_file(i)), clock.clone(), &s.codec)?);
        }
        let (cam, more_cameras) = (sizes.first().copied(), sizes.len().saturating_sub(1));
        let mic = mic.map(|i| attach(i, &s.dir.join("mic.wav"), &clock, &error)).transpose()?;
        let system = system.map(|i| attach(i, &s.dir.join("system.wav"), &clock, &error)).transpose()?;
        let (stop, stats): (Arc<AtomicBool>, Arc<Stats>) = Default::default();
        let mouse = src.pointer().map(|p| follow_mouse(p, s.area, &s.dir.join("mouse.txt"), clock.clone(), stop.clone())).transpose()?;
        let keys = capture::keys().filter(|_| s.keys).map(|k| follow_keys(k, &s.dir.join("keys.txt"), clock.clone(), stop.clone())).transpose()?;
        // Written up front so a crash still leaves a recoverable recording.
        let m = Manifest { duration: 0.0, width: size.0 as u32, height: size.1 as u32, fps: s.fps, camera: cam, more_cameras, mic: mic.is_some(), system: system.is_some(), mouse: mouse.is_some(), show_mouse: s.cursor, keys: keys.is_some(), good_until: None };
        save_manifest(&s.dir, &m)?;
        clock.pause(false);
        let _ = sink.tx.send((first.clone(), 0));

        let (stop2, stats2, clock2, err2) = (stop.clone(), stats.clone(), clock.clone(), error.clone());
        let snap: Arc<Mutex<Option<std::sync::mpsc::Sender<Yuv>>>> = Default::default();
        let snap2 = snap.clone();
        let screen = std::thread::spawn(move || {
            let mut last = first;
            let (mut last_sent, mut was_paused) = (0.0f64, false);
            let mut missed0 = src.missed();
            let r = loop {
                if stop2.load(Relaxed) {
                    break Ok(());
                }
                let paused = clock2.paused();
                if let Some(tx) = snap2.lock().unwrap().take() {
                    let _ = tx.send(last.clone());
                }
                let mut buf = sink.pool.try_recv().unwrap_or_default();
                let mut dt = Duration::ZERO;
                let got = src.next(&mut |f| {
                    let t = Instant::now();
                    if (f.w & !1, f.h & !1) == size {
                        buf.load_bgra(f.data, f.stride, f.w, f.h, f.rgb);
                    } else {
                        // A shared window was resized: keep the picture size, show what fits.
                        let mut t = Yuv::default();
                        t.load_bgra(f.data, f.stride, f.w, f.h, f.rgb);
                        buf = Yuv::new(size.0, size.1);
                        crate::scale::fit(&t.view(), &mut buf);
                    }
                    dt = t.elapsed();
                });
                let got = match got {
                    Ok(g) => g,
                    Err(e) => break Err(e),
                };
                // The picture is as old as the time since it was taken.
                let age = src.taken().filter(|_| got).map_or(0.0, |t| t.elapsed().as_secs_f64());
                let now = (clock2.now() - age).max(last_sent + 0.001);
                let missed = src.missed();
                stats2.dropped.fetch_add(missed - missed0, Relaxed);
                missed0 = missed;
                if got {
                    stats2.captured.fetch_add(1, Relaxed);
                    stats2.busy_us.fetch_add(dt.as_micros() as u64, Relaxed);
                    last = buf;
                }
                if paused || clock2.paused() {
                    was_paused = true;
                    continue;
                }
                // Repeat a still picture once a second so the file stays seekable and recoverable.
                if got || was_paused || now - last_sent > 1.0 {
                    was_paused = false;
                    last_sent = now;
                    match sink.tx.try_send((last.clone(), (now * 1000.0) as i64)) {
                        Err(TrySendError::Full(_)) => drop(stats2.dropped.fetch_add(1, Relaxed)),
                        Err(_) => break Err("Could not write video: is the disk full?".into()),
                        Ok(()) => {}
                    }
                }
            };
            *stats2.report.lock().unwrap() = src.report();
            if let Err(e) = &r {
                crate::log::line(&format!("recording: {e}"));
                *err2.lock().unwrap() = Some(e.clone());
            } else {
                let _ = sink.tx.send((last, (clock2.now() * 1000.0) as i64));
            }
            sink.finish()
        });
        Ok(Recording { dir: s.dir.clone(), clock, stats, codec, portal_token: token, error, fps: s.fps, size, cam, more_cameras, snap, stop, screen, mic, system, mouse, show_mouse: s.cursor, keys })
    }

    /// What is on the screen now.
    pub fn snapshot(&self) -> Option<Yuv> {
        let (tx, rx) = std::sync::mpsc::channel();
        *self.snap.lock().unwrap() = Some(tx);
        rx.recv_timeout(Duration::from_secs(2)).ok()
    }
    pub fn stop(self, mic: Option<&Input>, system: Option<&Input>, cameras: &[Arc<Camera>], good_until: Option<f64>) -> Res<Manifest> {
        self.clock.pause(true);
        let duration = self.clock.now();
        self.stop.store(true, Relaxed);
        for i in [mic, system].into_iter().flatten() {
            i.set_sink(None);
        }
        let mut res = self.screen.join().map_err(|_| "screen recorder crashed".to_string())?;
        for c in cameras {
            res = res.and(c.finish());
        }
        for w in [&self.mic, &self.system].into_iter().flatten() {
            if let Some(w) = w.lock().unwrap().take() {
                res = res.and(w.finish(duration).map_err(|e| format!("could not finish sound: {e}")));
            }
        }
        let mouse = self.mouse.map(|t| t.join()).is_some();
        let keys = self.keys.map(|t| t.join()).is_some();
        let m = Manifest { duration, width: self.size.0 as u32, height: self.size.1 as u32, fps: self.fps, camera: self.cam, more_cameras: self.more_cameras, mic: self.mic.is_some(), system: self.system.is_some(), mouse, show_mouse: self.show_mouse, keys, good_until };
        save_manifest(&self.dir, &m)?;
        res.map(|_| m)
    }
}

fn save_manifest(dir: &Path, m: &Manifest) -> Res<()> {
    std::fs::write(dir.join("recording.json"), serde_json::to_vec_pretty(m).unwrap()).map_err(|e| format!("cannot write the recording: {e}"))
}
/// Loads a recording folder, measuring the files when the app died before finishing it.
pub fn load_manifest(dir: &Path) -> Res<Manifest> {
    let b = std::fs::read(dir.join("recording.json")).map_err(|e| e.to_string())?;
    let mut m: Manifest = serde_json::from_slice(&b).map_err(|e| e.to_string())?;
    if m.duration <= 0.0 {
        for f in ["mic.wav", "system.wav"] {
            if let Ok(x) = std::fs::metadata(dir.join(f)) {
                m.duration = m.duration.max(x.len().saturating_sub(44) as f64 / 192_000.0);
            }
        }
        if m.duration <= 0.0 {
            // An unfinished file has no length in its header, so walk it.
            let (mut d, _) = Decoder::open(&dir.join("screen.mkv"))?;
            while let Ok(Some(Picture::Yuv(v))) = d.next() {
                m.duration = v.pts;
            }
        }
        if m.duration <= 0.0 {
            return Err("this recording is empty".into());
        }
        let _ = save_manifest(dir, &m);
    }
    Ok(m)
}

/// Recordings the app never got to open because it or the computer went down.
pub fn unfinished(base: &Path) -> Vec<PathBuf> {
    let Ok(l) = std::fs::read_dir(base) else { return vec![] };
    let mut v: Vec<PathBuf> = l.flatten().map(|e| e.path()).filter(|d| d.join("recording.json").exists() && !crate::names::project(d).exists()).collect();
    v.sort();
    v
}

pub fn new_dir(base: &Path, kind: &str) -> PathBuf {
    let name = format!("{kind} {}", chrono::Local::now().format("%Y-%m-%d %H.%M.%S"));
    let mut p = base.join(&name);
    let mut i = 2;
    while p.exists() {
        p = base.join(format!("{name} ({i})"));
        i += 1;
    }
    p
}
