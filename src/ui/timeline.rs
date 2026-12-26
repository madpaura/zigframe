//! The timeline: painted by hand so thousands of cuts stay smooth.
use super::*;
use crate::wave::PPS;
use egui::{Align2, Color32, CornerRadius, CursorIcon, FontId, Mesh, Pos2, Rect, Sense, Shape as Sh, Stroke, StrokeKind, Ui, pos2, vec2};

pub struct View {
    /// Points per second.
    scale: f32,
    /// Seconds at the left edge.
    left: f64,
    pub fit: bool,
    pub follow: bool,
    drag: Option<Drag>,
    known_len: f64,
}
impl Default for View {
    fn default() -> Self {
        View { scale: 20.0, left: 0.0, fit: true, follow: false, drag: None, known_len: 0.0 }
    }
}
#[derive(Clone, Copy, PartialEq, Debug)]
enum Part {
    Body,
    Head,
    Tail,
}
struct Drag {
    sel: Sel,
    part: Part,
    from: f64,
    origin: Project,
    /// New place of a clip that is being moved.
    drop: Option<usize>,
}

const RULER: f32 = 24.0;
const MAIN: f32 = 74.0;
const ROW: f32 = 25.0;
const GAP: f32 = 4.0;
const EDGE: f32 = 7.0;

fn lane_color(l: usize) -> Color32 {
    [Color32::from_rgb(196, 120, 36), Color32::from_rgb(120, 92, 214), Color32::from_rgb(96, 108, 130), Color32::from_rgb(38, 134, 104)][l]
}

/// Overlays packed into rows: (row, overlay index). Returns the row count too.
fn rows(p: &Project, lanes: &[usize]) -> (Vec<(usize, usize)>, usize) {
    let (mut out, mut base) = (vec![], 0);
    for &l in lanes {
        let mut ends: Vec<f64> = vec![];
        let mut v: Vec<usize> = (0..p.overlays.len()).filter(|&i| p.overlays[i].lane() == l).collect();
        v.sort_by(|&a, &b| p.overlays[a].start.total_cmp(&p.overlays[b].start));
        for i in v {
            let o = &p.overlays[i];
            let r = match ends.iter().position(|&e| e <= o.start + 1e-6) {
                Some(r) => r,
                None => {
                    ends.push(0.0);
                    ends.len() - 1
                }
            };
            ends[r] = o.end();
            out.push((base + r, i));
        }
        base += ends.len();
    }
    (out, base)
}

