//! Where the score is: its arrangement once through (or a score of loops'
//! longest cycle) with its tempo map, for the caption's position as
//! bar.beat and time.

use makepad_score_live::render::{self, Timing};
use makepad_score_live::ScoreDoc;

use makepad_score_live::node::Slot;
use makepad_score_live::player::SCOPE_BINS;
use makepad_synth_panel::dsp::Ballistics;
use makepad_widgets::*;

script_mod! {
    use mod.prelude.widgets_internal.*
    use mod.widgets.*

    mod.widgets.ScoreMeterBase = #(ScoreMeter::register_widget(vm))
    mod.widgets.ScoreMeter = set_type_default() do mod.widgets.ScoreMeterBase{
        width: 238 height: 26
        draw_name +: {text_style: theme.font_bold{font_size: 7.5}}
        draw_value +: {text_style: theme.font_code{font_size: 8}}
    }
}

/// The score bus, before cues and auditions. The scope publishes extrema,
/// so both bars and the slower marks show sample peaks, never inferred RMS.
#[derive(Script, ScriptHook, Widget)]
pub struct ScoreMeter {
    #[uid] uid: WidgetUid,
    #[walk] walk: Walk,
    #[redraw] #[live] draw_bg: super::tabs::DrawSeg,
    #[live] draw_bar: DrawColor,
    #[live] draw_name: DrawText,
    #[live] draw_value: DrawText,
    #[rust] span: (u64, Option<u16>),
    #[rust] levels: [Ballistics; 2],
    #[rust] last: f64,
    #[rust] peak: f32,
    #[rust] hold_until: f64,
}

fn peaks(bins: &[[f32; 4]]) -> [f32; 2] {
    let mut peaks = [0.0f32; 2];
    for [lo, hi, right_lo, right_hi] in bins {
        peaks[0] = peaks[0].max(lo.abs()).max(hi.abs());
        peaks[1] = peaks[1].max(right_lo.abs()).max(right_hi.abs());
    }
    peaks
}

impl ScoreMeter {
    pub(super) fn update(&mut self, cx: &mut Cx, slot: &Slot, playing: bool) {
        let now = Cx::time_now();
        let dt = (now - self.last).max(0.0) as f32;
        self.last = now;
        let mut input = [0.0; 2];
        if playing {
            if self.span.0 != slot.playing() {
                let name = format!("{}/master", slot.name());
                if let Some((generation, spans)) = slot.scope_spans(&[name]) {
                    self.span = (generation, spans[0]);
                }
            }
            let mut bins = [[0.0; 4]; SCOPE_BINS];
            if self.span.1.is_some_and(|span| slot.scope_read(self.span.0, span, &mut bins)) {
                input = peaks(&bins);
            }
        }
        let old = (self.levels, self.peak);
        if playing {
            for (meter, level) in self.levels.iter_mut().zip(input) {
                meter.feed(level, level, dt);
            }
            let peak = input[0].max(input[1]);
            if peak >= self.peak || now >= self.hold_until {
                self.peak = peak;
                self.hold_until = now + if peak >= 1.0 { 2.0 } else { 0.8 };
            }
        } else {
            self.levels = Default::default();
            self.peak = 0.0;
        }
        if old != (self.levels, self.peak) {
            self.redraw(cx);
        }
    }
}

