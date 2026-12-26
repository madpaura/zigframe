//! The edit: a magnetic main track plus overlays pinned to timeline time.
use crate::media::{self, Res};
use crate::record::Manifest;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub type Id = u64;
pub const MIN_LEN: f64 = 0.04;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Default)]
pub enum Aspect {
    #[default]
    Wide,
    Tall,
    Square,
}
impl Aspect {
    pub const ALL: [(Aspect, &'static str); 3] = [(Aspect::Wide, "16:9  YouTube"), (Aspect::Tall, "9:16  Shorts"), (Aspect::Square, "1:1  Square")];
    pub fn ratio(self) -> f64 {
        match self {
            Aspect::Wide => 16.0 / 9.0,
            Aspect::Tall => 9.0 / 16.0,
            Aspect::Square => 1.0,
        }
    }
    /// Pixel size where `p` is the "1080p"-style number: the short side.
    pub fn size(self, p: usize) -> (usize, usize) {
        match self {
            Aspect::Wide => ((p * 16 / 9 + 1) & !1, p),
            Aspect::Tall => (p, (p * 16 / 9 + 1) & !1),
            Aspect::Square => (p, p),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Media {
    pub id: Id,
    pub name: String,
    pub duration: f64,
    pub still: bool,
    /// Picture size and file.
    pub video: Option<PathBuf>,
    pub size: (u32, u32),
    pub camera: Option<PathBuf>,
    /// 48 kHz stereo WAV files, read straight from disk.
    pub mic: Option<PathBuf>,
    pub mic_clean: Option<PathBuf>,
    pub system: Option<PathBuf>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Default)]
pub enum Layout {
    #[default]
    ScreenCam,
    Screen,
    Camera,
    Split,
}
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Default)]
pub enum Shape {
    #[default]
    Circle,
    Rounded,
    Square,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Clip {
    pub id: Id,
    pub media: Id,
    pub src_in: f64,
    pub src_out: f64,
    pub speed: f64,
    pub volume: f32,
    pub muted: bool,
    pub layout: Layout,
    pub fill: bool,
    /// Left, top, right, bottom, as fractions cut off.
    pub crop: [f64; 4],
    /// Camera bubble centre and height, as fractions of the canvas.
    pub cam_pos: (f64, f64),
    pub cam_size: f64,
    pub cam_shape: Shape,
    pub fade_in: f64,
    pub fade_out: f64,
}
impl Default for Clip {
    fn default() -> Self {
        Clip { id: 0, media: 0, src_in: 0.0, src_out: 0.0, speed: 1.0, volume: 1.0, muted: false, layout: Layout::ScreenCam, fill: false, crop: [0.0; 4], cam_pos: (0.89, 0.81), cam_size: 0.3, cam_shape: Shape::Circle, fade_in: 0.0, fade_out: 0.0 }
    }
}
impl Clip {
    pub fn len(&self) -> f64 {
        (self.src_out - self.src_in) / self.speed
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum TextStyle {
    Title,
    LowerThird,
    Caption,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Kind {
    Text { text: String, style: TextStyle, x: f64, y: f64, size: f64, color: [u8; 3], backing: bool },
    Image { path: PathBuf, x: f64, y: f64, w: f64, opacity: f32 },
    Zoom { x: f64, y: f64, scale: f64 },
    Blur { x: f64, y: f64, w: f64, h: f64 },
    Audio { media: Id, src_in: f64, volume: f32, fade_in: f64, fade_out: f64, duck: bool },
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Overlay {
    pub id: Id,
    pub start: f64,
    pub dur: f64,
    pub kind: Kind,
}
impl Overlay {
    pub fn end(&self) -> f64 {
        self.start + self.dur
    }
    pub fn lane(&self) -> usize {
        match self.kind {
            Kind::Text { .. } | Kind::Image { .. } => 0,
            Kind::Zoom { .. } => 1,
            Kind::Blur { .. } => 2,
            Kind::Audio { .. } => 3,
        }
    }
    /// 0..1 presence with a soft start and end.
    pub fn ease(&self, t: f64, ramp: f64) -> f64 {
        let r = ramp.min(self.dur / 2.0).max(1e-6);
        let k = ((t - self.start) / r).min((self.end() - t) / r).clamp(0.0, 1.0);
        k * k * (3.0 - 2.0 * k)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Marker {
    pub t: f64,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Look {
    /// Index into `BACKDROPS`.
    pub backdrop: usize,
    pub padding: f64,
    pub radius: f64,
}
impl Default for Look {
    fn default() -> Self {
        Look { backdrop: 0, padding: 0.0, radius: 0.0 }
    }
}
/// Diagonal gradients, from top left to bottom right.
pub const BACKDROPS: [(&str, [u8; 3], [u8; 3]); 8] = [
    ("Black", [0, 0, 0], [0, 0, 0]),
    ("White", [245, 245, 247], [245, 245, 247]),
    ("Slate", [30, 41, 59], [71, 85, 105]),
    ("Ocean", [14, 116, 144], [30, 58, 138]),
    ("Sunset", [251, 146, 60], [190, 24, 93]),
    ("Forest", [22, 101, 52], [101, 163, 13]),
    ("Violet", [91, 33, 182], [219, 39, 119]),
    ("Sand", [254, 243, 199], [251, 191, 136]),
];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Mix {
    pub mic: f32,
    pub system: f32,
    pub denoise: bool,
    /// Bring the export to YouTube's playback loudness (-14 LUFS).
    pub loudness: bool,
}
impl Default for Mix {
    fn default() -> Self {
        Mix { mic: 1.0, system: 1.0, denoise: true, loudness: true }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Project {
    pub version: u32,
    pub name: String,
    pub aspect: Aspect,
    pub fps: u32,
    pub look: Look,
    pub mix: Mix,
    pub media: Vec<Media>,
    pub clips: Vec<Clip>,
    pub overlays: Vec<Overlay>,
    pub markers: Vec<Marker>,
    pub next_id: Id,
}

impl Project {
    pub fn new(name: &str) -> Self {
        Project { version: 1, name: name.into(), fps: 30, next_id: 1, ..Default::default() }
    }
    pub fn id(&mut self) -> Id {
        self.next_id += 1;
        self.next_id
    }
    pub fn media(&self, id: Id) -> Option<&Media> {
        self.media.iter().find(|m| m.id == id)
    }
    pub fn main_len(&self) -> f64 {
        self.clips.iter().map(|c| c.len()).sum()
    }
    /// (index, start) for every clip.
    pub fn starts(&self) -> impl Iterator<Item = (f64, &Clip)> {
        self.clips.iter().scan(0.0, |t, c| {
            let s = *t;
            *t += c.len();
            Some((s, c))
        })
    }
    pub fn clip_start(&self, i: usize) -> f64 {
        self.clips[..i].iter().map(|c| c.len()).sum()
    }
    pub fn clip_at(&self, t: f64) -> Option<(usize, f64)> {
        let (mut s, mut last) = (0.0, None);
        for (i, c) in self.clips.iter().enumerate() {
            if t < s + c.len() - 1e-9 && t >= s - 1e-9 {
                return Some((i, s));
            }
            last = Some((i, s));
            s += c.len();
        }
        last.filter(|_| t <= s + 1e-6)
    }

    pub fn add_clip(&mut self, media: Id, at: usize) -> Id {
        let id = self.id();
        let m = self.media(media).unwrap();
        let mut c = Clip { id, media, src_out: if m.still { 5.0 } else { m.duration }, ..Default::default() };
        if m.video.is_none() {
            c.layout = Layout::Camera;
        }
        let at = at.min(self.clips.len());
        let (t, d) = (self.clip_start(at), c.len());
        self.clips.insert(at, c);
        self.open_gap(t, d);
        id
    }
    /// Timeline material was inserted at t: later overlays move along.
    pub fn open_gap(&mut self, t: f64, d: f64) {
        for o in &mut self.overlays {
            if o.start >= t - 1e-6 && !matches!(o.kind, Kind::Audio { .. } if o.start < 1e-6) {
                o.start += d;
            }
        }
        for m in &mut self.markers {
            if m.t >= t - 1e-6 && m.t > 1e-6 {
                m.t += d;
            }
        }
    }
    /// Timeline material between a and b is gone: overlays inside go, later ones move up.
    pub fn close_gap(&mut self, a: f64, b: f64) {
        let map = |t: f64| if t <= a { t } else if t >= b { t - (b - a) } else { a };
        self.overlays.retain_mut(|o| {
            if matches!(o.kind, Kind::Audio { .. }) {
                // Music keeps playing across a cut.
                o.start = map(o.start);
                return true;
            }
            let (s, e) = (map(o.start), map(o.end()));
            let keep = e - s > MIN_LEN || e - s >= o.dur - 1e-9;
            (o.start, o.dur) = (s, e - s);
            keep
        });
        self.markers.retain_mut(|m| {
            let keep = m.t <= a + 1e-9 || m.t >= b - 1e-9;
            m.t = map(m.t);
            keep
        });
    }
    /// Split the main track at t. Returns false at an existing edge.
    pub fn split(&mut self, t: f64) -> bool {
        let Some((i, s)) = self.clip_at(t) else { return false };
        let c = &self.clips[i];
        if t - s < MIN_LEN || s + c.len() - t < MIN_LEN {
            return false;
        }
        let mut b = c.clone();
        b.id = self.id();
        let cut = self.clips[i].src_in + (t - s) * self.clips[i].speed;
        b.src_in = cut;
        b.fade_in = 0.0;
        self.clips[i].src_out = cut;
        self.clips[i].fade_out = 0.0;
        self.clips.insert(i + 1, b);
        true
    }
    /// Ripple-delete a timeline range from the main track.
    pub fn cut(&mut self, a: f64, b: f64) {
        let (a, b) = (a.max(0.0), b.min(self.main_len()));
        if b - a < 1e-3 {
            return;
        }
        let mut out = Vec::with_capacity(self.clips.len() + 1);
        let mut s = 0.0;
        for c in std::mem::take(&mut self.clips) {
            let e = s + c.len();
            let at = |t: f64| c.src_in + (t - s) * c.speed;
            if e <= a + 1e-9 || s >= b - 1e-9 {
                out.push(c.clone());
            } else {
                let head = (a - s > MIN_LEN).then(|| Clip { src_out: at(a), fade_out: 0.0, ..c.clone() });
                let tail = (e - b > MIN_LEN).then(|| Clip { src_in: at(b), fade_in: 0.0, ..c.clone() });
                let both = head.is_some() && tail.is_some();
                out.extend(head);
                if let Some(mut t) = tail {
                    if both {
                        self.next_id += 1;
                        t.id = self.next_id;
                    }
                    out.push(t);
                }
            }
            s = e;
        }
        self.clips = out;
        self.close_gap(a, b);
    }
    pub fn move_clip(&mut self, from: usize, to: usize) {
        if from < self.clips.len() && to != from {
            let c = self.clips.remove(from);
            self.clips.insert(to.min(self.clips.len()), c);
        }
    }
    /// YouTube reads "0:00 Name" lines in the description as chapters.
    pub fn chapters(&self) -> String {
        let mut m = self.markers.clone();
        m.sort_by(|a, b| a.t.total_cmp(&b.t));
        if m.first().is_none_or(|f| f.t >= 1.0) {
            m.insert(0, Marker { t: 0.0, name: "Intro".into() });
        }
        m.iter().map(|m| format!("{} {}\n", clock(m.t.floor()), m.name)).collect()
    }

    /// Adds a finished recording folder.
    pub fn add_recording(&mut self, dir: &Path, m: &Manifest) -> Id {
        let id = self.id();
        let f = |n: &str, have: bool| have.then(|| dir.join(n));
        self.media.push(Media {
            id,
            name: dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
            duration: m.duration,
            still: false,
            video: Some(dir.join("screen.mkv")),
            size: (m.width, m.height),
            camera: f("camera.mkv", m.camera.is_some()),
            mic: f("mic.wav", m.mic),
            mic_clean: None,
            system: f("system.wav", m.system),
        });
        id
    }
    /// Imports any video, picture or sound file. Sound is unpacked into `cache` once.
    pub fn import(&mut self, path: &Path, cache: &Path, progress: &mut dyn FnMut(f64) -> bool) -> Res<Id> {
        let i = media::probe(path)?;
        let mut m = Media { id: 0, name: path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(), duration: i.duration, still: i.is_still, video: None, size: (i.width, i.height), camera: None, mic: None, mic_clean: None, system: None };
        if i.width > 0 {
            m.video = Some(path.to_path_buf());
        }
        if i.has_audio {
            std::fs::create_dir_all(cache).map_err(|e| e.to_string())?;
            let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            let mut wav = cache.join(format!("{stem}.wav"));
            let mut n = 2;
            while wav.exists() {
                wav = cache.join(format!("{stem}-{n}.wav"));
                n += 1;
            }
            if let Err(e) = media::extract_audio(path, &wav, progress) {
                let _ = std::fs::remove_file(&wav);
                return Err(e);
            }
            if m.video.is_none() {
                m.duration = std::fs::metadata(&wav).map(|x| (x.len() - 44) as f64 / 192_000.0).unwrap_or(m.duration);
            }
            m.system = Some(wav);
        }
        if !m.still && m.duration <= 0.0 {
            return Err("this file has no length".into());
        }
        m.id = self.id();
        let id = m.id;
        self.media.push(m);
        Ok(id)
    }

    fn paths(&mut self, mut f: impl FnMut(&mut PathBuf)) {
        for m in &mut self.media {
            for p in [&mut m.video, &mut m.camera, &mut m.mic, &mut m.mic_clean, &mut m.system].into_iter().flatten() {
                f(p);
            }
        }
        for o in &mut self.overlays {
            if let Kind::Image { path, .. } = &mut o.kind {
                f(path);
            }
        }
    }
    /// Files next to the project are stored relative, so a project folder can be moved.
    pub fn save(&self, file: &Path) -> Res<()> {
        let dir = file.parent().unwrap_or(Path::new("."));
        let mut p = self.clone();
        p.paths(|x| {
            if let Ok(r) = x.strip_prefix(dir) {
                *x = r.to_path_buf();
            }
        });
        let tmp = file.with_extension("tmp");
        std::fs::create_dir_all(dir)
            .and_then(|_| std::fs::write(&tmp, serde_json::to_vec_pretty(&p).unwrap()))
            .and_then(|_| std::fs::rename(&tmp, file))
            .map_err(|e| format!("cannot save the project: {e}"))
    }
    pub fn load(file: &Path) -> Res<Self> {
        let b = std::fs::read(file).map_err(|e| format!("cannot open {}: {e}", file.display()))?;
        let mut p: Project = serde_json::from_slice(&b).map_err(|e| format!("this is not a Zipreel project: {e}"))?;
        let dir = file.parent().unwrap_or(Path::new(".")).to_path_buf();
        p.paths(|x| {
            if x.is_relative() {
                *x = dir.join(&*x);
            }
        });
        p.fps = p.fps.clamp(1, 120);
        p.clips.retain(|c| c.speed > 0.0 && c.src_out > c.src_in && p.media.iter().any(|m| m.id == c.media));
        Ok(p)
    }
}

pub fn clock(t: f64) -> String {
    let s = t.max(0.0) as u64;
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn demo() -> Project {
        let mut p = Project::new("t");
        p.media.push(Media { id: 1, name: "a".into(), duration: 10.0, still: false, video: Some("a.mkv".into()), size: (1920, 1080), camera: None, mic: None, mic_clean: None, system: None });
        p.next_id = 1;
        p.add_clip(1, 0);
        p
    }
    fn zoom(p: &mut Project, start: f64, dur: f64) {
        let id = p.id();
        p.overlays.push(Overlay { id, start, dur, kind: Kind::Zoom { x: 0.5, y: 0.5, scale: 2.0 } });
    }
    #[test]
    fn split_and_ripple() {
        let mut p = demo();
        zoom(&mut p, 7.0, 1.0);
        zoom(&mut p, 3.2, 0.5);
        assert!(p.split(3.0) && p.split(4.0) && !p.split(4.0));
        assert_eq!(p.clips.len(), 3);
        p.cut(3.0, 4.0);
        assert_eq!(p.clips.len(), 2);
        assert!((p.main_len() - 9.0).abs() < 1e-9);
        assert_eq!(p.overlays.len(), 1, "overlay inside the cut is gone");
        assert!((p.overlays[0].start - 6.0).abs() < 1e-9, "later overlay moved up");
        assert!((p.clips[1].src_in - 4.0).abs() < 1e-9);
    }
    #[test]
    fn cut_inside_one_clip_with_speed() {
        let mut p = demo();
        p.clips[0].speed = 2.0;
        p.cut(1.0, 2.0);
        assert_eq!(p.clips.len(), 2);
        assert_eq!((p.clips[0].src_out, p.clips[1].src_in), (2.0, 4.0));
        assert_ne!(p.clips[0].id, p.clips[1].id);
        assert!((p.main_len() - 4.0).abs() < 1e-9);
    }
    #[test]
    fn chapters_start_at_zero() {
        let mut p = demo();
        p.markers.push(Marker { t: 65.4, name: "Setup".into() });
        assert_eq!(p.chapters(), "0:00 Intro\n1:05 Setup\n");
    }
    #[test]
    fn saves_relative_paths() {
        let d = std::env::temp_dir().join(format!("zr-proj-{}", std::process::id()));
        let mut p = demo();
        p.media[0].video = Some(d.join("a.mkv"));
        p.save(&d.join("x.zipreel")).unwrap();
        assert!(std::fs::read_to_string(d.join("x.zipreel")).unwrap().contains("\"a.mkv\""));
        assert_eq!(Project::load(&d.join("x.zipreel")).unwrap(), p);
        std::fs::remove_dir_all(d).unwrap();
    }
}