pub(super) fn show(ui: &mut Ui, d: &mut Doc) {
    // Claim the whole space, or the panel shrinks to its smallest size.
    let area = ui.available_rect_before_wrap();
    ui.advance_cursor_after_rect(area);
    let area = area.shrink2(vec2(8.0, 2.0));
    if area.width() < 50.0 || area.height() < 60.0 {
        return;
    }
    let len = d.p.main_len();
    let v = &mut d.tl;
    if v.known_len == 0.0 && len > 0.0 {
        v.fit = true;
    }
    v.known_len = len;
    if std::mem::take(&mut v.fit) {
        v.scale = (area.width() - 40.0) / (len.max(1.0) as f32);
        v.left = 0.0;
    }

    // Wheel scrolls, Ctrl+wheel or pinch zooms around the pointer.
    let hover = ui.ctx().input(|i| i.pointer.hover_pos()).filter(|p| area.contains(*p));
    if let Some(p) = hover {
        let (zoom, s) = ui.ctx().input(|i| (i.zoom_delta(), i.smooth_scroll_delta()));
        if zoom != 1.0 {
            let at = v.left + ((p.x - area.left()) / v.scale) as f64;
            v.scale = (v.scale * zoom).clamp(0.2, 2000.0);
            v.left = at - ((p.x - area.left()) / v.scale) as f64;
        } else {
            v.left -= ((s.x + s.y) / v.scale) as f64;
        }
    }
    let now = d.player.time();
    let span = (area.width() / v.scale) as f64;
    if (d.player.playing() || std::mem::take(&mut v.follow)) && v.drag.is_none() && (now < v.left || now > v.left + span * 0.95) {
        v.left = now - span * 0.1;
    }
    v.left = v.left.clamp(0.0, (len - span * 0.5).max(0.0));
    let (scale, left) = (v.scale, v.left);
    let x = |t: f64| area.left() + ((t - left) * scale as f64) as f32;
    let t_at = |px: f32| left + ((px - area.left()) / scale) as f64;
    let p = ui.painter_at(area);

    // ---- rows: titles, zooms and blurs above the video, sound below
    let (over, n_over) = rows(&d.p, &[0, 1, 2]);
    let (under, n_under) = rows(&d.p, &[3]);
    let avail = area.height() - RULER - MAIN - GAP * 2.0;
    let row_h = ROW.min(avail / (n_over + n_under).max(1) as f32).max(13.0);
    let top = area.top() + RULER + GAP;
    let main = Rect::from_min_size(pos2(area.left(), top + n_over as f32 * row_h), vec2(area.width(), MAIN));
    p.rect_filled(main, 6.0, Color32::from_rgb(18, 19, 23));

    // ---- pointer on empty space: select nothing, or scrub on the ruler
    let bg = ui.interact(area, ui.scope_id().with("tl-bg"), Sense::click());
    if bg.clicked() {
        d.sel = Sel::None;
        d.pauses = None;
        if let Some(q) = bg.interact_pointer_pos() {
            d.player.seek(t_at(q.x).clamp(0.0, len));
        }
    }
    let ruler = Rect::from_min_size(area.min, vec2(area.width(), RULER));
    let rr = ui.interact(ruler, ui.scope_id().with("tl-ruler"), Sense::click_and_drag());
    if let Some(q) = rr.interact_pointer_pos().filter(|_| rr.dragged() || rr.clicked()) {
        d.player.play(false);
        d.player.seek(t_at(q.x).clamp(0.0, len));
    }

    // ---- ruler
    let step = [0.1, 0.2, 0.5, 1.0, 2.0, 5.0, 10.0, 15.0, 30.0, 60.0, 120.0, 300.0, 600.0, 1800.0, 3600.0].into_iter().find(|s| s * scale as f64 > 70.0).unwrap_or(7200.0);
    let mut k = (left / step).floor();
    while k * step < left + span {
        let t = k * step;
        p.vline(x(t), ruler.bottom() - 6.0..=ruler.bottom(), Stroke::new(1.0, LINE));
        let l = if step < 1.0 { format!("{}.{}", clock(t), (t * 10.0).round() as i64 % 10) } else { clock(t) };
        p.text(pos2(x(t) + 4.0, ruler.top() + 3.0), Align2::LEFT_TOP, l, FontId::proportional(10.5), DIM);
        k += 1.0;
    }

    // ---- the part to export: everything else gets darker further down
    let part = d.p.part;
    if let Some([a, b]) = part {
        p.rect_filled(Rect::from_min_max(pos2(x(a), ruler.bottom() - 3.0), pos2(x(b), ruler.bottom())), 1.0, ACCENT);
    }

    // ---- items
    let mut items: Vec<(Sel, Rect, f64, f64)> = vec![];
    let mut s = 0.0;
    for c in &d.p.clips {
        let e = s + c.len();
        if x(e) >= area.left() - 1.0 && x(s) <= area.right() {
            items.push((Sel::Clip(c.id), Rect::from_min_max(pos2(x(s), main.top()), pos2(x(e), main.bottom())), s, e));
        }
        s = e;
    }
    for (list, y0) in [(&over, top), (&under, main.bottom() + GAP)] {
        for &(r, i) in list {
            let o = &d.p.overlays[i];
            let y = y0 + r as f32 * row_h;
            items.push((Sel::Overlay(o.id), Rect::from_min_max(pos2(x(o.start), y), pos2(x(o.end()).max(x(o.start) + 4.0), y + row_h - 3.0)), o.start, o.end()));
        }
    }

    let mut begin: Option<(Sel, Part, f64)> = None;
    for (sel, r, _, _) in &items {
        let vis = r.intersect(area);
        if vis.width() <= 0.0 {
            continue;
        }
        let selected = d.sel == *sel;
        match sel {
            Sel::Clip(id) => {
                let i = d.p.clips.iter().position(|c| c.id == *id).unwrap();
                paint_clip(&p, &d.p, i, *r, vis, selected, scale);
            }
            Sel::Overlay(id) => {
                let o = d.p.overlays.iter().find(|o| o.id == *id).unwrap();
                paint_overlay(&p, &d.p, o, *r, vis, selected);
            }
            Sel::None => {}
        }
        let hit = ui.interact(vis, ui.scope_id().with(("tl", format!("{sel:?}"))), Sense::click_and_drag());
        let edge = EDGE.min(r.width() / 4.0);
        let part_at = |q: Pos2| if q.x < r.left() + edge { Part::Head } else if q.x > r.right() - edge { Part::Tail } else { Part::Body };
        if let Some(q) = hit.hover_pos() {
            if part_at(q) != Part::Body {
                ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
            }
        }
        if hit.clicked() {
            d.sel = *sel;
            d.pauses = None;
            if let Some(q) = hit.interact_pointer_pos() {
                d.player.seek(t_at(q.x).clamp(0.0, len));
            }
        }
        if hit.drag_started() {
            if let Some(q) = ui.ctx().input(|i| i.pointer.press_origin()) {
                begin = Some((*sel, part_at(q), t_at(q.x)));
            }
        }
    }
    if let Some((sel, part, from)) = begin {
        d.sel = sel;
        d.pauses = None;
        d.player.play(false);
        d.tl.drag = Some(Drag { sel, part, from, origin: d.p.clone(), drop: None });
    }

    // ---- dragging
    let (ptr, down) = ui.ctx().input(|i| (i.pointer.interact_pos(), i.pointer.primary_down()));
    if let (Some(g), Some(q)) = (&mut d.tl.drag, ptr) {
        let by = t_at(q.x) - g.from;
        let near = 8.0 / scale as f64;
        let mut stops: Vec<f64> = vec![0.0, now];
        for (s, c) in g.origin.starts() {
            stops.extend([s, s + c.len()]);
        }
        stops.extend(g.origin.overlays.iter().filter(|o| g.sel != Sel::Overlay(o.id)).flat_map(|o| [o.start, o.end()]));
        let snap = |t: f64| stops.iter().copied().min_by(|a, b| (a - t).abs().total_cmp(&(b - t).abs())).filter(|s| (s - t).abs() < near).unwrap_or(t);
        match g.sel {
            Sel::Overlay(id) => {
                let o = g.origin.overlays.iter().find(|o| o.id == id).unwrap().clone();
                let src_len = match o.kind {
                    Kind::Audio { media, .. } => g.origin.media(media).map(|m| m.duration).unwrap_or(f64::MAX),
                    _ => f64::MAX,
                };
                if let Some(n) = d.p.overlays.iter_mut().find(|x| x.id == id) {
                    match g.part {
                        Part::Body => {
                            let a = snap(o.start + by);
                            let b = snap(o.end() + by) - o.dur;
                            n.start = if (a - o.start - by).abs() > 1e-9 || (b - o.start - by).abs() < 1e-9 { a } else { b }.max(0.0);
                        }
                        Part::Head => {
                            let lo = match o.kind {
                                Kind::Audio { src_in, .. } => (o.start - src_in).max(0.0),
                                _ => 0.0,
                            };
                            n.start = snap(o.start + by).clamp(lo, o.end() - 0.1);
                            n.path = o.path.clone();
                            n.shift_path(n.start - o.start);
                            n.dur = o.end() - n.start;
                            if let (Kind::Audio { src_in, .. }, Kind::Audio { src_in: s0, .. }) = (&mut n.kind, &o.kind) {
                                *src_in = s0 + n.start - o.start;
                            }
                        }
                        Part::Tail => {
                            let most = match o.kind {
                                Kind::Audio { src_in, .. } => src_len - src_in,
                                _ => f64::MAX,
                            };
                            n.dur = (snap(o.end() + by) - o.start).clamp(0.1, most.max(0.1));
                        }
                    }
                }
            }
            Sel::Clip(id) => {
                let i = g.origin.clips.iter().position(|c| c.id == id).unwrap();
                let (c, s) = (g.origin.clips[i].clone(), g.origin.clip_start(i));
                let e = s + c.len();
                let m = g.origin.media(c.media);
                let most = if m.is_none_or(|m| m.still) { f64::MAX } else { m.unwrap().duration };
                if g.part == Part::Body {
                    // Only a real move rearranges clips; a small wobble is a click.
                    let t = t_at(q.x);
                    g.drop = None;
                    if by.abs() * scale as f64 > 12.0 && (t < s || t > e) {
                        let k = g.origin.starts().filter(|(s, c)| s + c.len() / 2.0 < t).count();
                        g.drop = Some(k).filter(|&k| k != i && k != i + 1);
                    }
                } else {
                    d.p = g.origin.clone();
                    if g.part == Part::Head {
                        let to = c.src_in + (snap(s + by) - s) * c.pace();
                        let to = if most == f64::MAX { c.src_in + (snap(s + by) - s) } else { to.max(0.0) }.min(c.src_out - MIN_LEN * c.pace());
                        let cut = (to - c.src_in) / c.pace();
                        if cut > 0.0 { d.p.close_gap(s, s + cut) } else { d.p.open_gap(s, -cut) }
                        d.p.clips[i].src_in = to;
                    } else {
                        let to = (c.src_out + (snap(e + by) - e) * c.pace()).clamp(c.src_in + MIN_LEN * c.pace(), most);
                        let add = (to - c.src_out) / c.pace();
                        if add < 0.0 { d.p.close_gap(e + add, e) } else { d.p.open_gap(e, add) }
                        d.p.clips[i].src_out = to;
                    }
                }
                if let Some(k) = g.drop {
                    let at = x(g.origin.clip_start(k));
                    p.vline(at, main.y_range(), Stroke::new(3.0, ACCENT));
                    ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
                }
            }
            Sel::None => {}
        }
    }
    if !down {
        if let Some(g) = d.tl.drag.take() {
            if let (Some(k), Sel::Clip(id)) = (g.drop, g.sel) {
                let i = d.p.clips.iter().position(|c| c.id == id).unwrap();
                d.p.move_clip(i, if k > i { k - 1 } else { k });
            }
            d.player.seek(d.player.time().min(d.p.main_len()));
        }
    }

    // ---- on top: pauses, chapters, playhead
    if let Some(s) = &d.pauses {
        for &(a, b) in &s.found {
            if x(b) > area.left() && x(a) < area.right() {
                p.rect_filled(Rect::from_min_max(pos2(x(a), main.top()), pos2(x(b), main.bottom())), 0.0, Color32::from_rgba_unmultiplied(230, 50, 50, 120));
            }
        }
    }
    if let Some([a, b]) = part {
        let dark = Color32::from_rgba_unmultiplied(12, 13, 16, 150);
        let low = main.bottom() + GAP + n_under as f32 * row_h;
        for (from, to) in [(area.left(), x(a)), (x(b), x(len))] {
            if to > from {
                p.rect_filled(Rect::from_min_max(pos2(from, top), pos2(to, low)), 0.0, dark);
            }
        }
    }
    for m in &d.p.markers {
        let c = pos2(x(m.t), ruler.bottom() - 5.0);
        p.add(Sh::convex_polygon(vec![c + vec2(-5.0, -8.0), c + vec2(5.0, -8.0), c + vec2(5.0, 0.0), c + vec2(0.0, 5.0), c + vec2(-5.0, 0.0)], Color32::from_rgb(240, 190, 70), Stroke::NONE));
    }
    let px = x(d.player.time());
    p.vline(px, area.y_range(), Stroke::new(1.5, TEXT));
    p.circle_filled(pos2(px, ruler.bottom() - 4.0), 5.0, TEXT);
}

