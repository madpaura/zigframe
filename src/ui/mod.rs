//! The window: record page, edit page, and everything that ties them together.
mod bar;
mod commands;
mod edit_view;
mod words_view;
mod export_view;
pub mod icons;
mod item_view;
mod join_view;
mod look_view;
mod saving;
pub(crate) use saving::draft;
mod settings_view;
mod record_view;
mod sound_view;
pub mod theme;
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
    Draw,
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
    cameras: Vec<Arc<Camera>>,
    /// The place on the desktop, when it is known.
    area: Option<capture::Area>,
    /// Recording time when the user came back to this window.
    back: Option<f64>,
    away: bool,
    /// Chapters marked on the way.
    marks: Vec<f64>,
    drawing: Drawing,
}
/// The drawing board on the screen; it goes when the recording ends.
#[derive(Default)]
struct Drawing(Arc<Mutex<Option<std::process::Child>>>);
impl Drop for Drawing {
    fn drop(&mut self) {
        if let Some(mut c) = self.0.lock().unwrap().take() {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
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
    /// The transition into this clip.
    Join(Id),
}
/// What the right side shows.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Side {
    Look,
    Themes,
    /// Whatever is selected.
    Item,
    Camera,
    Chapters,
    Mouse,
    Words,
    Sound,
}
/// An open project.
struct Doc {
    p: Project,
    file: PathBuf,
    committed: Project,
    /// What is in the project file.
    kept: Project,
    /// Never saved by the user.
    fresh: bool,
    /// The selected stretch of the timeline.
    region: Option<[f64; 2]>,
    /// The selection that the side panel knows about.
    shown: Sel,
    /// Camera changes go to every clip.
    every: bool,
    undo: Vec<Project>,
    redo: Vec<Project>,
    quiet_since: Instant,
    sent: Project,
    sel: Sel,
    player: Player,
    /// Playing stops here.
    until: Option<f64>,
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
        Doc { committed: p.clone(), kept: p.clone(), fresh: !file.exists(), region: None, shown: Sel::None, every: true, sent: p.clone(), file, undo: vec![], redo: vec![], quiet_since: Instant::now(), sel: Sel::None, player, until: None, tex: None, tl: Default::default(), drag: None, pauses: None, side: Side::Look, words: Default::default(), voice: None, p }
    }
    /// Imported sound and other working files of this project.
    fn cache(&self) -> PathBuf {
        self.file.parent().unwrap_or(Path::new(".")).join("media")
    }
    /// Every state in the history must know about a new helper file.
    fn everywhere(&mut self, f: impl Fn(&mut Project)) {
        for p in self.undo.iter_mut().chain(&mut self.redo).chain([&mut self.committed, &mut self.kept, &mut self.p]) {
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

/// How a short message at the top looks.
#[derive(Clone, Copy, PartialEq)]
enum Tone {
    Good,
    Remark,
    Bad,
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
    /// The first one is the main camera.
    cameras: Vec<(String, Arc<Camera>)>,
    helpers: Vec<std::process::Child>,
    cam_tex: Vec<egui::TextureHandle>,
    screen: record_view::ScreenPreview,
    doc: Option<Doc>,
    jobs: Vec<Job>,
    toast: Option<(String, Tone, Instant)>,
    export: Option<export_view::Dialog>,
    queue: Vec<export_view::Task>,
    show_queue: bool,
    /// The window was asked to close while an export is running.
    ask_quit: bool,
    quitting: bool,
    themes: Vec<look_view::Theme>,
    /// The user's own backgrounds.
    backs: Vec<PathBuf>,
    renaming: Option<(String, String)>,
    /// Name and picture of the projects on the record page.
    cards: std::collections::HashMap<PathBuf, Option<(String, PathBuf)>>,
    /// What waits for an answer about unsaved work.
    asking: Option<saving::Then>,
    /// Everything is saved or given up: the window may close.
    leaving: bool,
    /// The search box: its text and the chosen line.
    finder: Option<(String, usize)>,
    polish: Option<commands::Polish>,
    show_settings: bool,
    show_keys: bool,
    bar: bar::Bar,
    /// When to put the window back once more, and where.
    settle: Option<(Instant, Option<egui::Pos2>)>,
    marked: Option<Instant>,
    /// A name being typed for a new style, and whether texts and pictures go with it.
    new_style: Option<(String, bool)>,
    copied: Option<edit_view::Copied>,
    samples: join_view::Samples,
    /// Font names on this computer; filled in the background.
    fonts: Arc<Mutex<Vec<String>>>,
    remote: Receiver<Remote>,
    /// Fonts for scripts met in the project, and the groups of letters already looked for.
    scripts: (Vec<(String, egui::FontData)>, std::collections::HashSet<u32>),
    later: std::sync::mpsc::Sender<Remote>,
    _keys: Option<global_hotkey::GlobalHotKeyManager>,
    keys_ok: bool,
    normal_size: egui::Vec2,
    window: Option<usize>,
}

/// Ctrl+Alt+R and Ctrl+Alt+P work from any app (Windows, macOS and X11). `zigframe toggle` covers Wayland.
fn remote_control(ctx: &Context) -> ((Receiver<Remote>, std::sync::mpsc::Sender<Remote>), Option<global_hotkey::GlobalHotKeyManager>, bool) {
    use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState, hotkey::*};
    let (tx, rx) = channel();
    let rx = (rx, tx.clone());
    #[cfg(unix)]
    {
        let (tx, ctx) = (tx.clone(), ctx.clone());
        crate::cli::serve_remote(move |r| {
            let _ = tx.send(r);
            ctx.request_repaint();
        });
    }
    #[cfg(target_os = "linux")]
    if capture::is_wayland() {
        return (rx, None, false);
    }
    let Ok(m) = GlobalHotKeyManager::new() else { return (rx, None, false) };
    let mods = Some(Modifiers::CONTROL | Modifiers::ALT);
    let (r, p) = (HotKey::new(mods, Code::KeyR), HotKey::new(mods, Code::KeyP));
    let a = HotKey::new(mods, Code::KeyA);
    let ok = m.register(r).is_ok();
    let _ = m.register(p);
    let _ = m.register(a);
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        while let Ok(e) = GlobalHotKeyEvent::receiver().recv() {
            if e.state == HotKeyState::Pressed {
                let _ = tx.send(if e.id == r.id() { Remote::Toggle } else if e.id == a.id() { Remote::Draw } else { Remote::Pause });
                ctx.request_repaint();
            }
        }
    });
    (rx, Some(m), ok)
}

