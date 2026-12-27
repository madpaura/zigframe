//! Speech to timed words, on this computer: whisper.cpp with its "base" model inside the program.
use crate::audio::RATE;
use crate::media::Res;
use crate::wave;
use serde::{Deserialize, Serialize};
use std::ffi::{CString, c_char, c_int, c_void};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

static MODEL: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/deps/speech/model.bin"));

type TokenFn = unsafe extern "C" fn(*mut c_void, *const u8, c_int, i64, i64, i64, f32, c_int);
type ProgressFn = unsafe extern "C" fn(*mut c_void, c_int) -> c_int;
type Engine = unsafe extern "C" fn(*const u8, usize, *const f32, c_int, *const c_char, c_int, *const c_char, c_int, *mut c_void, TokenFn, ProgressFn, *mut u8) -> c_int;
unsafe extern "C" {
    fn zr_speech_base(model: *const u8, size: usize, pcm: *const f32, n: c_int, lang: *const c_char, translate: c_int, prompt: *const c_char, threads: c_int, ud: *mut c_void, token: TokenFn, progress: ProgressFn, lang_out: *mut u8) -> c_int;
    #[cfg(target_arch = "x86_64")]
    fn zr_speech_avx2(model: *const u8, size: usize, pcm: *const f32, n: c_int, lang: *const c_char, translate: c_int, prompt: *const c_char, threads: c_int, ud: *mut c_void, token: TokenFn, progress: ProgressFn, lang_out: *mut u8) -> c_int;
}

/// One spoken word, in seconds of the recording.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Word {
    pub a: f64,
    pub b: f64,
    pub text: String,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
pub struct Transcript {
    /// Two-letter code of the language that was spoken.
    pub lang: String,
    pub words: Vec<Word>,
}

/// Codes and names of the languages offered first; the model knows 99.
pub const LANGUAGES: [(&str, &str); 26] = [
    ("auto", "Find out"), ("en", "English"), ("hi", "Hindi"), ("bn", "Bengali"), ("ta", "Tamil"), ("te", "Telugu"), ("kn", "Kannada"), ("ml", "Malayalam"),
    ("mr", "Marathi"), ("gu", "Gujarati"), ("ur", "Urdu"), ("es", "Spanish"), ("pt", "Portuguese"), ("fr", "French"), ("de", "German"), ("it", "Italian"),
    ("nl", "Dutch"), ("pl", "Polish"), ("tr", "Turkish"), ("ru", "Russian"), ("uk", "Ukrainian"), ("ar", "Arabic"), ("id", "Indonesian"), ("ja", "Japanese"), ("ko", "Korean"), ("zh", "Chinese"),
];

pub struct Ask<'a> {
    pub sound: &'a Path,
    pub lang: &'a str,
    /// Write English, whatever was spoken.
    pub translate: bool,
    /// A larger whisper.cpp model file, instead of the built-in one.
    pub model: Option<PathBuf>,
}

struct Token {
    text: Vec<u8>,
    /// When the model had heard it, so about where it ends. Hundredths of a second.
    t: i64,
    first: bool,
}
struct Gather<'a> {
    tokens: Vec<Token>,
    stop: &'a AtomicBool,
    progress: &'a dyn Fn(f64),
}
unsafe extern "C" fn on_token(ud: *mut c_void, s: *const u8, n: c_int, dtw: i64, _a: i64, b: i64, _p: f32, first: c_int) {
    let g = unsafe { &mut *(ud as *mut Gather) };
    let text = unsafe { std::slice::from_raw_parts(s, n as usize) }.to_vec();
    g.tokens.push(Token { text, t: if dtw >= 0 { dtw } else { b }, first: first != 0 });
}
unsafe extern "C" fn on_progress(ud: *mut c_void, pct: c_int) -> c_int {
    let g = unsafe { &*(ud as *const Gather) };
    if pct >= 0 {
        (g.progress)(pct as f64 / 100.0);
    }
    g.stop.load(Relaxed) as c_int
}

/// Seconds in the shortened sound handed to the model, and where they were in the recording.
struct Map(Vec<(f64, f64)>);
impl Map {
    fn back(&self, t: f64) -> f64 {
        let i = self.0.partition_point(|m| m.0 <= t).max(1) - 1;
        self.0[i].1 + t - self.0[i].0
    }
    /// A stretch of the shortened sound, kept to the side of a removed silence where most of it is.
    fn span(&self, a: f64, b: f64) -> (f64, f64) {
        match self.0.iter().skip(1).find(|m| m.0 > a && m.0 < b) {
            Some(m) if m.0 - a > b - m.0 => (self.back(a), self.back(a) + m.0 - a),
            Some(m) => (m.1, m.1 + b - m.0),
            None => (self.back(a), self.back(a) + b - a),
        }
    }
}

