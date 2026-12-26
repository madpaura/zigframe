//! The window: record page, edit page, and everything that ties them together.
mod edit_view;
mod words_view;
mod export_view;
mod record_view;
mod sound_view;
mod theme;
mod timeline;

use crate::audio::{self, Input};
use crate::capture::{self, Targets};
use crate::media::{self, Codec, Res};
use crate::project::*;
use crate::record::{self, Camera, Manifest, Recording};
use crate::settings::Settings;
use crate::{player::Player, wave};
use egui::{Context, Key, Modifiers, ViewportCommand as VC};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use theme::*;

#[derive(PartialEq, Clone, Copy)]
enum Page {
    Record,
    Edit,
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Remote {
    Toggle,
    Pause,
}

type Finish = Box<dyn FnOnce(&mut App) + Send>;
struct Job {
    label: String,
    progress: Arc<AtomicU32>, // percent, or 0 for unknown
    rx: Receiver<Res<Finish>>,
}

struct Active {
    rec: Recording,
    mic: Option<Arc<Input>>,
    system: Option<Arc<Input>>,
    camera: Option<Arc<Camera>>,
    /// Recording time when the user came back to this window.
    back: Option<f64>,
    away: bool,
}
enum Rec {
    Idle,
    Countdown(Instant),
    Starting(Receiver<Res<Active>>),
    Active(Box<Active>),
    Stopping,
}

#[derive(Default)]
struct Found {
    targets: Targets,
    audio: audio::Devices,
    cameras: Vec<(String, String)>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Sel {
    None,
    Clip(Id),
    Overlay(Id),
}
/// What the right side shows while nothing is selected.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Side {
    Project,
    Mouse,
    Words,
    Sound,
}
/// An open project.
struct Doc {
    p: Project,
    file: PathBuf,
    committed: Project,
    undo: Vec<Project>,
    redo: Vec<Project>,
    quiet_since: Instant,
    sent: Project,
    sel: Sel,
    player: Player,
    tex: Option<egui::TextureHandle>,
    tl: timeline::View,
    drag: Option<edit_view::StageDrag>,
    pauses: Option<edit_view::Pauses>,
    side: Side,
    words: words_view::Words,
    voice: Option<sound_view::Voice>,
}
impl Doc {
    fn new(p: Project, file: PathBuf, ctx: &Context) -> Doc {
        let player = Player::new(Arc::new(p.clone()), ctx.clone());
        Doc { committed: p.clone(), sent: p.clone(), file, undo: vec![], redo: vec![], quiet_since: Instant::now(), sel: Sel::None, player, tex: None, tl: Default::default(), drag: None, pauses: None, side: Side::Project, words: Default::default(), voice: None, p }
    }
    /// Imported sound and other working files of this project.
    fn cache(&self) -> PathBuf {
        self.file.parent().unwrap_or(Path::new(".")).join("media")
    }
    /// Every state in the history must know about a new helper file.
    fn everywhere(&mut self, f: impl Fn(&mut Project)) {
        for p in self.undo.iter_mut().chain(&mut self.redo).chain([&mut self.committed, &mut self.p]) {
            f(p);
        }
    }
    fn step(&mut self, back: bool) {
        let (from, to) = if back { (&mut self.undo, &mut self.redo) } else { (&mut self.redo, &mut self.undo) };
        if let Some(p) = from.pop() {
            to.push(std::mem::replace(&mut self.p, p));
            self.committed = self.p.clone();
            self.sel = Sel::None;
        }
    }
}

pub struct App {
    ctx: Context,
    set: Settings,
    saved: Settings,
    page: Page,
    rec: Rec,
    found: Found,
    found_rx: Option<Receiver<Found>>,
    looked: Instant,
    gpu: Arc<Mutex<Option<Vec<Codec>>>>,
    mic: Option<(String, Arc<Input>)>,
    system: Option<Arc<Input>>,
    camera: Option<(String, Arc<Camera>)>,
    cam_tex: Option<egui::TextureHandle>,
    screen: record_view::ScreenPreview,
    doc: Option<Doc>,
    jobs: Vec<Job>,
    toast: Option<(String, bool, Instant)>,
    export: Option<export_view::Dialog>,
    copied: Option<edit_view::Copied>,
    /// Font names on this computer; filled in the background.
    fonts: Arc<Mutex<Vec<String>>>,
    remote: Receiver<Remote>,
    _keys: Option<global_hotkey::GlobalHotKeyManager>,
    keys_ok: bool,
    normal_size: egui::Vec2,
    window: Option<usize>,
}

const SMALL: egui::Vec2 = egui::vec2(430.0, 64.0);

/// Ctrl+Alt+R and Ctrl+Alt+P work from any app (Windows and X11). `zipreel toggle` covers Wayland.
fn remote_control(ctx: &Context) -> (Receiver<Remote>, Option<global_hotkey::GlobalHotKeyManager>, bool) {
    use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState, hotkey::*};
    let (tx, rx) = channel();
    #[cfg(target_os = "linux")]
    {
        let (tx, ctx) = (tx.clone(), ctx.clone());
        crate::cli::serve_remote(move |r| {
            let _ = tx.send(r);
            ctx.request_repaint();
        });
        if capture::is_wayland() {
            return (rx, None, false);
        }
    }
    let Ok(m) = GlobalHotKeyManager::new() else { return (rx, None, false) };
    let mods = Some(Modifiers::CONTROL | Modifiers::ALT);
    let (r, p) = (HotKey::new(mods, Code::KeyR), HotKey::new(mods, Code::KeyP));
    let ok = m.register(r).is_ok();
    let _ = m.register(p);
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        while let Ok(e) = GlobalHotKeyEvent::receiver().recv() {
            if e.state == HotKeyState::Pressed {
                let _ = tx.send(if e.id == r.id() { Remote::Toggle } else { Remote::Pause });
                ctx.request_repaint();
            }
        }
    });
    (rx, Some(m), ok)
}

