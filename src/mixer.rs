//! Turns the project into sound, any stretch at a time.
use crate::audio::RATE;
use crate::project::*;
use crate::wave::{self, PPS, Wave};
use std::collections::HashMap;
use std::sync::Arc;

const R: f64 = RATE as f64;

/// Pitch-preserving speed change (WSOLA).
#[derive(Default)]
struct Stretch {
    shift: HashMap<i64, i64>,
}
impl Stretch {
    const H: i64 = 960;
    /// `gone` tells how much of the recording passes in so many seconds of the clip.
    fn place(k: i64, gone: &dyn Fn(f64) -> f64) -> i64 {
        (gone((k * Self::H) as f64 / R) * R) as i64
    }
    fn src(&self, k: i64, gone: &dyn Fn(f64) -> f64) -> i64 {
        Self::place(k, gone) + self.shift.get(&k).copied().unwrap_or(0)
    }
    fn align(&mut self, k: i64, gone: &dyn Fn(f64) -> f64, w: &Wave, base: i64) {
        if self.shift.contains_key(&k) {
            return;
        }
        let mut best = 0;
        if self.shift.contains_key(&(k - 1)) {
            let mono = |i: i64| {
                let s = w.at(base + i);
                s[0] + s[1]
            };
            let want = self.src(k - 1, gone) + Self::H;
            let near = Self::place(k, gone);
            let target: Vec<f32> = (0..Self::H / 8).map(|i| mono(want + i * 8)).collect();
            let score = |d: i64| {
                let (mut dot, mut e) = (0f32, 1e-6f32);
                for (i, t) in target.iter().enumerate() {
                    let s = mono(near + d + i as i64 * 8);
                    dot += s * t;
                    e += s * s;
                }
                dot / e.sqrt()
            };
            let pick = |it: &mut dyn Iterator<Item = i64>| it.map(|d| (score(d), d)).max_by(|a, b| a.0.total_cmp(&b.0)).unwrap().1;
            best = pick(&mut (-480..=480).step_by(6));
            best = pick(&mut (best - 5..=best + 5));
        }
        if self.shift.len() > 4096 {
            self.shift.retain(|&j, _| (j - k).abs() < 64);
        }
        self.shift.insert(k, best);
    }
    /// Output sample i of the stretched clip whose source starts at `base`.
    fn fill(&mut self, i0: i64, gone: &dyn Fn(f64) -> f64, w: &Wave, base: i64, gain: f32, out: &mut [f32]) {
        for (n, o) in out.chunks_exact_mut(2).enumerate() {
            let i = i0 + n as i64;
            let (k, r) = (i.div_euclid(Self::H), i.rem_euclid(Self::H));
            if n == 0 || r == 0 {
                self.align(k - 1, gone, w, base);
                self.align(k, gone, w, base);
            }
            let f = 0.5 - 0.5 * (std::f32::consts::PI * r as f32 / Self::H as f32).cos();
            let (a, b) = (w.at(base + self.src(k - 1, gone) + Self::H + r), w.at(base + self.src(k, gone) + r));
            o[0] += (a[0] * (1.0 - f) + b[0] * f) * gain;
            o[1] += (a[1] * (1.0 - f) + b[1] * f) * gain;
        }
    }
}

/// A gentle filter for one band, in stereo.
#[derive(Clone, Copy, Default)]
struct Band {
    c: [f32; 5],
    s: [[f32; 2]; 2],
}
impl Band {
    /// `kind` 0 lifts everything below `f`, 1 a hill around it, 2 everything above.
    fn new(kind: usize, f: f64, db: f32, old: &Band) -> Band {
        let a = 10f64.powf(db as f64 / 40.0);
        let w = std::f64::consts::TAU * f / R;
        let (sn, cs) = w.sin_cos();
        let (al, q) = (sn / 2.0 * 2f64.sqrt(), 0.8);
        let r = 2.0 * a.sqrt() * al;
        let (b, d) = match kind {
            0 => ([a * ((a + 1.0) - (a - 1.0) * cs + r), 2.0 * a * ((a - 1.0) - (a + 1.0) * cs), a * ((a + 1.0) - (a - 1.0) * cs - r)], [(a + 1.0) + (a - 1.0) * cs + r, -2.0 * ((a - 1.0) + (a + 1.0) * cs), (a + 1.0) + (a - 1.0) * cs - r]),
            1 => {
                let al = sn / (2.0 * q);
                ([1.0 + al * a, -2.0 * cs, 1.0 - al * a], [1.0 + al / a, -2.0 * cs, 1.0 - al / a])
            }
            _ => ([a * ((a + 1.0) + (a - 1.0) * cs + r), -2.0 * a * ((a - 1.0) + (a + 1.0) * cs), a * ((a + 1.0) + (a - 1.0) * cs - r)], [(a + 1.0) - (a - 1.0) * cs + r, 2.0 * ((a - 1.0) - (a + 1.0) * cs), (a + 1.0) - (a - 1.0) * cs - r]),
        };
        Band { c: [b[0] / d[0], b[1] / d[0], b[2] / d[0], d[1] / d[0], d[2] / d[0]].map(|v| v as f32), s: old.s }
    }
    fn run(&mut self, x: f32, ch: usize) -> f32 {
        let (c, s) = (&self.c, &mut self.s[ch]);
        let y = c[0] * x + s[0];
        s[0] = c[1] * x - c[3] * y + s[1];
        s[1] = c[2] * x - c[4] * y;
        y
    }
}