fn paint_wave(p: &egui::Painter, file: &Path, vis: Rect, t0: f64, per_pt: f64, gain: f32, color: Color32) {
    let Some(w) = wave::get(file) else { return };
    let Some(pk) = w.peaks_ready() else {
        p.ctx().request_repaint_after(Duration::from_millis(100));
        return;
    };
    let mut m = Mesh::default();
    let n = vis.width().ceil() as usize;
    for i in 0..n {
        let a = ((t0 + i as f64 * per_pt) * PPS as f64).max(0.0) as usize;
        let b = (((t0 + (i + 1) as f64 * per_pt) * PPS as f64) as usize).max(a + 1).min(pk.len());
        if a >= pk.len() {
            break;
        }
        // Long stretches: a few samples per column are enough to look right.
        let step = ((b - a) / 32).max(1);
        let v = pk[a..b].iter().step_by(step).copied().max().unwrap_or(0) as f32 / 255.0;
        let h = (v * gain.sqrt()).min(1.0) * vis.height() / 2.0;
        let x = vis.left() + i as f32;
        m.add_colored_rect(Rect::from_min_max(pos2(x, vis.center().y - h.max(0.5)), pos2(x + 1.0, vis.center().y + h.max(0.5))), color);
    }
    p.add(Sh::mesh(m));
}