pub fn run(open: Option<PathBuf>) -> Res<()> {
    let icon = image::load_from_memory(include_bytes!("../../assets/icon.png")).map(|i| i.to_rgba8()).ok();
    let mut vp = egui::ViewportBuilder::default().with_title("Zipreel").with_app_id("zipreel").with_inner_size([1240.0, 780.0]).with_min_inner_size([420.0, 60.0]);
    if let Some(i) = icon {
        vp = vp.with_icon(egui::IconData { width: i.width(), height: i.height(), rgba: i.into_raw() });
    }
    let o = eframe::NativeOptions { viewport: vp, renderer: eframe::Renderer::Glow, ..Default::default() };
    eframe::run_native("Zipreel", o, Box::new(move |cc| Ok(Box::new(App::new(cc, open))))).map_err(|e| format!("cannot open a window: {e}"))
}

impl App {
    fn new(cc: &eframe::CreationContext, open: Option<PathBuf>) -> App {
        let ctx = cc.egui_ctx.clone();
        theme::apply(&ctx);
        let gpu: Arc<Mutex<Option<Vec<Codec>>>> = Default::default();
        let (g2, c2) = (gpu.clone(), ctx.clone());
        std::thread::spawn(move || {
            *g2.lock().unwrap() = Some(media::working_gpu_encoders());
            c2.request_repaint();
        });
        let (remote, keys, keys_ok) = remote_control(&ctx);
        let set = Settings::load();
        let mut a = App {
            saved: set.clone(),
            set,
            page: Page::Record,
            rec: Rec::Idle,
            found: Default::default(),
            found_rx: None,
            looked: Instant::now(),
            gpu,
            mic: None,
            system: None,
            camera: None,
            cam_tex: None,
            screen: Default::default(),
            doc: None,
            jobs: vec![],
            toast: None,
            export: None,
            copied: None,
            fonts: { let f: Arc<Mutex<Vec<String>>> = Default::default(); let g = f.clone(); std::thread::spawn(move || { let v = crate::text::Fonts::families(); *g.lock().unwrap() = v; }); f },
            remote,
            _keys: keys,
            keys_ok,
            normal_size: egui::vec2(1240.0, 780.0),
            window: None,
            ctx,
        };
        a.look();
        let lost = record::unfinished(&a.set.folder);
        if !lost.is_empty() {
            for d in &lost {
                a.set.add_recent(d.join("project.zipreel"));
            }
            a.say("A recording was cut short. It is the first one under Recent.");
        }
        if let Some(f) = open {
            let f = std::path::absolute(&f).unwrap_or(f);
            if f.extension().is_some_and(|e| e == "zipreel") { a.open_project(&f) } else { a.import(vec![f]) }
        }
        a
    }