pub fn run(open: Option<PathBuf>) -> Res<()> {
    let icon = image::load_from_memory(include_bytes!("../../assets/icon.png")).map(|i| i.to_rgba8()).ok();
    let mut vp = egui::ViewportBuilder::default().with_title("Zigframe").with_app_id("zigframe").with_inner_size([1280.0, 800.0]).with_min_inner_size([900.0, 560.0]).with_transparent(true);
    if cfg!(target_os = "macos") {
        // An empty one leaves the icon of the app bundle in the Dock.
        vp = vp.with_icon(egui::IconData::default());
    } else if let Some(i) = icon {
        vp = vp.with_icon(egui::IconData { width: i.width(), height: i.height(), rgba: i.into_raw() });
    }
    crate::window::open("Zigframe", vp, || {
        let open = open.clone();
        Box::new(move |cc| Ok(Box::new(App::new(cc, open))))
    })
}

const COUNT: Duration = Duration::from_secs(3);
/// Time until this minute of the day comes round.
fn until(minute: u32) -> Duration {
    use chrono::Timelike;
    let gone = chrono::Local::now().num_seconds_from_midnight() as i64;
    let left = (minute as i64 * 60 - gone).rem_euclid(86400);
    Duration::from_secs(if left == 0 { 86400 } else { left as u64 })
}

/// Tries the graphics card in the background; until it has passed the processor draws.
fn look_for_card(ctx: &egui::Context) {
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        crate::card::start();
        ctx.request_repaint();
    });
}

