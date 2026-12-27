//! Sound in and out: 48 kHz stereo everywhere inside the app.
use crate::media::Res;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::{Arc, Mutex};

pub const RATE: u32 = 48_000;

#[derive(Clone, Debug, PartialEq)]
pub struct Device {
    pub id: String,
    pub name: String,
}
#[derive(Clone, Debug, Default)]
pub struct Devices {
    pub mics: Vec<Device>,
    pub default_mic: String,
}

type Sink = Box<dyn FnMut(&[f32]) + Send>;

/// A running capture. Samples go to the attached sink; the level is always live for the meters.
pub struct Input {
    level: Arc<AtomicU32>,
    sink: Arc<Mutex<Option<Sink>>>,
    stop: Arc<AtomicBool>,
    failed: Arc<Mutex<Option<String>>>,
    live: Arc<AtomicBool>,
    muted: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}
impl Input {
    /// `id` empty = default device. `system` = what the computer is playing.
    pub fn open(id: &str, system: bool) -> Input {
        let mut i = Input { level: Default::default(), sink: Default::default(), stop: Default::default(), failed: Default::default(), live: Default::default(), muted: Default::default(), thread: None };
        let (live, muted, mut quiet) = (i.live.clone(), i.muted.clone(), vec![]);
        let (level, sink, stop, failed, id) = (i.level.clone(), i.sink.clone(), i.stop.clone(), i.failed.clone(), id.to_string());
        let feed = move |s: &[f32]| {
            live.store(true, Relaxed);
            let peak = s.iter().fold(0f32, |a, b| a.max(b.abs()));
            let old = f32::from_bits(level.load(Relaxed));
            level.store(peak.max(old * 0.85).to_bits(), Relaxed);
            if let Some(f) = sink.lock().unwrap().as_mut() {
                if muted.load(Relaxed) {
                    quiet.resize(s.len(), 0.0);
                    f(&quiet);
                } else {
                    f(s);
                }
            }
        };
        let t = std::thread::spawn(move || {
            if let Err(e) = sys::capture(&id, system, Box::new(feed), &stop) {
                *failed.lock().unwrap() = Some(e);
            }
        });
        i.thread = Some(t);
        i
    }
    pub fn level(&self) -> f32 {
        f32::from_bits(self.level.load(Relaxed))
    }
    /// Whoever listens gets silence instead.
    pub fn mute(&self, on: bool) {
        self.muted.store(on, Relaxed);
    }
    pub fn muted(&self) -> bool {
        self.muted.load(Relaxed)
    }
    /// Waits until sound is flowing, so a recording never starts with a gap.
    pub fn wait_live(&self, max: std::time::Duration) {
        let t = std::time::Instant::now();
        while !self.live.load(Relaxed) && t.elapsed() < max && self.error().is_none() {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }
    pub fn error(&self) -> Option<String> {
        self.failed.lock().unwrap().clone()
    }
    pub fn set_sink(&self, s: Option<Sink>) {
        *self.sink.lock().unwrap() = s;
    }
}
impl Drop for Input {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
        // Never wait here: a stuck sound server must not freeze the window.
        if let Some(t) = self.thread.take() {
            t.thread().unpark();
        }
    }
}

