//! Live preview: a drawing thread that follows the sound card's clock.
use crate::audio::{Output, RATE};
use crate::mixer::Mixer;
use crate::project::Project;
use crate::render::Renderer;
use egui::{Color32, ColorImage};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

struct State {
    project: Arc<Project>,
    t: f64,
    playing: bool,
    size: (usize, usize),
    dirty: bool,
    quit: bool,
    /// Bumped on every seek or play, so the drawing thread restarts the sound.
    epoch: u64,
}
struct Shared {
    s: Mutex<State>,
    cv: Condvar,
    frame: Mutex<Option<ColorImage>>,
}
pub struct Player {
    sh: Arc<Shared>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Player {
    pub fn new(project: Arc<Project>, ctx: egui::Context) -> Player {
        let sh = Arc::new(Shared {
            s: Mutex::new(State { project, t: 0.0, playing: false, size: (960, 540), dirty: true, quit: false, epoch: 0 }),
            cv: Condvar::new(),
            frame: Mutex::new(None),
        });
        let s2 = sh.clone();
        let thread = std::thread::spawn(move || run(&s2, &ctx));
        Player { sh, thread: Some(thread) }
    }
    fn change(&self, f: impl FnOnce(&mut State)) {
        let mut s = self.sh.s.lock().unwrap();
        f(&mut s);
        s.dirty = true;
        self.sh.cv.notify_all();
    }
    pub fn set_project(&self, p: Arc<Project>) {
        self.change(|s| s.project = p);
    }
    pub fn set_size(&self, size: (usize, usize)) {
        if self.sh.s.lock().unwrap().size != size {
            self.change(|s| s.size = size);
        }
    }
    pub fn seek(&self, t: f64) {
        self.change(|s| {
            s.t = t;
            s.epoch += 1;
        });
    }
    pub fn play(&self, on: bool) {
        self.change(|s| {
            let len = s.project.main_len();
            if on && s.t >= len - 0.05 {
                s.t = 0.0;
            }
            s.playing = on && len > 0.0;
            s.epoch += 1;
        });
    }
    pub fn playing(&self) -> bool {
        self.sh.s.lock().unwrap().playing
    }
    pub fn time(&self) -> f64 {
        self.sh.s.lock().unwrap().t
    }
    pub fn take_frame(&self) -> Option<ColorImage> {
        self.sh.frame.lock().unwrap().take()
    }
}
impl Drop for Player {
    fn drop(&mut self) {
        self.change(|s| s.quit = true);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

struct Sound {
    out: Output,
    from: f64,
    began: Instant,
    epoch: u64,
}
impl Sound {
    fn start(sh: &Arc<Shared>, t: f64, epoch: u64) -> Sound {
        let (sh, mut mix, mut at) = (sh.clone(), Mixer::new(), (t * RATE as f64) as i64);
        let out = Output::open(move |b| {
            let p = sh.s.lock().unwrap().project.clone();
            mix.render(&p, at, b);
            at += b.len() as i64 / 2;
        });
        Sound { out, from: t, began: Instant::now(), epoch }
    }
    fn time(&self) -> f64 {
        self.from + self.out.heard().unwrap_or_else(|| self.began.elapsed().as_secs_f64())
    }
}

fn run(sh: &Arc<Shared>, ctx: &egui::Context) {
    let mut r = Renderer::new(true);
    let mut sound: Option<Sound> = None;
    loop {
        let (p, t, size, playing) = {
            let mut s = sh.s.lock().unwrap();
            while !s.dirty && !s.playing && !s.quit {
                sound = None;
                s = sh.cv.wait(s).unwrap();
            }
            if s.quit {
                return;
            }
            s.dirty = false;
            if s.playing {
                if sound.as_ref().is_none_or(|x| x.epoch != s.epoch) {
                    let (t, e) = (s.t, s.epoch);
                    drop(s);
                    drop(sound.take());
                    sound = Some(Sound::start(sh, t, e));
                    s = sh.s.lock().unwrap();
                    if s.epoch != e {
                        s.dirty = true;
                        continue;
                    }
                }
                let snd = sound.as_ref().unwrap();
                s.t = snd.time().max(s.t);
                if s.t >= s.project.main_len() {
                    s.t = s.project.main_len();
                    s.playing = false;
                }
            } else {
                sound = None;
            }
            (s.project.clone(), s.t, s.size, s.playing)
        };
        r.sharp = !playing;
        let began = Instant::now();
        // At the very end show the last picture instead of an empty stage.
        let last = (p.main_len() - 0.5 / p.fps.max(1) as f64).max(0.0);
        let f = r.frame(&p, t.min(last), size.0, size.1);
        let px: Vec<Color32> = f.to_rgba().chunks_exact(4).map(|c| Color32::from_rgb(c[0], c[1], c[2])).collect();
        *sh.frame.lock().unwrap() = Some(ColorImage::new([f.w, f.h], px));
        ctx.request_repaint();
        if playing {
            let step = Duration::from_secs_f64(1.0 / p.fps.clamp(24, 60) as f64);
            if let Some(d) = step.checked_sub(began.elapsed()) {
                std::thread::sleep(d);
            }
        }
    }
}
