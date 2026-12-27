//! The edit: a magnetic main track plus overlays pinned to timeline time.
use crate::media::{self, Res};
use crate::record::Manifest;
use serde::{Deserialize, Serialize};
use crate::speech::Transcript;
use std::path::{Path, PathBuf};
use std::sync::Arc;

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

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
pub struct Media {
    pub id: Id,
    pub name: String,
    pub duration: f64,
    pub still: bool,
    /// Picture size and file.
    pub video: Option<PathBuf>,
    pub size: (u32, u32),
    pub camera: Option<PathBuf>,
    /// Other cameras of the same recording.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub more_cams: Vec<PathBuf>,
    /// The pointer's path, when the picture does not show the pointer itself.
    #[serde(default)]
    pub mouse: Option<PathBuf>,
    /// The shortcuts that were pressed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keys: Option<PathBuf>,
    /// 48 kHz stereo WAV files, read straight from disk.
    pub mic: Option<PathBuf>,
    pub mic_clean: Option<PathBuf>,
    /// The clean voice without the echo of the room.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mic_dry: Option<PathBuf>,
    pub system: Option<PathBuf>,
    /// What was said, once someone asked for it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub words: Option<Arc<Transcript>>,
}

impl Media {
    /// Camera number `n`, or the first one when there are fewer.
    pub fn cam(&self, n: usize) -> Option<&PathBuf> {
        n.checked_sub(1).and_then(|n| self.more_cams.get(n)).or(self.camera.as_ref())
    }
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
/// What happens to the room behind the person on camera.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Default)]
pub enum Behind {
    #[default]
    Keep,
    /// The person is recognised.
    Person,
    /// A plain coloured wall is recognised.
    Green,
}
/// Colour correction. Zero is untouched, the ends are -1 and 1.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Tune {
    pub light: f64,
    pub contrast: f64,
    pub colour: f64,
    pub warmth: f64,
}
/// How a clip takes over from the one before it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum Join {
    #[default]
    Cut,
    Dissolve,
    Slide,
    Wipe,
    Zoom,
    Flash,
    /// The screen and the camera move from their old places to the new ones.
    Glide,
    // The rest is explained in joins.rs.
    Black,
    Blur,
    Ink,
    Leak,
    Burn,
    Cover,
    Reveal,
    Whip,
    Drop,
    Slices,
    Pull,
    Spin,
    Pop,
    Shrink,
    Split,
    Circle,
    Diamond,
    Clock,
    Blinds,
    Tiles,
    Cube,
    Flip,
    Page,
    Doors,
    Pixels,
    Glitch,
    Ripple,
    Swirl,
}
/// Where something moves.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Way {
    Left,
    Right,
    Up,
    Down,
}
/// Speed of a clip that shows a single frozen frame: slow enough to stand still, and the usual sums still work.
pub const FROZEN: f64 = 1e-4;