pub struct Mixer {
    stretch: HashMap<(Id, bool), (u64, Stretch)>,
    duck: f32,
    next: i64,
    /// Extra gain for the whole mix.
    pub gain: f32,
    limit: f32,
    bands: [Band; 3],
    /// How loud the voice has been just now.
    loud: f32,
}
impl Mixer {
    pub fn new() -> Self {
        Mixer { stretch: HashMap::new(), duck: 1.0, next: i64::MIN, gain: 1.0, limit: 1.0, bands: Default::default(), loud: 0.0 }
    }
    fn mic<'a>(p: &Project, m: &'a Media) -> Option<&'a std::path::PathBuf> {
        if let Some(f) = m.mic_dry.as_ref().filter(|_| p.mix.echo) {
            return Some(f);
        }
        if p.mix.denoise { m.mic_clean.as_ref().or(m.mic.as_ref()) } else { m.mic.as_ref() }
    }
    /// Someone is talking around timeline time t.
    fn speech(p: &Project, t: f64) -> bool {
        // A voice recorded in the editor.
        for o in p.overlays.iter().filter(|o| t >= o.start && t < o.end()) {
            if let Kind::Audio { media, src_in, .. } = o.kind {
                if let Some(pk) = p.media(media).filter(|m| m.mic.is_some()).and_then(|m| Self::mic(p, m)).and_then(|f| wave::get(f)).as_ref().and_then(|w| w.peaks_ready()) {
                    let at = ((src_in + t - o.start) * PPS as f64) as usize;
                    if pk[at.saturating_sub(5).min(pk.len())..(at + 25).min(pk.len())].iter().any(|&v| v > 55) {
                        return true;
                    }
                }
            }
        }
        let Some((i, s)) = p.clip_at(t) else { return false };
        let c = &p.clips[i];
        if c.muted || t >= s + c.len() {
            return false;
        }
        let Some(m) = p.media(c.media) else { return false };
        // An imported video's own sound counts as the voice.
        let Some(w) = Self::mic(p, m).or(m.system.as_ref()).and_then(|f| wave::get(f)) else { return false };
        let Some(pk) = w.peaks_ready() else { return false };
        let at = (c.src(t - s) * PPS as f64) as usize;
        pk[at.saturating_sub(5).min(pk.len())..(at + 25).min(pk.len())].iter().any(|&v| v > 55) // about -27 dB
    }

    /// Mix `out.len()/2` frames starting at frame `at`.
    pub fn render(&mut self, p: &Project, at: i64, out: &mut [f32]) {
        out.fill(0.0);
        let n = out.len() as i64 / 2;
        let (t0, t1) = (at as f64 / R, (at + n) as f64 / R);
        let seq = self.next == at;
        self.next = at + n;

        let mut voice = vec![0f32; out.len()];
        let count = p.clips.len();
        let mut s = 0.0;
        for (ci, c) in p.clips.iter().enumerate() {
            let (a, b) = (s, s + c.len());
            s = b;
            if b <= t0 || a >= t1 || c.frozen() {
                continue;
            }
            let Some(m) = p.media(c.media) else { continue };
            let (fa, fb) = ((a * R).round() as i64, (b * R).round() as i64);
            let (x0, x1) = (fa.max(at), fb.min(at + n));
            if x1 <= x0 {
                continue;
            }
            let joins = |l: &Clip, r: &Clip| l.media == r.media && (l.rate(l.len()) - r.speed).abs() < 1e-6 && (l.src_out - r.src_in).abs() < 1e-4;
            let soft_in = ci == 0 || !joins(&p.clips[ci - 1], c);
            let soft_out = ci + 1 == count || !joins(c, &p.clips[ci + 1]);
            let base = (c.src_in * R).round() as i64;
            for (is_mic, file, g) in if c.muted { vec![] } else { vec![(true, Self::mic(p, m), p.mix.mic), (false, m.system.as_ref(), p.mix.system)] } {
                let Some(w) = file.and_then(|f| wave::get(f)) else { continue };
                let g = g * c.volume;
                if g <= 0.0 {
                    continue;
                }
                let mut buf = vec![0f32; (x1 - x0) as usize * 2];
                if (c.speed - 1.0).abs() < 1e-6 && c.ramp == 0.0 {
                    let o = base + x0 - fa;
                    for (i, d) in buf.chunks_exact_mut(2).enumerate() {
                        let v = w.at(o + i as i64);
                        d[0] += v[0] * g;
                        d[1] += v[1] * g;
                    }
                } else {
                    let key = (c.speed * 1e6) as u64 ^ (c.ramp * 1e6) as u64 * 7919 ^ (base as u64) << 24;
                    let e = self.stretch.entry((c.id, is_mic)).or_default();
                    if e.0 != key || !seq {
                        *e = (key, Stretch::default());
                    }
                    e.1.fill(x0 - fa, &|t| c.gone(t), &w, base, g, &mut buf);
                }
                // An imported video without a microphone track has the voice in its own sound.
                let to = if is_mic || m.mic.is_none() { &mut voice[..] } else { &mut *out };
                // Fades, and a 4 ms ramp at real cuts so they never click.
                let (fin, fout) = (if soft_in { c.fade_in.max(0.004) } else { c.fade_in }, if soft_out { c.fade_out.max(0.004) } else { c.fade_out });
                let off = (x0 - at) as usize * 2;
                for (i, d) in buf.chunks_exact(2).enumerate() {
                    let x = x0 + i as i64;
                    let mut g = 1.0f64;
                    if fin > 0.0 {
                        g = g.min((x - fa) as f64 / R / fin);
                    }
                    if fout > 0.0 {
                        g = g.min((fb - x) as f64 / R / fout);
                    }
                    let g = g.clamp(0.0, 1.0) as f32;
                    to[off + i * 2] += d[0] * g;
                    to[off + i * 2 + 1] += d[1] * g;
                }
            }
            // The click of the mouse button.
            if let Some(track) = m.mouse.as_ref().filter(|_| p.pointer.sound > 0.0).and_then(|f| crate::mouse::get(f)) {
                let snd = crate::sounds::click();
                let long = snd.len() as i64;
                let (from, to) = (c.src(t0 - a - 0.1), c.src(t1 - a));
                let first = track.clicks.partition_point(|k| k.0 < from.max(c.src_in));
                for k in track.clicks[first..].iter().take_while(|k| k.0 < to.min(c.src_out)) {
                    let at0 = ((a + c.when(k.0)) * R) as i64;
                    for x in at0.max(at)..(at0 + long).min(at + n) {
                        let v = snd[(x - at0) as usize] * p.pointer.sound * 0.5;
                        out[(x - at) as usize * 2] += v;
                        out[(x - at) as usize * 2 + 1] += v;
                    }
                }
            }
        }

        // Music and voice-over, cut off where the video ends.
        let main = p.main_len();
        let end = if main > 0.0 { main } else { f64::MAX };
        let want = if Self::speech(p, t0) { 0.22 } else { 1.0 };
        let step = if want < self.duck { 0.78 / (0.15 * R) } else { 0.78 / (0.6 * R) } as f32;
        let duck0 = if seq { self.duck } else { want };
        self.duck = duck0 + (want - duck0).clamp(-step * n as f32, step * n as f32);
        for o in &p.overlays {
            let Kind::Audio { media, src_in, volume, fade_in, fade_out, duck } = &o.kind else { continue };
            let last = o.end().min(end);
            if last <= t0 || o.start >= t1 {
                continue;
            }
            let Some(m) = p.media(*media) else { continue };
            let Some(w) = Self::mic(p, m).or(m.system.as_ref()).and_then(|f| wave::get(f)) else { continue };
            let to = if m.mic.is_some() { &mut voice[..] } else { &mut *out };
            let src = (src_in * R) as i64 - (o.start * R).round() as i64;
            for (i, d) in to.chunks_exact_mut(2).enumerate() {
                let x = at + i as i64;
                let t = x as f64 / R;
                if t < o.start || t >= last {
                    continue;
                }
                let f = ((t - o.start) / fade_in.max(0.004)).min((last - t) / fade_out.max(0.004)).clamp(0.0, 1.0) as f32;
                let k = if *duck { duck0 + (want - duck0).clamp(-step * i as f32, step * i as f32) } else { 1.0 };
                let v = w.at(src + x);
                d[0] += v[0] * volume * f * k;
                d[1] += v[1] * volume * f * k;
            }
        }
        self.polish(p, &mut voice, seq);
        out.iter_mut().zip(&voice).for_each(|(o, v)| *o += v);
        self.master(out, seq);
    }

    /// Equaliser and level control for the voice.
    fn polish(&mut self, p: &Project, v: &mut [f32], seq: bool) {
        if !seq {
            (self.bands, self.loud) = (Default::default(), 0.0);
        }
        for (i, (&db, f)) in p.mix.eq.iter().zip([160.0, 2800.0, 7500.0]).enumerate() {
            if db.abs() > 0.05 {
                let mut b = Band::new(i, f, db, &self.bands[i]);
                v.iter_mut().enumerate().for_each(|(n, x)| *x = b.run(*x, n % 2));
                self.bands[i] = b;
            }
        }
        let k = p.mix.level;
        if k > 0.0 {
            // Above -30 dB everything moves closer together, then the whole voice comes up again.
            let (floor, ratio) = (0.0316f32, 1.0 - 1.0 / (1.0 + 3.0 * k));
            let up = (0.25f32 / floor).powf(ratio);
            let (fast, slow) = (1.0 - (-1.0 / (0.004 * R as f32)).exp(), 1.0 - (-1.0 / (0.18 * R as f32)).exp());
            for d in v.chunks_exact_mut(2) {
                let x = d[0].abs().max(d[1].abs());
                self.loud += (x - self.loud) * if x > self.loud { fast } else { slow };
                // Quiet noise between words stays quiet.
                let g = if self.loud > floor { (floor / self.loud).powf(ratio) * up } else { 1.0 + (up - 1.0) * (self.loud / floor).powi(2) };
                d[0] *= g;
                d[1] *= g;
            }
        }
    }

    /// Master gain and a peak limiter working in 2 ms steps.
    fn master(&mut self, out: &mut [f32], seq: bool) {
        const TOP: f32 = 0.89; // -1 dB, leaves room for AAC overshoot
        if !seq {
            self.limit = 1.0;
        }
        for b in out.chunks_mut(192) {
            let peak = b.iter().fold(0f32, |a, v| a.max(v.abs())) * self.gain;
            let need = if peak > TOP { TOP / peak } else { 1.0 };
            let (from, to) = (self.limit.min(need), need.min(self.limit + 0.004));
            let n = b.len() as f32;
            for (i, v) in b.iter_mut().enumerate() {
                *v = (*v * self.gain * (from + (to - from) * i as f32 / n)).clamp(-0.95, 0.95);
            }
            self.limit = to;
        }
    }
}

