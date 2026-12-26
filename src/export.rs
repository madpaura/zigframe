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

#[derive(Clone, Debug)]
pub struct Settings {
    pub path: PathBuf,
    pub size: (usize, usize),
    pub fps: u32,
    pub quality: u8,
    pub codec: Codec,
}
#[derive(Default)]
pub struct Progress {
    pub done: AtomicU64,
    pub total: AtomicU64,
    pub cancel: AtomicBool,
}

pub fn run(p: &Project, s: &Settings, prog: &Arc<Progress>) -> Res<f64> {
    let len = p.main_len();
    if len <= 0.0 {
        return Err("the timeline is empty".into());
    }
    let clock = Instant::now();
    let total = ((len * s.fps as f64).round() as u64).max(1);
    prog.total.store(total, Relaxed);
    if let Some(d) = s.path.parent() {
        std::fs::create_dir_all(d).map_err(|e| format!("cannot write there: {e}"))?;
    }
    // Written next to the target and renamed at the end, so a half export never replaces a good one.
    let ext = s.path.extension().map(|e| e.to_string_lossy().into_owned()).unwrap_or("mp4".into());
    let part = s.path.with_extension(format!("part.{ext}"));
    let r = encode(p, s, prog, total, &part);
    if r.is_err() || prog.cancel.load(Relaxed) {
        let _ = std::fs::remove_file(&part);
        r?;
        return Err("cancelled".into());
    }
    std::fs::rename(&part, &s.path).map_err(|e| format!("cannot write {}: {e}", s.path.display()))?;
    Ok(clock.elapsed().as_secs_f64())
}

fn encode(p: &Project, s: &Settings, prog: &Arc<Progress>, total: u64, part: &Path) -> Res<()> {
    let (w, h) = s.size;
    let open = |c: &Codec| Encoder::open(part, &EncOpts { w, h, fps: s.fps, realtime: false, quality: s.quality, audio: true, codec: c });
    let mut enc = open(&s.codec).or_else(|e| if s.codec.is_gpu() { open(&Codec::cpu()) } else { Err(e) })?;
    let (tx, rx) = bounded::<Yuv>(8);
    std::thread::scope(|sc| {
        // Loudness is measured while the first frames are already being drawn.
        let gain = sc.spawn(|| {
            mixer::warm(p);
            if p.mix.loudness { mixer::loudness_gain(p, &|| prog.cancel.load(Relaxed)) } else { 1.0 }
        });
        sc.spawn(move || {
            let mut r = Renderer::new(true);
            for n in 0..total {
                if prog.cancel.load(Relaxed) || tx.send(r.frame(p, n as f64 / s.fps as f64, w, h)).is_err() {
                    break;
                }
            }
        });
        let mut mix = Mixer::new();
        mix.gain = gain.join().map_err(|_| "sound analysis failed".to_string())?;
        let mut at = 0i64;
        let mut buf = vec![];
        for (n, f) in rx.iter().enumerate() {
            if prog.cancel.load(Relaxed) {
                break;
            }
            enc.video(&f, n as i64)?;
            let end = (n as i64 + 1) * RATE as i64 / s.fps as i64;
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