    fn say(&mut self, s: impl Into<String>) {
        self.toast = Some((s.into(), false, Instant::now()));
    }
    fn fail(&mut self, s: impl Into<String>) {
        let mut s = s.into();
        if let Some(c) = s.get(..1) {
            s = c.to_uppercase() + &s[1..];
        }
        self.toast = Some((s, true, Instant::now()));
    }
    fn job(&mut self, label: impl Into<String>, f: impl FnOnce(&AtomicU32) -> Res<Finish> + Send + 'static) {
        let (tx, rx) = channel();
        let progress: Arc<AtomicU32> = Default::default();
        let (p2, ctx) = (progress.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let _ = tx.send(f(&p2));
            ctx.request_repaint();
        });
        self.jobs.push(Job { label: label.into(), progress, rx });
    }

    /// Look for screens, cameras and microphones without holding up the window.
    fn look(&mut self) {
        if self.found_rx.is_some() {
            return;
        }
        let (tx, rx) = channel();
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(Found { targets: capture::targets(), audio: audio::devices(), cameras: capture::cameras() });
            ctx.request_repaint();
        });
        self.found_rx = Some(rx);
        self.looked = Instant::now();
    }

    fn codec(&self) -> Codec {
        let g = self.gpu.lock().unwrap();
        g.as_ref().filter(|_| self.set.gpu).and_then(|v| v.first().cloned()).unwrap_or(Codec::cpu())
    }

    // ---- recording ---------------------------------------------------------

    fn start_recording(&mut self) {
        if !matches!(self.rec, Rec::Idle | Rec::Countdown(_)) {
            return;
        }
        self.screen.close();
        let t = &self.found.targets;
        let area = match self.set.source {
            _ if t.system_picker => Default::default(),
            Source::Window => match self.window.and_then(|i| t.windows.get(i)) {
                Some(w) => w.area,
                None => {
                    self.rec = Rec::Idle;
                    return self.fail("Choose a window to record first");
                }
            },
            Source::Area if self.set.area.is_some() => self.set.area.unwrap(),
            _ => t.monitors.get(self.set.monitor).or(t.monitors.first()).map(|m| m.area).unwrap_or_default(),
        };
        let s = record::Setup {
            dir: record::new_dir(&self.set.folder, "Recording"),
            area,
            monitors: t.monitors.clone(),
            fps: self.set.fps,
            cursor: self.set.cursor,
            keys: self.set.keys,
            codec: self.codec(),
            portal_token: self.set.portal_token.clone().filter(|_| self.set.remember_share),
        };
        let mic = self.mic.as_ref().filter(|_| self.set.mic).map(|m| m.1.clone());
        let system = self.system.clone().filter(|_| self.set.system);
        let camera = self.camera.as_ref().filter(|_| self.set.camera).map(|c| c.1.clone());
        for (on, i, what) in [(self.set.mic, &mic, "microphone"), (self.set.system, &system, "computer sound")] {
            if let Some(e) = i.as_ref().and_then(|i| i.error()).filter(|_| on) {
                self.rec = Rec::Idle;
                return self.fail(format!("{e}. Fix it or turn {what} off."));
            }
        }
        let (tx, rx) = channel();
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            let r = Recording::start(s, mic.as_deref(), system.as_deref(), camera.as_deref());
            let _ = tx.send(r.map(|rec| Active { rec, mic, system, camera, back: None, away: false }));
            ctx.request_repaint();
        });
        self.rec = Rec::Starting(rx);
    }

    fn begin(&mut self) {
        if !self.set.countdown || self.found.targets.system_picker {
            return self.start_recording();
        }
        self.screen.close();
        self.rec = Rec::Countdown(Instant::now());
        self.shrink();
    }
    /// Become a small bar that stays on top. On Windows it is invisible to the recording.
    fn shrink(&mut self) {
        if let Some(r) = self.ctx.input(|i| i.viewport().inner_rect) {
            if r.width() > SMALL.x + 100.0 {
                self.normal_size = r.size();
            }
        }
        for c in [VC::ContentProtected(true), VC::InnerSize(SMALL), VC::WindowLevel(egui::WindowLevel::AlwaysOnTop)] {
            self.ctx.send_viewport_cmd(c);
        }
    }
    fn unshrink(&mut self) {
        for c in [VC::ContentProtected(false), VC::Minimized(false), VC::WindowLevel(egui::WindowLevel::Normal), VC::InnerSize(self.normal_size), VC::Focus] {
            self.ctx.send_viewport_cmd(c);
        }
    }

    /// `here`: stopped from this window, so its appearance at the end can be trimmed off.
    fn stop_recording(&mut self, here: bool) {
        let Rec::Active(a) = std::mem::replace(&mut self.rec, Rec::Stopping) else { return };
        self.unshrink();
        let dir = a.rec.dir.clone();
        if let Some(t) = a.rec.portal_token.clone() {
            self.set.portal_token = Some(t);
        }
        self.job("Finishing the recording", move |_| {
            let good = a.back.filter(|_| here && cfg!(not(windows))).map(|t| (t - 0.4).max(0.5));
            let failed = a.rec.error.lock().unwrap().clone();
            let r = a.rec.stop(a.mic.as_deref(), a.system.as_deref(), a.camera.as_deref(), good);
            Ok(Box::new(move |app: &mut App| {
                app.rec = Rec::Idle;
                match r {
                    Ok(m) => app.finished(&dir, m),
                    Err(e) => app.fail(e),
                }
                if let Some(e) = failed {
                    app.fail(format!("{e}. Everything up to that point was kept."));
                }
            }))
        });
    }
    fn discard_recording(&mut self) {
        let Rec::Active(a) = std::mem::replace(&mut self.rec, Rec::Stopping) else { return };
        self.unshrink();
        self.job("Discarding", move |_| {
            let dir = a.rec.dir.clone();
            let _ = a.rec.stop(a.mic.as_deref(), a.system.as_deref(), a.camera.as_deref(), None);
            for f in ["screen.mkv", "camera.mkv", "mic.wav", "system.wav", "mouse.txt", "keys.txt", "recording.json"] {
                let _ = std::fs::remove_file(dir.join(f));
            }
            let _ = std::fs::remove_dir(&dir);
            Ok(Box::new(|app: &mut App| {
                app.rec = Rec::Idle;
                app.say("Recording discarded");
            }))
        });
    }

    fn finished(&mut self, dir: &Path, m: Manifest) {
        // With a project open, a new take lands at the end of it.
        if self.doc.is_none() {
            let name = dir.file_name().unwrap_or_default().to_string_lossy().into_owned();
            let mut p = Project::new(&name);
            p.fps = m.fps;
            p.pointer.show = m.show_mouse;
            self.doc = Some(Doc::new(p, dir.join("project.zipreel"), &self.ctx));
        }
        let d = self.doc.as_mut().unwrap();
        let id = d.p.add_recording(dir, &m);
        let end = d.p.clips.len();
        let c = d.p.add_clip(id, end);
        if let Some(g) = m.good_until.filter(|g| *g < m.duration) {
            d.p.clips.last_mut().unwrap().src_out = g;
        }
        if self.set.auto_zoom {
            d.p.zoom_on_clicks(end..end + 1, 1.8);
        }
        d.sel = Sel::Clip(c);
        let at = d.p.clip_start(end);
        d.player.seek(at);
        let file = d.file.clone();
        self.page = Page::Edit;
        self.set.add_recent(file);
        self.clean_voice(id);
    }

    /// Prepare the noise-free copy of the microphone in the background.
    fn clean_voice(&mut self, id: Id) {
        let Some(d) = &self.doc else { return };
        let (file, Some(m)) = (d.file.clone(), d.p.media(id)) else { return };
        let Some(mic) = m.mic.clone().filter(|_| m.mic_clean.is_none()) else { return self.dry_voice() };
        self.job("Removing background noise", move |_| {
            if wave::get(&mic).is_some_and(|w| w.peaks().iter().all(|&p| p < 3)) {
                return Err("Your microphone recorded only silence. Check that it is not muted before the next take.".into());
            }
            let out = if mic.file_name().is_some_and(|n| n == "mic.wav") { mic.with_file_name("mic.clean.wav") } else { mic.with_extension("clean.wav") };
            wave::denoise(&mic, &out)?;
            Ok(Box::new(move |app: &mut App| {
                if let Some(d) = app.doc.as_mut().filter(|d| d.file == file) {
                    d.everywhere(|p| {
                        if let Some(m) = p.media.iter_mut().find(|m| m.id == id) {
                            m.mic_clean = Some(out.clone());
                        }
                    });
                    let _ = d.p.save(&d.file);
                }
                app.dry_voice();
            }))
        });
    }

    // ---- projects ----------------------------------------------------------

    fn open_project(&mut self, file: &Path) {
        match Project::load(file) {
            Ok(p) => {
                self.close_project();
                let missing = p.media.iter().filter(|m| m.video.as_ref().or(m.system.as_ref()).is_some_and(|f| !f.exists())).count();
                let ids: Vec<Id> = p.media.iter().filter(|m| m.mic.is_some()).map(|m| m.id).collect();
                self.doc = Some(Doc::new(p, file.to_path_buf(), &self.ctx));
                self.page = Page::Edit;
                self.set.add_recent(file.to_path_buf());
                ids.into_iter().for_each(|i| self.clean_voice(i));
                if missing > 0 {
                    self.fail(format!("{missing} file(s) used by this project have been moved or deleted"));
                }
            }
            Err(e) => {
                self.set.recent.retain(|r| r != file);
                self.fail(e);
            }
        }
    }
    /// Opens a recording folder, including one left behind by a crash.
    fn open_folder(&mut self, dir: &Path) {
        if dir.join("project.zipreel").exists() {
            return self.open_project(&dir.join("project.zipreel"));
        }
        let dir = dir.to_path_buf();
        self.job("Opening the recording", move |_| {
            let m = record::load_manifest(&dir)?;
            Ok(Box::new(move |app: &mut App| {
                app.close_project();
                app.finished(&dir, m);
            }))
        });
    }
    fn close_project(&mut self) {
        if let Some(d) = self.doc.take() {
            if !d.p.clips.is_empty() || !d.p.overlays.is_empty() {
                let _ = d.p.save(&d.file);
            }
        }
        self.page = Page::Record;
    }

    /// Bring in files: videos and pictures join the end of the timeline, sound lands at the playhead.
    fn import(&mut self, files: Vec<PathBuf>) {
        if self.doc.is_none() {
            let dir = record::new_dir(&self.set.folder, "Project");
            let name = dir.file_name().unwrap_or_default().to_string_lossy().into_owned();
            let file = dir.join("project.zipreel");
            self.set.add_recent(file.clone());
            self.doc = Some(Doc::new(Project::new(&name), file, &self.ctx));
        }
        self.page = Page::Edit;
        let d = self.doc.as_ref().unwrap();
        let (file, cache) = (d.file.clone(), d.cache());
        for f in files {
            let (file, cache) = (file.clone(), cache.clone());
            let name = f.file_name().unwrap_or_default().to_string_lossy().into_owned();
            self.job(format!("Importing {name}"), move |prog| {
                let mut tmp = Project::new("");
                tmp.import(&f, &cache, &mut |p| {
                    prog.store((p * 100.0) as u32, Relaxed);
                    true
                })
                .map_err(|e| format!("{name}: {e}"))?;
                let mut m = tmp.media.remove(0);
                Ok(Box::new(move |app: &mut App| {
                    let Some(d) = app.doc.as_mut().filter(|d| d.file == file) else { return };
                    m.id = d.p.id();
                    let (id, sound, dur) = (m.id, m.video.is_none(), m.duration);
                    let first = d.p.clips.is_empty();
                    if m.still && !first {
                        // A picture on top of a video: a logo or an illustration.
                        let (start, oid) = (d.player.time().min((d.p.main_len() - 0.5).max(0.0)), d.p.id());
                        let kind = Kind::Image { path: m.video.unwrap(), x: 0.5, y: 0.5, w: 0.4, opacity: 1.0 };
                        d.p.overlays.push(Overlay::new(oid, start, 5f64.min(d.p.main_len() - start).max(0.5), kind));
                        d.sel = Sel::Overlay(oid);
                        return;
                    }
                    d.p.media.push(m);
                    if sound {
                        let start = if d.p.overlays.iter().any(|o| o.lane() == 3) { d.player.time() } else { 0.0 };
                        let oid = d.p.id();
                        let kind = Kind::Audio { media: id, src_in: 0.0, volume: 0.35, fade_in: 0.5, fade_out: 2.0, duck: true };
                        d.p.overlays.push(Overlay::new(oid, start, dur, kind));
                        d.sel = Sel::Overlay(oid);
                    } else {
                        let c = d.p.add_clip(id, usize::MAX);
                        d.sel = Sel::Clip(c);
                        if first {
                            d.player.seek(0.0);
                        }
                    }
                }))
            });
        }
    }
    fn pick_files(&mut self) {
        self.job("Choosing files", |_| {
            let f = rfd::FileDialog::new()
                .add_filter("Video, sound and pictures", &["mp4", "mov", "mkv", "webm", "avi", "m4v", "ts", "wmv", "mp3", "wav", "m4a", "aac", "flac", "ogg", "opus", "png", "jpg", "jpeg", "webp", "bmp"])
                .add_filter("Everything", &["*"])
                .pick_files();
            Ok(Box::new(move |app: &mut App| {
                if let Some(f) = f {
                    app.import(f);
                }
            }))
        });
    }

    // ---- every frame -------------------------------------------------------

    fn tick(&mut self) {
        if let Some(f) = self.found_rx.as_ref().and_then(|r| r.try_recv().ok()) {
            self.found = f;
            self.found_rx = None;
        }
        let mut i = 0;
        while i < self.jobs.len() {
            match self.jobs[i].rx.try_recv() {
                Ok(r) => {
                    self.jobs.remove(i);
                    match r {
                        Ok(f) => f(self),
                        Err(e) => self.fail(e),
                    }
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => drop(self.jobs.remove(i)),
                Err(_) => i += 1,
            }
        }
        while let Ok(r) = self.remote.try_recv() {
            match (r, &self.rec) {
                (Remote::Toggle, Rec::Idle) => {
                    self.page = Page::Record;
                    self.inputs();
                    self.begin();
                }
                (Remote::Toggle, Rec::Active(_)) => self.stop_recording(false),
                (Remote::Toggle, Rec::Countdown(_)) => self.cancel_countdown(),
                (Remote::Pause, Rec::Active(a)) => a.rec.clock.pause(!a.rec.clock.paused()),
                _ => {}
            }
        }
        match &mut self.rec {
            Rec::Countdown(t) if t.elapsed() >= Duration::from_secs(3) => {
                // Out of the way before the first frame is taken.
                if cfg!(not(windows)) {
                    self.ctx.send_viewport_cmd(VC::Minimized(true));
                    if t.elapsed() < Duration::from_millis(3250) {
                        self.ctx.request_repaint_after(Duration::from_millis(30));
                        return;
                    }
                }
                self.start_recording();
            }
            Rec::Countdown(_) => self.ctx.request_repaint_after(Duration::from_millis(50)),
            Rec::Starting(rx) => match rx.try_recv() {
                Ok(Ok(a)) => {
                    self.rec = Rec::Active(Box::new(a));
                    self.shrink();
                    if cfg!(not(windows)) {
                        self.ctx.send_viewport_cmd(VC::Minimized(true));
                    }
                }
                Ok(Err(e)) => {
                    self.rec = Rec::Idle;
                    self.unshrink();
                    if e.contains("cancelled") { self.say("Recording cancelled") } else { self.fail(e) }
                }
                Err(_) => {}
            },
            Rec::Active(a) => {
                let (min, focus) = self.ctx.input(|i| (i.viewport().minimized == Some(true), i.viewport().focused == Some(true)));
                if min || !focus {
                    a.away = true;
                    a.back = None;
                } else if a.away && a.back.is_none() {
                    a.back = Some(a.rec.clock.now());
                }
                if a.rec.error.lock().unwrap().is_some() {
                    self.stop_recording(false);
                } else if !min {
                    self.ctx.request_repaint_after(Duration::from_millis(100));
                }
            }
            _ => {}
        }
        if self.set != self.saved {
            self.set.save();
            self.saved = self.set.clone();
        }
        self.voice_tick();
        self.sync_doc();
    }
    fn cancel_countdown(&mut self) {
        self.rec = Rec::Idle;
        self.unshrink();
    }

    /// Feed edits to the preview, and group them into undo steps.
    fn sync_doc(&mut self) {
        let Some(d) = &mut self.doc else { return };
        if d.p != d.sent {
            d.sent = d.p.clone();
            d.player.set_project(Arc::new(d.p.clone()));
        }
        if d.p == d.committed {
            d.quiet_since = Instant::now();
            return;
        }
        let (down, typing) = self.ctx.input(|i| (i.pointer.any_down(), i.events.iter().any(|e| matches!(e, egui::Event::Text(_) | egui::Event::Key { .. }))));
        if down || typing {
            d.quiet_since = Instant::now();
        }
        if !down && (!self.ctx.text_edit_focused() || d.quiet_since.elapsed() > Duration::from_millis(700)) {
            d.undo.push(std::mem::replace(&mut d.committed, d.p.clone()));
            if d.undo.len() > 200 {
                d.undo.remove(0);
            }
            d.redo.clear();
            if let Err(e) = d.p.save(&d.file) {
                self.fail(e);
            }
        } else {
            self.ctx.request_repaint_after(Duration::from_millis(200));
        }
    }

    /// Open only the devices the record page needs, and let go of them elsewhere.
    fn inputs(&mut self) {
        let busy = !matches!(self.rec, Rec::Idle);
        let want = self.page == Page::Record || busy;
        if busy && self.mic.is_some() {
            return;
        }
        if !(want && self.set.mic) {
            self.mic = None;
        } else if self.mic.as_ref().is_none_or(|m| m.0 != self.set.mic_id) {
            self.mic = None;
            self.mic = Some((self.set.mic_id.clone(), Arc::new(Input::open(&self.set.mic_id, false))));
        }
        if !(want && self.set.system) {
            self.system = None;
        } else if self.system.is_none() {
            self.system = Some(Arc::new(Input::open("", true)));
        }
        let id = if self.found.cameras.iter().any(|c| c.0 == self.set.camera_id) { self.set.camera_id.clone() } else { self.found.cameras.first().map(|c| c.0.clone()).unwrap_or_default() };
        if !(want && self.set.camera) || id.is_empty() {
            self.camera = None;
        } else if self.camera.as_ref().is_none_or(|c| c.0 != id) {
            self.camera = None;
            let ctx = self.ctx.clone();
            self.camera = Some((id.clone(), Arc::new(Camera::open(&id, move || ctx.request_repaint()))));
        }
    }

    fn shortcuts(&mut self) {
        let ctx = self.ctx.clone();
        let hit = |m: Modifiers, k: Key| ctx.input_mut(|i| i.consume_key(m, k));
        if hit(Modifiers::COMMAND, Key::O) {
            self.pick_files();
        }
        if ctx.text_edit_focused() || self.export.is_some() {
            return;
        }
        if self.page == Page::Edit {
            if hit(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z) || hit(Modifiers::COMMAND, Key::Y) {
                self.doc.iter_mut().for_each(|d| d.step(false));
            }
            if hit(Modifiers::COMMAND, Key::Z) {
                self.doc.iter_mut().for_each(|d| d.step(true));
            }
            if hit(Modifiers::COMMAND, Key::E) {
                self.open_export();
            }
            self.clipboard();
            self.edit_keys();
        }
    }

    fn top_bar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_centered(|ui| {
            ui.add_space(6.0);
            ui.label(egui::RichText::new("Zipreel").size(17.0).strong().color(ACCENT));
            ui.add_space(14.0);
            for (p, l) in [(Page::Record, "Record"), (Page::Edit, "Edit")] {
                if tab(ui, self.page == p, l).clicked() && self.page != p {
                    if let Some(d) = &self.doc {
                        d.player.play(false);
                    }
                    self.page = p;
                    self.look();
                }
            }
            if let (Page::Edit, Some(d)) = (self.page, &mut self.doc) {
                ui.add_space(14.0);
                ui.add(egui::TextEdit::singleline(&mut d.p.name).desired_width(240.0).align(egui::Align2::LEFT_CENTER).min_size(egui::vec2(0.0, 28.0)).frame(egui::Frame::NONE)).on_hover_text("Project name");
            }
            for j in &self.jobs {
                if j.label.starts_with("Choosing") {
                    continue;
                }
                ui.add_space(10.0);
                ui.spinner();
                let p = j.progress.load(Relaxed);
                ui.label(egui::RichText::new(if p > 0 { format!("{} {p}%", j.label) } else { j.label.clone() }).color(DIM));
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_space(6.0);
                if self.page == Page::Edit && self.doc.as_ref().is_some_and(|d| !d.p.clips.is_empty()) && primary(ui, "Export").on_hover_text("Ctrl+E").clicked() {
                    self.open_export();
                }
                if self.page == Page::Edit && self.doc.is_some() && ui.button("Close project").on_hover_text("Your work is always saved").clicked() {
                    self.close_project();
                }
            });
        });
    }

    fn toast(&mut self) {
        let Some((s, bad, at)) = &self.toast else { return };
        let life = if *bad { 9.0 } else { 4.0 };
        if at.elapsed().as_secs_f32() > life {
            self.toast = None;
            return;
        }
        let (s, bad) = (s.clone(), *bad);
        self.ctx.request_repaint_after(Duration::from_millis(500));
        let r = egui::Area::new(egui::Id::unique("toast")).anchor(egui::Align2::CENTER_BOTTOM, [0.0, -24.0]).order(egui::Order::Foreground).show(&self.ctx.clone(), |ui| {
            egui::Frame::new().fill(if bad { BAD } else { RAISED }).corner_radius(8).inner_margin(egui::Margin::symmetric(16, 10)).show(ui, |ui| {
                ui.set_max_width(620.0);
                ui.label(egui::RichText::new(s).color(TEXT));
            });
        });
        if r.response.interact(egui::Sense::click()).clicked() {
            self.toast = None;
        }
    }
}

