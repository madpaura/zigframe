//! Export: drawing and encoding run side by side, sound is mixed as it goes.
use crate::audio::RATE;
use crate::media::*;
use crate::mixer::{self, Mixer};
use crate::project::Project;
use crate::render::Renderer;
use crossbeam_channel::bounded;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::time::Instant;

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub path: PathBuf,
    pub size: (usize, usize),
    pub fps: u32,
    /// 0 to 100.
    pub quality: u8,
    /// 0 fast, 1 normal, 2 careful: slower, with more detail kept for the same size.
    pub effort: u8,
    /// Largest allowed file, in megabytes.
    pub limit: Option<f64>,
    pub codec: Codec,
    /// Only this part of the timeline.
    pub part: Option<[f64; 2]>,
    /// Write the captions next to the video as well.
    pub srt: bool,
}
impl Settings {
    /// Start and length on the timeline.
    pub fn span(&self, p: &Project) -> (f64, f64) {
        let all = p.main_len();
        let [a, b] = self.part.unwrap_or([0.0, all]);
        let a = a.clamp(0.0, all);
        (a, (b.min(all) - a).max(0.0))
    }
    fn crf(&self) -> u32 {
        32 - (self.quality.min(100) as u32 * 16 + 50) / 100
    }
}
/// Frames on the graphics card at one time.
const AHEAD: u64 = 3;
const AUDIO: u32 = 320_000;
/// Exports are always MP4, whatever name was typed.
pub fn mp4(p: &Path) -> PathBuf {
    if p.extension().is_some_and(|e| e.eq_ignore_ascii_case("mp4")) {
        return p.to_path_buf();
    }
    let known = p.extension().is_some_and(|e| ["mov", "mkv", "avi", "webm", "m4v", "wmv"].contains(&e.to_string_lossy().to_lowercase().as_str()));
    if known { p.with_extension("mp4") } else { PathBuf::from(format!("{}.mp4", p.display())) }
}
#[derive(Default)]
pub struct Progress {
    /// Milliseconds a frame with the graphics card and with the processor, when both were tried.
    pub tried: std::sync::Mutex<Option<(f64, f64)>>,
    pub done: AtomicU64,
    pub total: AtomicU64,
    pub cancel: AtomicBool,
    /// The graphics card's encoder failed and the processor did the work.
    pub gave_up: AtomicBool,
}

/// Lets the graphics card and the processor take turns at the start of an export and keeps the faster one.
/// Only the whole job tells: a small card shares its power and memory with a processor that is busy encoding.
struct Race {
    /// How long the card and the processor took so far, and for how many frames.
    took: [(f64, u32); 2],
    /// The processor won.
    processor: bool,
    over: bool,
}
impl Race {
    /// Frames before it starts: the first ones prepare a lot.
    const WARM: u64 = 12;
    const LEG: u64 = 16;
    /// The first frames of a leg still carry work of the one before it.
    const SETTLE: u64 = 5;
    /// Card, processor, processor, card: whatever changes along the way touches both.
    const TURNS: [usize; 4] = [0, 1, 1, 0];
    const FRAMES: u64 = Self::WARM + Self::LEG * 4;
    fn new(run: bool) -> Self {
        Race { took: [(0.0, 0); 2], processor: false, over: !run }
    }
    /// Called before each frame with the time the last one took. True when the processor should draw this one.
    fn next(&mut self, n: u64, last: f64) -> bool {
        if self.over || n < Self::WARM {
            return self.processor;
        }
        let (leg, step) = ((n - Self::WARM) / Self::LEG, (n - Self::WARM) % Self::LEG);
        let before = if step == 0 { leg.checked_sub(1) } else { Some(leg) };
        if let Some(l) = before.filter(|_| step == 0 || step > Self::SETTLE) {
            let t = &mut self.took[Self::TURNS[l as usize]];
            *t = (t.0 + last, t.1 + 1);
        }
        if step == 0 && leg >= 2 {
            let (card, cpu) = self.each();
            // Half way through, only a clear result ends it.
            if leg == 4 || card > cpu * 1.5 || cpu > card * 1.5 {
                // When both are equally fast the card leaves the processor free for other programs.
                (self.over, self.processor) = (true, card > cpu * 1.03);
                return self.processor;
            }
        }
        Self::TURNS[leg as usize] == 1
    }
    /// Seconds a frame: card, processor.
    fn each(&self) -> (f64, f64) {
        let [a, b] = self.took.map(|t| t.0 / t.1.max(1) as f64);
        (a, b)
    }
}
/// The last result, for videos too short to try both.
static SLOW_CARD: AtomicBool = AtomicBool::new(false);

