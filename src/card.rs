//! Finds out whether the graphics card can draw the effects. A poor driver can hang or crash the program that asks,
//! so a second copy of Zipreel tries every card with a test picture, and only a card that passes is used here.
use crate::canvas::{Canvas, Shot};
use crate::gpu::{self, Gpu};
use crate::media::Yuv;
use crate::project::*;
use crate::scale::RectF;
use serde::{Deserialize, Serialize};
use std::io::Read;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

#[derive(Clone, Debug, Default, PartialEq)]
pub enum State {
    /// Nobody has asked yet, or the person turned it off.
    #[default]
    Off,
    Looking,
    On(String),
    /// Why the processor does the work.
    No(String),
}
static STATE: Mutex<State> = Mutex::new(State::Off);
pub fn state() -> State {
    let s = STATE.lock().unwrap().clone();
    match s {
        State::On(n) if gpu::get().is_none() => State::No(format!("{n} stopped working")),
        s => s,
    }
}

/// What the last test found.
#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(default)]
struct Found {
    version: String,
    when: u64,
    /// Empty when no card passed.
    card: String,
    why: String,
}
fn file() -> Option<PathBuf> {
    Some(dirs::config_dir()?.join("zipreel").join("graphics.json"))
}
fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}
impl Found {
    /// A card that passed is trusted for a month unless its driver changes, a failure is tried again the next day.
    fn load() -> Option<Found> {
        let f: Found = serde_json::from_slice(&std::fs::read(file()?).ok()?).ok()?;
        let days = now().saturating_sub(f.when) / 86400;
        (f.version == env!("CARGO_PKG_VERSION") && days < if f.card.is_empty() { 1 } else { 30 }).then_some(f)
    }
    fn save(&self) {
        let Some(f) = file() else { return };
        let _ = std::fs::create_dir_all(f.parent().unwrap());
        let _ = std::fs::write(f, serde_json::to_vec_pretty(self).unwrap());
    }
}

/// Switches drawing over to the graphics card if there is one that works. Takes a second or two the first time.
pub fn start() {
    {
        let mut s = STATE.lock().unwrap();
        if *s == State::Looking || (matches!(*s, State::On(_)) && gpu::get().is_some()) {
            return;
        }
        *s = State::Looking;
    }
    let r = find();
    let mut s = STATE.lock().unwrap();
    // Turned off in the meantime.
    if *s != State::Looking {
        return;
    }
    *s = match r {
        Ok(g) => {
            let n = g.name.clone();
            gpu::set(Some(g));
            State::On(n)
        }
        Err(e) => State::No(e),
    };
}
pub fn stop() {
    *STATE.lock().unwrap() = State::Off;
    gpu::set(None);
}

/// True when a card that worked got lost, as happens when a laptop sleeps, and it is time to look for it again.
pub fn lost() -> bool {
    static TRIES: Mutex<(u32, Option<Instant>)> = Mutex::new((0, None));
    if gpu::get().is_some() || !matches!(*STATE.lock().unwrap(), State::On(_)) {
        return false;
    }
    let mut t = TRIES.lock().unwrap();
    if t.0 >= 3 || t.1.is_some_and(|t| t.elapsed().as_secs() < 10) {
        return false;
    }
    *t = (t.0 + 1, Some(Instant::now()));
    true
}

fn find() -> Result<Arc<Gpu>, String> {
    if std::env::var_os("ZIPREEL_GPU").is_some_and(|v| v == "off") {
        return Err("turned off".into());
    }
    if let Some(f) = Found::load() {
        if f.card.is_empty() {
            return Err(f.why);
        }
        if let Ok(g) = gpu::open(&f.card) {
            return Ok(g);
        }
    }
    let r = ask();
    let found = Found { version: env!("CARGO_PKG_VERSION").into(), when: now(), card: r.clone().unwrap_or_default(), why: r.clone().err().unwrap_or_default() };
    found.save();
    gpu::open(&r?)
}