impl eframe::App for App {
    fn logic(&mut self, _: &Context, _: &mut eframe::Frame) {
        self.tick();
    }
    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        self.inputs();
        if !matches!(self.rec, Rec::Idle) {
            egui::CentralPanel::default().frame(egui::Frame::new().fill(PANEL).inner_margin(8.0)).show(ui, |ui| self.bar(ui));
            return;
        }
        self.shortcuts();
        let drop: Vec<PathBuf> = ui.ctx().input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).collect());
        if !drop.is_empty() {
            match &drop[..] {
                [f] if f.extension().is_some_and(|e| e == "zipreel") => self.open_project(f),
                [f] if f.join("recording.json").exists() => self.open_folder(f),
                _ => self.import(drop),
            }
        }
        egui::Panel::top("top").exact_size(44.0).frame(egui::Frame::new().fill(PANEL).inner_margin(egui::Margin::symmetric(8, 0))).show(ui, |ui| self.top_bar(ui));
        match self.page {
            Page::Record => self.record_page(ui),
            Page::Edit => self.edit_page(ui),
        }
        self.export_dialog();
        self.toast();
    }
    fn on_exit(&mut self, _: Option<&eframe::glow::Context>) {
        // Closing the window mid-recording still keeps the recording.
        if let Rec::Active(a) = std::mem::replace(&mut self.rec, Rec::Idle) {
            let _ = a.rec.stop(a.mic.as_deref(), a.system.as_deref(), a.camera.as_deref(), None);
        }
        if let Some(d) = self.doc.take().filter(|d| !d.p.clips.is_empty()) {
            let _ = d.p.save(&d.file);
        }
        self.set.save();
    }
}
use crate::settings::Source;

pub fn show_in_folder(p: &Path) {
    #[cfg(windows)]
    let _ = std::process::Command::new("explorer").arg(format!("/select,{}", p.display())).spawn();
    #[cfg(not(windows))]
    let _ = std::process::Command::new("xdg-open").arg(p.parent().unwrap_or(p)).spawn();
}
