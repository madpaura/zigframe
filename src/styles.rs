//! Saved styles: how a video looks and sounds, kept for the next one. Pictures are copied along.
use crate::media::Res;
use crate::project::*;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Style {
    pub aspect: Aspect,
    pub look: Look,
    pub pointer: Pointer,
    pub captions: Captions,
    pub mix: Mix,
    pub keys: KeyLook,
    /// Layout, camera and colours of a clip; the rest of it is ignored.
    pub clip: Option<Clip>,
    /// Texts, pictures and shapes, and how long the video was that they come from.
    pub items: Vec<Overlay>,
    pub length: f64,
}

/// Styles that come with the app.
pub const READY: [&str; 4] = ["Clean", "Tutorial", "Product demo", "Shorts"];

pub fn dir() -> Option<PathBuf> {
    Some(dirs::config_dir()?.join("zipreel").join("styles"))
}
/// The names of the user's own styles.
pub fn list(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(dir).into_iter().flatten().flatten().filter(|e| e.path().join("style.json").exists()).map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    v.sort_by_key(|n| n.to_lowercase());
    v
}
/// A name that can be a folder.
pub fn tidy(name: &str) -> String {
    let s: String = name.chars().map(|c| if "/\\:*?\"<>|".contains(c) || c.is_control() { '-' } else { c }).take(60).collect();
    s.trim().trim_matches('.').to_string()
}
pub fn load(dir: &Path, name: &str) -> Res<Style> {
    let d = dir.join(name);
    if let Some(s) = ready(name).filter(|_| !d.exists()) {
        return Ok(s);
    }
    let b = std::fs::read(d.join("style.json")).map_err(|e| format!("cannot open the style: {e}"))?;
    let mut s: Style = serde_json::from_slice(&b).map_err(|e| format!("the style is damaged: {e}"))?;
    s.files(|f| {
        if f.is_relative() {
            *f = d.join(&*f);
        }
    });
    Ok(s)
}
pub fn delete(dir: &Path, name: &str) {
    let d = dir.join(name);
    if d.join("style.json").exists() {
        let _ = std::fs::remove_dir_all(d);
    }
}

fn ready(name: &str) -> Option<Style> {
    let mut s = Style::default();
    let mut c = Clip::default();
    match name {
        "Clean" => {
            (s.look.backdrop, s.look.padding, s.look.radius, s.look.shadow) = (2, 0.05, 0.02, 0.5);
            (c.cam_shape, c.cam_size) = (Shape::Rounded, 0.26);
        }
        "Tutorial" => {
            (s.look.backdrop, s.look.padding, s.look.radius, s.look.shadow) = (3, 0.04, 0.02, 0.5);
            (s.pointer.size, s.pointer.highlight, s.pointer.smooth) = (2.0, Highlight::Glow, 0.6);
            (c.cam.border, c.cam.shadow) = (0.02, 0.5);
            (s.mix.level, s.mix.eq) = (0.4, [0.0, 0.0, 2.0]);
        }
        "Product demo" => {
            (s.look.kind, s.look.colors) = (Back::Moving, [[91, 33, 182], [14, 116, 144]]);
            (s.look.padding, s.look.radius, s.look.shadow, s.look.frame, s.look.motion_blur) = (0.07, 0.015, 0.7, Frame::Window, true);
            (s.pointer.size, s.pointer.smooth, s.pointer.click, s.pointer.hide_idle) = (1.8, 0.8, Click::Ripple, true);
            c.layout = Layout::Screen;
        }
        "Shorts" => {
            s.aspect = Aspect::Tall;
            c.layout = Layout::Split;
            s.captions = Captions { show: true, y: 0.62, size: 0.075, karaoke: Karaoke::Light, most: 18, backing: false, look: TextLook { font: "Poppins".into(), outline: 0.12, ..Default::default() }, ..Default::default() };
            s.mix.level = 0.5;
        }
        _ => return None,
    }
    s.clip = Some(c);
    Some(s)
}