/// Lets a copy of this program try the cards. Returns the one to use.
fn ask() -> Result<String, String> {
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    let mut crashed: Vec<String> = vec![];
    for _ in 0..4 {
        let mut c = Command::new(&me);
        c.arg("--test-card").args(&crashed).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
        let mut child = c.spawn().map_err(|e| e.to_string())?;
        let mut out = child.stdout.take().unwrap();
        let reader = std::thread::spawn(move || {
            let mut s = String::new();
            let _ = out.read_to_string(&mut s);
            s
        });
        let clock = Instant::now();
        while child.try_wait().is_ok_and(|s| s.is_none()) {
            if clock.elapsed() > Duration::from_secs(30) {
                let _ = child.kill();
                let _ = child.wait();
            }
            std::thread::sleep(Duration::from_millis(30));
        }
        let s = reader.join().unwrap_or_default();
        let (mut trying, mut why) = (None, "no graphics card found".to_string());
        for l in s.lines() {
            match l.split_once('\t') {
                Some(("try", n)) => trying = Some(n.to_string()),
                Some(("use", n)) => return Ok(n.to_string()),
                Some(("no", e)) => {
                    why = e.to_string();
                    trying = None;
                }
                _ => {}
            }
        }
        // It went down in the middle of a card: leave that one out.
        match trying {
            Some(n) => crashed.push(n),
            None => return Err(why),
        }
    }
    Err("the graphics driver does not work".into())
}

/// The other side of `ask`. `skip` are cards that crashed before.
pub fn test(skip: &[String]) {
    for id in gpu::list() {
        if skip.contains(&id) {
            println!("no\tthe driver of {} crashed", gpu::plain(&id));
            continue;
        }
        println!("try\t{id}");
        match gpu::open(&id).and_then(|g| judge(&g)) {
            Ok(_) => return println!("use\t{id}"),
            Err(e) => println!("no\t{e}"),
        }
    }
}

/// Draws the same pictures on both sides and compares looks and speed. Returns milliseconds a frame: processor, card.
pub fn judge(g: &Arc<Gpu>) -> Result<(f64, f64), String> {
    let (w, h) = (1280, 720);
    let mut px = vec![255u8; w * h * 4];
    for (i, p) in px.chunks_exact_mut(4).enumerate() {
        let (x, y) = (i % w, i / w);
        let line = (x / 8 + y / 14) % 5 == 0 && y % 14 > 4;
        p[..3].copy_from_slice(&if line { [30, 40, 60] } else { [(x * 255 / w) as u8, (y * 255 / h) as u8, 200] });
    }
    let mut pic = Yuv::default();
    pic.load_bgra(&px, w * 4, w, h, true);
    let on = |g: Option<Arc<Gpu>>, k: f64, w: usize, h: usize| scene(&g, &pic, k, w, h).start();
    for k in [0.2, 0.7] {
        let a = on(None, k, 1280, 720).take().unwrap_or_default();
        let b = on(Some(g.clone()), k, 1280, 720).take().ok_or("the graphics card does not finish its work")?;
        let near = a.likeness(&b);
        if near < 36.0 {
            return Err(format!("{} draws wrong pictures ({near:.0} dB)", g.name));
        }
    }
    let speed = |g: Option<Arc<Gpu>>| {
        let (mut wait, mut clock) = (std::collections::VecDeque::<Shot>::new(), Instant::now());
        for i in 0..16 {
            if i == 4 {
                clock = Instant::now();
            }
            wait.push_back(on(g.clone(), i as f64 / 16.0, 1920, 1080));
            if wait.len() > 2 {
                drop(wait.pop_front().map(|s| s.take()));
            }
        }
        // As many come out as go in while the clock runs.
        clock.elapsed().as_secs_f64() * 1000.0 / 12.0
    };
    let (cpu, card) = (speed(None), speed(Some(g.clone())));
    if !g.ok() {
        return Err(format!("{} gave up", g.name));
    }
    // A card that is a little slower still helps, because the processor is free to encode meanwhile.
    if card > 8.0 && card > cpu * 1.5 && !gpu::pretend_allowed() {
        return Err(format!("the processor is faster than {}", g.name));
    }
    Ok((cpu, card))
}