/// Gain that brings the finished mix to -14 LUFS, YouTube's playback level.
pub fn loudness_gain(p: &Project, stop: &dyn Fn() -> bool) -> f32 {
    let total = (p.main_len() * R) as i64;
    let mut meter = ebur128::EbuR128::new(2, RATE, ebur128::Mode::I).unwrap();
    let mut m = Mixer::new();
    let mut b = vec![0f32; 9600];
    let mut at = 0;
    while at < total {
        if stop() {
            return 1.0;
        }
        m.render(p, at, &mut b);
        let _ = meter.add_frames_f32(&b);
        at += b.len() as i64 / 2;
    }
    match meter.loudness_global() {
        Ok(l) if l.is_finite() => 10f64.powf((-14.0 - l).clamp(-24.0, 20.0) / 20.0) as f32,
        _ => 1.0,
    }
}

/// Make sure waveform data used for ducking is there before an export.
pub fn warm(p: &Project) {
    let used: Vec<Arc<Wave>> = p.media.iter().filter_map(|m| Mixer::mic(p, m).or(m.system.as_ref())).filter_map(|f| wave::get(f)).collect();
    for w in used {
        w.peaks();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn equaliser_bands() {
        // Loudness of a tone after each band is lifted by 6 dB.
        let tone = |kind: usize, f: f64, hz: f64| {
            let mut b = Band::new(kind, f, 6.0, &Band::default());
            let (mut e, mut e0) = (0f64, 0f64);
            for i in 0..48000 {
                let x = (std::f64::consts::TAU * hz * i as f64 / R).sin();
                let y = b.run(x as f32, 0) as f64;
                if i > 24000 {
                    e += y * y;
                    e0 += x * x;
                }
            }
            10.0 * (e / e0).log10()
        };
        for (kind, f, inside, outside) in [(0, 160.0, 30.0, 4000.0), (1, 2800.0, 2800.0, 100.0), (2, 7500.0, 18000.0, 300.0)] {
            let (a, b) = (tone(kind, f, inside), tone(kind, f, outside));
            assert!((a - 6.0).abs() < 0.4 && b.abs() < 0.3, "band {kind}: {a} inside, {b} outside");
        }
    }
}