impl Style {
    /// Reads the style of a project: of its clip `like`, or the first one with a camera. `items` takes texts, pictures and shapes along.
    pub fn of(p: &Project, like: Option<Id>, items: bool) -> Style {
        let cam = |c: &&Clip| p.media(c.media).is_some_and(|m| m.camera.is_some());
        let clip = p.clips.iter().find(|c| Some(c.id) == like).or(p.clips.iter().find(cam)).or(p.clips.first());
        let items = p.overlays.iter().filter(|o| items && o.lane() == 0).cloned().collect();
        Style { aspect: p.aspect, look: p.look.clone(), pointer: p.pointer.clone(), captions: p.captions.clone(), mix: p.mix.clone(), keys: p.keys.clone(), clip: clip.cloned(), items, length: p.main_len() }
    }
    fn files(&mut self, mut f: impl FnMut(&mut PathBuf)) {
        self.look.picture.iter_mut().for_each(&mut f);
        self.pointer.picture.iter_mut().for_each(&mut f);
        for o in &mut self.items {
            if let Kind::Image { path, .. } = &mut o.kind {
                f(path);
            }
        }
    }
    pub fn save(&self, dir: &Path, name: &str) -> Res<()> {
        // Written beside the old one first, which may hold pictures that this one uses.
        let (to, new) = (dir.join(name), dir.join(format!("{name}.new")));
        let _ = std::fs::remove_dir_all(&new);
        let e = |e: std::io::Error| format!("cannot save the style: {e}");
        std::fs::create_dir_all(&new).map_err(e)?;
        let mut s = self.clone();
        let (mut n, mut bad) = (0, None);
        s.files(|f| {
            n += 1;
            let own = PathBuf::from(format!("{n}.{}", f.extension().map(|e| e.to_string_lossy().into_owned()).unwrap_or("png".into())));
            match std::fs::copy(&*f, new.join(&own)) {
                Ok(_) => *f = own,
                Err(e) => bad = Some(e),
            }
        });
        bad.map_or(Ok(()), |b| Err(e(b)))?;
        std::fs::write(new.join("style.json"), serde_json::to_vec_pretty(&s).unwrap()).map_err(e)?;
        if to.exists() {
            std::fs::remove_dir_all(&to).map_err(e)?;
        }
        std::fs::rename(&new, &to).map_err(e)
    }
    /// The camera and layout of clips `range`.
    pub fn dress(&self, p: &mut Project, range: std::ops::Range<usize>) {
        if let Some(s) = &self.clip {
            for i in range {
                let has = |f: fn(&Media) -> bool| p.media(p.clips[i].media).is_some_and(f);
                let (cam, screen) = (has(|m| m.camera.is_some()), has(|m| m.video.is_some()));
                let c = &mut p.clips[i];
                if cam && screen {
                    c.layout = s.layout;
                }
                (c.cam_pos, c.cam_size, c.cam_shape, c.cam, c.tune) = (s.cam_pos, s.cam_size, s.cam_shape, s.cam.clone(), s.tune);
            }
        }
    }
    /// Dresses clips `range` and, for the parts that belong to the whole video, everything.
    pub fn apply(&self, p: &mut Project, range: std::ops::Range<usize>) {
        (p.aspect, p.look, p.pointer, p.mix, p.keys) = (self.aspect, self.look.clone(), self.pointer.clone(), self.mix.clone(), self.keys.clone());
        // Recordings that show their own pointer must not get a second one.
        p.captions = self.captions.clone();
        self.dress(p, range);
        let len = p.main_len();
        for o in &self.items {
            let mut o = o.clone();
            let (front, back) = (o.start < 1.0, self.length - o.end() < 1.0);
            // A logo stays for the whole video, and an ending stays at the end.
            match (front, back) {
                (true, true) => o.dur = (len - o.start).max(0.5),
                (false, true) => o.start = (len - (self.length - o.start)).max(0.0),
                _ => {}
            }
            if o.start < len {
                o.dur = o.dur.min(len - o.start).max(MIN_LEN);
                o.id = p.id();
                p.overlays.push(o);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_style_travels() {
        let dir = std::env::temp_dir().join(format!("zipreel-styles-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let logo = dir.join("logo.png");
        std::fs::write(&logo, b"picture").unwrap();
        let mut p = Project::new("a");
        p.media.push(Media { id: 1, duration: 10.0, camera: Some("c".into()), video: Some("v".into()), ..Default::default() });
        p.clips = vec![Clip { id: 2, media: 1, src_out: 10.0, cam_size: 0.5, ..Default::default() }];
        p.look.padding = 0.1;
        let img = |a, b| Overlay::new(3, a, b, Kind::Image { path: logo.clone(), x: 0.9, y: 0.1, w: 0.1, opacity: 1.0 });
        p.overlays = vec![img(0.0, 10.0), img(8.0, 2.0)];
        Style::of(&p, None, true).save(&dir, "Mine").unwrap();
        std::fs::remove_file(&logo).unwrap();
        assert_eq!(list(&dir), ["Mine"]);
        let s = load(&dir, "Mine").unwrap();
        // Saving over a style that uses its own pictures keeps them.
        s.save(&dir, "Mine").unwrap();
        let s = load(&dir, "Mine").unwrap();
        let mut q = Project::new("b");
        q.media = p.media.clone();
        q.clips = vec![Clip { id: 2, media: 1, src_out: 4.0, ..Default::default() }];
        s.apply(&mut q, 0..1);
        assert_eq!((q.look.padding, q.clips[0].cam_size), (0.1, 0.5));
        assert_eq!(q.overlays.iter().map(|o| (o.start, o.dur)).collect::<Vec<_>>(), [(0.0, 4.0), (2.0, 2.0)]);
        for o in &q.overlays {
            let Kind::Image { path, .. } = &o.kind else { panic!() };
            assert_eq!(std::fs::read(path).unwrap(), b"picture");
        }
        assert!(READY.iter().all(|n| load(&dir, n).is_ok()));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
