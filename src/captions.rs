//! Spoken words on the timeline: caption lines, subtitle files, and what the transcript panel shows.
use crate::project::*;
use crate::speech::Word;

/// A word at its place on the timeline.
pub struct Said<'a> {
    pub a: f64,
    pub b: f64,
    pub word: &'a Word,
    pub media: Id,
    /// Its number in the transcript of `media`.
    pub i: usize,
}
/// All words that are still in the video, in order.
pub fn said(p: &Project) -> Vec<Said<'_>> {
    let mut v = vec![];
    for (start, c) in p.starts() {
        let Some(t) = p.media(c.media).and_then(|m| m.words.as_ref()) else { continue };
        let first = t.words.partition_point(|w| w.b <= c.src_in);
        for (i, w) in t.words.iter().enumerate().skip(first).take_while(|(_, w)| w.a < c.src_out) {
            let mid = (w.a + w.b) / 2.0;
            if mid >= c.src_in && mid < c.src_out {
                let at = |t: f64| start + c.when(t.clamp(c.src_in, c.src_out));
                v.push(Said { a: at(w.a), b: at(w.b), word: w, media: c.media, i });
            }
        }
    }
    // Voice-over speaks too.
    let clips = v.len();
    for o in &p.overlays {
        let Kind::Audio { media, src_in, .. } = o.kind else { continue };
        let Some(t) = p.media(media).filter(|m| m.mic.is_some()).and_then(|m| m.words.as_ref()) else { continue };
        for (i, w) in t.words.iter().enumerate() {
            let mid = (w.a + w.b) / 2.0;
            if mid >= src_in && mid < src_in + o.dur {
                v.push(Said { a: o.start + w.a - src_in, b: o.start + w.b - src_in, word: w, media, i });
            }
        }
    }
    if v.len() > clips {
        v.sort_by(|a, b| a.a.total_cmp(&b.a));
    }
    v
}

fn dense(c: char) -> bool {
    matches!(c as u32, 0x3000..=0x30ff | 0x3400..=0x9fff | 0xf900..=0xfaff | 0xff00..=0xffef)
}
/// What goes between two words: nothing in languages written without spaces.
pub fn gap(a: &str, b: &str) -> &'static str {
    if a.chars().last().is_some_and(dense) && b.chars().next().is_some_and(dense) { "" } else { " " }
}

pub struct Line {
    pub a: f64,
    pub b: f64,
    pub words: Vec<(f64, f64, String)>,
}
impl Line {
    pub fn text(&self) -> String {
        let mut s = String::new();
        for (_, _, w) in &self.words {
            if !s.is_empty() {
                s += gap(&s, w);
            }
            s += w;
        }
        s
    }
}

/// Groups words into captions of at most `most` characters, ending at sentences and breaths.
pub fn lines(p: &Project, most: usize) -> Vec<Line> {
    let mut out: Vec<Line> = vec![];
    let mut size = 0;
    for w in said(p) {
        let n = w.word.text.chars().count() + 1;
        let fresh = match out.last() {
            None => true,
            Some(l) => {
                let (_, end, text) = l.words.last().unwrap();
                let stop = text.ends_with(['.', '?', '!', '。', '？', '！', '।', '؟']) && size > most / 4;
                let comma = text.ends_with([',', ';', ':', '、', '，']) && size > most * 3 / 5;
                size + n > most + 1 || w.a - end > 0.7 || stop || comma || w.a - l.a > 7.0
            }
        };
        let item = (w.a, w.b, w.word.text.clone());
        if fresh {
            out.push(Line { a: w.a, b: w.b, words: vec![item] });
            size = n;
        } else {
            let l = out.last_mut().unwrap();
            l.b = w.b;
            l.words.push(item);
            size += n;
        }
    }
    // Leave each one up long enough to read, without a flicker before the next.
    for i in 0..out.len() {
        let next = out.get(i + 1).map_or(f64::MAX, |l| l.a);
        let l = &mut out[i];
        let want = (l.b + 0.35).max(l.a + 1.0);
        l.b = if next - want < 0.35 { next } else { want };
    }
    let end = p.main_len();
    out.iter_mut().for_each(|l| l.b = l.b.min(end));
    out
}

/// All captions as a subtitle file, or those of one part of the timeline, counted from its start.
pub fn srt(p: &Project, part: Option<[f64; 2]>) -> String {
    let [from, to] = part.unwrap_or([0.0, f64::MAX]);
    let stamp = |t: f64| {
        let ms = (t.max(0.0) * 1000.0).round() as u64;
        format!("{:02}:{:02}:{:02},{:03}", ms / 3_600_000, ms / 60_000 % 60, ms / 1000 % 60, ms % 1000)
    };
    lines(p, 74).iter().filter(|l| l.a < to && l.b > from).enumerate().map(|(i, l)| {
        let text = l.text();
        // Two even rows read better than one long one.
        let n = text.chars().count();
        let split = if n > 42 {
            text.char_indices().enumerate().filter(|(_, (_, c))| *c == ' ').min_by_key(|(k, _)| k.abs_diff(n / 2)).map(|(_, (b, _))| b)
        } else {
            None
        };
        let text = match split {
            Some(b) => format!("{}\n{}", &text[..b], &text[b + 1..]),
            None => text,
        };
        format!("{}\n{} --> {}\n{text}\n\n", i + 1, stamp(l.a - from), stamp(l.b.min(to) - from))
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::speech::Transcript;
    #[test]
    fn captions_follow_cuts() {
        let mut p = Project::new("t");
        p.next_id = 1;
        let words = "Hello there my friend. Um, today we build a small house".split(' ').enumerate().map(|(i, w)| Word { a: i as f64 * 0.5, b: i as f64 * 0.5 + 0.4, text: w.into() }).collect();
        p.media.push(Media { id: 1, name: "a".into(), duration: 6.0, video: Some("a.mkv".into()), size: (1920, 1080), words: Some(Transcript { lang: "en".into(), words }.into()), ..Default::default() });
        p.add_clip(1, 0);
        let l = lines(&p, 30);
        assert_eq!(l[0].text(), "Hello there my friend.");
        p.cut(2.0, 2.45); // "Um,"
        let s = srt(&p, None);
        assert!(!s.contains("Um") && s.contains("today we build") && s.starts_with("1\n00:00:00,000 --> "), "{s}");
        let v = said(&p);
        assert!((v[4].a - 2.05).abs() < 1e-6, "{}", v[4].a);
        assert_eq!(gap("日", "本"), "");
    }
}
