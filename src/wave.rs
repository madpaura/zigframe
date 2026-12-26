//! Sound files on disk, memory-mapped, with peaks for waveforms and pause detection.
use crate::audio::RATE;
use crate::media::Res;
use rayon::prelude::*;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

/// Peaks per second.
pub const PPS: usize = 100;
const STEP: usize = RATE as usize / PPS;

pub struct Wave {
    map: memmap2::Mmap,
    frames: usize,
    peaks: OnceLock<Vec<u8>>,
}
impl Wave {
    fn open(p: &Path) -> std::io::Result<Wave> {
        let f = std::fs::File::open(p)?;
        // SAFETY: Zipreel never truncates a sound file once it is in a project.
        let map = unsafe { memmap2::Mmap::map(&f)? };
        if map.len() < 44 {
            return Err(std::io::ErrorKind::UnexpectedEof.into());
        }
        let frames = (map.len() - 44) / 4;
        Ok(Wave { map, frames, peaks: OnceLock::new() })
    }
    pub fn frames(&self) -> usize {
        self.frames
    }
    #[inline]
    pub fn at(&self, i: i64) -> [f32; 2] {
        if i < 0 || i as usize >= self.frames {
            return [0.0; 2];
        }
        let b = &self.map[44 + i as usize * 4..][..4];
        [i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0, i16::from_le_bytes([b[2], b[3]]) as f32 / 32768.0]
    }
    /// Square-root scaled, so quiet speech is still visible.
    pub fn peaks(&self) -> &[u8] {
        self.peaks.get_or_init(|| {
            self.map[44..44 + self.frames * 4]
                .par_chunks(STEP * 4)
                .map(|c| {
                    let m = c.chunks_exact(2).fold(0u16, |m, b| m.max(i16::from_le_bytes([b[0], b[1]]).unsigned_abs()));
                    ((m as f32 / 32768.0).sqrt() * 255.0) as u8
                })
                .collect()
        })
    }
    pub fn peaks_ready(&self) -> Option<&[u8]> {
        self.peaks.get().map(|v| v.as_slice())
    }
}

type Store = Mutex<HashMap<PathBuf, Option<Arc<Wave>>>>;
fn store() -> &'static Store {
    static S: OnceLock<Store> = OnceLock::new();
    S.get_or_init(Default::default)
}
/// Opens (or reuses) a sound file and works out its peaks in the background.
pub fn get(p: &Path) -> Option<Arc<Wave>> {
    if let Some(w) = store().lock().unwrap().get(p) {
        return w.clone();
    }
    let w = Wave::open(p).ok().map(Arc::new);
    if let Some(w) = w.clone() {
        std::thread::spawn(move || drop(w.peaks().len()));
    }
    store().lock().unwrap().insert(p.to_path_buf(), w.clone());
    w
}

/// Removes steady background noise from speech. Writes a new file next to the original.
pub fn denoise(input: &Path, output: &Path) -> Res<()> {
    use nnnoiseless::DenoiseState;
    const F: usize = DenoiseState::FRAME_SIZE;
    let w = Wave::open(input).map_err(|e| e.to_string())?;
    let total = w.frames.div_ceil(F);
    // Independent stretches, each warmed up on the second before it.
    let (part, warm) = (100 * 30, 100);
    let mut out = vec![0u8; total * F * 4];
    out.par_chunks_mut(part * F * 4).enumerate().for_each(|(i, o)| {
        let mut st = DenoiseState::new();
        let (mut a, mut b) = ([0f32; F], [0f32; F]);
        let first = i * part;
        // RNNoise answers one frame late.
        for f in first.saturating_sub(warm)..first + o.len() / (F * 4) + 1 {
            for (k, s) in a.iter_mut().enumerate() {
                let [l, r] = w.at((f * F + k) as i64);
                *s = (l + r) * 0.5 * 32768.0;
            }
            st.process_frame(&mut b, &a);
            if f > first {
                for (c, s) in o[(f - first - 1) * F * 4..][..F * 4].chunks_exact_mut(4).zip(&b) {
                    let v = (s.clamp(-32768.0, 32767.0) as i16).to_le_bytes();
                    c[..2].copy_from_slice(&v);
                    c[2..].copy_from_slice(&v);
                }
            }
        }
    });
    let tmp = output.with_extension("part");
    let mut all = crate::record::wav_header(w.frames as u64 * 4).to_vec();
    all.extend_from_slice(&out[..w.frames * 4]);
    std::fs::write(&tmp, all).and_then(|_| std::fs::rename(&tmp, output)).map_err(|e| format!("cannot write cleaned sound: {e}"))
}

/// Quiet stretches in seconds, already shrunk by `keep` on both sides.
pub fn pauses(peaks: &[u8], sensitivity: f32, min_len: f64, keep: f64) -> Vec<(f64, f64)> {
    if peaks.is_empty() {
        return vec![];
    }
    // Judge "quiet" against this recording's own speech level.
    let mut s = peaks.to_vec();
    s.sort_unstable();
    let loud = s[s.len() * 95 / 100] as f32 / 255.0;
    let floor = s[s.len() * 10 / 100] as f32 / 255.0;
    let limit = (floor + (loud - floor) * (0.08 + 0.34 * sensitivity)).max(0.03);
    let mut v = vec![];
    let mut from: Option<usize> = Some(0);
    let mut blip = 0;
    for (i, &p) in peaks.iter().chain(&[255u8; 4]).enumerate() {
        if p as f32 / 255.0 > limit {
            blip += 1;
            // Clicks shorter than 30 ms do not count as speech.
            if blip >= 3 {
                if let Some(a) = from.take() {
                    let (a, b) = (a as f64 / PPS as f64, (i + 1 - blip) as f64 / PPS as f64);
                    let (x, y) = (if a > 0.0 { a + keep } else { 0.0 }, if i + 1 - blip >= peaks.len() { b } else { b - keep });
                    if b - a >= min_len && y - x > 0.05 {
                        v.push((x, y));
                    }
                }
            }
        } else {
            if blip >= 3 || from.is_none() {
                from = Some(i);
            }
            blip = 0;
        }
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn finds_pauses() {
        let mut p = vec![5u8; 100];
        p.extend(vec![180; 200]);
        p.extend(vec![6; 150]);
        p.push(200); // a click
        p.extend(vec![6; 50]);
        p.extend(vec![170; 100]);
        p.extend(vec![6; 20]);
        p.extend(vec![170; 100]);
        let v = pauses(&p, 0.5, 0.6, 0.1);
        assert_eq!(v.len(), 2, "{v:?}");
        assert!((v[0].0, v[0].1) == (0.0, 0.9) && (v[1].0 - 3.1).abs() < 0.02 && (v[1].1 - 4.91).abs() < 0.02, "{v:?}");
    }
}