/// Speaker output that pulls from a callback and reports how much has been heard.
pub struct Output {
    stop: Arc<AtomicBool>,
    /// First request (the device buffer), all requests, time of the latest.
    fed: Arc<Mutex<Option<(u64, u64, std::time::Instant)>>>,
    ok: Arc<AtomicBool>,
    began: std::time::Instant,
    thread: Option<std::thread::JoinHandle<()>>,
}
impl Output {
    pub fn open(mut pull: impl FnMut(&mut [f32]) + Send + 'static) -> Output {
        let mut o = Output { stop: Default::default(), fed: Default::default(), ok: Arc::new(AtomicBool::new(true)), began: std::time::Instant::now(), thread: None };
        let (stop, fed, ok) = (o.stop.clone(), o.fed.clone(), o.ok.clone());
        let f = move |b: &mut [f32]| {
            pull(b);
            let n = b.len() as u64 / 2;
            let mut f = fed.lock().unwrap();
            let (first, all) = f.map_or((n, n), |f| (f.0, f.1 + n));
            *f = Some((first, all, std::time::Instant::now()));
        };
        let t = std::thread::spawn(move || {
            if sys::play(Box::new(f), &stop).is_err() {
                ok.store(false, Relaxed);
            }
        });
        o.thread = Some(t);
        o
    }
    /// Seconds heard so far, or None if there is no sound device.
    pub fn heard(&self) -> Option<f64> {
        if !self.ok.load(Relaxed) {
            return None;
        }
        let Some((first, all, at)) = *self.fed.lock().unwrap() else {
            // Still connecting. Give up on sound if that takes too long.
            let t = self.began.elapsed().as_secs_f64();
            return Some((t - 1.0).max(0.0));
        };
        // A request means that much was just played; run on from there until the buffer would be empty.
        let run = at.elapsed().as_secs_f64().min(first as f64 / RATE as f64);
        Some((all - first) as f64 / RATE as f64 + run)
    }
}
impl Drop for Output {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
        // Never wait here: a stuck sound server must not freeze the window.
        if let Some(t) = self.thread.take() {
            t.thread().unpark();
        }
    }
}
/// Buffer asked of the sound server.
#[cfg(target_os = "linux")]
pub const OUT_LATENCY: f64 = 0.05;

pub fn devices() -> Devices {
    sys::devices().unwrap_or_default()
}

#[cfg(target_os = "linux")]
mod sys {
    // Speaks the PulseAudio protocol directly; PipeWire desktops serve it too, so no library is needed.
    use super::*;
    use futures::executor::block_on;
    use pulseaudio::{AsPlaybackSource, Client, protocol::*};