/// 16 kHz mono without the long silences, which only tempt the model to invent words.
fn prepare(w: &wave::Wave) -> (Vec<f32>, Map) {
    let len = w.len() as f64 / RATE as f64;
    let mut keep = vec![];
    let mut at = 0.0;
    for (a, b) in wave::pauses(w.peaks(), 0.3, 1.6, 0.4) {
        if a > at + 0.05 {
            keep.push((at, a));
        }
        at = b;
    }
    if len > at + 0.05 {
        keep.push((at, len));
    }
    // Low-pass before keeping every third sample.
    const N: i64 = 12;
    let taps: Vec<f32> = (-N..=N)
        .map(|i| {
            let x = i as f32 / 3.0 * 0.92 * std::f32::consts::PI;
            let sinc = if i == 0 { 1.0 } else { x.sin() / x };
            sinc * (0.5 + 0.5 * (i as f32 / (N as f32 + 1.0) * std::f32::consts::PI).cos())
        })
        .collect();
    let sum: f32 = taps.iter().sum::<f32>() * 2.0;
    let (mut pcm, mut map) = (vec![], vec![]);
    for (a, b) in keep {
        map.push((pcm.len() as f64 / 16000.0, a));
        let (from, n) = ((a * RATE as f64) as i64, ((b - a) * 16000.0) as i64);
        pcm.extend((0..n).map(|i| {
            let c = from + i * 3;
            taps.iter().enumerate().map(|(k, t)| { let [l, r] = w.at(c + k as i64 - N); (l + r) * t }).sum::<f32>() / sum
        }));
    }
    if map.is_empty() {
        map.push((0.0, 0.0));
    }
    (pcm, Map(map))
}

pub fn listen(ask: &Ask, stop: &AtomicBool, progress: &dyn Fn(f64)) -> Res<Transcript> {
    let w = wave::get(ask.sound).ok_or("cannot read the sound")?;
    let (mut pcm, map) = prepare(&w);
    if pcm.len() < 1600 {
        return Ok(Transcript::default());
    }
    // Quiet recordings are brought up to a normal level.
    let top = pcm.iter().fold(0f32, |m, v| m.max(v.abs()));
    if top > 0.001 && top < 0.5 {
        pcm.iter_mut().for_each(|v| *v *= 0.5 / top);
    }
    // The model wants at least a second.
    pcm.resize(pcm.len().max(16000 * 5 / 4), 0.0);
    let own = match &ask.model {
        Some(f) => {
            let f = std::fs::File::open(f).map_err(|e| format!("cannot open the speech model: {e}"))?;
            // SAFETY: read only; the file is the person's own model.
            Some(unsafe { memmap2::Mmap::map(&f) }.map_err(|e| e.to_string())?)
        }
        None => None,
    };
    let model: &[u8] = own.as_deref().unwrap_or(MODEL);
    #[cfg(target_arch = "x86_64")]
    let engine: Engine = if is_x86_feature_detected!("avx2") && is_x86_feature_detected!("fma") && is_x86_feature_detected!("f16c") && is_x86_feature_detected!("bmi2") { zr_speech_avx2 } else { zr_speech_base };
    #[cfg(not(target_arch = "x86_64"))]
    let engine: Engine = zr_speech_base;
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get()).min(8);
    let lang = CString::new(ask.lang).map_err(|e| e.to_string())?;
    // An example with hesitations keeps the model from tidying them away.
    let prompt = CString::new(if ask.lang == "en" && !ask.translate { "Umm, let me think like, hmm... Okay, uh, here's what I'm, like, thinking." } else { "" }).unwrap();
    let mut g = Gather { tokens: vec![], stop, progress };
    let mut found = [0u8; 8];
    let r = unsafe {
        engine(model.as_ptr(), model.len(), pcm.as_ptr(), pcm.len() as c_int, lang.as_ptr(), ask.translate as c_int, prompt.as_ptr(), threads as c_int, &mut g as *mut Gather as *mut c_void, on_token, on_progress, found.as_mut_ptr())
    };
    match r {
        0 => {}
        1 => return Err("cancelled".into()),
        -1 => return Err("this speech model cannot be used".into()),
        _ => return Err("speech recognition failed".into()),
    }
    let lang = String::from_utf8_lossy(&found).trim_end_matches('\0').to_string();
    if std::env::var_os("ZR_TRACE").is_some() {
        for t in &g.tokens {
            eprintln!("{:?} {} {}", String::from_utf8_lossy(&t.text), t.t, t.first);
        }
    }
    let mut words = group(&g.tokens, &map);
    settle(&mut words, w.peaks());
    Ok(Transcript { lang, words })
}

