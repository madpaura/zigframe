use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Default)]
pub enum Source {
    #[default]
    Screen,
    Window,
    Area,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub folder: PathBuf,
    pub source: Source,
    pub monitor: usize,
    pub area: Option<crate::capture::Area>,
    pub fps: u32,
    pub cursor: bool,
    pub countdown: bool,
    pub mic: bool,
    pub mic_id: String,
    pub system: bool,
    pub camera: bool,
    pub camera_id: String,
    /// Other cameras that record at the same time.
    pub more_cameras: Vec<String>,
    /// Start by itself at this minute of the day.
    pub start_at: Option<u32>,
    /// Stop after this many minutes.
    pub stop_after: Option<u32>,
    /// Prefer the graphics chip for encoding.
    pub gpu: bool,
    pub remember_share: bool,
    pub portal_token: Option<String>,
    pub export_height: usize,
    /// 0 to 100. The old name held 0 to 2, so it is not read any more.
    pub export_level: u8,
    pub export_effort: u8,
    pub export_format: crate::media::Format,
    pub export_srt: bool,
    /// Saved style that new recordings get.
    pub style: Option<String>,
    /// Zoom in on clicks as soon as a recording is finished.
    pub auto_zoom: bool,
    /// Write down shortcuts while recording.
    pub keys: bool,
    pub speech_lang: String,
    /// Write captions in English, whatever is spoken.
    pub speech_english: bool,
    pub speech_model: Option<PathBuf>,
    pub recent: Vec<PathBuf>,
    /// How the app looks.
    pub skin: crate::ui::theme::Skin,
    /// Colours that were used before, for the next video.
    pub swatches: Vec<[u8; 3]>,
    /// Own backgrounds that were taken off the list.
    pub hidden: Vec<PathBuf>,
    /// Keep the small bar in sight while recording.
    pub bar: bool,
    /// Also where the system cannot leave it out of the video.
    pub bar_seen: bool,
    /// A new recording joins the open project instead of starting its own.
    pub join: bool,
}
impl Default for Settings {
    fn default() -> Self {
        let base = dirs::video_dir().or_else(dirs::home_dir).unwrap_or_default();
        Settings {
            folder: crate::names::videos(&base),
            source: Source::Screen,
            monitor: 0,
            area: None,
            fps: 30,
            cursor: true,
            countdown: true,
            mic: true,
            mic_id: String::new(),
            system: true,
            camera: false,
            camera_id: String::new(),
            more_cameras: vec![],
            start_at: None,
            stop_after: None,
            gpu: true,
            remember_share: true,
            portal_token: None,
            export_height: 1080,
            export_level: 80,
            export_effort: 1,
            export_format: Default::default(),
            export_srt: false,
            style: None,
            auto_zoom: false,
            keys: false,
            speech_lang: "auto".into(),
            speech_english: false,
            speech_model: None,
            recent: vec![],
            skin: Default::default(),
            swatches: vec![],
            hidden: vec![],
            bar: true,
            bar_seen: false,
            join: false,
        }
    }
}
fn file() -> Option<PathBuf> {
    Some(crate::names::config()?.join("settings.json"))
}
impl Settings {
    pub fn load() -> Self {
        file().and_then(|f| std::fs::read(f).ok()).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }
    pub fn save(&self) {
        if let Some(f) = file() {
            let _ = std::fs::create_dir_all(f.parent().unwrap());
            let _ = std::fs::write(f, serde_json::to_vec_pretty(self).unwrap());
        }
    }
    pub fn add_recent(&mut self, p: PathBuf) {
        self.recent.retain(|r| *r != p);
        self.recent.insert(0, p);
        // What was deleted goes first. It is not shown, but may come back with a drive that is not plugged in.
        while self.recent.len() > 12 {
            let i = self.recent.iter().skip(1).rposition(|r| !crate::names::is_there(r)).map_or(self.recent.len() - 1, |i| i + 1);
            self.recent.remove(i);
        }
    }
}