/// A bit of everything a frame can have.
fn scene(g: &Option<Arc<Gpu>>, pic: &Yuv, k: f64, w: usize, h: usize) -> Canvas {
    let (fw, fh) = (w as f64, h as f64);
    let at = |x: f64, y: f64, w: f64, h: f64| RectF::new(x * fw, y * fh, w * fw, h * fh);
    let all = RectF::new(0.0, 0.0, pic.w as f64, pic.h as f64);
    let tune = Tune { light: 0.2, contrast: 0.3, colour: 0.2, warmth: 0.3 };
    let mut c = Canvas::new(g, w, h);
    c.blurred(&pic.view(), 0.4);
    let r = at(0.08, 0.08, 0.84 + 0.1 * k, 0.84 + 0.1 * k);
    c.shadow(r, 0.03 * fh, 0.05 * fh, 0.6);
    c.video(&pic.view(), all, r, 0.03 * fh, &Tune::default());
    c.spotlight(r, 0.4 * fw, 0.4 * fh, 0.2 * fh, 0.4);
    for (i, f) in [Form::Arrow, Form::Box, Form::Ellipse, Form::Marker, Form::Step].into_iter().enumerate() {
        let x = 0.12 + 0.15 * i as f64;
        c.shape(f, (x * fw, 0.2 * fh), ((x + 0.1) * fw, 0.35 * fh), 0.008 * fh, true, 0.5 + k / 2.0, 1.0, [255, 90, 60]);
    }
    c.ring(0.3 * fw, 0.6 * fh, 0.05 * fh, k, true, [255, 200, 0]);
    c.pointer(crate::capture::Shape::Arrow, 0.5 * fw, 0.5 * fh, 0.08 * fh, 1.0, false);
    c.pointer(crate::capture::Shape::Hand, 0.6 * fw, 0.5 * fh, 0.08 * fh, 1.0, false);
    c.blur(at(0.15, 0.6, 0.2, 0.15));
    let cam = at(0.7, 0.55, 0.25, 0.25 * fw / fh);
    c.round(RectF::new(cam.x - 4.0, cam.y - 4.0, cam.w + 8.0, cam.h + 8.0), cam.w, 1.0, [255; 3], None);
    c.video(&pic.view(), RectF::new(280.0, 0.0, 720.0, 720.0), cam, cam.w / 2.0, &tune);
    let mut back = Canvas::new(g, w, h);
    back.round(at(0.2, 0.2, 0.6, 0.6), 20.0, 1.0, [60, 120, 200], None);
    let leaning = Canvas::lean(c, back, r, 6.0, (8.0 * k, -5.0), (1.0 + 0.3 * k, 0.1 * k, 0.1 * k));
    let mut next = Canvas::new(g, w, h);
    next.video(&pic.view(), all, at(0.0, 0.0, 1.0, 1.0), 0.0, &tune);
    let mut o = Canvas::join(&crate::joins::Turn::new(Join::Wipe, 0.3 + 0.2 * k), leaning, next);
    o.darken(0.9);
    o
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Needs a graphics card, or `ZIPREEL_GPU=software` and a software driver.
    #[test]
    fn card_draws_the_same_and_can_be_lost() {
        let Some(id) = gpu::list().into_iter().next() else { return };
        let g = gpu::open(&id).unwrap();
        judge(&g).unwrap();
        let mut pic = Yuv::new(320, 240);
        pic.y.fill(90);
        g.lose();
        assert!(scene(&Some(g.clone()), &pic, 0.5, 640, 360).start().take().is_none());
        assert!(!g.ok());
        // The processor takes over without anybody noticing.
        let mut r = crate::render::Renderer::on(Some(g));
        assert_eq!(r.frame(&Project::default(), 0.0, 640, 360).w, 640);
    }

    #[test]
    fn an_unknown_card_is_refused() {
        assert!(gpu::open("nothing|Vulkan|").is_err());
    }
}