impl Widget for ScoreMeter {
    fn draw_walk(&mut self, cx: &mut Cx2d, _scope: &mut Scope, walk: Walk) -> DrawStep {
        let p = makepad_look::palette::get(cx);
        let r = cx.walk_turtle(walk);
        let clip = self.peak >= 1.0;
        self.draw_bg.radius = 4.0;
        self.draw_bg.fill = Vec4f::from_u32(if clip { p.danger_wash } else { p.well });
        self.draw_bg.edge = Vec4f::from_u32(if clip { p.danger } else { p.line });
        self.draw_bg.draw_abs(cx, r);
        let mid = r.pos.y + r.size.y * 0.5;
        let x = r.pos.x + 58.0;
        let w = r.size.x - 141.0;
        self.draw_name.color = Vec4f::from_u32(if clip { p.danger } else { p.secondary });
        self.draw_name.draw_abs(cx, dvec2(r.pos.x + 8.0, mid - 5.5), if clip { "CLIP" } else { "MASTER" });
        for (i, level) in self.levels.iter().enumerate() {
            let y = mid + if i == 0 { -6.0 } else { 1.0 };
            let mut bar = |from: f64, to: f64, color: u32| {
                if to > from {
                    self.draw_bar.color = Vec4f::from_u32(color);
                    self.draw_bar.draw_abs(cx, Rect { pos: dvec2(x + from, y), size: dvec2(to - from, 5.0) });
                }
            };
            bar(0.0, w, p.edge_lo);
            let body = w * Ballistics::height(level.rms) as f64;
            let tick = w * Ballistics::height(level.peak) as f64;
            let warn = w * 42.0 / 51.0;
            let full = w * 48.0 / 51.0;
            bar(0.0, body.min(warn), p.live);
            bar(warn, body.min(full), p.amber);
            bar(full, body, p.danger);
            for db in [-36.0, -24.0, -12.0, -6.0, 0.0] {
                let at = w * (db + 48.0) / 51.0;
                bar(at, at + 1.0, p.well);
            }
            if tick > 0.0 { bar((tick - 1.5).max(0.0), tick, p.text_hi); }
        }
        self.draw_value.color = Vec4f::from_u32(if clip { p.danger } else if self.peak > 0.89 { p.amber } else { p.text_hi });
        let value = if self.peak > 0.0 { format!("{:.1} dBFS", 20.0 * self.peak.log10()) } else { "— dBFS".into() };
        let width = badge::advance(&self.draw_value, cx, &value);
        self.draw_value.draw_abs(cx, dvec2(r.pos.x + r.size.x - width - 8.0, mid - 5.5), &value);
        DrawStep::done()
    }
}

/// One section of the arrangement, in beats from its start.
#[derive(Clone, Debug, PartialEq)]
pub struct Band {
    pub name: String,
    pub start: f64,
    pub len: f64,
}

/// The arrangement once through: its sections and its tempo map.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Arrangement {
    pub beats_per_bar: f64,
    pub bands: Vec<Band>,
    timing: Option<Timing>,
    /// A loop's cycle, not an arrangement: it repeats, and a click seeks
    /// (there are no sections to loop).
    pub cycle: bool,
}

impl Arrangement {
    /// A score of loops (no arrangement): its longest loop's cycle of
    /// `beats`, one segment per bar, repeating.
    pub fn cycle(doc: &ScoreDoc, beats: f64) -> Arrangement {
        let beats_per_bar = doc.beats_per_bar().max(1.0);
        let bars = (beats / beats_per_bar).ceil().max(1.0) as usize;
        let bands = (0..bars).map(|i| Band { name: format!("{}", i + 1), start: i as f64 * beats_per_bar, len: beats_per_bar }).collect();
        let timing = Timing { bpm: render::transport_bpm(doc), beats_per_bar, seconds: 0.0, sections: Vec::new(), tempo: Vec::new() };
        Arrangement { beats_per_bar, bands, timing: Some(timing), cycle: true }
    }

    pub fn of(doc: &ScoreDoc) -> Arrangement {
        let beats_per_bar = doc.beats_per_bar().max(1.0);
        let mut start = 0.0;
        let bands = doc.arrange.iter().filter_map(|name| doc.sections.iter().find(|s| &s.name == name)).map(|s| {
            let band = Band { name: s.name.clone(), start, len: s.bars * beats_per_bar };
            start += band.len;
            band
        }).collect();
        let timing = Timing { bpm: render::transport_bpm(doc), beats_per_bar, seconds: 0.0, sections: Vec::new(), tempo: render::arrangement_tempo(doc) };
        Arrangement { beats_per_bar, bands, timing: Some(timing), cycle: false }
    }

    /// Beats once through.
    pub fn beats(&self) -> f64 {
        self.bands.last().map_or(0.0, |b| b.start + b.len)
    }

