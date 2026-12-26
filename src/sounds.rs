//! Sounds made by calculation: the click under the pointer, a small library, and echo removal.
use crate::audio::RATE;
use crate::media::Res;
use rayon::prelude::*;
use std::path::Path;
use std::sync::OnceLock;

const R: f32 = RATE as f32;
const TAU: f32 = std::f32::consts::TAU;

/// The same noise every time.
fn noise(seed: u32) -> impl FnMut() -> f32 {
    let mut s = seed | 1;
    move || {
        s ^= s << 13;
        s ^= s >> 17;
        s ^= s << 5;
        s as f32 / u32::MAX as f32 * 2.0 - 1.0
    }
}
/// A mouse button going down.
pub fn click() -> &'static [f32] {
    static S: OnceLock<Vec<f32>> = OnceLock::new();
    S.get_or_init(|| {
        let mut n = noise(77);
        let mut low = 0.0;
        (0..(0.05 * R) as usize)
            .map(|i| {
                let t = i as f32 / R;
                low += (n() - low) * 0.55;
                let tick = low * (-t * 420.0).exp() * 0.9 + (TAU * 2100.0 * t).sin() * (-t * 300.0).exp() * 0.35;
                let u = t - 0.018;
                tick + if u > 0.0 { low * (-u * 700.0).exp() * 0.35 } else { 0.0 }
            })
            .collect()
    })
}

pub const LIBRARY: [&str; 8] = ["Whoosh", "Swipe", "Pop", "Ding", "Success", "Error", "Rise", "Thump"];

