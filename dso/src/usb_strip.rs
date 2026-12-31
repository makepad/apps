//! The strip of USB packets on a pane of the scope: a capsule at the time of each packet, and
//! the cursor of the selected one through the whole pane. The traces and the logic lanes draw
//! it with their own shaders.
#![forbid(unsafe_code)]
use crate::{
    display_appearance::Theme,
    readout::TextLines,
    usb_decode::Kind,
    usb_passthrough::{Mark, Strip},
    usb_sync::signed_time,
};
use makepad_widgets::*;
use std::fmt;

pub const HEIGHT: f64 = 24.;
/// The room of the voltage labels at the left of a pane.
const SCALE: f64 = 68.;
/// A finger is wider than a capsule.
const REACH: f64 = 14.;

/// The inks of the packets and of what lies around them, light on dark themes and dark on Paper.
#[derive(Clone, Copy)]
pub struct Skin {
    pub light: bool,
    pub page: Vec4f,
    pub card: Vec4f,
    pub edge: Vec4f,
    pub text: Vec4f,
    pub dim: Vec4f,
    pub accent: Vec4f,
}
pub fn mix(a: Vec4f, b: Vec4f, t: f32) -> Vec4f {
    let m = |a: f32, b: f32| a + (b - a) * t;
    vec4(m(a.x, b.x), m(a.y, b.y), m(a.z, b.z), 1.)
}
impl Skin {
    pub fn new(theme: Theme) -> Self {
        let p = theme.palette();
        let light = theme.light_ink();
        let accent = theme.control_colors().1;
        Self {
            light,
            page: p.surface,
            card: if light { mix(p.surface, vec4(1., 1., 1., 1.), 0.5) } else { mix(p.surface, p.grid, 0.6) },
            edge: p.grid,
            text: p.readout,
            dim: p.text,
            accent: vec4(accent.x, accent.y, accent.z, 1.),
        }
    }
    pub fn ink(&self, kind: Kind) -> Vec4f {
        let [dark, light] = match kind {
            Kind::Setup => [0xf7c775ff, 0x8a5200ff],
            Kind::In => [0x62d9f0ff, 0x006a86ff],
            Kind::Out => [0xb79cffff, 0x5b3fb0ff],
            Kind::Stall => [0xff7a6bff, 0xb3261eff],
            Kind::Bus => [0xaab4baff, 0x5f5848ff],
        };
        Vec4f::from_u32(if self.light { light } else { dark })
    }
    /// The ink on a face of one of the packet colours or the accent.
    pub fn on_ink(&self) -> Vec4f {
        if self.light { vec4(1., 1., 1., 1.) } else { vec4(0.03, 0.05, 0.07, 1.) }
    }
}

/// The packet a tap at a point means: the nearest within reach.
pub fn hit(targets: &[(Rect, u32)], at: Vec2d) -> Option<u32> {
    let away = |r: &Rect| (r.pos.x - at.x).max(at.x - r.pos.x - r.size.x).max(0.);
    targets.iter().filter(|(r, _)| at.y >= r.pos.y - 6. && at.y <= r.pos.y + r.size.y + 6. && away(r) <= REACH)
        .min_by(|a, b| away(&a.0).total_cmp(&away(&b.0))).map(|t| t.1)
}

/// Packets too close to stand apart share a capsule.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Capsule {
    x: f64,
    /// Of the last packet in it.
    end: f64,
    lead: Mark,
    count: usize,
}
/// Capsules from left to right. The selected packet, a STALL or a SETUP leads one, and a tap
/// on it finds the leader.
fn capsules(strip: &Strip, width: f64, out: &mut Vec<Capsule>) {
    const APART: f64 = 7.;
    let rank = |m: &Mark| if strip.selected.is_some_and(|s| s.seq == m.seq) { 3 } else { match m.kind { Kind::Stall => 2, Kind::Setup => 1, _ => 0 } };
    out.clear();
    for mark in &strip.marks {
        let x = strip.window.place(mark.t) * width;
        match out.last_mut() {
            Some(last) if x - last.end < APART => {
                last.end = x;
                last.count += 1;
                if rank(mark) > rank(&last.lead) { last.lead = *mark; }
            }
            _ => out.push(Capsule { x, end: x, lead: *mark, count: 1 }),
        }
    }
}