fn paint_clip(p: &egui::Painter, proj: &Project, i: usize, r: Rect, vis: Rect, selected: bool, scale: f32) {
    let c = &proj.clips[i];
    let m = proj.media(c.media);
    let body = Rect::from_min_max(pos2(r.left().max(vis.left()) + 0.5, r.top()), pos2(r.right().min(vis.right()) - 0.5, r.bottom()));
    let fill = if selected { Color32::from_rgb(47, 83, 138) } else { Color32::from_rgb(36, 60, 99) };
    p.rect_filled(body, CornerRadius::same(5), fill);
    if let Some(m) = m {
        let per_pt = c.pace() / scale as f64;
        let t0 = c.src_in + ((body.left() - r.left()) as f64) * per_pt;
        let waves: Vec<(&PathBuf, f32, Color32)> = [
            (m.mic.as_ref(), proj.mix.mic, Color32::from_rgb(126, 190, 255)),
            (m.system.as_ref(), proj.mix.system, if m.mic.is_some() { Color32::from_rgb(110, 214, 170) } else { Color32::from_rgb(126, 190, 255) }),
        ]
        .into_iter()
        .filter_map(|(f, g, col)| f.map(|f| (f, g * if c.muted { 0.0 } else { c.volume }, col)))
        .collect();
        let zone = Rect::from_min_max(pos2(body.left(), body.top() + 18.0), pos2(body.right(), body.bottom() - 3.0));
        let h = zone.height() / waves.len().max(1) as f32;
        for (k, (f, g, col)) in waves.into_iter().enumerate() {
            let z = Rect::from_min_size(pos2(zone.left(), zone.top() + k as f32 * h), vec2(zone.width(), h));
            paint_wave(p, f, z, t0, per_pt, g, col.gamma_multiply(0.85));
        }
        if body.width() > 46.0 {
            let mut name = if c.frozen() { "Freeze  ".into() } else if c.ramp > 0.0 { format!("{}× to {}×  ", c.speed, c.ramp) } else if (c.speed - 1.0).abs() > 1e-6 { format!("{}×  ", c.speed) } else { String::new() };
            name += &m.name;
            if c.muted {
                name = format!("(muted) {name}");
            }
            p.with_clip_rect(body.shrink(4.0).intersect(p.clip_rect())).text(body.left_top() + vec2(7.0, 3.0), Align2::LEFT_TOP, name, FontId::proportional(11.0), TEXT);
        }
    }
    for (d, x, dir) in [(c.fade_in, r.left(), 1.0), (c.fade_out, r.right(), -1.0)] {
        if d > 0.0 {
            let w = d as f32 * scale * dir;
            p.add(Sh::convex_polygon(vec![pos2(x, r.top()), pos2(x + w, r.top()), pos2(x, r.bottom())], Color32::from_black_alpha(130), Stroke::NONE));
        }
    }
    if selected {
        p.rect_stroke(body, CornerRadius::same(5), Stroke::new(2.0, ACCENT), StrokeKind::Inside);
    }
}