fn make(name: &str) -> Vec<[f32; 2]> {
    let len = match name {
        "Whoosh" => 0.8,
        "Swipe" => 0.35,
        "Pop" => 0.16,
        "Ding" => 1.8,
        "Success" => 1.5,
        "Error" => 0.6,
        "Rise" => 2.0,
        _ => 0.7,
    };
    let bell = |t: f32, f: f32, fade: f32| if t < 0.0 { 0.0 } else { ((TAU * f * t).sin() + 0.5 * (TAU * f * 2.0 * t).sin() * (-t * 3.0).exp() + 0.25 * (TAU * f * 3.01 * t).sin() * (-t * 6.0).exp()) * (-t * fade).exp() * (t * 900.0).min(1.0) };
    let mut n = noise(name.len() as u32 * 7919 + name.as_bytes()[0] as u32);
    // A filter that sweeps through noise makes wind.
    let (mut a, mut b) = (0.0f32, 0.0f32);
    let mut turn = 0.0f32;
    let count = (len * R) as usize;
    (0..count)
        .map(|i| {
            let t = i as f32 / R;
            let k = t / len;
            let mut wind = |f: f32, q: f32| {
                let w = 2.0 * (std::f32::consts::PI * f / R).sin();
                let x = n();
                a += w * b;
                b += w * (x - a - q * b);
                b
            };
            let v = match name {
                "Whoosh" => wind(300.0 + 2600.0 * (std::f32::consts::PI * k).sin(), 0.5) * (std::f32::consts::PI * k).sin().powi(2) * 0.9,
                "Swipe" => wind(900.0 + 4200.0 * k, 0.6) * (1.0 - k).powi(2) * (k * 12.0).min(1.0) * 0.9,
                "Rise" => {
                    turn += TAU * (180.0 + 700.0 * k * k) / R;
                    (wind(400.0 + 5000.0 * k * k, 0.4) * 0.5 + turn.sin() * 0.25) * k * k * ((1.0 - k) * 40.0).min(1.0)
                }
                "Pop" => {
                    turn += TAU * (900.0 - 2200.0 * t).max(300.0) / R;
                    turn.sin() * (-t * 38.0).exp() * (t * 1500.0).min(1.0) * 0.8
                }
                "Ding" => bell(t, 1318.5, 3.2) * 0.45,
                "Success" => (bell(t, 659.3, 4.0) + bell(t - 0.12, 830.6, 4.0) + bell(t - 0.24, 987.8, 3.2)) * 0.3,
                "Error" => (bell(t, 311.1, 8.0) + bell(t - 0.17, 233.1, 7.0)) * 0.5,
                _ => {
                    turn += TAU * (45.0 + 90.0 * (-t * 18.0).exp()) / R;
                    turn.sin() * (-t * 6.0).exp() * 0.9
                }
            };
            let v = v * ((count - i) as f32 / 400.0).min(1.0);
            // Wind passes from left to right.
            let side = if matches!(name, "Whoosh" | "Swipe") { (k - 0.5) * 0.7 } else { 0.0 };
            [v * (1.0 - side), v * (1.0 + side)]
        })
        .collect()
}
fn save(path: &Path, frames: &[[f32; 2]]) -> Res<()> {
    let mut all = crate::record::wav_header(frames.len() as u64 * 4).to_vec();
    all.reserve(frames.len() * 4);
    for v in frames.iter().flatten() {
        all.extend_from_slice(&((v.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes());
    }
    let tmp = path.with_extension("part");
    std::fs::write(&tmp, all).and_then(|_| std::fs::rename(&tmp, path)).map_err(|e| format!("cannot write the sound: {e}"))
}
/// Writes a sound from the library. Returns its length.
pub fn write(name: &str, path: &Path) -> Res<f64> {
    let v = make(name);
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
    }
    save(path, &v)?;
    Ok(v.len() as f64 / RATE as f64)
}

// ---- echo ------------------------------------------------------------------

const N: usize = 2048;
const HOP: usize = N / 4;

/// In-place Fourier transform of (real, imaginary) pairs.
fn fft(v: &mut [(f32, f32)], back: bool) {
    let n = v.len();
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j |= bit;
        if i < j {
            v.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= n {
        let ang = TAU as f64 / len as f64 * if back { 1.0 } else { -1.0 };
        let turn: Vec<(f32, f32)> = (0..len / 2).map(|k| ((ang * k as f64).cos() as f32, (ang * k as f64).sin() as f32)).collect();
        for part in v.chunks_mut(len) {
            let (a, b) = part.split_at_mut(len / 2);
            for ((x, y), w) in a.iter_mut().zip(b).zip(&turn) {
                let t = (y.0 * w.0 - y.1 * w.1, y.0 * w.1 + y.1 * w.0);
                *y = (x.0 - t.0, x.1 - t.1);
                *x = (x.0 + t.0, x.1 + t.1);
            }
        }
        len <<= 1;
    }
}

/// Takes the ringing of the room off a voice: what still sounds a moment after it was said is turned down.
pub fn dry(input: &Path, output: &Path) -> Res<()> {
    let w = crate::wave::get(input).ok_or("cannot read the sound")?;
    let total = w.len();
    let win: Vec<f32> = (0..N).map(|i| (0.5 - 0.5 * (TAU * i as f32 / N as f32).cos()).sqrt()).collect();
    // Independent stretches, each started a little early so the estimate has settled.
    let (part, early) = (HOP * 2800, HOP * 120);
    let parts: Vec<Vec<f32>> = (0..total.div_ceil(part))
        .into_par_iter()
        .map(|p| {
            let from = (p * part) as i64 - early as i64;
            let len = early + part;
            let mut out = vec![0f32; len + N];
            // Late sound is what was there two to four steps ago, fading by the room.
            let late = 4;
            let mut old = vec![vec![0f32; N / 2 + 1]; late];
            let mut tail = vec![0f32; N / 2 + 1];
            let mut gain = vec![1f32; N / 2 + 1];
            let mut b = vec![(0f32, 0f32); N];
            for f in 0..len / HOP {
                for (i, v) in b.iter_mut().enumerate() {
                    let s = w.at(from + (f * HOP + i) as i64);
                    *v = ((s[0] + s[1]) * 0.5 * win[i], 0.0);
                }
                fft(&mut b, false);
                let past = &old[f % late];
                let now: Vec<f32> = b[..=N / 2].iter().map(|c| c.0 * c.0 + c.1 * c.1).collect();
                for k in 0..=N / 2 {
                    tail[k] = (tail[k] * 0.86).max(past[k] * 0.32);
                    let want = (1.0 - tail[k] / (now[k] + 1e-9)).clamp(0.0, 1.0).sqrt().max(0.12);
                    // Quick to open for a new sound, slower to close.
                    gain[k] += (want - gain[k]) * if want > gain[k] { 0.8 } else { 0.45 };
                }
                old[f % late] = now;
                for k in 0..=N / 2 {
                    // Neighbours together, or single tones warble.
                    let (a, c) = (gain[k.max(1) - 1], gain[(k + 1).min(N / 2)]);
                    let g = (a + 2.0 * gain[k] + c) / 4.0;
                    b[k] = (b[k].0 * g, b[k].1 * g);
                    if k > 0 && k < N / 2 {
                        b[N - k] = (b[k].0, -b[k].1);
                    }
                }
                fft(&mut b, true);
                for i in 0..N {
                    out[f * HOP + i] += b[i].0 * win[i] / N as f32 / 2.0;
                }
            }
            out[early..early + part].to_vec()
        })
        .collect();
    let all: Vec<[f32; 2]> = parts.into_iter().flatten().take(total).map(|v| [v, v]).collect();
    save(output, &all)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn echo_goes_and_voice_stays() {
        let d = std::env::temp_dir().join(format!("zr-dry-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        // Short bursts, each followed by a fading room.
        let mut n = noise(5);
        let len = RATE as usize * 3;
        let clean: Vec<f32> = (0..len).map(|i| { let t = (i as f32 / R) % 0.75; if t < 0.12 { (TAU * 400.0 * t).sin() * 0.4 } else { 0.0 } }).collect();
        let mut wet = clean.clone();
        let room: Vec<(usize, f32)> = (0..160).map(|k| (2400 + k * 180, n() * 0.12 * (-(k as f32) / 55.0).exp())).collect();
        for (i, v) in clean.iter().enumerate().filter(|v| *v.1 != 0.0) {
            for (at, g) in &room {
                if i + at < len {
                    wet[i + at] += v * g;
                }
            }
        }
        save(&d.join("a.wav"), &wet.iter().map(|v| [*v; 2]).collect::<Vec<_>>()).unwrap();
        dry(&d.join("a.wav"), &d.join("b.wav")).unwrap();
        let w = crate::wave::get(&d.join("b.wav")).unwrap();
        let power = |a: f32, b: f32, f: &dyn Fn(usize) -> f32| ((a * R) as usize..(b * R) as usize).map(|i| f(i).powi(2)).sum::<f32>();
        let (dry_v, dry_e) = (power(1.5, 1.62, &|i| w.at(i as i64)[0]), power(1.75, 2.2, &|i| w.at(i as i64)[0]));
        let (wet_v, wet_e) = (power(1.5, 1.62, &|i| wet[i]), power(1.75, 2.2, &|i| wet[i]));
        assert!(dry_v > wet_v * 0.7, "voice kept: {dry_v} of {wet_v}");
        assert!(dry_e < wet_e * 0.35, "echo reduced: {dry_e} of {wet_e}");
        std::fs::remove_dir_all(d).unwrap();
    }
}