    fn client() -> Res<Client> {
        // PulseAudio can turn a client away while it is still settling its login cookie.
        let mut last = String::new();
        for _ in 0..4 {
            match Client::from_env(c"Zigframe") {
                Ok(c) => return Ok(c),
                Err(e) => last = e.to_string(),
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        Err(format!("cannot reach the sound server ({last})"))
    }
    fn spec() -> SampleSpec {
        SampleSpec { format: SampleFormat::Float32Le, channels: 2, sample_rate: RATE }
    }
    pub fn devices() -> Res<Devices> {
        let c = client()?;
        let (list, info) = block_on(async { (c.list_sources().await, c.server_info().await) });
        let mics = list.map_err(|e| e.to_string())?.into_iter().filter(|s| s.monitor_of_sink_index.is_none()).map(|s| {
            let id = s.name.to_string_lossy().into_owned();
            Device { name: s.description.map_or(id.clone(), |d| d.to_string_lossy().into_owned()), id }
        });
        let default_mic = info.ok().and_then(|i| i.default_source_name).map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        Ok(Devices { mics: mics.collect(), default_mic })
    }
    pub fn capture(id: &str, system: bool, mut feed: Sink, stop: &AtomicBool) -> Res<()> {
        let c = client()?;
        let name = if system { "@DEFAULT_MONITOR@" } else if id.is_empty() { "@DEFAULT_SOURCE@" } else { id };
        let err = |_| if system { "cannot record computer sound".to_string() } else { "cannot open the microphone".to_string() };
        let name = std::ffi::CString::new(name).unwrap();
        let info = block_on(c.source_info_by_name(name)).map_err(err)?;
        let frag = RATE / 100 * 8;
        let p = RecordStreamParams {
            sample_spec: spec(),
            channel_map: ChannelMap::stereo(),
            source_index: Some(info.index),
            buffer_attr: stream::BufferAttr { fragment_size: frag, ..Default::default() },
            flags: stream::StreamFlags { adjust_latency: true, ..Default::default() },
            cvolume: Some(ChannelVolume::norm(2)),
            ..Default::default()
        };
        let mut buf: Vec<f32> = vec![];
        let s = block_on(c.create_record_stream(p, move |d: &[u8]| {
            buf.clear();
            buf.extend(d.chunks_exact(4).map(|b| f32::from_le_bytes(b.try_into().unwrap())));
            feed(&buf);
        }))
        .map_err(err)?;
        while !stop.load(Relaxed) {
            std::thread::park_timeout(std::time::Duration::from_millis(500));
        }
        let _ = block_on(s.delete());
        Ok(())
    }
    pub fn play(mut pull: Box<dyn FnMut(&mut [f32]) + Send>, stop: &AtomicBool) -> Res<()> {
        let c = client()?;
        let p = PlaybackStreamParams {
            sample_spec: spec(),
            channel_map: ChannelMap::stereo(),
            sink_name: Some(DEFAULT_SINK.to_owned()),
            cvolume: Some(ChannelVolume::norm(2)),
            buffer_attr: stream::BufferAttr { target_length: (OUT_LATENCY * RATE as f64) as u32 * 8, ..Default::default() },
            flags: stream::StreamFlags { adjust_latency: true, ..Default::default() },
            ..Default::default()
        };
        let mut buf: Vec<f32> = vec![];
        let cb = move |d: &mut [u8]| {
            buf.resize(d.len() / 8 * 2, 0.0);
            pull(&mut buf);
            for (o, s) in d.chunks_exact_mut(4).zip(&buf) {
                o.copy_from_slice(&s.to_le_bytes());
            }
            buf.len() * 4
        };
        let s = block_on(c.create_playback_stream(p, cb.as_playback_source())).map_err(|e| e.to_string())?;
        while !stop.load(Relaxed) {
            std::thread::park_timeout(std::time::Duration::from_millis(500));
        }
        let _ = block_on(s.delete());
        Ok(())
    }
}

#[cfg(any(windows, target_os = "macos"))]
mod sys {
    use super::*;
    use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
    use cpal::{FromSample, Sample, SampleFormat, SizedSample};

    pub fn devices() -> Res<Devices> {
        let h = cpal::default_host();
        let dev = |d: &cpal::Device| Some(Device { id: d.id().ok()?.to_string(), name: d.description().ok()?.name().to_string() });
        Ok(Devices {
            mics: h.input_devices().map_err(|e| e.to_string())?.filter_map(|d| dev(&d)).collect(),
            default_mic: h.default_input_device().and_then(|d| dev(&d)).map(|d| d.id).unwrap_or_default(),
        })
    }
    /// Any channel count and rate to 48 kHz stereo, linear interpolation.
    struct Conv {
        ch: usize,
        step: f64,
        pos: f64,
        last: [f32; 2],
    }
    impl Conv {
        fn new(ch: usize, rate: u32) -> Self {
            Conv { ch, step: rate as f64 / RATE as f64, pos: 0.0, last: [0.0; 2] }
        }
        fn run(&mut self, i: &[f32]) -> Vec<f32> {
            let n = i.len() / self.ch;
            let get = |k: usize| [i[k * self.ch], i[k * self.ch + if self.ch > 1 { 1 } else { 0 }]];
            if self.step == 1.0 {
                return (0..n).flat_map(get).collect();
            }
            let mut o = Vec::with_capacity((n as f64 / self.step) as usize * 2 + 4);
            // position 0 is the last frame of the previous block
            while self.pos < n as f64 {
                let k = self.pos as usize;
                let f = (self.pos - k as f64) as f32;
                let a = if k == 0 { self.last } else { get(k - 1) };
                let b = get(k);
                o.extend([a[0] + (b[0] - a[0]) * f, a[1] + (b[1] - a[1]) * f]);
                self.pos += self.step;
            }
            self.pos -= n as f64;
            if n > 0 {
                self.last = get(n - 1);
            }
            o
        }
    }
    fn input<T: SizedSample + Send + 'static>(d: &cpal::Device, c: &cpal::SupportedStreamConfig, mut feed: Sink, bad: Arc<AtomicBool>) -> Result<cpal::Stream, cpal::Error>
    where
        f32: FromSample<T>,
    {
        let mut conv = Conv::new(c.channels() as usize, c.sample_rate());
        let mut tmp: Vec<f32> = vec![];
        d.build_input_stream(
            c.config(),
            move |s: &[T], _: &_| {
                tmp.clear();
                tmp.extend(s.iter().map(|&x| f32::from_sample(x)));
                feed(&conv.run(&tmp));
            },
            move |_| bad.store(true, Relaxed),
            None,
        )
    }
    pub fn capture(id: &str, system: bool, feed: Sink, stop: &AtomicBool) -> Res<()> {
        #[cfg(target_os = "macos")]
        {
            if system {
                return crate::capture::computer_sound(feed, stop);
            }
            crate::capture::ask_device(crate::capture::Device::Microphone)?;
        }
        let h = cpal::default_host();
        let what = if system { "cannot record computer sound" } else { "cannot open the microphone" };
        // An input stream on an output device is Windows loopback capture.
        let d = if system {
            h.default_output_device()
        } else {
            h.input_devices().ok().and_then(|mut l| l.find(|d| !id.is_empty() && d.id().is_ok_and(|i| i.to_string() == id))).or_else(|| h.default_input_device())
        }
        .ok_or(what)?;
        let c = if system { d.default_output_config() } else { d.default_input_config() }.map_err(|_| what)?;
        let bad = Arc::new(AtomicBool::new(false));
        let s = match c.sample_format() {
            SampleFormat::F32 => input::<f32>(&d, &c, feed, bad.clone()),
            SampleFormat::I16 => input::<i16>(&d, &c, feed, bad.clone()),
            SampleFormat::I32 => input::<i32>(&d, &c, feed, bad.clone()),
            SampleFormat::U8 => input::<u8>(&d, &c, feed, bad.clone()),
            _ => return Err(what.into()),
        }
        .map_err(|e| format!("{what}: {e}"))?;
        s.play().map_err(|e| e.to_string())?;
        while !stop.load(Relaxed) {
            std::thread::park_timeout(std::time::Duration::from_millis(500));
        }
        Ok(())
    }
    pub fn play(mut pull: Box<dyn FnMut(&mut [f32]) + Send>, stop: &AtomicBool) -> Res<()> {
        let d = cpal::default_host().default_output_device().ok_or("no speakers")?;
        let c = d.default_output_config().map_err(|e| e.to_string())?;
        let (ch, step) = (c.channels() as usize, RATE as f64 / c.sample_rate() as f64);
        let (mut buf, mut pos, mut prev): (Vec<f32>, f64, [f32; 2]) = (vec![], 0.0, [0.0; 2]);
        // Shared-mode Windows devices and CoreAudio always accept float.
        let s = d
            .build_output_stream(
                c.config(),
                move |o: &mut [f32], _: &_| {
                    let n = o.len() / ch;
                    let need = (pos + (n - 1) as f64 * step) as usize + 1;
                    buf.resize(need * 2, 0.0);
                    pull(&mut buf);
                    let at = |k: usize| if k == 0 { prev } else { [buf[k * 2 - 2], buf[k * 2 - 1]] };
                    for f in o.chunks_exact_mut(ch) {
                        let k = pos as usize;
                        let t = (pos - k as f64) as f32;
                        let (a, b) = (at(k), at((k + 1).min(need)));
                        for (i, s) in f.iter_mut().enumerate() {
                            *s = if i < 2 { a[i] + (b[i] - a[i]) * t } else { 0.0 };
                        }
                        if ch == 1 {
                            f[0] = (a[0] + a[1]) * 0.5;
                        }
                        pos += step;
                    }
                    prev = at(need);
                    pos -= need as f64;
                },
                |_| {},
                None,
            )
            .map_err(|e| e.to_string())?;
        s.play().map_err(|e| e.to_string())?;
        while !stop.load(Relaxed) {
            std::thread::park_timeout(std::time::Duration::from_millis(500));
        }
        Ok(())
    }
}