/// How the camera picture is dressed when it sits on top of the screen.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CamStyle {
    /// Width over height. Circles ignore it.
    pub ratio: f64,
    /// Corner radius of the rounded shape, as a fraction of the height.
    pub round: f64,
    /// Outline width as a fraction of the height.
    pub border: f64,
    pub border_color: [u8; 3],
    pub shadow: f64,
    pub mirror: bool,
    pub zoom: f64,
    /// Step aside while the screen is zoomed in.
    pub shrink: bool,
    pub behind: Behind,
    /// The colour of the wall for `Behind::Green`, and how far from it still counts as wall.
    pub green: [u8; 3],
    pub reach: f64,
    /// Blur the room instead of taking it away.
    pub soften: bool,
    pub tune: Tune,
}
impl Default for CamStyle {
    fn default() -> Self {
        CamStyle { ratio: 4.0 / 3.0, round: 0.12, border: 0.0, border_color: [255; 3], shadow: 0.0, mirror: false, zoom: 1.0, shrink: false, behind: Behind::Keep, green: [0, 200, 60], reach: 0.35, soften: false, tune: Tune::default() }
    }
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
    pub cam: CamStyle,
    /// Which camera, from 0.
    pub cam_no: usize,
    pub fade_in: f64,
    pub fade_out: f64,
    /// Speed at the end when it changes along the way, or 0.
    pub ramp: f64,
    pub join: Join,
    pub join_len: f64,
    /// None for the direction that suits the transition.
    pub join_way: Option<Way>,
    pub tune: Tune,
}
impl Default for Clip {
    fn default() -> Self {
        Clip { id: 0, media: 0, src_in: 0.0, src_out: 0.0, speed: 1.0, volume: 1.0, muted: false, layout: Layout::ScreenCam, fill: false, crop: [0.0; 4], cam_pos: (0.89, 0.81), cam_size: 0.3, cam_shape: Shape::Circle, cam: CamStyle::default(), cam_no: 0, fade_in: 0.0, fade_out: 0.0, ramp: 0.0, join: Join::Cut, join_len: 0.6, join_way: None, tune: Tune::default() }
    }
}
impl Clip {
    pub fn len(&self) -> f64 {
        (self.src_out - self.src_in) / self.pace()
    }
    /// Average speed.
    pub fn pace(&self) -> f64 {
        if self.ramp > 0.0 { (self.speed + self.ramp) / 2.0 } else { self.speed }
    }
    /// Speed `t` seconds into the clip.
    pub fn rate(&self, t: f64) -> f64 {
        if self.ramp > 0.0 { self.speed + (self.ramp - self.speed) * (t / self.len()).clamp(0.0, 1.0) } else { self.speed }
    }
    /// Seconds of the recording that have gone by `t` seconds into the clip. Also right before and after the clip.
    pub fn gone(&self, t: f64) -> f64 {
        let l = self.len();
        if self.ramp <= 0.0 || t <= 0.0 {
            t * self.speed
        } else if t > l {
            self.src_out - self.src_in + (t - l) * self.ramp
        } else {
            self.speed * t + (self.ramp - self.speed) * t * t / (2.0 * l)
        }
    }
    /// Place in the recording `t` seconds into the clip.
    pub fn src(&self, t: f64) -> f64 {
        self.src_in + self.gone(t)
    }
    /// The other way round: when a moment of the recording is shown.
    pub fn when(&self, src: f64) -> f64 {
        let x = src - self.src_in;
        let k = (self.ramp - self.speed) / (2.0 * self.len());
        if self.ramp <= 0.0 || k.abs() < 1e-9 {
            return x / self.speed;
        }
        ((self.speed * self.speed + 4.0 * k * x).max(0.0).sqrt() - self.speed) / (2.0 * k)
    }
    pub fn frozen(&self) -> bool {
        self.speed <= FROZEN * 1.01
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum TextStyle {
    Title,
    LowerThird,
    Caption,
}
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Default)]
pub enum Anim {
    None,
    #[default]
    Fade,
    Pop,
    Slide,
    /// Letter by letter.
    Type,
    /// Word by word.
    Words,
}
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Default)]
pub enum Align {
    Left,
    #[default]
    Middle,
    Right,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TextLook {
    pub font: String,
    pub bold: bool,
    pub italic: bool,
    pub upper: bool,
    pub align: Align,
    /// Colour and strength of the plate behind the text, when there is one.
    pub plate: [u8; 3],
    pub plate_alpha: f64,
    /// Outline width as a fraction of the letter size.
    pub outline: f64,
    pub outline_color: [u8; 3],
    pub shadow: bool,
    pub anim: Anim,
}
impl Default for TextLook {
    fn default() -> Self {
        TextLook { font: "Inter".into(), bold: true, italic: false, upper: false, align: Align::Middle, plate: [16, 18, 24], plate_alpha: 0.78, outline: 0.0, outline_color: [0; 3], shadow: true, anim: Anim::Fade }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Form {
    Arrow,
    Line,
    Box,
    Ellipse,
    /// A highlighter pen.
    Marker,
    /// A numbered dot.
    Step,
}

/// How captions show which word is being said.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Default)]
pub enum Karaoke {
    #[default]
    Off,
    /// The word lights up.
    Light,
    /// Words appear as they are said.
    Grow,
    /// One big word at a time.
    Single,
}
/// Captions made from the transcript.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Captions {
    pub show: bool,
    pub y: f64,
    pub size: f64,
    pub color: [u8; 3],
    pub accent: [u8; 3],
    pub karaoke: Karaoke,
    /// Most letters at a time.
    pub most: usize,
    pub backing: bool,
    pub look: TextLook,
}
impl Default for Captions {
    fn default() -> Self {
        Captions { show: false, y: 0.88, size: 0.05, color: [255; 3], accent: [255, 214, 10], karaoke: Karaoke::Off, most: 42, backing: true, look: TextLook::default() }
    }
}

/// How a zoom moves in and out.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Default)]
pub enum Ease {
    #[default]
    Smooth,
    Quick,
    Gentle,
    Even,
    Spring,
}
impl Ease {
    /// Seconds a move takes.
    fn time(self) -> f64 {
        match self {
            Ease::Smooth | Ease::Even => 0.6,
            Ease::Quick => 0.35,
            Ease::Gentle => 1.3,
            Ease::Spring => 0.9,
        }
    }
    pub fn at(self, k: f64) -> f64 {
        match self {
            Ease::Smooth => k * k * (3.0 - 2.0 * k),
            Ease::Quick => 1.0 - (1.0 - k).powi(4),
            Ease::Gentle => k * k * k * (k * (6.0 * k - 15.0) + 10.0),
            Ease::Even => k,
            Ease::Spring => 1.0 - (-6.0 * k).exp() * (8.0 * k).cos() * (1.0 - k),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Kind {
    Text { text: String, style: TextStyle, x: f64, y: f64, size: f64, color: [u8; 3], backing: bool, #[serde(default)] look: TextLook },
    Shape {
        form: Form,
        /// Top left and size; for lines and arrows from x, y to x + w, y + h.
        x: f64,
        y: f64,
        w: f64,
        h: f64,
        color: [u8; 3],
        /// Line width as a fraction of the picture's short side.
        width: f64,
        fill: bool,
        /// The number of a step.
        n: u32,
        /// Stays on its place in the recording while the view zooms.
        pinned: bool,
    },
    Image { path: PathBuf, x: f64, y: f64, w: f64, opacity: f32 },
    Zoom {
        x: f64,
        y: f64,
        scale: f64,
        /// Move with the mouse instead of looking at x, y.
        #[serde(default)]
        follow: bool,
        #[serde(default)]
        ease: Ease,
        /// Leans the picture sideways and backwards, in degrees.
        #[serde(default)]
        tilt: (f64, f64),
    },
    Blur { x: f64, y: f64, w: f64, h: f64 },
    Audio { media: Id, src_in: f64, volume: f32, fade_in: f64, fade_out: f64, duck: bool },
}
impl Kind {
    pub fn zoom(scale: f64, follow: bool) -> Kind {
        Kind::Zoom { x: 0.5, y: 0.5, scale, follow, ease: Ease::Smooth, tilt: (0.0, 0.0) }
    }
    /// Where it is, for everything that can move.
    pub fn place(&mut self) -> Option<(&mut f64, &mut f64)> {
        match self {
            Kind::Text { x, y, .. } | Kind::Shape { x, y, .. } | Kind::Image { x, y, .. } | Kind::Blur { x, y, .. } => Some((x, y)),
            _ => None,
        }
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Overlay {
    pub id: Id,
    pub start: f64,
    pub dur: f64,
    pub kind: Kind,
    /// Stops along the way, for things that move: seconds after the start, x, y.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub path: Vec<[f64; 3]>,
}
impl Overlay {
    pub fn new(id: Id, start: f64, dur: f64, kind: Kind) -> Overlay {
        Overlay { id, start, dur, kind, path: vec![] }
    }
    pub fn end(&self) -> f64 {
        self.start + self.dur
    }
    /// The kind with its place at time t, for things that move.
    pub fn placed(&self, t: f64) -> std::borrow::Cow<'_, Kind> {
        if self.path.is_empty() {
            return std::borrow::Cow::Borrowed(&self.kind);
        }
        let mut k = self.kind.clone();
        if let Some((x, y)) = k.place() {
            (*x, *y) = self.stop(t - self.start);
        }
        std::borrow::Cow::Owned(k)
    }
    fn stop(&self, t: f64) -> (f64, f64) {
        let v = &self.path;
        let i = v.partition_point(|s| s[0] <= t);
        let (a, b) = (v[i.max(1) - 1], v[i.min(v.len() - 1)]);
        let k = if b[0] > a[0] { ((t - a[0]) / (b[0] - a[0])).clamp(0.0, 1.0) } else { 0.0 };
        // Close stops come from tracking and are followed exactly; far ones are a move that starts and ends softly.
        let k = if b[0] - a[0] > 0.3 { k * k * (3.0 - 2.0 * k) } else { k };
        (a[1] + (b[1] - a[1]) * k, a[2] + (b[2] - a[2]) * k)
    }
    /// Moves it to x, y; something that travels gets a stop at time t.
    pub fn put(&mut self, t: f64, to: (f64, f64)) {
        if !self.path.is_empty() {
            let t = (t - self.start).clamp(0.0, self.dur);
            self.path.retain(|s| (s[0] - t).abs() > 0.05);
            self.path.push([t, to.0, to.1]);
            self.path.sort_by(|a, b| a[0].total_cmp(&b[0]));
        }
        if let Some((x, y)) = self.kind.place() {
            (*x, *y) = to;
        }
    }
    /// The start moved while everything else stays where it is.
    pub fn shift_path(&mut self, by: f64) {
        self.path.iter_mut().for_each(|s| s[0] -= by);
    }
    /// How far a zoom has got, 0 to 1.
    pub fn moved(&self, t: f64) -> f64 {
        let Kind::Zoom { ease, .. } = self.kind else { return 0.0 };
        let r = ease.time().min(self.dur / 2.0).max(1e-6);
        let (a, b) = ((t - self.start) / r, (self.end() - t) / r);
        if a <= b { ease.at(a.clamp(0.0, 1.0)) } else { let b = b.clamp(0.0, 1.0); if ease == Ease::Quick || ease == Ease::Spring { 1.0 - ease.at(1.0 - b) } else { ease.at(b) } }
    }
    pub fn lane(&self) -> usize {
        match self.kind {
            Kind::Text { .. } | Kind::Image { .. } | Kind::Shape { .. } => 0,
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

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Default)]
pub enum Back {
    #[default]
    Preset,
    Color,
    Picture,
    /// The recording itself, enlarged and out of focus.
    Screen,
    /// Slowly drifting colours.
    Moving,
    /// Four colours that flow into each other.
    Glow,
    /// One of the drawn pictures in `scenes`.
    Scene,
}
/// What a drawn background shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum Scene {
    #[default]
    Halo,
    Orbits,
    Silk,
    Liquid,
    Lights,
    Beams,
    Bokeh,
    Horizon,
    Waves,
    Dots,
    Grid,
    Drive,
    Night,
    Contours,
    Grain,
    Crystal,
    Rings,
    Shapes,
    Comic,
}
/// A device or window drawn around the screen.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Default)]
pub enum Frame {
    #[default]
    None,
    Window,
    Browser,
    Laptop,
    Phone,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Look {
    pub kind: Back,
    /// For `Back::Color`: a gradient between the two, or plain when they are equal.
    pub colors: [[u8; 3]; 2],
    pub picture: Option<PathBuf>,
    /// Softens the picture, 0 to 1.
    pub blur: f64,
    pub shadow: f64,
    /// Index into `BACKDROPS`.
    pub backdrop: usize,
    pub padding: f64,
    pub radius: f64,
    pub frame: Frame,
    pub frame_light: bool,
    /// What the browser frame shows as its address.
    pub address: String,
    pub motion_blur: bool,
    /// The colours of `Back::Glow`.
    pub glow: [[u8; 3]; 4],
    /// Direction of the colours in `Back::Color`, in degrees.
    pub angle: f64,
    pub scene: Scene,
    /// The colours of `Back::Scene`, the ground first.
    pub scene_colors: [[u8; 3]; 4],
    /// Lets a soft scene move slowly.
    pub drift: bool,
}
impl Default for Look {
    fn default() -> Self {
        Look { kind: Back::Preset, colors: [[40, 44, 60], [90, 70, 140]], picture: None, blur: 0.0, shadow: 0.0, backdrop: 0, padding: 0.0, radius: 0.0, frame: Frame::None, frame_light: false, address: String::new(), motion_blur: false, glow: GLOWS[0].1, angle: 45.0, scene: Scene::Halo, scene_colors: crate::scenes::SCENES[0].2, drift: false }
    }
}
/// Diagonal gradients, from top left to bottom right.
pub const GLOWS: [(&str, [[u8; 3]; 4]); 12] = [
    ("Aurora", [[18, 32, 74], [36, 122, 148], [88, 60, 178], [22, 180, 150]]),
    ("Peach", [[255, 176, 136], [255, 120, 140], [255, 214, 150], [214, 100, 190]]),
    ("Deep sea", [[8, 22, 58], [14, 74, 130], [10, 40, 92], [30, 150, 190]]),
    ("Candy", [[255, 140, 200], [140, 120, 255], [255, 196, 160], [90, 190, 255]]),
    ("Ember", [[52, 14, 28], [220, 70, 40], [110, 24, 60], [255, 160, 70]]),
    ("Meadow", [[196, 236, 170], [110, 200, 160], [240, 240, 170], [70, 160, 150]]),
    ("Dusk", [[40, 24, 84], [230, 110, 130], [70, 50, 140], [255, 180, 120]]),
    ("Ice", [[226, 240, 252], [176, 208, 244], [240, 232, 252], [198, 226, 236]]),
    ("Night code", [[10, 14, 26], [0, 90, 160], [22, 20, 48], [0, 122, 204]]),
    ("Graphite", [[34, 36, 42], [70, 74, 86], [22, 24, 28], [96, 100, 112]]),
    ("Royal", [[60, 20, 140], [150, 60, 230], [24, 14, 80], [80, 110, 250]]),
    ("Cream", [[250, 240, 224], [246, 220, 198], [255, 250, 240], [234, 212, 206]]),
];
pub const BACKDROPS: [(&str, [u8; 3], [u8; 3]); 16] = [
    ("Black", [0, 0, 0], [0, 0, 0]),
    ("White", [245, 245, 247], [245, 245, 247]),
    ("Slate", [30, 41, 59], [71, 85, 105]),
    ("Ocean", [14, 116, 144], [30, 58, 138]),
    ("Sunset", [251, 146, 60], [190, 24, 93]),
    ("Forest", [22, 101, 52], [101, 163, 13]),
    ("Violet", [91, 33, 182], [219, 39, 119]),
    ("Sand", [254, 243, 199], [251, 191, 136]),
    ("Indigo", [30, 27, 75], [99, 102, 241]),
    ("Rose", [136, 19, 55], [251, 113, 133]),
    ("Mint", [167, 243, 208], [45, 212, 191]),
    ("Sky", [186, 230, 253], [56, 189, 248]),
    ("Gold", [120, 53, 15], [245, 158, 11]),
    ("Plum", [59, 7, 100], [168, 85, 247]),
    ("Steel", [148, 163, 184], [226, 232, 240]),
    ("Ink", [2, 6, 23], [30, 41, 59]),
];

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Default)]
pub enum Click {
    None,
    #[default]
    Ring,
    Ripple,
}
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Default)]
pub enum Highlight {
    #[default]
    None,
    Glow,
    Spotlight,
}
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Default)]
pub enum Arrow {
    #[default]
    Dark,
    Light,
    Dot,
    Picture,
}
/// How the recorded pointer is drawn.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Pointer {
    pub show: bool,
    pub size: f64,
    pub smooth: f64,
    pub click: Click,
    pub highlight: Highlight,
    pub color: [u8; 3],
    pub hide_idle: bool,
    pub arrow: Arrow,
    /// For `Arrow::Picture`. Its tip is at `tip`, as fractions of the picture.
    pub picture: Option<PathBuf>,
    pub tip: (f64, f64),
    /// Loudness of the click sound.
    pub sound: f32,
}
impl Default for Pointer {
    fn default() -> Self {
        Pointer { show: true, size: 1.5, smooth: 0.5, click: Click::Ring, highlight: Highlight::None, color: [255, 196, 0], hide_idle: false, arrow: Arrow::Dark, picture: None, tip: (0.0, 0.0), sound: 0.0 }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Mix {
    pub mic: f32,
    pub system: f32,
    pub denoise: bool,
    /// Take the echo of the room off the voice.
    pub echo: bool,
    /// Equaliser for the voice: low, middle and high, in decibels.
    pub eq: [f32; 3],
    /// Evens out loud and quiet words, 0 to 1.
    pub level: f32,
    /// Bring the export to YouTube's playback loudness (-14 LUFS).
    pub loudness: bool,
}
impl Default for Mix {
    fn default() -> Self {
        Mix { mic: 1.0, system: 1.0, denoise: true, echo: false, eq: [0.0; 3], level: 0.0, loudness: true }
    }
}

/// How pressed shortcuts are shown.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct KeyLook {
    pub show: bool,
    pub x: f64,
    pub y: f64,
    pub size: f64,
    pub light: bool,
    /// Only shortcuts, not keys like Enter on their own.
    pub only_shortcuts: bool,
}
impl Default for KeyLook {
    fn default() -> Self {
        KeyLook { show: true, x: 0.5, y: 0.9, size: 0.05, light: false, only_shortcuts: false }
    }
}

/// The colours and the font that belong to a channel. Titles, captions, clicks and shapes start with them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Brand {
    pub accent: [u8; 3],
    pub text: [u8; 3],
    pub font: String,
}
impl Default for Brand {
    fn default() -> Self {
        Brand { accent: [255, 92, 66], text: [255; 3], font: "Inter".into() }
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
    pub brand: Brand,
    pub mix: Mix,
    pub pointer: Pointer,
    pub captions: Captions,
    pub keys: KeyLook,
    pub media: Vec<Media>,
    pub clips: Vec<Clip>,
    pub overlays: Vec<Overlay>,
    pub markers: Vec<Marker>,
    /// The part to export, when it is not everything.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub part: Option<[f64; 2]>,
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
        for m in self.part.iter_mut().flatten() {
            if *m > t + 1e-6 {
                *m += d;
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
            // Stops keep their moment on the timeline.
            let from = o.start;
            o.path.iter_mut().for_each(|p| p[0] = map(from + p[0]) - s);
            let keep = e - s > MIN_LEN || e - s >= o.dur - 1e-9;
            (o.start, o.dur) = (s, e - s);
            keep
        });
        self.markers.retain_mut(|m| {
            let keep = m.t <= a + 1e-9 || m.t >= b - 1e-9;
            m.t = map(m.t);
            keep
        });
        self.part = self.part.map(|p| p.map(map)).filter(|p| p[1] - p[0] > MIN_LEN);
    }
    /// Split the main track at t. Returns false at an existing edge.
    pub fn split(&mut self, t: f64) -> bool {
        let Some((i, s)) = self.clip_at(t) else { return false };
        let c = &self.clips[i];
        if t - s < MIN_LEN || s + c.len() - t < MIN_LEN {
            return false;
        }
        let mut b = c.clone();
        let (cut, rate) = (c.src(t - s), c.rate(t - s));
        b.id = self.id();
        b.src_in = cut;
        b.speed = rate;
        b.fade_in = 0.0;
        b.join = Join::Cut;
        if self.clips[i].ramp > 0.0 {
            self.clips[i].ramp = rate;
        }
        self.clips[i].src_out = cut;
        self.clips[i].fade_out = 0.0;
        self.clips.insert(i + 1, b);
        true
    }
    /// Holds the frame at t for `len` seconds.
    pub fn freeze(&mut self, t: f64, len: f64) -> Option<Id> {
        let (i, s) = self.clip_at(t)?;
        let at = self.clips[i].src(t - s).min(self.clips[i].src_out - 1e-3);
        let i = if self.split(t) { i + 1 } else if t - s < MIN_LEN { i } else { i + 1 };
        let near = self.clips.get(i).or(self.clips.get(i.max(1) - 1))?.clone();
        let id = self.id();
        self.clips.insert(i, Clip { id, src_in: at, src_out: at + len * FROZEN, speed: FROZEN, ramp: 0.0, muted: true, fade_in: 0.0, fade_out: 0.0, join: Join::Cut, ..near });
        let t = self.clip_start(i);
        self.open_gap(t, len);
        Some(id)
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
            let at = |t: f64| c.src(t - s);
            let turn = |t: f64| if c.ramp > 0.0 { c.rate(t - s) } else { 0.0 };
            if e <= a + 1e-9 || s >= b - 1e-9 {
                out.push(c.clone());
            } else {
                let head = (a - s > MIN_LEN).then(|| Clip { src_out: at(a), ramp: turn(a), fade_out: 0.0, ..c.clone() });
                let tail = (e - b > MIN_LEN).then(|| Clip { src_in: at(b), speed: c.rate(b - s), fade_in: 0.0, join: Join::Cut, ..c.clone() });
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
    /// Everything on top of the video follows when the stretch from a to b takes `len` seconds instead.
    pub fn stretch(&mut self, a: f64, b: f64, len: f64) {
        if b - a < 1e-6 {
            return;
        }
        let map = |t: f64| if t <= a + 1e-9 { t } else if t >= b - 1e-9 { t + len - (b - a) } else { a + (t - a) * len / (b - a) };
        for o in &mut self.overlays {
            let (s, e) = (map(o.start), map(o.end()));
            if !matches!(o.kind, Kind::Audio { .. }) {
                let from = o.start;
                o.path.iter_mut().for_each(|p| p[0] = map(from + p[0]) - s);
                o.dur = e - s;
            }
            o.start = s;
        }
        self.markers.iter_mut().for_each(|m| m.t = map(m.t));
        self.part = self.part.map(|p| p.map(map));
    }
    /// Splits at both ends of a stretch and returns the clips inside it.
    pub fn isolate(&mut self, a: f64, b: f64) -> std::ops::Range<usize> {
        self.split(a);
        self.split(b);
        let inside: Vec<usize> = self.starts().enumerate().filter(|(_, (s, c))| s + c.len() / 2.0 > a && s + c.len() / 2.0 < b).map(|(i, _)| i).collect();
        match (inside.first(), inside.last()) {
            (Some(&x), Some(&y)) => x..y + 1,
            _ => 0..0,
        }
    }
    /// Gives clip `i` another speed and keeps everything on top of it in step.
    pub fn set_speed(&mut self, i: usize, speed: f64, ramp: f64) {
        let (a, old) = (self.clip_start(i), self.clips[i].len());
        (self.clips[i].speed, self.clips[i].ramp) = (speed, ramp);
        let new = self.clips[i].len();
        self.stretch(a, a + old, new);
    }
    /// Plays the stretch from a to b `k` times as fast as normal. Returns where it ends now.
    pub fn speed(&mut self, a: f64, b: f64, k: f64) -> f64 {
        let range = self.isolate(a, b);
        for i in range.clone() {
            let still = self.media(self.clips[i].media).is_none_or(|m| m.still);
            if !still && !self.clips[i].frozen() {
                self.set_speed(i, k, 0.0);
            }
        }
        if range.is_empty() { b } else { self.clip_start(range.end) }
    }
    /// Takes out everything but the stretch from a to b.
    pub fn keep(&mut self, a: f64, b: f64) {
        self.cut(b, self.main_len());
        self.cut(0.0, a);
    }
    /// Changes the colours and the font of the channel, and of everything that uses them.
    pub fn rebrand(&mut self, new: Brand) {
        let old = std::mem::replace(&mut self.brand, new.clone());
        let turn = |c: &mut [u8; 3], a: [u8; 3], b: [u8; 3]| if *c == a { *c = b };
        if old.accent != new.accent {
            (self.pointer.color, self.captions.accent) = (new.accent, new.accent);
            self.clips.iter_mut().for_each(|c| turn(&mut c.cam.border_color, old.accent, new.accent));
        }
        if old.text != new.text {
            self.captions.color = new.text;
        }
        if old.font != new.font {
            self.captions.look.font = new.font.clone();
        }
        for o in &mut self.overlays {
            match &mut o.kind {
                Kind::Text { color, look, .. } => {
                    turn(color, old.accent, new.accent);
                    turn(color, old.text, new.text);
                    turn(&mut look.plate, old.accent, new.accent);
                    if look.font == old.font {
                        look.font = new.font.clone();
                    }
                }
                Kind::Shape { color, .. } => turn(color, old.accent, new.accent),
                _ => {}
            }
        }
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

    /// Timeline moments of the recorded clicks in clips `range`.
    fn clicks(&self, range: std::ops::Range<usize>) -> Vec<f64> {
        let mut v = vec![];
        for (i, (start, c)) in self.starts().enumerate() {
            let Some(m) = self.media(c.media).and_then(|m| m.mouse.as_ref()).and_then(|f| crate::mouse::get(f)).filter(|_| range.contains(&i)) else { continue };
            let seen = |p: [f32; 2]| p.iter().all(|v| (0.0..=1.0).contains(v));
            v.extend(m.clicks.iter().filter(|k| k.0 >= c.src_in && k.0 < c.src_out && seen(k.1)).map(|k| start + c.when(k.0)));
        }
        v
    }
    /// Adds a zoom around every group of clicks, in place of the mouse-following zooms already there.
    /// Returns how many were added.
    pub fn zoom_on_clicks(&mut self, range: std::ops::Range<usize>, scale: f64) -> usize {
        let mut spans: Vec<(f64, f64)> = vec![];
        let end = self.main_len();
        for t in self.clicks(range.clone()) {
            let (a, b) = ((t - 0.8).max(0.0), (t + 2.0).min(end));
            match spans.last_mut() {
                // A short look back at the whole screen would only be restless.
                Some(s) if a < s.1 + 1.2 => s.1 = b,
                _ => spans.push((a, b)),
            }
        }
        if spans.is_empty() {
            return 0;
        }
        let from = self.clip_start(range.start);
        let to = if range.end < self.clips.len() { self.clip_start(range.end) } else { end };
        self.overlays.retain(|o| !matches!(o.kind, Kind::Zoom { follow: true, .. }) || o.start >= to || o.end() <= from);
        for &(a, b) in &spans {
            let id = self.id();
            self.overlays.push(Overlay::new(id, a, (b - a).max(0.5), Kind::zoom(scale, true)));
        }
        spans.len()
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
            more_cams: (1..=m.more_cameras).map(|i| dir.join(crate::record::camera_file(i))).collect(),
            mouse: f("mouse.txt", m.mouse),
            keys: f("keys.txt", m.keys),
            mic_dry: None,
            mic: f("mic.wav", m.mic),
            mic_clean: None,
            system: f("system.wav", m.system),
            words: None,
        });
        id
    }
    /// Imports any video, picture or sound file. Sound is unpacked into `cache` once.
    pub fn import(&mut self, path: &Path, cache: &Path, progress: &mut dyn FnMut(f64) -> bool) -> Res<Id> {
        let i = media::probe(path)?;
        let mut m = Media { id: 0, name: path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(), duration: i.duration, still: i.is_still, video: None, size: (i.width, i.height), camera: None, more_cams: vec![], mouse: None, keys: None, mic_dry: None, mic: None, mic_clean: None, system: None, words: None };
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
            for p in [&mut m.video, &mut m.camera, &mut m.mouse, &mut m.keys, &mut m.mic_dry, &mut m.mic, &mut m.mic_clean, &mut m.system].into_iter().flatten().chain(&mut m.more_cams) {
                f(p);
            }
        }
        if let Some(p) = &mut self.look.picture {
            f(p);
        }
        for o in &mut self.overlays {
            if let Kind::Image { path, .. } = &mut o.kind {
                f(path);
            }
        }
        if let Some(p) = &mut self.pointer.picture {
            f(p);
        }
    }
    /// Files next to the project are stored relative, so a project folder can be moved.
    pub fn save(&self, file: &Path) -> Res<()> {
        let dir = file.parent().unwrap_or(Path::new("."));
        let mut p = self.clone();
        p.paths(|x| {
            if let Ok(r) = x.strip_prefix(dir) {
                // Forward slashes work on both systems, so a project can move between them.
                *x = if cfg!(windows) { r.to_string_lossy().replace('\\', "/").into() } else { r.to_path_buf() };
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
        let mut p: Project = serde_json::from_slice(&b).map_err(|e| format!("this is not a Zigframe project: {e}"))?;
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
        p.media.push(Media { id: 1, name: "a".into(), duration: 10.0, still: false, video: Some("a.mkv".into()), size: (1920, 1080), more_cams: vec![], mouse: None, keys: None, mic_dry: None, camera: None, mic: None, mic_clean: None, system: None, words: None });
        p.next_id = 1;
        p.add_clip(1, 0);
        p
    }
    fn zoom(p: &mut Project, start: f64, dur: f64) {
        let id = p.id();
        p.overlays.push(Overlay::new(id, start, dur, Kind::zoom(2.0, false)));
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
        p.save(&d.join("x.zigframe")).unwrap();
        assert!(std::fs::read_to_string(d.join("x.zigframe")).unwrap().contains("\"a.mkv\""));
        assert_eq!(Project::load(&d.join("x.zigframe")).unwrap(), p);
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_stretch_changes_speed_with_what_is_on_it() {
        let mut p = Project::new("a");
        p.media.push(Media { id: 1, duration: 10.0, video: Some("v".into()), ..Default::default() });
        p.clips = vec![Clip { id: 2, media: 1, src_out: 10.0, ..Default::default() }];
        let o = |id, a, d| Overlay::new(id, a, d, Kind::zoom(2.0, false));
        p.overlays = vec![o(3, 1.0, 1.0), o(4, 5.0, 1.0), o(5, 8.0, 1.0)];
        p.markers = vec![Marker { t: 9.0, name: "x".into() }];
        // 4 to 6 at half speed takes four seconds.
        assert!((p.speed(4.0, 6.0, 0.5) - 8.0).abs() < 1e-9);
        assert_eq!(p.clips.len(), 3);
        assert!((p.main_len() - 12.0).abs() < 1e-9);
        let at: Vec<(f64, f64)> = p.overlays.iter().map(|o| (o.start, o.dur)).collect();
        assert_eq!(at, [(1.0, 1.0), (6.0, 2.0), (10.0, 1.0)]);
        assert_eq!(p.markers[0].t, 11.0);
        p.keep(4.0, 8.0);
        assert!((p.main_len() - 4.0).abs() < 1e-9 && p.overlays.len() == 1);
    }
    #[test]
    fn a_new_brand_reaches_everything() {
        let mut p = Project::new("a");
        let accent = p.brand.accent;
        p.overlays.push(Overlay::new(9, 0.0, 1.0, Kind::Shape { form: Form::Box, x: 0.0, y: 0.0, w: 0.1, h: 0.1, color: accent, width: 0.01, fill: false, n: 1, pinned: true }));
        p.rebrand(Brand { accent: [1, 2, 3], text: [9; 3], font: "Poppins".into() });
        assert_eq!((p.pointer.color, p.captions.accent, p.captions.color), ([1, 2, 3], [1, 2, 3], [9; 3]));
        assert_eq!(p.captions.look.font, "Poppins");
        assert!(matches!(p.overlays[0].kind, Kind::Shape { color: [1, 2, 3], .. }));
    }
}