fn dense(c: char) -> bool {
    matches!(c as u32, 0x3040..=0x30ff | 0x3400..=0x9fff | 0xf900..=0xfaff)
}
/// Joins the model's word pieces into words.
fn group(tokens: &[Token], map: &Map) -> Vec<Word> {
    let mut raw: Vec<(Vec<u8>, i64, i64)> = vec![];
    let mut before = 0;
    for t in tokens {
        match raw.last_mut() {
            Some(w) if !t.first && t.text.first() != Some(&b' ') => {
                w.0.extend(&t.text);
                w.2 = w.2.max(t.t);
            }
            // A word starts where the one before it ended.
            _ => raw.push((t.text.clone(), before, t.t)),
        }
        before = before.max(t.t);
    }
    let mut out: Vec<Word> = vec![];
    let mut aside = false;
    for i in 0..raw.len() {
        let text = String::from_utf8_lossy(&raw[i].0).trim().to_string();
        // Notes such as [Music] or (laughs) are not speech.
        let (open, close) = (text.starts_with(['[', '(', '♪', '*']), text.ends_with([']', ')', '♪', '*']) || text.trim_end_matches(['.', ',']).ends_with([']', ')']));
        let skip = aside || open;
        aside = (aside || open) && !close;
        if skip || text.is_empty() {
            continue;
        }
        let a = raw[i].1 as f64 / 100.0;
        let b = (raw[i].2 as f64 / 100.0).max(a + 0.08);
        // Punctuation alone belongs to the word before it.
        if !text.chars().any(|c| c.is_alphanumeric()) {
            if let Some(w) = out.last_mut() {
                w.text.push_str(&text);
            }
            continue;
        }
        if text.chars().filter(|c| dense(*c)).count() > 1 {
            // Languages without spaces: one entry per character.
            let n = text.chars().count() as f64;
            for (k, c) in text.chars().enumerate() {
                if !c.is_alphanumeric() {
                    if let Some(w) = out.last_mut() {
                        w.text.push(c);
                    }
                    continue;
                }
                let at = |k: usize| map.back(a + (b - a) * k as f64 / n);
                out.push(Word { a: at(k), b: at(k + 1), text: c.to_string() });
            }
            continue;
        }
        let (a, b) = map.span(a, b);
        out.push(Word { a, b, text });
    }
    out
}

/// Moves word edges to the quiet moments near them, so cuts land between words.
fn settle(words: &mut [Word], peaks: &[u8]) {
    let pps = wave::PPS as f64;
    let at = |t: f64| ((t.max(0.0) * pps) as usize).min(peaks.len());
    for i in 1..words.len() {
        let (t, joined) = (words[i].a, words[i].a - words[i - 1].b < 0.05);
        if !joined {
            continue;
        }
        let (from, to) = (at((t - 0.1).max(words[i - 1].a + 0.05)), at((t + 0.1).min(words[i].b - 0.05)));
        let cost = |k: &usize| peaks[*k] as f64 + (*k as f64 / pps - t).abs() * 150.0;
        if let Some(k) = (from..to.max(from)).min_by(|x, y| cost(x).total_cmp(&cost(y))) {
            words[i].a = (k as f64 + 0.5) / pps;
            words[i - 1].b = words[i].a;
        }
    }
    // Leave out silence at both ends of a word.
    let mut s = peaks.to_vec();
    s.sort_unstable();
    let quiet = s.get(s.len() / 5).copied().unwrap_or(0) as f64 * 1.4 + 6.0;
    let still = |k: usize| (peaks[k] as f64) < quiet;
    for w in words {
        let (mut i, mut j) = (at(w.a), at(w.b));
        while i + 8 < j && still(i) {
            i += 1;
        }
        while i + 8 < j && still(j - 1) {
            j -= 1;
        }
        (w.a, w.b) = (w.a.max(i as f64 / pps - 0.06), w.b.min(j as f64 / pps + 0.08));
    }
}

/// Hesitations that say nothing.
pub fn filler(w: &str) -> bool {
    let s: String = w.chars().filter(|c| c.is_alphabetic()).flat_map(|c| c.to_lowercase()).collect();
    matches!(s.as_str(), "um" | "umm" | "ummm" | "uh" | "uhh" | "uhm" | "er" | "erm" | "err" | "ah" | "ahh" | "hm" | "hmm" | "hmmm" | "mm" | "mmm" | "mhm" | "eh" | "euh" | "ähm" | "äh" | "eeh" | "este")
}

#[cfg(test)]
mod tests {
    use super::*;
    fn t(s: &str, t: i64, first: bool) -> Token {
        Token { text: s.as_bytes().to_vec(), t, first }
    }
    #[test]
    fn pieces_become_words() {
        let map = Map(vec![(0.0, 0.0), (1.0, 5.0)]);
        let v = group(&[t(" Hel", 10, true), t("lo", 20, false), t(",", 40, false), t(" world", 50, false), t(".", 80, false), t(" [", 90, false), t("Music", 95, false), t("]", 99, false), t(" Again", 120, true)], &map);
        assert_eq!(v.iter().map(|w| w.text.as_str()).collect::<Vec<_>>(), ["Hello,", "world.", "Again"]);
        assert!((v[2].b - 5.2).abs() < 1e-9, "silence that was left out is added back");
        assert!(filler("Um,") && filler("uh") && !filler("umbrella") && !filler("so"));
    }
}