fn paint_overlay(p: &egui::Painter, proj: &Project, o: &Overlay, r: Rect, vis: Rect, selected: bool) {
    let c = lane_color(o.lane());
    p.rect_filled(vis, 4.0, if selected { c } else { c.gamma_multiply(0.75) });
    let label = match &o.kind {
        Kind::Text { text, .. } => text.lines().next().unwrap_or("").to_string(),
        Kind::Image { path, .. } => path.file_name().unwrap_or_default().to_string_lossy().into_owned(),
        Kind::Shape { form, n, .. } => match form {
            Form::Arrow => "Arrow".into(),
            Form::Line => "Line".into(),
            Form::Box => "Box".into(),
            Form::Ellipse => "Ellipse".into(),
            Form::Marker => "Highlight".into(),
            Form::Step => format!("Step {n}"),
        },
        Kind::Zoom { scale, follow, .. } => format!("{} {:.0}%", if *follow { "Follow mouse" } else { "Zoom" }, scale * 100.0),
        Kind::Blur { .. } => "Blur".into(),
        Kind::Audio { media, src_in, volume, .. } => {
            let m = proj.media(*media);
            if let Some(f) = m.and_then(|m| m.mic.as_ref().or(m.system.as_ref())) {
                let per_pt = o.dur / r.width().max(1.0) as f64;
                paint_wave(p, f, vis.shrink2(vec2(0.0, 2.0)), src_in + (vis.left() - r.left()) as f64 * per_pt, per_pt, *volume, Color32::from_white_alpha(70));
            }
            m.map(|m| m.name.clone()).unwrap_or_default()
        }
    };
    p.with_clip_rect(vis.shrink2(vec2(4.0, 0.0)).intersect(p.clip_rect())).text(vis.left_center() + vec2(7.0, 0.0), Align2::LEFT_CENTER, label, FontId::proportional(11.0), Color32::WHITE);
    if selected {
        p.rect_stroke(vis, 4.0, Stroke::new(2.0, Color32::WHITE), StrokeKind::Inside);
    }
}