/// What the strips of a picture leave behind. The storage carries the next picture's.
#[derive(Default)]
pub struct Picture {
    /// The packets, by where a tap finds them.
    pub targets: Vec<(Rect, u32)>,
    /// For the marks of the next strip.
    pub marks: Vec<Mark>,
    capsules: Vec<Capsule>,
    /// The place and ink of each of `texts`; one without them is not shown.
    words: Vec<Option<(Vec2d, Vec4f)>>,
    texts: TextLines,
}

/// Draw the strip in `track`, and the cursor through `plot`, whose width is the strip's window.
/// The readout beside the cursor stays in `pane`.
pub fn draw(cx: &mut Cx2d, (rect, text): (&mut DrawColor, &mut DrawText), skin: &Skin, strip: Strip, [pane, plot, track]: [Rect; 3], pixel: f64, picture: &mut Picture) {
    let Picture { targets, marks, capsules: all, words, texts } = picture;
    words.clear();
    texts.clear();
    let old = (text.color, text.font_scale);
    text.font_scale = 1.;
    let width = |text: &DrawText, cx: &mut Cx2d, s: &str| crate::plot::DsoPlot::text_width(text, cx, s);
    let line = f64::from(text.layout(cx, 0., 0., None, false, Align::default(), "0").size_in_lpxs.height);
    let at = |x: f64, y: f64, w: f64, h: f64| Rect { pos: dvec2(x, y), size: dvec2(w, h) };
    rect.begin_many_instances(cx);
    let mut fill = |cx: &mut Cx2d, r: Rect, color: Vec4f| {
        rect.color = color;
        rect.draw_abs(cx, r);
    };
    let faded = |c: Vec4f, w: f32| vec4(c.x, c.y, c.z, w);
    fill(cx, track, faded(skin.page, 0.86));
    fill(cx, at(track.pos.x, track.pos.y, track.size.x, pixel), faded(skin.dim, 0.35));
    let (top, high) = (track.pos.y + 4., track.size.y - 8.);
    let base = top + (high - line) * 0.5;
    let right = track.pos.x + track.size.x;
    capsules(&strip, track.size.x, all);
    for (i, c) in all.iter().enumerate() {
        let x = track.pos.x + c.x;
        let next = all.get(i + 1).map_or(right, |n| track.pos.x + n.x) - 2.;
        let name = texts.push(fmt::from_fn(|f| match (c.count, c.lead.kind) {
            (1, kind @ (Kind::In | Kind::Out)) if c.lead.endpoint != 0 => write!(f, "{} {:02X}", kind.name(), c.lead.endpoint),
            (1, kind) => f.write_str(kind.name()),
            (n, _) => write!(f, "{n}×"),
        }));
        let wide = width(text, cx, texts.get(name)) + 10.;
        let labelled = next - x >= wide.max(c.end - c.x);
        let w = if labelled { wide } else { 5. }.max(c.end - c.x + 5.).min((next - x).max(3.));
        let chosen = strip.selected.is_some_and(|s| s.seq == c.lead.seq);
        let ink = skin.ink(c.lead.kind);
        // Rounded by two notches: the rows at the top and the bottom are shorter.
        let notch = if w > 6. { 1.5 } else { 0. };
        fill(cx, at(x, top + notch, w, high - 2. * notch), ink);
        fill(cx, at(x + notch, top, w - 2. * notch, high), ink);
        if chosen {
            fill(cx, at(x, top - 3., w, 2.), skin.accent);
            fill(cx, at(x, top + high + 1., w, 2.), skin.accent);
        }
        words.push(labelled.then(|| (dvec2(x + (w - wide) * 0.5 + 5., base), skin.on_ink())));
        targets.push((at(x, track.pos.y, w, track.size.y), c.lead.seq));
    }
    // The name stands where no capsule does, or gives way.
    let title = match (strip.simulated, strip.undated) {
        (_, true) => "USB  no trigger time",
        (true, _) if strip.marks.is_empty() => "USB SIM  no packets here",
        (true, _) => "USB SIM",
        _ if strip.marks.is_empty() => "USB  no packets here",
        _ => "USB",
    };
    let first = all.first().map_or(track.size.x, |c| c.x);
    if first > width(text, cx, title) + 14. {
        texts.push(title);
        words.push(Some((dvec2(track.pos.x + 6., base), skin.dim)));
    }
    if let Some(selected) = strip.selected {
        let place = strip.window.place(selected.t);
        let inside = (0. ..=1.).contains(&place);
        let (before, after) = if inside { ("", "") } else if place < 0. { ("◂ ", "") } else { ("", " ▸") };
        let label = texts.push(format_args!("{before}t = {}{after}", signed_time(selected.t)));
        let w = width(text, cx, texts.get(label)) + 12.;
        let x = plot.pos.x + place.clamp(0., 1.) * plot.size.x;
        // The readout stands beside the cursor, on the side with room for it, clear of the strip.
        let left = if x + w + 6. > pane.pos.x + pane.size.x { x - w - 4. } else { x + 4. }.max(pane.pos.x + if inside { 0. } else { SCALE });
        let above = track.pos.y > plot.pos.y + plot.size.y * 0.5;
        let step = line + 6.;
        let rows = 1. + f64::from(u8::from(strip.skew.is_some()));
        let y = if above { track.pos.y - 6. - rows * step } else { track.pos.y + track.size.y + 6. };
        if inside { fill(cx, at((x - pixel).max(plot.pos.x), plot.pos.y, 2. * pixel.max(0.5), plot.size.y), skin.accent); }
        fill(cx, at(left, y, w, line + 4.), skin.accent);
        words.push(Some((dvec2(left + 6., y + 2.), skin.on_ink())));
        if let Some(skew) = strip.skew {
            let skew = texts.push(format_args!("sync Δ {}", signed_time(skew)));
            let w = width(text, cx, texts.get(skew)) + 12.;
            let left = left.min(pane.pos.x + pane.size.x - w);
            fill(cx, at(left, y + step, w, line + 4.), skin.card);
            words.push(Some((dvec2(left + 6., y + step + 2.), skin.text)));
        }
    }
    rect.end_many_instances(cx);
    for (i, word) in words.iter().enumerate() {
        let Some((pos, ink)) = *word else { continue };
        text.color = ink;
        text.draw_abs(cx, pos, texts.get(i));
    }
    *marks = strip.marks;
    (text.color, text.font_scale) = old;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::usb_sync::Window;

    fn strip(times: &[(f64, Kind)], selected: Option<usize>) -> Strip {
        let marks: Vec<_> = times.iter().enumerate().map(|(i, &(t, kind))| Mark { seq: i as u32, t, kind, endpoint: 1 }).collect();
        Strip { window: Window { from: -1e-3, span: 2e-3 }, selected: selected.map(|i| marks[i]), marks, skew: None, armed: false, simulated: false, undated: false }
    }
    #[test]
    fn capsules_stand_at_their_time_and_close_ones_join() {
        let s = strip(&[(-1e-3, Kind::In), (0., Kind::Out), (2e-6, Kind::Setup), (4e-6, Kind::In), (0.5e-3, Kind::Stall)], None);
        let mut c = Vec::new();
        capsules(&s, 1000., &mut c);
        assert_eq!(c.iter().map(|c| (c.x.round(), c.count, c.lead.seq)).collect::<Vec<_>>(), [(0., 1, 0), (500., 3, 2), (750., 1, 4)]);
        // The selected packet leads its capsule.
        let s = strip(&[(0., Kind::Out), (2e-6, Kind::Setup)], Some(0));
        capsules(&s, 1000., &mut c);
        assert_eq!((c.len(), c[0].lead.seq), (1, 0));
    }
    #[test]
    fn a_tap_finds_the_nearest_packet() {
        let r = |x: f64, w: f64| Rect { pos: dvec2(x, 100.), size: dvec2(w, 24.) };
        let targets = [(r(10., 5.), 1), (r(40., 50.), 2)];
        assert_eq!(hit(&targets, dvec2(22., 110.)), Some(1));
        assert_eq!(hit(&targets, dvec2(30., 110.)), Some(2));
        assert_eq!(hit(&targets, dvec2(60., 98.)), Some(2));
        assert_eq!(hit(&targets, dvec2(60., 60.)), None);
        assert_eq!(hit(&targets, dvec2(200., 110.)), None);
    }
}