pub fn run(p: &Project, s: &Settings, prog: &Arc<Progress>) -> Res<f64> {
    let (_, len) = s.span(p);
    if len <= 0.0 {
        return Err("there is nothing to export".into());
    }
    let clock = Instant::now();
    let total = ((len * s.fps as f64).round() as u64).max(1);
    prog.total.store(total, Relaxed);
    if let Some(d) = s.path.parent() {
        std::fs::create_dir_all(d).map_err(|e| format!("cannot write there: {e}"))?;
    }
    // Written next to the target and renamed at the end, so a half export never replaces a good one.
    let path = mp4(&s.path);
    let part = path.with_extension("part.mp4");
    let make = |s: &Settings| match s.limit {
        None => encode(p, s, prog, total, &part, None),
        Some(mb) => within(p, s, prog, total, &part, mb, len),
    };
    let mut r = make(s);
    // A graphics card can start well and still give up on the way. The processor always can.
    if r.is_err() && s.codec.is_gpu() && !prog.cancel.load(Relaxed) {
        prog.done.store(0, Relaxed);
        prog.gave_up.store(true, Relaxed);
        r = make(&Settings { codec: Codec::cpu_for(s.codec.format()), ..s.clone() });
    }
    if r.is_err() || prog.cancel.load(Relaxed) {
        let _ = std::fs::remove_file(&part);
        r?;
        return Err("cancelled".into());
    }
    std::fs::rename(&part, &path).map_err(|e| format!("cannot write {}: {e}", path.display()))?;
    if s.srt {
        std::fs::write(path.with_extension("srt"), crate::captions::srt(p, s.part)).map_err(|e| format!("the video is ready, but not its captions: {e}"))?;
    }
    Ok(clock.elapsed().as_secs_f64())
}

/// Encodes to fit a file size. Rate control is only roughly right, so an oversized result is redone smaller.
fn within(p: &Project, s: &Settings, prog: &Arc<Progress>, total: u64, part: &Path, mb: f64, len: f64) -> Res<()> {
    let room = mb * 8e6 * 0.98;
    // Sound first, but never more than a fifth of a tight budget.
    let audio = (room / len * 0.2).clamp(64_000.0, 192_000.0);
    let least = s.size.0 as f64 * s.size.1 as f64 * s.fps as f64 * 0.004;
    let mut video = room / len - audio;
    if video < least {
        return Err(format!("{mb:.0} MB is too small for this length. Use at least {:.0} MB, or a smaller picture size", ((least + audio) * len / 8e6 / 0.98).ceil()));
    }
    for _ in 0..4 {
        prog.done.store(0, Relaxed);
        encode(p, s, prog, total, part, Some((video as u64, audio as u32)))?;
        let got = std::fs::metadata(part).map(|m| m.len() as f64 / 1e6).unwrap_or(0.0);
        if got <= mb || prog.cancel.load(Relaxed) {
            return Ok(());
        }
        video *= mb / got * 0.96;
    }
    Err(format!("could not get the video under {mb:.0} MB. Try a smaller picture size"))
}

/// Guesses the file size in megabytes by encoding a few short samples.
pub fn estimate(p: &Project, s: &Settings, cancel: &AtomicBool) -> Res<f64> {
    let (start, len) = s.span(p);
    let tmp = std::env::temp_dir().join(format!("zigframe-size-{}-{:?}.mp4", std::process::id(), std::thread::current().id()));
    let r = (|| {
        let mut enc = Encoder::open(&tmp, &EncOpts { w: s.size.0, h: s.size.1, fps: s.fps, realtime: false, crf: s.crf(), effort: s.effort, bitrate: None, audio: None, codec: &s.codec })?;
        let mut r = Renderer::new(true);
        // Whole keyframe intervals, spread over the video.
        let (part, n) = (2.0, if len > 8.0 { 3 } else { 1 });
        let each = if n == 1 { len.min(8.0) } else { part };
        let mut k = 0;
        for i in 0..n {
            let from = start + if n == 1 { 0.0 } else { (len - each) * (i as f64 + 0.5) / n as f64 };
            for f in 0..(each * s.fps as f64) as u64 {
                if cancel.load(Relaxed) {
                    return Err("cancelled".to_string());
                }
                enc.video(&r.frame(p, from + f as f64 / s.fps as f64, s.size.0, s.size.1), k)?;
                k += 1;
            }
        }
        enc.finish()?;
        let bytes = std::fs::metadata(&tmp).map_err(|e| e.to_string())?.len() as f64;
        Ok((bytes * len * s.fps as f64 / k.max(1) as f64 + AUDIO as f64 / 8.0 * len) / 1e6)
    })();
    let _ = std::fs::remove_file(&tmp);
    r
}