impl App {
    fn new(cc: &eframe::CreationContext, open: Option<PathBuf>) -> App {
        let ctx = cc.egui_ctx.clone();
        theme::apply(&ctx);
        #[cfg(target_os = "macos")]
        crate::mac::wake(&ctx);
        let gpu: Arc<Mutex<Option<Vec<Codec>>>> = Default::default();
        let (g2, c2) = (gpu.clone(), ctx.clone());
        std::thread::spawn(move || {
            for c in media::candidates() {
                let works = media::check_encoder(&c);
                g2.lock().unwrap().get_or_insert_default().extend(works.then_some(c));
                c2.request_repaint();
            }
        });
        let (remote, keys, keys_ok) = remote_control(&ctx);
        let set = Settings::load();
        let backs = look_view::own_pictures().into_iter().filter(|b| !set.hidden.contains(b)).collect();
        #[cfg(target_os = "linux")]
        {
            use raw_window_handle::{HasWindowHandle, RawWindowHandle};
            match cc.window_handle().map(|h| h.as_raw()) {
                Ok(RawWindowHandle::Xlib(h)) => capture::set_own_window(h.window as u32),
                Ok(RawWindowHandle::Xcb(h)) => capture::set_own_window(h.window.get()),
                _ => {}
            }
        }
        if set.gpu {
            look_for_card(&ctx);
        }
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
            cameras: vec![],
            helpers: vec![],
            cam_tex: vec![],
            screen: Default::default(),
            doc: None,
            jobs: vec![],
            toast: None,
            export: None,
            queue: vec![],
            show_queue: false,
            ask_quit: false,
            quitting: false,
            themes: look_view::all_themes(),
            backs,
            renaming: None,
            cards: Default::default(),
            asking: None,
            leaving: false,
            finder: None,
            polish: None,
            show_settings: false,
            show_keys: false,
            bar: Default::default(),
            settle: None,
            marked: None,
            new_style: None,
            copied: None,
            samples: Default::default(),
            fonts: { let f: Arc<Mutex<Vec<String>>> = Default::default(); let g = f.clone(); std::thread::spawn(move || { let v = crate::text::Fonts::families(); *g.lock().unwrap() = v; }); f },
            remote: remote.0,
            scripts: Default::default(),
            later: remote.1,
            _keys: keys,
            keys_ok,
            normal_size: egui::vec2(1280.0, 800.0),
            window: None,
            ctx,
        };
        a.look();
        let lost = record::unfinished(&a.set.folder);
        if !lost.is_empty() {
            for d in &lost {
                a.set.add_recent(crate::names::project(d));
            }
            a.say("A recording was cut short. It is the first one under Your videos.");
        }
        if let Some(f) = open {
            let f = std::path::absolute(&f).unwrap_or(f);
            if crate::names::is_project(&f) { a.open_project(&f) } else if crate::styles::is_parcel(&f) { a.take_theme(&f) } else { a.import(vec![f]) }
        }
        a
    }

    /// Files dropped on the window, or opened from the desktop.
    fn take_files(&mut self, l: Vec<PathBuf>) {
        match &l[..] {
            [] => {}
            [f] if crate::names::is_project(f) => self.leave(saving::Then::Open(f.clone())),
            [f] if crate::styles::is_parcel(f) => self.take_theme(f),
            [f] if f.join("recording.json").exists() => self.leave(saving::Then::Folder(f.clone())),
            _ => self.import(l),
        }
    }
    fn say(&mut self, s: impl Into<String>) {
        self.toast = Some((s.into(), Tone::Good, Instant::now()));
    }
    /// Something to know about work that succeeded.
    fn remark(&mut self, s: impl Into<String>) {
        self.toast = Some((s.into(), Tone::Remark, Instant::now()));
    }
    fn fail(&mut self, s: impl Into<String>) {
        let mut s = s.into();
        if let Some(c) = s.get(..1) {
            s = c.to_uppercase() + &s[1..];
        }
        crate::log::line(&format!("shown: {s}"));
        self.toast = Some((s, Tone::Bad, Instant::now()));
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
        self.cards.clear();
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
        g.as_ref().filter(|_| self.set.gpu).and_then(|v| Codec::best(v, media::Format::H264)).unwrap_or(Codec::cpu())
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
                    self.cancel_countdown();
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
        mic.iter().for_each(|m| m.mute(false));
        let system = self.system.clone().filter(|_| self.set.system);
        let cameras: Vec<_> = self.cameras.iter().map(|c| c.1.clone()).collect();
        let known = (!t.system_picker).then_some(area);
        if let Some(e) = self.no_sound() {
            self.cancel_countdown();
            return self.fail(e);
        }
        let (tx, rx) = channel();
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            let r = Recording::start(s, mic.as_deref(), system.as_deref(), &cameras);
            let _ = tx.send(r.map(|rec| Active { rec, mic, system, cameras, area: known, back: None, away: false, marks: vec![], drawing: Default::default() }));
            ctx.request_repaint();
        });
        self.rec = Rec::Starting(rx);
    }

    /// What is wrong with the chosen sound inputs, if anything.
    fn no_sound(&self) -> Option<String> {
        let mic = self.mic.as_ref().filter(|_| self.set.mic).map(|m| &m.1);
        let system = self.system.as_ref().filter(|_| self.set.system);
        [(mic, "microphone"), (system, "computer sound")].into_iter().find_map(|(i, what)| i.and_then(|i| i.error()).map(|e| format!("{e}. Fix it or turn the {what} off.")))
    }
    fn begin(&mut self) {
        if let Some(e) = self.no_sound() {
            return self.fail(e);
        }
        let wait = self.set.start_at.map(until);
        if wait.is_none() && self.found.targets.system_picker {
            return self.start_recording();
        }
        self.screen.close();
        if wait.is_none() && !self.set.countdown {
            // Just long enough for this window to become the bar before the first frame is taken.
            let now = Instant::now();
            self.rec = Rec::Countdown(now.checked_sub(COUNT - Duration::from_millis(450)).unwrap_or(now));
            return self.shrink();
        }
        // A planned start counts down as well, so that it falls on the minute.
        self.rec = Rec::Countdown(Instant::now() + wait.unwrap_or_default().saturating_sub(COUNT));
        self.shrink();
    }
    /// A small window of its own, like the notes.
    fn helper(&mut self, args: &[&str]) {
        self.helpers.retain_mut(|c| matches!(c.try_wait(), Ok(None)));
        match std::env::current_exe().and_then(|e| std::process::Command::new(e).args(args).spawn()) {
            Ok(c) => {
                #[cfg(target_os = "macos")]
                capture::helper_opened();
                self.helpers.push(c)
            }
            Err(e) => self.fail(format!("cannot open the window: {e}")),
        }
    }
    /// Freezes the picture on the screen and lets the user draw on it, which the recording shows.
    fn draw(&mut self) {
        let Rec::Active(a) = &self.rec else { return self.say("Drawing works while you record") };
        if a.drawing.0.lock().unwrap().as_mut().is_some_and(|c| matches!(c.try_wait(), Ok(None))) {
            return;
        }
        let Some(f) = a.rec.snapshot() else { return };
        let whole = a.area.is_none_or(|x| self.found.targets.monitors.iter().any(|m| m.area == x));
        let (slot, area) = (a.drawing.0.clone(), a.area.unwrap_or_default());
        std::thread::spawn(move || {
            if let Ok(c) = crate::board::open(&f, area, whole) {
                #[cfg(target_os = "macos")]
                capture::helper_opened();
                *slot.lock().unwrap() = Some(c);
            }
        });
    }

    /// `here`: stopped from this window, so its appearance at the end can be trimmed off.
    fn stop_recording(&mut self, here: bool) {
        let Rec::Active(a) = std::mem::replace(&mut self.rec, Rec::Stopping) else { return };
        let away = self.bar.away;
        self.unshrink();
        let dir = a.rec.dir.clone();
        if let Some(t) = a.rec.portal_token.clone() {
            self.set.portal_token = Some(t);
        }
        self.job("Finishing the recording", move |_| {
            let good = a.back.filter(|_| here && away).map(|t| (t - 0.4).max(0.5));
            let failed = a.rec.error.lock().unwrap().clone();
            let marks = a.marks;
            let r = a.rec.stop(a.mic.as_deref(), a.system.as_deref(), &a.cameras, good);
            Ok(Box::new(move |app: &mut App| {
                app.rec = Rec::Idle;
                match r {
                    Ok(m) => app.finished(&dir, m, &marks),
                    Err(e) => app.fail(e),
                }
                if let Some(e) = failed {
                    app.fail(format!("{e}. Everything up to that point was kept."));
                }
            }))
        });
    }
    /// `again`: starts a new one right away.
    fn discard_recording(&mut self, again: bool) {
        let Rec::Active(a) = std::mem::replace(&mut self.rec, Rec::Stopping) else { return };
        self.unshrink();
        self.job("Discarding", move |_| {
            let dir = a.rec.dir.clone();
            let _ = a.rec.stop(a.mic.as_deref(), a.system.as_deref(), &a.cameras, None);
            for f in record::files() {
                let _ = std::fs::remove_file(dir.join(f));
            }
            let _ = std::fs::remove_dir(&dir);
            Ok(Box::new(move |app: &mut App| {
                app.rec = Rec::Idle;
                if again { app.begin() } else { app.say("Recording deleted") }
            }))
        });
    }

    fn finished(&mut self, dir: &Path, m: Manifest, marks: &[f64]) {
        // Only when the user wants that does a new take land at the end of the open project.
        if !self.set.join && self.doc.is_some() {
            self.close_project();
        }
        if self.doc.is_none() {
            let name = dir.file_name().unwrap_or_default().to_string_lossy().into_owned();
            let mut p = Project::new(&name);
            p.fps = m.fps;
            p.pointer.show = m.show_mouse;
            self.doc = Some(Doc::new(p, crate::names::project(dir), &self.ctx));
        }
        let d = self.doc.as_mut().unwrap();
        let id = d.p.add_recording(dir, &m);
        let end = d.p.clips.len();
        let c = d.p.add_clip(id, end);
        if let Some(g) = m.good_until.filter(|g| *g < m.duration) {
            d.p.clips.last_mut().unwrap().src_out = g;
        }
        if let Some(s) = self.set.style.clone() {
            match crate::styles::dir().ok_or("no settings folder".to_string()).and_then(|d| crate::styles::load(&d, &s)) {
                // The first take dresses the project, later ones only themselves.
                Ok(s) if end == 0 => s.apply(&mut d.p, 0..1),
                Ok(s) => s.dress(&mut d.p, end..end + 1),
                Err(_) => self.set.style = None,
            }
            d.p.pointer.show = m.show_mouse;
        }
        if self.set.auto_zoom {
            d.p.zoom_on_clicks(end..end + 1, 1.8);
        }
        // The look comes first: it is what most videos need next.
        (d.sel, d.shown, d.side, d.region, d.tl.fit) = (Sel::Clip(c), Sel::Clip(c), Side::Look, None, true);
        let at = d.p.clip_start(end);
        for t in marks.iter().filter(|t| **t < m.good_until.unwrap_or(m.duration)) {
            let n = d.p.markers.len() + 1;
            d.p.markers.push(Marker { t: at + t, name: format!("Chapter {n}") });
        }
        d.player.seek(at);
        let file = d.file.clone();
        // One undo must not take the recording itself away.
        d.committed = d.p.clone();
        let _ = d.keep();
        self.page = Page::Edit;
        self.set.add_recent(file);
        self.clean_voice(id);
    }

    /// Prepare the noise-free copy of the microphone in the background.
    fn clean_voice(&mut self, id: Id) {
        let Some(d) = &self.doc else { return };
        let (file, Some(m)) = (d.file.clone(), d.p.media(id)) else { return };
        let Some(mic) = m.mic.clone().filter(|_| m.mic_clean.is_none()) else { return self.dry_voice() };
        let fresh = d.fresh;
        self.job("Removing background noise", move |_| {
            if wave::get(&mic).is_some_and(|w| w.peaks().iter().all(|&p| p < 3)) {
                if !fresh {
                    // Said already, when it was recorded.
                    return Ok(Box::new(|_: &mut App| ()));
                }
                return Ok(Box::new(|app: &mut App| app.remark("Your screen was recorded, but the microphone picked up no sound. Check that it is on and not muted before the next take.")));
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
                    let _ = d.keep();
                }
                app.dry_voice();
            }))
        });
    }

    // ---- projects ----------------------------------------------------------

    fn open_project(&mut self, file: &Path) {
        // Edits that were never saved come back.
        let draft = saving::draft(file);
        let kept = Project::load(file);
        let back = draft.exists().then(|| Project::load(&draft).ok()).flatten();
        let again = back.is_some();
        match back.map_or(kept.clone(), Ok) {
            Ok(p) => {
                self.close_project();
                let missing = p.media.iter().filter(|m| m.video.as_ref().or(m.system.as_ref()).is_some_and(|f| !f.exists())).count();
                let ids: Vec<Id> = p.media.iter().filter(|m| m.mic.is_some()).map(|m| m.id).collect();
                let mut d = Doc::new(p, file.to_path_buf(), &self.ctx);
                if let Ok(k) = kept {
                    d.kept = k;
                }
                if again && d.unsaved() {
                    self.say(if d.fresh { "Here is your unsaved project" } else { "Your unsaved changes from last time are here. Save to keep them." });
                }
                self.doc = Some(d);
                self.find_scripts();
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
        if crate::names::project(dir).exists() || saving::draft(&crate::names::project(dir)).exists() {
            return self.open_project(&crate::names::project(dir));
        }
        let dir = dir.to_path_buf();
        self.job("Opening the recording", move |_| {
            let m = record::load_manifest(&dir)?;
            Ok(Box::new(move |app: &mut App| {
                app.close_project();
                app.finished(&dir, m, &[]);
            }))
        });
    }
    fn close_project(&mut self) {
        self.doc = None;
        self.page = Page::Record;
    }

    /// Bring in files: videos and pictures join the end of the timeline, sound lands at the playhead.
    fn import(&mut self, files: Vec<PathBuf>) {
        if self.doc.is_none() {
            let dir = record::new_dir(&self.set.folder, "Project");
            let name = dir.file_name().unwrap_or_default().to_string_lossy().into_owned();
            let file = dir.join("project.zigframe");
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
        self.settle();
        if self.set.gpu && crate::card::lost() {
            look_for_card(&self.ctx);
        }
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
                    // From another app nobody can answer a question, so the work is saved.
                    if !self.set.join && self.doc.as_ref().is_some_and(|d| d.unsaved()) && !self.save() {
                        continue;
                    }
                    self.asking = None;
                    self.page = Page::Record;
                    self.inputs();
                    self.begin();
                }
                (Remote::Toggle, Rec::Active(_)) => self.stop_recording(false),
                (Remote::Toggle, Rec::Countdown(_)) => self.cancel_countdown(),
                (Remote::Draw, _) => self.draw(),
                (Remote::Pause, Rec::Active(a)) => a.rec.clock.pause(!a.rec.clock.paused()),
                _ => {}
            }
        }
        match &mut self.rec {
            Rec::Countdown(t) if t.elapsed() >= COUNT => {
                // Out of the way before the first frame is taken.
                if self.bar.away {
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
                    if self.bar.away {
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
                if min || !focus || !self.bar.away {
                    a.away = true;
                    a.back = None;
                } else if a.away && a.back.is_none() {
                    a.back = Some(a.rec.clock.now());
                }
                let enough = self.set.stop_after.is_some_and(|m| a.rec.clock.now() >= m as f64 * 60.0);
                if self.set.stop_after.is_some() {
                    self.ctx.request_repaint_after(Duration::from_millis(250));
                }
                if enough || a.rec.error.lock().unwrap().is_some() {
                    self.stop_recording(false);
                } else if !min {
                    self.ctx.request_repaint_after(Duration::from_millis(if crate::window::software() { 250 } else { 100 }));
                }
            }
            _ => {}
        }
        if self.set != self.saved {
            self.set.save();
            self.saved = self.set.clone();
        }
        if self.ctx.input(|i| i.viewport().close_requested()) && !self.leaving && matches!(self.rec, Rec::Idle) && self.doc.as_ref().is_some_and(|d| d.unsaved()) {
            self.ctx.send_viewport_cmd(VC::CancelClose);
            self.leave(saving::Then::Quit);
        } else {
            self.queue_tick();
        }
        if let Some(d) = &mut self.doc {
            if d.sel != d.shown {
                // A title or a zoom shows its own settings. A clip does not push away what the user is looking at.
                match d.sel {
                    Sel::Overlay(_) | Sel::Join(_) => d.side = Side::Item,
                    Sel::None if d.side == Side::Item => d.side = Side::Look,
                    _ => {}
                }
                if d.sel != Sel::None {
                    d.words.sel = None;
                }
                d.shown = d.sel;
            }
        }
        self.voice_tick();
        self.sync_doc();
    }
    fn cancel_countdown(&mut self) {
        self.rec = Rec::Idle;
        self.unshrink();
    }

    /// Finds fonts for letters that the window's own font lacks.
    fn find_scripts(&mut self) {
        let Some(d) = &self.doc else { return };
        let words = d.p.media.iter().filter_map(|m| m.words.as_ref()).flat_map(|w| w.words.iter().flat_map(|w| w.text.chars()));
        let texts = d.p.overlays.iter().filter_map(|o| if let Kind::Text { text, .. } = &o.kind { Some(text.chars()) } else { None }).flatten();
        let strange = |c: &char| (0x530..0x2000).contains(&(*c as u32)) || (0x2e80..0xfb00).contains(&(*c as u32));
        let mut new = vec![];
        for c in words.chain(texts).chain(d.p.name.chars()).filter(strange) {
            // All of Chinese and Japanese is one group.
            let group = if c as u32 >= 0x2e80 && !(0xac00..0xd7b0).contains(&(c as u32)) { 1 } else { c as u32 >> 7 };
            if self.scripts.1.insert(group) {
                new.push(c);
            }
        }
        if new.is_empty() {
            return;
        }
        self.job("Choosing fonts", move |_| {
            let mut f = crate::text::Fonts::new();
            let found: Vec<_> = new.into_iter().filter_map(|c| f.with(c)).collect();
            Ok(Box::new(move |a: &mut App| {
                for (n, d, i) in found {
                    if !a.scripts.0.iter().any(|s| s.0 == n) {
                        a.scripts.0.push((n, egui::FontData { index: i, ..egui::FontData::from_owned(d) }));
                    }
                }
                theme::fonts(&a.ctx, &a.scripts.0);
            }))
        });
    }

    /// Feed edits to the preview, and group them into undo steps.
    fn sync_doc(&mut self) {
        if self.doc.as_ref().is_some_and(|d| d.p != d.sent) {
            self.find_scripts();
        }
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
            if let Err(e) = d.keep() {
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
        let first = if self.found.cameras.iter().any(|c| c.0 == self.set.camera_id) { Some(self.set.camera_id.clone()) } else { self.found.cameras.first().map(|c| c.0.clone()) };
        let mut ids: Vec<String> = vec![];
        for i in first.into_iter().chain(self.set.more_cameras.iter().filter(|i| self.found.cameras.iter().any(|c| c.0 == **i)).cloned()) {
            if want && self.set.camera && !ids.contains(&i) {
                ids.push(i);
            }
        }
        if !self.cameras.iter().map(|c| &c.0).eq(&ids) {
            let mut old = std::mem::take(&mut self.cameras);
            old.retain(|c| ids.contains(&c.0));
            self.cam_tex.clear();
            for id in ids {
                let c = old.iter().position(|c| c.0 == id).map(|i| old.remove(i));
                let ctx = self.ctx.clone();
                self.cameras.push(c.unwrap_or_else(|| (id.clone(), Arc::new(Camera::open(&id, move || ctx.request_repaint())))));
            }
        }
    }

    fn shortcuts(&mut self) {
        let ctx = self.ctx.clone();
        let hit = |m: Modifiers, k: Key| ctx.input_mut(|i| i.consume_key(m, k));
        if self.export.is_some() || self.show_queue || self.asking.is_some() || self.polish.is_some() || self.renaming.is_some() || self.finder.is_some() || self.show_keys || self.show_settings {
            return;
        }
        for (m, k, act) in [(Modifiers::COMMAND, Key::O, "media"), (Modifiers::COMMAND, Key::S, "save"), (Modifiers::COMMAND, Key::Comma, "settings"), (Modifiers::NONE, Key::F1, "keys")] {
            if hit(m, k) {
                self.run(act);
            }
        }
        if hit(Modifiers::COMMAND, Key::K) {
            self.finder = Some(Default::default());
        }
        if ctx.text_edit_focused() {
            return;
        }
        if self.page == Page::Edit {
            if hit(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z) || hit(Modifiers::COMMAND, Key::Y) {
                self.run("redo");
            }
            if hit(Modifiers::COMMAND, Key::Z) {
                self.run("undo");
            }
            if hit(Modifiers::COMMAND, Key::E) {
                self.open_export();
            }
            self.clipboard();
            self.edit_keys();
        }
    }

    fn top_bar(&mut self, ui: &mut egui::Ui) {
        use egui::RichText;
        let p = pal();
        ui.horizontal_centered(|ui| {
            ui.add_space(6.0);
            logo(ui);
            ui.label(RichText::new("Zigframe").size(16.0).strong());
            ui.add_space(12.0);
            let mut page = self.page;
            ui.allocate_ui(egui::vec2(168.0, 30.0), |ui| choice(ui, &mut page, &[(Page::Record, "Record"), (Page::Edit, "Edit")]));
            if page != self.page {
                self.doc.iter().for_each(|d| d.player.play(false));
                self.page = page;
                self.look();
            }
            let mut act = "";
            if let (Page::Edit, Some(d)) = (self.page, &mut self.doc) {
                ui.add_space(8.0);
                let (undo, redo) = (!d.undo.is_empty() || d.p != d.committed, !d.redo.is_empty());
                for (on, i, tip, id) in [(undo, icons::UNDO_2, "Undo (Ctrl+Z)", "undo"), (redo, icons::REDO_2, "Redo (Ctrl+Shift+Z)", "redo")] {
                    if ui.add_enabled_ui(on, |ui| icon_button(ui, i, tip)).inner.clicked() {
                        act = id;
                    }
                }
                ui.add_space(6.0);
                ui.add(egui::TextEdit::singleline(&mut d.p.name).desired_width(200.0).align(egui::Align2::LEFT_CENTER).min_size(egui::vec2(0.0, 28.0)).frame(egui::Frame::NONE)).on_hover_text("Name of the project. Click to change it");
                if d.unsaved() {
                    if button(ui, icons::SAVE, "Save").on_hover_text(keyed("Not saved yet (Ctrl+S)")).clicked() {
                        act = "save";
                    }
                } else {
                    ui.label(icon(icons::CHECK, 14.0).color(GOOD));
                    ui.label(RichText::new("Saved").small().color(p.dim));
                }
            }
            for j in self.jobs.iter().filter(|j| !j.label.starts_with("Choosing")) {
                ui.add_space(8.0);
                ui.spinner();
                let n = j.progress.load(Relaxed);
                ui.label(RichText::new(if n > 0 { format!("{} {n}%", j.label) } else { j.label.clone() }).small().color(p.dim));
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_space(4.0);
                let editing = self.page == Page::Edit && self.doc.as_ref().is_some_and(|d| !d.p.clips.is_empty());
                if editing {
                    if primary_icon(ui, icons::DOWNLOAD, "Export").on_hover_text(keyed("Ctrl+E")).clicked() {
                        act = "export";
                    }
                    if button(ui, icons::WAND_SPARKLES, "Polish").on_hover_text("Theme, zooms, pauses and sound in one go").clicked() {
                        act = "polish";
                    }
                }
                self.queue_button(ui);
                if icon_button(ui, icons::SETTINGS, "Settings and app colours (Ctrl+,)").clicked() {
                    act = "settings";
                }
                if icon_button(ui, icons::SEARCH, "Search every action (Ctrl+K)").clicked() {
                    self.finder = Some(Default::default());
                }
                if self.page == Page::Edit && self.doc.is_some() && icon_button(ui, icons::X, "Close the project").clicked() {
                    act = "close";
                }
                if let crate::card::State::On(n) = crate::card::state() {
                    ui.label(icon(icons::ZAP, 14.0).color(GOOD)).on_hover_text(format!("The graphics card is on: {n} draws the effects"));
                }
            });
            if !act.is_empty() {
                self.run(act);
            }
        });
    }

    fn toast(&mut self) {
        let Some((s, tone, at)) = &self.toast else { return };
        let life = if *tone == Tone::Good { 4.0 } else { 9.0 };
        if at.elapsed().as_secs_f32() > life {
            self.toast = None;
            return;
        }
        let (s, tone, bad) = (s.clone(), *tone, *tone == Tone::Bad);
        self.ctx.request_repaint_after(Duration::from_millis(500));
        // Over the picture, clear of the panel beside it.
        let aside = if self.page == Page::Edit && self.doc.is_some() { -183.0 } else { 0.0 };
        let r = egui::Area::new(egui::Id::unique("toast")).anchor(egui::Align2::CENTER_TOP, [aside, 58.0]).order(egui::Order::Foreground).show(&self.ctx.clone(), |ui| {
            let p = pal();
            let ink = if bad { egui::Color32::WHITE } else { p.text };
            egui::Frame::new().fill(if bad { BAD } else { p.raised }).stroke(egui::Stroke::new(1.0, p.line)).shadow(egui::Shadow { offset: [0, 4], blur: 18, spread: 0, color: egui::Color32::from_black_alpha(90) }).corner_radius(10).inner_margin(egui::Margin::symmetric(14, 10)).show(ui, |ui| {
                ui.set_max_width(620.0);
                ui.horizontal(|ui| {
                    ui.label(match tone {
                        Tone::Good => icon(icons::CIRCLE_CHECK, 16.0).color(GOOD),
                        Tone::Remark => icon(icons::TRIANGLE_ALERT, 16.0).color(WARN),
                        Tone::Bad => icon(icons::CIRCLE_ALERT, 16.0).color(ink),
                    });
                    ui.add(egui::Label::new(egui::RichText::new(s).color(ink)).wrap());
                });
            });
        });
        if r.response.interact(egui::Sense::click()).clicked() {
            self.toast = None;
        }
    }
}

impl eframe::App for App {
    fn clear_color(&self, _: &egui::Visuals) -> [f32; 4] {
        if self.bar.on { [0.0; 4] } else { pal().bg.to_normalized_gamma_f32() }
    }
    fn logic(&mut self, _: &Context, _: &mut eframe::Frame) {
        self.tick();
    }
    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        self.inputs();
        if !matches!(self.rec, Rec::Idle) {
            egui::CentralPanel::default().frame(egui::Frame::NONE).show(ui, |ui| self.bar(ui));
            return;
        }
        self.shortcuts();
        #[cfg(target_os = "macos")]
        self.take_files(crate::mac::opened());
        let drop: Vec<PathBuf> = ui.ctx().input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).collect());
        self.take_files(drop);
        egui::Panel::top("top").exact_size(48.0).frame(egui::Frame::new().fill(pal().panel).inner_margin(egui::Margin::symmetric(8, 0))).show(ui, |ui| self.top_bar(ui));
        match self.page {
            Page::Record => self.record_page(ui),
            Page::Edit => self.edit_page(ui),
        }
        self.export_dialog();
        self.queue_dialog();
        self.polish_dialog();
        self.settings_dialog();
        self.keys_dialog();
        self.palette();
        self.saving_dialog();
        self.toast();
    }
    fn on_exit(&mut self, _: Option<&eframe::glow::Context>) {
        // Closing the window mid-recording still keeps the recording.
        if let Rec::Active(a) = std::mem::replace(&mut self.rec, Rec::Idle) {
            let _ = a.rec.stop(a.mic.as_deref(), a.system.as_deref(), &a.cameras, None);
        }
        // Killed or shut down without an answer: the edits wait in their own file.
        if let Some(d) = self.doc.take().filter(|d| d.unsaved()) {
            let _ = d.keep();
        }
        self.set.save();
    }
}
use crate::settings::Source;

pub fn show_in_folder(p: &Path) {
    #[cfg(windows)]
    let _ = std::process::Command::new("explorer").arg(format!("/select,{}", p.display())).spawn();
    #[cfg(target_os = "macos")]
    let _ = std::process::Command::new("open").arg("-R").arg(p).spawn();
    #[cfg(target_os = "linux")]
    let _ = std::process::Command::new("xdg-open").arg(p.parent().unwrap_or(p)).spawn();
}
