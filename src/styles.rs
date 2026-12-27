//! Saved styles: how a video looks and sounds, kept for the next one. Pictures are copied along.
use crate::media::Res;
use crate::project::*;
use base64::Engine;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Style {
    pub aspect: Aspect,
    pub look: Look,
    pub brand: Option<Brand>,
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
pub const READY: [&str; 20] = ["Clean", "Release notes", "Tutorial", "Product demo", "Keynote", "Aurora", "Sunset", "Studio", "Terminal", "Paper", "Bold", "Shorts", "Launch", "Silk", "Code class", "Night drive", "Playful", "Calm sea", "Soft launch", "Deep violet"];

pub fn dir() -> Option<PathBuf> {
    Some(crate::names::config()?.join("styles"))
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
    let b = std::fs::read(d.join("style.json")).map_err(|e| format!("cannot open the theme: {e}"))?;
    let mut s: Style = serde_json::from_slice(&b).map_err(|e| format!("the theme is damaged: {e}"))?;
    s.files(|f| {
        if f.is_relative() {
            *f = d.join(&*f);
        }
    });
    Ok(s)
}
/// A name that is still free, starting from this one.
pub fn free(dir: &Path, name: &str) -> String {
    (1..).map(|n| if n == 1 { name.to_string() } else { format!("{name} {n}") }).find(|n| !dir.join(n).exists() && !READY.contains(&n.as_str())).unwrap()
}
pub fn rename(dir: &Path, old: &str, new: &str) -> Res<()> {
    if dir.join(new).exists() {
        return Err(format!("there is already a theme called {new}"));
    }
    std::fs::rename(dir.join(old), dir.join(new)).map_err(|e| format!("cannot rename the theme: {e}"))
}

/// A theme in one file, to give away: the style and the pictures it uses.
#[derive(Serialize, Deserialize)]
struct Parcel {
    #[serde(alias = "zipreel_theme")]
    zigframe_theme: u32,
    name: String,
    style: Style,
    /// File name and content, in base 64.
    files: Vec<(String, String)>,
}
/// The ending of such a file.
pub const PARCEL: &str = "zigframetheme";
/// The same from before the app got its present name.
pub const OLD_PARCEL: &str = "zipreeltheme";
pub fn is_parcel(f: &Path) -> bool {
    f.extension().is_some_and(|e| e == PARCEL || e == OLD_PARCEL)
}
pub fn pack(dir: &Path, name: &str, to: &Path) -> Res<()> {
    let mut style = load(dir, name)?;
    let (mut files, mut bad) = (vec![], None);
    style.files(|f| match std::fs::read(&*f) {
        Ok(b) => {
            let own = format!("{}.{}", files.len() + 1, f.extension().map(|e| e.to_string_lossy().into_owned()).unwrap_or("png".into()));
            files.push((own.clone(), base64::engine::general_purpose::STANDARD.encode(b)));
            *f = own.into();
        }
        Err(e) => bad = Some(format!("cannot read {}: {e}", f.display())),
    });
    if let Some(e) = bad {
        return Err(e);
    }
    let p = Parcel { zigframe_theme: 1, name: name.into(), style, files };
    std::fs::write(to, serde_json::to_vec(&p).unwrap()).map_err(|e| format!("cannot save the theme: {e}"))
}
/// Adds a theme from such a file and returns its name.
pub fn unpack(dir: &Path, from: &Path) -> Res<String> {
    let b = std::fs::read(from).map_err(|e| format!("cannot open the theme: {e}"))?;
    let p: Parcel = serde_json::from_slice(&b).map_err(|_| "this is not a Zigframe theme".to_string())?;
    let tmp = std::env::temp_dir().join(format!("zigframe-theme-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).map_err(|e| e.to_string())?;
    // The file comes from someone else: only plain names of pictures count, inside our own folder.
    let plain = |n: &str| !n.is_empty() && n.len() < 40 && n.chars().all(|c| c.is_ascii_alphanumeric() || c == '.') && !n.starts_with('.');
    let mut have = vec![];
    for (n, data) in &p.files {
        let b = base64::engine::general_purpose::STANDARD.decode(data).ok().filter(|_| plain(n)).ok_or("the theme is damaged")?;
        std::fs::write(tmp.join(n), b).map_err(|e| e.to_string())?;
        have.push(n.clone());
    }
    let (mut style, mut bad) = (p.style, false);
    style.files(|f| match f.to_str().filter(|n| have.iter().any(|h| h == n)) {
        Some(n) => *f = tmp.join(n),
        None => bad = true,
    });
    if bad {
        return Err("the theme is damaged".into());
    }
    let name = Some(tidy(&p.name)).filter(|n| !n.is_empty()).unwrap_or("Theme".into());
    let name = free(dir, &name);
    let r = style.save(dir, &name).map(|_| name);
    let _ = std::fs::remove_dir_all(&tmp);
    r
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
    let l = &mut s.look;
    // Border, corners, shadow.
    let stage = |l: &mut Look, p: f64, r: f64, d: f64| (l.padding, l.radius, l.shadow) = (p, r, d);
    let glow = |l: &mut Look, n: &str| {
        l.kind = Back::Glow;
        l.glow = GLOWS.iter().find(|g| g.0 == n).unwrap().1;
    };
    let scene = |l: &mut Look, n: &str| {
        let s = crate::scenes::SCENES.iter().find(|s| s.0 == n).unwrap();
        (l.kind, l.scene, l.scene_colors) = (Back::Scene, s.1, s.2);
    };
    let brand = |accent, font: &str| Some(Brand { accent, text: [255; 3], font: font.into() });
    match name {
        "Clean" => {
            stage(l, 0.05, 0.02, 0.5);
            l.backdrop = 2;
            s.brand = brand([255, 92, 66], "Inter");
            (c.cam_shape, c.cam_size) = (Shape::Rounded, 0.26);
        }
        "Release notes" => {
            stage(l, 0.075, 0.012, 0.8);
            glow(l, "Night code");
            (l.frame, l.motion_blur) = (Frame::Window, true);
            s.brand = brand([0, 152, 255], "Inter");
            (s.pointer.size, s.pointer.smooth, s.pointer.click, s.pointer.hide_idle) = (1.8, 0.8, Click::Ripple, true);
            (c.cam_shape, c.cam_size, c.cam.round, c.cam.shadow) = (Shape::Rounded, 0.24, 0.16, 0.6);
        }
        "Tutorial" => {
            stage(l, 0.04, 0.02, 0.5);
            l.backdrop = 3;
            s.brand = brand([255, 196, 0], "Inter");
            (s.pointer.size, s.pointer.highlight, s.pointer.smooth) = (2.0, Highlight::Glow, 0.6);
            (c.cam.border, c.cam.shadow) = (0.02, 0.5);
            (s.mix.level, s.mix.eq) = (0.4, [0.0, 0.0, 2.0]);
        }
        "Product demo" => {
            stage(l, 0.07, 0.015, 0.7);
            (l.kind, l.colors, l.frame, l.motion_blur) = (Back::Moving, [[91, 33, 182], [14, 116, 144]], Frame::Window, true);
            s.brand = brand([167, 139, 250], "Poppins");
            (s.pointer.size, s.pointer.smooth, s.pointer.click, s.pointer.hide_idle) = (1.8, 0.8, Click::Ripple, true);
            c.layout = Layout::Screen;
        }
        "Keynote" => {
            stage(l, 0.09, 0.02, 0.9);
            glow(l, "Graphite");
            l.motion_blur = true;
            s.brand = brand([120, 180, 255], "Poppins");
            (s.pointer.size, s.pointer.smooth) = (1.8, 0.8);
            (c.cam_shape, c.cam_size, c.cam.round, c.cam.shadow) = (Shape::Rounded, 0.3, 0.2, 0.7);
        }
        "Aurora" => {
            stage(l, 0.065, 0.025, 0.7);
            glow(l, "Aurora");
            s.brand = brand([80, 240, 200], "Poppins");
            (c.cam.border, c.cam.border_color, c.cam.shadow) = (0.02, [80, 240, 200], 0.5);
        }
        "Sunset" => {
            stage(l, 0.065, 0.03, 0.6);
            glow(l, "Peach");
            s.brand = brand([255, 94, 120], "Poppins");
            (c.cam.border, c.cam.shadow) = (0.03, 0.5);
        }
        "Studio" => {
            stage(l, 0.06, 0.02, 0.7);
            glow(l, "Dusk");
            (l.frame, l.frame_light) = (Frame::Browser, false);
            s.brand = brand([255, 170, 110], "Inter");
            (s.pointer.highlight, s.pointer.smooth) = (Highlight::Glow, 0.7);
            (c.layout, c.cam.shadow) = (Layout::Split, 0.5);
        }
        "Terminal" => {
            stage(l, 0.05, 0.01, 0.6);
            (l.backdrop, l.frame) = (15, Frame::Window);
            s.brand = brand([74, 246, 140], "JetBrains Mono");
            (c.cam_shape, c.cam_size, c.cam.border, c.cam.border_color) = (Shape::Square, 0.22, 0.015, [74, 246, 140]);
        }
        "Paper" => {
            stage(l, 0.07, 0.012, 0.45);
            glow(l, "Cream");
            (l.frame, l.frame_light) = (Frame::Window, true);
            s.brand = Some(Brand { accent: [190, 84, 40], text: [52, 40, 32], font: "Playfair Display".into() });
            s.captions.look.plate = [250, 243, 232];
            (c.cam.border, c.cam.shadow) = (0.03, 0.35);
        }
        "Launch" => {
            stage(l, 0.085, 0.018, 0.9);
            scene(l, "Horizon blue");
            l.motion_blur = true;
            s.brand = brand([120, 190, 255], "Inter");
            (s.pointer.size, s.pointer.smooth, s.pointer.click, s.pointer.hide_idle) = (1.8, 0.8, Click::Ripple, true);
            c.layout = Layout::Screen;
        }
        "Soft launch" => {
            stage(l, 0.085, 0.022, 0.45);
            scene(l, "Soft lilac");
            (l.drift, l.motion_blur) = (true, true);
            s.brand = Some(Brand { accent: [124, 58, 237], text: [28, 22, 48], font: "Poppins".into() });
            s.captions.look.plate = [255, 255, 255];
            (s.pointer.size, s.pointer.smooth, s.pointer.click, s.pointer.hide_idle) = (1.8, 0.8, Click::Ripple, true);
            (c.cam_shape, c.cam_size, c.cam.round, c.cam.shadow) = (Shape::Rounded, 0.26, 0.2, 0.35);
        }
        "Deep violet" => {
            stage(l, 0.08, 0.02, 0.9);
            scene(l, "Deep violet");
            (l.drift, l.motion_blur) = (true, true);
            s.brand = brand([176, 120, 255], "Inter");
            (s.pointer.size, s.pointer.smooth) = (1.8, 0.8);
            (c.cam_shape, c.cam_size, c.cam.border, c.cam.border_color) = (Shape::Circle, 0.3, 0.015, [176, 120, 255]);
        }
        "Silk" => {
            stage(l, 0.075, 0.025, 0.8);
            scene(l, "Silk violet");
            (l.drift, l.motion_blur) = (true, true);
            s.brand = brand([255, 130, 190], "Poppins");
            (s.pointer.size, s.pointer.smooth) = (1.8, 0.8);
            (c.cam_shape, c.cam_size, c.cam.round, c.cam.shadow) = (Shape::Rounded, 0.28, 0.2, 0.6);
        }
        "Code class" => {
            stage(l, 0.065, 0.012, 0.8);
            scene(l, "Grid night");
            l.frame = Frame::Window;
            s.brand = brand([0, 190, 255], "JetBrains Mono");
            (s.pointer.size, s.pointer.highlight, s.pointer.smooth) = (1.8, Highlight::Glow, 0.6);
            (c.cam_shape, c.cam_size, c.cam.border, c.cam.border_color) = (Shape::Rounded, 0.24, 0.015, [0, 190, 255]);
        }
        "Night drive" => {
            stage(l, 0.075, 0.015, 0.8);
            scene(l, "Night drive");
            s.brand = brand([255, 70, 170], "Anton");
            (c.cam.border, c.cam.border_color, c.cam.shadow) = (0.025, [40, 220, 255], 0.6);
        }
        "Playful" => {
            stage(l, 0.075, 0.035, 0.45);
            scene(l, "Shapes");
            s.brand = brand([255, 92, 88], "Poppins");
            (s.pointer.size, s.pointer.click) = (2.2, Click::Ripple);
            (c.cam_shape, c.cam_size, c.cam.border, c.cam.border_color) = (Shape::Circle, 0.32, 0.035, [40, 120, 240]);
        }
        "Calm sea" => {
            stage(l, 0.07, 0.025, 0.6);
            scene(l, "Waves ocean");
            s.brand = brand([20, 110, 200], "Inter");
            (c.cam_shape, c.cam_size, c.cam.round, c.cam.shadow) = (Shape::Rounded, 0.26, 0.2, 0.5);
        }
        "Bold" => {
            stage(l, 0.045, 0.035, 0.0);
            (l.kind, l.colors) = (Back::Color, [[255, 214, 0], [255, 214, 0]]);
            s.brand = brand([230, 30, 60], "Anton");
            (s.pointer.size, s.pointer.click) = (2.4, Click::Ripple);
            (c.cam_shape, c.cam_size, c.cam.border, c.cam.border_color) = (Shape::Circle, 0.36, 0.04, [20, 20, 24]);
        }
        "Shorts" => {
            s.aspect = Aspect::Tall;
            c.layout = Layout::Split;
            s.brand = brand([255, 214, 10], "Poppins");
            s.captions = Captions { show: true, y: 0.62, size: 0.075, karaoke: Karaoke::Light, most: 18, backing: false, look: TextLook { font: "Poppins".into(), outline: 0.12, ..Default::default() }, ..Default::default() };
            s.mix.level = 0.5;
        }
        _ => return None,
    }
    if let Some(b) = &s.brand {
        (s.pointer.color, s.captions.accent, s.captions.color, s.captions.look.font) = (b.accent, b.accent, b.text, b.font.clone());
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
        Style { aspect: p.aspect, look: p.look.clone(), brand: Some(p.brand.clone()), pointer: p.pointer.clone(), captions: p.captions.clone(), mix: p.mix.clone(), keys: p.keys.clone(), clip: clip.cloned(), items, length: p.main_len() }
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
        let e = |e: std::io::Error| format!("cannot save the theme: {e}");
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
        (p.aspect, p.look, p.mix, p.keys) = (self.aspect, self.look.clone(), self.mix.clone(), self.keys.clone());
        if let Some(b) = &self.brand {
            // Titles that are there already change with it.
            p.rebrand(b.clone());
        }
        // Recordings that show their own pointer must not get a second one.
        let show = p.pointer.show;
        p.pointer = Pointer { show: show && self.pointer.show, ..self.pointer.clone() };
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
        let dir = std::env::temp_dir().join(format!("zigframe-styles-{}", std::process::id()));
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
        // Given away in one file and taken in again under a free name.
        let f = dir.join("mine.zigframetheme");
        pack(&dir, "Mine", &f).unwrap();
        assert_eq!(unpack(&dir, &f).unwrap(), "Mine 2");
        let t = load(&dir, "Mine 2").unwrap();
        let Kind::Image { path, .. } = &t.items[0].kind else { panic!() };
        assert_eq!((t.look.padding, std::fs::read(path).unwrap()), (0.1, b"picture".to_vec()));
        // So can one from before the app got its present name.
        let old = dir.join("old.zipreeltheme");
        std::fs::write(&old, std::fs::read_to_string(&f).unwrap().replace("zigframe_theme", "zipreel_theme")).unwrap();
        assert!(is_parcel(&old));
        delete(&dir, &unpack(&dir, &old).unwrap());
        // A file that points outside itself is refused.
        let evil = std::fs::read_to_string(&f).unwrap().replace("\"1.png\"", "\"../../x.png\"");
        std::fs::write(&f, evil).unwrap();
        assert!(unpack(&dir, &f).is_err());
        rename(&dir, "Mine 2", "Yours").unwrap();
        assert_eq!(list(&dir), ["Mine", "Yours"]);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