fn encode(p: &Project, s: &Settings, prog: &Arc<Progress>, total: u64, part: &Path, rate: Option<(u64, u32)>) -> Res<()> {
    let (w, h) = s.size;
    let open = |c: &Codec| Encoder::open(part, &EncOpts { w, h, fps: s.fps, realtime: false, crf: s.crf(), effort: s.effort, bitrate: rate.map(|r| r.0), audio: Some(rate.map_or(AUDIO, |r| r.1)), codec: c });
    let mut enc = open(&s.codec).or_else(|e| if s.codec.is_gpu() { open(&Codec::cpu_for(s.codec.format())) } else { Err(e) })?;
    let from = s.span(p).0;
    let (tx, rx) = bounded::<Yuv>(8);
    std::thread::scope(|sc| {
        // Loudness is measured while the first frames are already being drawn.
        let gain = sc.spawn(|| {
            mixer::warm(p);
            if p.mix.loudness { mixer::loudness_gain(p, &|| prog.cancel.load(Relaxed)) } else { 1.0 }
        });
        sc.spawn(move || {
            let mut r = Renderer::new(true);
            let card = crate::gpu::get().is_some();
            let mut race = Race::new(card && total >= Race::FRAMES * 3 / 2);
            race.processor = card && race.over && SLOW_CARD.load(Relaxed);
            let (mut clock, racing) = (Instant::now(), !race.over);
            // A graphics card works on some frames while the next ones are being prepared.
            let mut wait = std::collections::VecDeque::new();
            let at = |n: u64| from + n as f64 / s.fps as f64;
            for n in 0..total + AHEAD {
                if prog.cancel.load(Relaxed) {
                    break;
                }
                if n < total {
                    let was = race.over;
                    r.choose(race.next(n, clock.elapsed().as_secs_f64()));
                    clock = Instant::now();
                    if racing && race.over && !was {
                        SLOW_CARD.store(race.processor, Relaxed);
                        let (a, b) = race.each();
                        *prog.tried.lock().unwrap() = Some((a * 1000.0, b * 1000.0));
                    }
                    wait.push_back((n, r.start(p, at(n), w, h)));
                }
                if n >= AHEAD {
                    let Some((n, shot)) = wait.pop_front() else { break };
                    // A frame the graphics card has lost is drawn again.
                    if tx.send(shot.take().unwrap_or_else(|| r.frame(p, at(n), w, h))).is_err() {
                        break;
                    }
                }
            }
        });
        let mut mix = Mixer::new();
        mix.gain = gain.join().map_err(|_| "sound analysis failed".to_string())?;
        let first = (from * RATE as f64) as i64;
        let mut at = first;
        let mut buf = vec![];
        for (n, f) in rx.iter().enumerate() {
            if prog.cancel.load(Relaxed) {
                break;
            }
            enc.video(&f, n as i64)?;
            let end = first + (n as i64 + 1) * RATE as i64 / s.fps as i64;
            buf.resize((end - at) as usize * 2, 0.0);
            mix.render(p, at, &mut buf);
            enc.audio(&buf)?;
            at = end;
            prog.done.store(n as u64 + 1, Relaxed);
        }
        drop(rx);
        enc.finish()
    })
}

/// One frame as a picture, for thumbnails.
pub fn still(p: &Project, t: f64, size: (usize, usize), path: &Path) -> Res<()> {
    let f = Renderer::new(true).frame(p, t, size.0, size.1);
    let rgb: Vec<u8> = f.to_rgba().chunks_exact(4).flat_map(|c| [c[0], c[1], c[2]]).collect();
    image::save_buffer(path, &rgb, f.w as u32, f.h as u32, image::ColorType::Rgb8).map_err(|e| format!("cannot save the picture: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs a race in which a frame takes this long on the card and on the processor. Returns the winner and the frames it took.
    fn race(card: f64, cpu: f64) -> (bool, u64) {
        let mut r = Race::new(true);
        let mut last = 0.0;
        for n in 0..1000 {
            let p = r.next(n, last);
            if r.over {
                return (p, n);
            }
            last = if p { cpu } else { card };
        }
        panic!("never ends");
    }
    #[test]
    fn the_faster_side_draws() {
        assert_eq!(race(0.03, 0.02).0, true);
        assert_eq!(race(0.02, 0.03).0, false);
        assert_eq!(race(0.02, 0.02).0, false);
        // Close calls take the whole race, clear ones half of it.
        assert_eq!(race(0.022, 0.02), (true, Race::FRAMES));
        assert!(race(0.05, 0.02).1 < Race::FRAMES);
        let mut none = Race::new(false);
        assert!((0..500).all(|n| !none.next(n, 0.1)));
    }
}