    /// Where a transport beat is in the arrangement when nothing jumped:
    /// once through, then the last section repeating (a live score never
    /// falls silent).
    pub fn fold(&self, beat: f64) -> f64 {
        let total = self.beats();
        if self.cycle && total > 0.0 {
            return beat.max(0.0) % total;
        }
        match self.bands.last() {
            Some(last) if beat >= total && last.len > 0.0 => last.start + (beat - total) % last.len,
            _ => beat.max(0.0),
        }
    }

    /// Seconds from the start to `beat` on the score's tempo map (as the
    /// render places it).
    pub fn seconds_at(&self, beat: f64) -> f64 {
        self.timing.as_ref().map_or(0.0, |t| t.seconds_at(beat))
    }

}

/// `beat` (from the start) as bar.beat, both from 1.
pub fn bar_beat(beat: f64, beats_per_bar: f64) -> String {
    let bpb = beats_per_bar.max(1.0);
    let beat = beat.max(0.0);
    let bar = (beat / bpb).floor();
    format!("{}.{}", bar as u64 + 1, ((beat - bar * bpb).floor() as u64 + 1).min(bpb as u64))
}

/// Seconds as m:ss.
pub fn clock(seconds: f64) -> String {
    let s = seconds.max(0.0).floor() as u64;
    format!("{}:{:02}", s / 60, s % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stereo_peaks_include_both_polarities_and_overs() {
        assert_eq!(peaks(&[]), [0.0, 0.0]);
        assert_eq!(peaks(&[[-0.8, 0.3, -0.5, 0.1], [-0.2, 0.6, -0.4, 1.2]]), [0.8, 1.2]);
    }

    const PIECE: &str = r#"use mod.score.*
let clock = Clock{bpm: 120 sig: [4 4]}
let kit = Drums{kit: @analog_hybrid}
let kick = Loop{play: kit hits: "x..."}
let intro = Section{bars: 4 loops: [kick]}
let drop = Section{bars: 8 loops: [kick] bpm: 60}
Score{label: "t" clock kit kick intro drop arrange: [intro drop intro]}
"#;

    fn piece() -> Arrangement {
        Arrangement::of(&ScoreDoc::load_controlled(PIECE, &makepad_score_live::PrepareControl::default()).expect("the piece loads"))
    }

    #[test]
    fn bands_follow_the_arrangement() {
        let a = piece();
        let bands: Vec<(&str, f64, f64)> = a.bands.iter().map(|b| (b.name.as_str(), b.start, b.len)).collect();
        assert_eq!(bands, vec![("intro", 0.0, 16.0), ("drop", 16.0, 32.0), ("intro", 48.0, 16.0)]);
        assert_eq!(a.beats(), 64.0);
        // Past the end the last section repeats.
        assert_eq!(a.fold(64.0 + 5.0), 48.0 + 5.0);
        assert_eq!(a.fold(10.0), 10.0);
    }

    #[test]
    fn position_text_and_time() {
        let a = piece();
        assert_eq!(bar_beat(0.0, 4.0), "1.1");
        assert_eq!(bar_beat(18.5, 4.0), "5.3");
        // 16 beats at 120, then the drop at 60 bpm: 8 s + 2 beats = 10 s.
        assert!((a.seconds_at(16.0) - 8.0).abs() < 1e-6);
        assert!((a.seconds_at(18.0) - 10.0).abs() < 1e-6);
        assert_eq!(clock(70.9), "1:10");
    }

    #[test]
    fn a_score_of_loops_scrubs_its_longest_cycle() {
        let doc = ScoreDoc::load_controlled(PIECE, &makepad_score_live::PrepareControl::default()).expect("the piece loads");
        let c = Arrangement::cycle(&doc, 14.0);
        assert!(c.cycle);
        assert_eq!(c.bands.iter().map(|b| b.name.as_str()).collect::<Vec<_>>(), vec!["1", "2", "3", "4"]);
        assert_eq!(c.beats(), 16.0);
        assert_eq!(c.fold(37.0), 5.0);
        assert!((c.seconds_at(8.0) - 4.0).abs() < 1e-6);
    }

}
