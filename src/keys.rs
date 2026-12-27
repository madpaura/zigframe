//! Shortcuts pressed while recording. Ordinary typing is never written down.
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

/// What is held down right now.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Held {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub logo: bool,
    /// Keys other than those four, by name.
    pub keys: Vec<String>,
}
pub type KeyReader = Box<dyn FnMut() -> Option<Held> + Send>;

/// Keys that say nothing about what someone is writing.
const OPEN: [&str; 32] = [
    "Enter", "Tab", "Esc", "Delete", "Home", "End", "Page Up", "Page Down", "Insert", "Up", "Down", "Left", "Right", "Print", "Menu", "Pause", "F1", "F2", "F3", "F4", "F5", "F6", "F7", "F8", "F9", "F10", "F11", "F12", "Play", "Mute",
    "Louder", "Quieter",
];

/// Turns what is held into shortcuts, one per press.
#[derive(Default)]
pub struct Watch {
    last: Vec<String>,
}
impl Watch {
    pub fn see(&mut self, h: &Held) -> Vec<String> {
        let new: Vec<&String> = h.keys.iter().filter(|k| !self.last.contains(k)).collect();
        // Shift alone makes capitals, so it does not count as a shortcut.
        let strong = h.ctrl || h.alt || h.logo;
        let out = new
            .into_iter()
            .filter(|k| strong || OPEN.contains(&k.as_str()))
            .map(|k| {
                let mut s = String::new();
                for (on, n) in [(h.ctrl, "Ctrl+"), (h.alt, "Alt+"), (h.shift, "Shift+"), (h.logo, if cfg!(target_os = "macos") { "Cmd+" } else { "Win+" })] {
                    if on {
                        s += n;
                    }
                }
                s + k
            })
            // Zigframe's own keys are not part of the video.
            .filter(|k| !matches!(k.as_str(), "Ctrl+Alt+R" | "Ctrl+Alt+P" | "Ctrl+Alt+A"))
            .collect();
        self.last = h.keys.clone();
        out
    }
}

/// (moment, shortcut) of a whole recording.
pub type List = Vec<(f64, String)>;
fn parse(s: &str) -> List {
    s.lines().filter_map(|l| l.split_once(' ')).filter_map(|(t, k)| Some((t.parse::<f64>().ok()? / 1000.0, k.to_string()))).collect()
}
pub fn get(p: &Path) -> Option<Arc<List>> {
    static S: OnceLock<Mutex<HashMap<PathBuf, Option<Arc<List>>>>> = OnceLock::new();
    S.get_or_init(Default::default).lock().unwrap().entry(p.to_path_buf()).or_insert_with(|| std::fs::read_to_string(p).ok().map(|s| Arc::new(parse(&s)))).clone()
}
/// The shortcut to show at time t: (when, its keys, how often in a row).
pub fn at(l: &List, t: f64, hold: f64) -> Option<(f64, Vec<&str>, usize)> {
    let i = l.partition_point(|k| k.0 <= t).checked_sub(1)?;
    let (at, name) = &l[i];
    if t - at > hold {
        return None;
    }
    let mut n = 1;
    while i >= n && l[i - n].1 == *name && l[i - n + 1].0 - l[i - n].0 < hold {
        n += 1;
    }
    // "Ctrl++" is Ctrl with the plus key.
    let keys = match name.strip_suffix("++") {
        Some(a) => a.split('+').chain(["+"]).collect(),
        None if name == "+" => vec!["+"],
        None => name.split('+').collect(),
    };
    Some((*at, keys, n))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn typing_stays_private() {
        let mut w = Watch::default();
        let h = |c: bool, s: bool, k: &[&str]| Held { ctrl: c, shift: s, keys: k.iter().map(|s| s.to_string()).collect(), ..Default::default() };
        assert!(w.see(&h(false, false, &["P"])).is_empty());
        assert!(w.see(&h(false, true, &["P", "A"])).is_empty(), "capitals are typing");
        assert!(w.see(&h(false, false, &["7"])).is_empty() && w.see(&h(false, false, &["Space"])).is_empty());
        assert!(w.see(&h(false, false, &[])).is_empty());
        assert_eq!(w.see(&h(true, true, &["S"])), ["Ctrl+Shift+S"]);
        assert!(w.see(&h(true, true, &["S"])).is_empty(), "one press counts once");
        assert_eq!(w.see(&h(false, false, &["S", "Enter"])), ["Enter"]);
    }
    #[test]
    fn repeats_are_counted() {
        let l = parse("1000 Ctrl+Z\n1300 Ctrl+Z\n1500 Ctrl+Z\n5000 Ctrl++\nbroken");
        assert_eq!(at(&l, 1.6, 1.5), Some((1.5, vec!["Ctrl", "Z"], 3)));
        assert_eq!(at(&l, 4.0, 1.5), None);
        assert_eq!(at(&l, 5.1, 1.5), Some((5.0, vec!["Ctrl", "+"], 1)));
    }
}
