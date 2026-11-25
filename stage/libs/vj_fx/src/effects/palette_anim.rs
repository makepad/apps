//! THE PALETTE ANIMATOR: what the show palette's four colours do over time,
//! on a loop of beats and bars that runs on the app's beat clock.
//!
//! The loop is 1, 2, 4, 8, 16 or 32 bars long, four beats to the bar. Each
//! of the four colours has a lane of keyframes, and a keyframe is a colour
//! at a beat of the loop with the way the lane leaves it: FADE runs a
//! gradient to the next keyframe's colour, STEP holds the colour and jumps
//! at the next keyframe. The last keyframe of a lane leads round the loop's
//! end to the first. A lane with one keyframe gives that colour throughout,
//! and a lane with none leaves its colour to the show palette's hand.
//!
//! The show palette follows the animator while its FOLLOW is ANIMATOR
//! (`ShowSource::Animator`): once a frame the app hands
//! [`PaletteAnimator::gives`] the beat clock's position and the show's
//! hand-set colours, and the show grades and fades what comes back as it
//! does for any followed source.
//!
//! On screen the lanes are PRIMARY, SECONDARY, TERTIARY and GROUND, in that
//! order. An effect palette names the same colours ground, a, b, c, so
//! PRIMARY is a, SECONDARY b, TERTIARY c and GROUND the ground
//! ([`AnimLane::palette_index`]).
//!
//! Pure: no `Cx`, no files. The panel and the remote operations edit the
//! animator through the same methods, and the app keeps the text of
//! [`PaletteAnimator::encode`] in `palette-animator.txt`.

use super::palette::{color_hex, mix_one, parse_color, FxPalette};
use makepad_widgets::Vec4f;

/// Beats to the bar.
pub const BAR_BEATS: u32 = 4;

/// The loop lengths the header offers, in bars.
pub const BAR_CHOICES: [u32; 6] = [1, 2, 4, 8, 16, 32];

/// A new animator's loop, in bars.
pub const DEFAULT_BARS: u32 = 4;

/// A keyframe's beat is kept to this fraction of a beat: two beats closer
/// than that are one beat, so a beat typed as a decimal and the same beat
/// reached by the grid never stand as two keyframes a hair apart.
const BEAT_TICKS: f64 = 960.0;

/// A beat held to [`BEAT_TICKS`], `None` for one that is no number.
fn normal_beat(beat: f64) -> Option<f64> {
    if !beat.is_finite() {
        return None;
    }
    // Plus nought, so a nought typed with a sign is the loop's start too.
    Some((beat * BEAT_TICKS).round() / BEAT_TICKS + 0.0)
}

/// Whether two beats are one beat to a lane: the same to a 960th of a beat.
/// A beat that is no number is no beat at all, not even itself.
pub fn same_beat(a: f64, b: f64) -> bool {
    match (normal_beat(a), normal_beat(b)) {
        (Some(a), Some(b)) => a == b,
        _ => false,
    }
}

/// One of the four lanes, in the order the panel shows them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AnimLane {
    Primary,
    Secondary,
    Tertiary,
    Ground,
}

impl AnimLane {
    /// The panel's order, top to bottom.
    pub const ALL: [AnimLane; 4] = [AnimLane::Primary, AnimLane::Secondary, AnimLane::Tertiary, AnimLane::Ground];

    /// Its place in [`AnimLane::ALL`].
    pub fn index(self) -> usize {
        self as usize
    }

    /// The word the file and the remote operations use.
    pub fn key(self) -> &'static str {
        match self {
            AnimLane::Primary => "primary",
            AnimLane::Secondary => "secondary",
            AnimLane::Tertiary => "tertiary",
            AnimLane::Ground => "ground",
        }
    }

    /// The word at the lane's left.
    pub fn label(self) -> &'static str {
        match self {
            AnimLane::Primary => "PRIMARY",
            AnimLane::Secondary => "SECONDARY",
            AnimLane::Tertiary => "TERTIARY",
            AnimLane::Ground => "GROUND",
        }
    }

    pub fn from_key(key: &str) -> Option<AnimLane> {
        AnimLane::ALL.into_iter().find(|lane| lane.key() == key)
    }

    /// The colour it drives, as a place in an [`FxPalette`] (ground, a, b,
    /// c).
    pub fn palette_index(self) -> usize {
        match self {
            AnimLane::Ground => 0,
            AnimLane::Primary => 1,
            AnimLane::Secondary => 2,
            AnimLane::Tertiary => 3,
        }
    }
}

/// How a lane leaves a keyframe for the next one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Leave {
    /// A gradient from this colour to the next keyframe's.
    #[default]
    Fade,
    /// This colour until the next keyframe's beat, then that colour at once.
    Step,
}

impl Leave {
    /// The LEAVE row's order.
    pub const ALL: [Leave; 2] = [Leave::Fade, Leave::Step];

    pub fn key(self) -> &'static str {
        match self {
            Leave::Fade => "fade",
            Leave::Step => "step",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Leave::Fade => "FADE",
            Leave::Step => "STEP",
        }
    }

    pub fn from_key(key: &str) -> Option<Leave> {
        Leave::ALL.into_iter().find(|leave| leave.key() == key)
    }
}

/// A colour at a beat of the loop.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Keyframe {
    /// Beats from the loop's start: 0 up to the loop's length, the length
    /// itself excluded, held to a 960th of a beat.
    pub beat: f64,
    pub color: Vec4f,
    pub leave: Leave,
}

/// One colour's keyframes, ordered by beat, no two at one beat.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Lane {
    keys: Vec<Keyframe>,
}

impl Lane {
    pub fn keys(&self) -> &[Keyframe] {
        &self.keys
    }

    pub fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }

    pub fn len(&self) -> usize {
        self.keys.len()
    }

    /// The keyframe at `beat`, as a place in [`Lane::keys`].
    pub fn find(&self, beat: f64) -> Option<usize> {
        let beat = normal_beat(beat)?;
        self.keys.iter().position(|key| key.beat == beat)
    }

    /// The colour at `position`, which lies in `0..loop_beats`; `None` for a
    /// lane with no keyframe.
    fn color_at(&self, position: f64, loop_beats: f64) -> Option<Vec4f> {
        let count = self.keys.len();
        match count {
            0 => return None,
            1 => return Some(self.keys[0].color),
            _ => {}
        }
        // The keyframe at or before the position, the last one round the
        // loop's end when the position lies before the first.
        let after = self.keys.partition_point(|key| key.beat <= position);
        let from = if after == 0 { count - 1 } else { after - 1 };
        let to = (from + 1) % count;
        let (from, to) = (&self.keys[from], &self.keys[to]);
        match from.leave {
            Leave::Step => Some(from.color),
            Leave::Fade => {
                let wrap = |beats: f64| if beats < 0.0 { beats + loop_beats } else { beats };
                let span = wrap(to.beat - from.beat);
                let into = wrap(position - from.beat);
                let t = if span > 0.0 { (into / span).clamp(0.0, 1.0) } else { 0.0 };
                Some(mix_one(from.color, to.color, t as f32))
            }
        }
    }
}

/// The grid a press or a drag on a lane lands on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Snap {
    Bar,
    #[default]
    Beat,
    Half,
    Quarter,
}

impl Snap {
    /// The SNAP row's order, coarsest first.
    pub const ALL: [Snap; 4] = [Snap::Bar, Snap::Beat, Snap::Half, Snap::Quarter];

    pub fn key(self) -> &'static str {
        match self {
            Snap::Bar => "bar",
            Snap::Beat => "beat",
            Snap::Half => "half",
            Snap::Quarter => "quarter",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Snap::Bar => "BAR",
            Snap::Beat => "BEAT",
            Snap::Half => "HALF",
            Snap::Quarter => "QUARTER",
        }
    }

    pub fn from_key(key: &str) -> Option<Snap> {
        Snap::ALL.into_iter().find(|snap| snap.key() == key)
    }

    /// The distance between two lines of the grid, in beats.
    pub fn beats(self) -> f64 {
        match self {
            Snap::Bar => BAR_BEATS as f64,
            Snap::Beat => 1.0,
            Snap::Half => 0.5,
            Snap::Quarter => 0.25,
        }
    }

    /// `beat` to the nearest line of the grid, a beat halfway between two
    /// going to the later; one that is no number to the loop's start.
    pub fn snap(self, beat: f64) -> f64 {
        if !beat.is_finite() {
            return 0.0;
        }
        let step = self.beats();
        (beat / step).round() * step + 0.0
    }

    /// The nearest line of the grid inside a loop of `loop_beats`: a beat
    /// before the loop's start lands on the first line and one near its end
    /// on the last, never on the end itself, which is the start again.
    pub fn place(self, beat: f64, loop_beats: f64) -> f64 {
        let step = self.beats();
        let last = ((loop_beats / step).ceil() - 1.0).max(0.0) * step;
        self.snap(beat).clamp(0.0, last)
    }
}

/// A beat of the loop as the keyframe row reads it, bar and beat counted
/// from one: `2.3` for bar 2 beat 3. A beat off the beat's own line adds
/// its sixteenth, counted from one as well: `1.1.3` for half a beat past
/// the downbeat. Read to the nearest sixteenth.
pub fn beat_readout(beat: f64) -> String {
    let beat = if beat.is_finite() { beat.max(0.0) } else { 0.0 };
    let sixteenths = (beat * 4.0).round() as u64;
    let bar = sixteenths / 16 + 1;
    let in_bar = sixteenths / 4 % BAR_BEATS as u64 + 1;
    match sixteenths % 4 {
        0 => format!("{bar}.{in_bar}"),
        part => format!("{bar}.{in_bar}.{}", part + 1),
    }
}

/// The show's palette animator: the loop's length, the grid the panel
/// edits on, and the four lanes.
#[derive(Clone, Debug, PartialEq)]
pub struct PaletteAnimator {
    /// One of [`BAR_CHOICES`].
    bars: u32,
    /// The grid a press or a drag lands on. It moves no colour; it is kept
    /// with the animator so the panel opens on the grid it was left on.
    pub snap: Snap,
    /// In [`AnimLane::ALL`] order.
    lanes: [Lane; 4],
}

impl Default for PaletteAnimator {
    fn default() -> Self {
        PaletteAnimator { bars: DEFAULT_BARS, snap: Snap::default(), lanes: Default::default() }
    }
}

impl PaletteAnimator {
    pub fn bars(&self) -> u32 {
        self.bars
    }

    /// The loop's length in beats.
    pub fn loop_beats(&self) -> f64 {
        (self.bars * BAR_BEATS) as f64
    }

    pub fn lane(&self, lane: AnimLane) -> &Lane {
        &self.lanes[lane.index()]
    }

    pub fn key(&self, lane: AnimLane, index: usize) -> Option<&Keyframe> {
        self.lanes[lane.index()].keys.get(index)
    }

    /// No keyframe in any lane: the show's hand-set colours come through
    /// untouched.
    pub fn is_empty(&self) -> bool {
        self.lanes.iter().all(Lane::is_empty)
    }

    /// Where a beat clock's position (beats since its downbeat) falls in the
    /// loop: 0 up to the loop's length, the length itself being the start
    /// again. A position that is no number is the loop's start.
    pub fn loop_position(&self, clock: f64) -> f64 {
        if !clock.is_finite() {
            return 0.0;
        }
        let beats = self.loop_beats();
        let position = clock.rem_euclid(beats);
        // A hair below nought comes back as the length itself.
        if position >= beats {
            0.0
        } else {
            position
        }
    }

    /// The colour one lane gives at the clock's `position` (any beat; it
    /// is taken round the loop), `hand` being the show's hand-set colours,
    /// which a lane with no keyframe gives.
    pub fn lane_color(&self, lane: AnimLane, position: f64, hand: &FxPalette) -> Vec4f {
        let position = self.loop_position(position);
        self.lanes[lane.index()]
            .color_at(position, self.loop_beats())
            .unwrap_or(hand.0[lane.palette_index()])
    }

    /// The four colours at the clock's `position`, in the palette's order
    /// ground, a, b, c.
    pub fn gives(&self, position: f64, hand: &FxPalette) -> FxPalette {
        let mut out = *hand;
        for lane in AnimLane::ALL {
            out.0[lane.palette_index()] = self.lane_color(lane, position, hand);
        }
        out
    }

    /// Adds a keyframe at `beat`, or replaces the one already there, and
    /// answers its place in the lane. `None`, and nothing changes, for a
    /// beat outside the loop or one that is no number.
    pub fn set_key(&mut self, lane: AnimLane, beat: f64, color: Vec4f, leave: Leave) -> Option<usize> {
        let beat = normal_beat(beat).filter(|beat| (0.0..self.loop_beats()).contains(beat))?;
        let keys = &mut self.lanes[lane.index()].keys;
        let at = keys.partition_point(|key| key.beat < beat);
        let key = Keyframe { beat, color, leave };
        match keys.get_mut(at) {
            Some(there) if there.beat == beat => *there = key,
            _ => keys.insert(at, key),
        }
        Some(at)
    }

    /// A keyframe added where the panel was pressed: at `beat`, which the
    /// caller has snapped ([`Snap::place`]), with the colour the lane gives
    /// there now, so nothing on screen jumps, leaving by FADE. On a
    /// keyframe's own beat it answers that keyframe and changes nothing.
    pub fn insert_at(&mut self, lane: AnimLane, beat: f64, hand: &FxPalette) -> Option<usize> {
        if let Some(at) = self.lanes[lane.index()].find(beat) {
            return Some(at);
        }
        let color = self.lane_color(lane, beat, hand);
        self.set_key(lane, beat, color, Leave::Fade)
    }

    /// Moves keyframe `index` of `lane` toward `to`, on the grid of `snap`,
    /// and answers the beat it stands on after; `None` for no such
    /// keyframe. It never passes or meets its neighbours: it stops on the
    /// last line of the grid before one, and the first keyframe stops at the
    /// loop's start, the last one before its end. With no line of the grid
    /// free between its neighbours it stays where it is, and so it does
    /// when moved to its own beat: a keyframe off the grid, held where it
    /// stands, is not pulled onto the grid.
    pub fn move_key(&mut self, lane: AnimLane, index: usize, to: f64, snap: Snap) -> Option<f64> {
        let loop_beats = self.loop_beats();
        let keys = &mut self.lanes[lane.index()].keys;
        let here = keys.get(index)?.beat;
        if same_beat(to, here) {
            return Some(here);
        }
        let step = snap.beats();
        let low = match index.checked_sub(1) {
            Some(before) => (keys[before].beat / step).floor() * step + step,
            None => 0.0,
        };
        let high = match keys.get(index + 1) {
            Some(after) => (after.beat / step).ceil() * step - step,
            None => ((loop_beats / step).ceil() - 1.0) * step,
        };
        if low > high || !to.is_finite() {
            return Some(here);
        }
        let beat = normal_beat(snap.snap(to).clamp(low, high)).unwrap_or(here);
        keys[index].beat = beat;
        Some(beat)
    }

    /// The colour of keyframe `index`; false for no such keyframe.
    pub fn set_color(&mut self, lane: AnimLane, index: usize, color: Vec4f) -> bool {
        let Some(key) = self.lanes[lane.index()].keys.get_mut(index) else { return false };
        key.color = color;
        true
    }

    /// How the lane leaves keyframe `index`; false for no such keyframe.
    pub fn set_leave(&mut self, lane: AnimLane, index: usize, leave: Leave) -> bool {
        let Some(key) = self.lanes[lane.index()].keys.get_mut(index) else { return false };
        key.leave = leave;
        true
    }

    /// Takes keyframe `index` out of the lane and answers it.
    pub fn remove(&mut self, lane: AnimLane, index: usize) -> Option<Keyframe> {
        let keys = &mut self.lanes[lane.index()].keys;
        (index < keys.len()).then(|| keys.remove(index))
    }

    /// Takes the keyframe at `beat` out of the lane; false when there is
    /// none there.
    pub fn remove_at(&mut self, lane: AnimLane, beat: f64) -> bool {
        match self.lanes[lane.index()].find(beat) {
            Some(index) => self.remove(lane, index).is_some(),
            None => false,
        }
    }

    pub fn clear(&mut self, lane: AnimLane) {
        self.lanes[lane.index()].keys.clear();
    }

    pub fn clear_all(&mut self) {
        for lane in AnimLane::ALL {
            self.clear(lane);
        }
    }

    /// The loop's length, one of [`BAR_CHOICES`]; false, and nothing
    /// changes, for any other.
    ///
    /// A loop made shorter DROPS every keyframe at or past its new end: they
    /// are deleted, and making the loop long again does not bring them
    /// back. A lane holds only what it plays, so the panel never draws a
    /// keyframe it cannot show and the file never keeps one the operator
    /// cannot see.
    pub fn set_bars(&mut self, bars: u32) -> bool {
        if !BAR_CHOICES.contains(&bars) {
            return false;
        }
        self.bars = bars;
        let end = self.loop_beats();
        for lane in self.lanes.iter_mut() {
            lane.keys.retain(|key| key.beat < end);
        }
        true
    }

    /// The body of `palette-animator.txt`, one fact a line: the loop's
    /// length, the grid, then each keyframe as its lane, beat, colour and
    /// leave, lane by lane in the panel's order.
    pub fn encode(&self) -> String {
        let mut out = format!("bars {}\nsnap {}\n", self.bars, self.snap.key());
        for lane in AnimLane::ALL {
            for key in &self.lanes[lane.index()].keys {
                out.push_str(&format!("key {} {} {} {}\n", lane.key(), key.beat, color_hex(key.color), key.leave.key()));
            }
        }
        out
    }

    /// Tolerant read of [`PaletteAnimator::encode`]'s body: an unknown or
    /// malformed line is skipped and a missing one keeps the default, so a
    /// broken file gives what it still holds. The keyframes are read after
    /// the loop's length whatever the order of the lines: one outside the
    /// loop is dropped, as a shortened loop drops it, and of two at one
    /// beat the later line stands.
    pub fn decode(text: &str) -> PaletteAnimator {
        let mut animator = PaletteAnimator::default();
        let mut keys = Vec::new();
        for line in text.lines() {
            let mut words = line.split_whitespace();
            match words.next() {
                Some("bars") => {
                    let bars = words.next().and_then(|word| word.parse::<u32>().ok());
                    if let Some(bars) = bars.filter(|bars| BAR_CHOICES.contains(bars)) {
                        animator.bars = bars;
                    }
                }
                Some("snap") => {
                    if let Some(snap) = words.next().and_then(Snap::from_key) {
                        animator.snap = snap;
                    }
                }
                Some("key") => {
                    let lane = words.next().and_then(AnimLane::from_key);
                    let beat = words.next().and_then(|word| word.parse::<f64>().ok());
                    let color = words.next().and_then(parse_color);
                    let leave = words.next().and_then(Leave::from_key);
                    if let (Some(lane), Some(beat), Some(color), Some(leave)) = (lane, beat, color, leave) {
                        keys.push((lane, beat, color, leave));
                    }
                }
                _ => {}
            }
        }
        for (lane, beat, color, leave) in keys {
            let _ = animator.set_key(lane, beat, color, leave);
        }
        animator
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::palette::{graded, ShowPalette, ShowSource};

    fn rgb(hex: &str) -> Vec4f {
        parse_color(hex).unwrap()
    }

    fn red() -> Vec4f {
        rgb("#ff2020ff")
    }

    fn green() -> Vec4f {
        rgb("#20e040ff")
    }

    fn blue() -> Vec4f {
        rgb("#2040ffff")
    }

    /// The show's hand-set colours: ground, a, b, c.
    fn hand() -> FxPalette {
        FxPalette([rgb("#05060fff"), rgb("#40f0ffff"), rgb("#ff40a0ff"), rgb("#ffffffff")])
    }

    /// One bar, four beats.
    fn one_bar() -> PaletteAnimator {
        let mut animator = PaletteAnimator::default();
        assert!(animator.set_bars(1));
        animator
    }

    fn primary(animator: &PaletteAnimator, position: f64) -> Vec4f {
        animator.lane_color(AnimLane::Primary, position, &hand())
    }

    /// What every animator must hold whatever made it: each lane ordered by
    /// beat, no two at one beat, all inside the loop, the loop a choice.
    fn holds_its_rules(animator: &PaletteAnimator) {
        assert!(BAR_CHOICES.contains(&animator.bars()), "{}", animator.bars());
        for lane in AnimLane::ALL {
            let keys = animator.lane(lane).keys();
            for key in keys {
                assert!((0.0..animator.loop_beats()).contains(&key.beat), "{lane:?} at {}", key.beat);
            }
            for pair in keys.windows(2) {
                assert!(pair[0].beat < pair[1].beat, "{lane:?}: {} then {}", pair[0].beat, pair[1].beat);
            }
        }
    }

    #[test]
    fn the_lanes_are_named_in_the_panels_order_and_drive_their_colours() {
        assert_eq!(AnimLane::ALL.map(AnimLane::label), ["PRIMARY", "SECONDARY", "TERTIARY", "GROUND"]);
        assert_eq!(AnimLane::ALL.map(AnimLane::palette_index), [1, 2, 3, 0]);
        for (at, lane) in AnimLane::ALL.into_iter().enumerate() {
            assert_eq!(lane.index(), at);
            assert_eq!(AnimLane::from_key(lane.key()), Some(lane));
            assert_eq!(lane.label(), lane.key().to_uppercase());
        }
        assert_eq!(AnimLane::from_key("a"), None);
        assert_eq!(Leave::ALL.map(Leave::label), ["FADE", "STEP"]);
        for leave in Leave::ALL {
            assert_eq!(Leave::from_key(leave.key()), Some(leave));
        }
        assert_eq!(Leave::default(), Leave::Fade);
        assert_eq!(Snap::ALL.map(Snap::label), ["BAR", "BEAT", "HALF", "QUARTER"]);
        for snap in Snap::ALL {
            assert_eq!(Snap::from_key(snap.key()), Some(snap));
            assert_eq!(snap.label(), snap.key().to_uppercase());
        }
        let fresh = PaletteAnimator::default();
        assert_eq!((fresh.bars(), fresh.loop_beats(), fresh.snap), (DEFAULT_BARS, 16.0, Snap::Beat));
        assert!(fresh.is_empty());
    }

    #[test]
    fn an_empty_lane_gives_the_hand_set_colour_and_one_keyframe_its_own() {
        let mut animator = one_bar();
        // Nothing on any lane: the hand-set colours come through untouched.
        for position in [0.0, 1.5, 3.99, 4.0, 1e9, -7.0] {
            assert_eq!(animator.gives(position, &hand()), hand(), "at {position}");
        }
        // One keyframe on the ground lane: its colour throughout, and the
        // three other lanes still the hand's.
        assert_eq!(animator.set_key(AnimLane::Ground, 2.0, red(), Leave::Step), Some(0));
        for position in [0.0, 1.0, 2.0, 3.5, 100.25] {
            let gives = animator.gives(position, &hand());
            assert_eq!(gives.0[0], red(), "at {position}");
            assert_eq!(&gives.0[1..], &hand().0[1..]);
        }
        // A fade out of a lone keyframe has nowhere to go: still its colour.
        assert!(animator.set_leave(AnimLane::Ground, 0, Leave::Fade));
        assert_eq!(animator.gives(3.0, &hand()).0[0], red());
        // Each lane drives its own colour of the palette.
        let mut each = one_bar();
        for (lane, color) in AnimLane::ALL.into_iter().zip([red(), green(), blue(), rgb("#101010ff")]) {
            each.set_key(lane, 0.0, color, Leave::Fade);
        }
        assert_eq!(each.gives(1.0, &hand()), FxPalette([rgb("#101010ff"), red(), green(), blue()]));
    }

    #[test]
    fn a_fade_runs_the_shows_own_mix_and_wraps_round_the_loops_end() {
        let mut animator = one_bar();
        animator.set_key(AnimLane::Primary, 0.0, red(), Leave::Fade);
        animator.set_key(AnimLane::Primary, 2.0, blue(), Leave::Fade);
        // Exactly on a keyframe: its colour to the bit.
        assert_eq!(primary(&animator, 0.0), red());
        assert_eq!(primary(&animator, 2.0), blue());
        // Between two: the show palette's own mix, by how far along it is.
        assert_eq!(primary(&animator, 1.0), mix_one(red(), blue(), 0.5));
        assert_eq!(primary(&animator, 0.5), mix_one(red(), blue(), 0.25));
        // After the last keyframe the lane fades round the end to the first.
        assert_eq!(primary(&animator, 3.0), mix_one(blue(), red(), 0.5));
        assert_eq!(primary(&animator, 3.5), mix_one(blue(), red(), 0.75));
        // The loop's end is its start.
        assert_eq!(primary(&animator, 4.0), red());
        assert_eq!(primary(&animator, 5.0), primary(&animator, 1.0));
        assert_eq!(primary(&animator, -1.0), primary(&animator, 3.0));
        assert_eq!(primary(&animator, f64::NAN), red());
        // A first keyframe off the loop's start: before it, the fade from the
        // last one round the end, over the whole span between them.
        let mut late = one_bar();
        late.set_key(AnimLane::Primary, 1.0, red(), Leave::Fade);
        late.set_key(AnimLane::Primary, 3.0, blue(), Leave::Fade);
        assert_eq!(primary(&late, 0.0), mix_one(blue(), red(), 0.5));
        assert_eq!(primary(&late, 3.5), mix_one(blue(), red(), 0.25));
        assert_eq!(primary(&late, 1.0), red());
        // The mix is the one the show palette's fade uses, colour for colour.
        let whole = super::super::palette::mix(&FxPalette([red(); 4]), &FxPalette([blue(); 4]), 0.5);
        assert_eq!(primary(&animator, 1.0), whole.0[1]);
    }

    #[test]
    fn a_step_holds_and_then_jumps_and_a_lane_can_mix_both() {
        let mut animator = one_bar();
        animator.set_key(AnimLane::Primary, 0.0, red(), Leave::Step);
        animator.set_key(AnimLane::Primary, 2.0, blue(), Leave::Step);
        for position in [0.0, 0.5, 1.999] {
            assert_eq!(primary(&animator, position), red(), "at {position}");
        }
        for position in [2.0, 3.0, 3.999] {
            assert_eq!(primary(&animator, position), blue(), "at {position}");
        }
        // Round the end, the last keyframe's hold jumps back to the first.
        assert_eq!(primary(&animator, 4.0), red());

        // Red fades into green, green holds and jumps to blue, blue fades
        // round the end back to red.
        let mut both = one_bar();
        both.set_key(AnimLane::Primary, 0.0, red(), Leave::Fade);
        both.set_key(AnimLane::Primary, 1.0, green(), Leave::Step);
        both.set_key(AnimLane::Primary, 3.0, blue(), Leave::Fade);
        assert_eq!(primary(&both, 0.5), mix_one(red(), green(), 0.5));
        assert_eq!(primary(&both, 1.0), green());
        assert_eq!(primary(&both, 2.0), green());
        assert_eq!(primary(&both, 2.999), green());
        assert_eq!(primary(&both, 3.0), blue());
        assert_eq!(primary(&both, 3.5), mix_one(blue(), red(), 0.5));
        assert_eq!(primary(&both, 4.0), red());
        // A fade into a step keyframe still arrives at its colour.
        assert!(primary(&both, 0.999) != green());
        assert_eq!(primary(&both, 0.999), mix_one(red(), green(), 0.999));
    }

    #[test]
    fn the_shows_grading_lies_over_what_the_animator_gives() {
        let mut animator = one_bar();
        animator.set_key(AnimLane::Primary, 0.0, red(), Leave::Fade);
        animator.set_key(AnimLane::Primary, 2.0, blue(), Leave::Step);
        let mut show = ShowPalette::default();
        show.fade_seconds = 0.0;
        show.saturation = 0.5;
        show.lightness = 0.1;
        show.set_source(ShowSource::Animator);
        let gives = animator.gives(1.0, &hand());
        show.follow(gives);
        assert_eq!(show.shown(), graded(&gives, 0.5, 0.1));
    }

    #[test]
    fn a_keyframe_is_added_or_replaced_at_its_beat_inside_the_loop() {
        let mut animator = one_bar();
        assert_eq!(animator.set_key(AnimLane::Primary, 2.0, red(), Leave::Fade), Some(0));
        assert_eq!(animator.set_key(AnimLane::Primary, 0.5, green(), Leave::Fade), Some(0));
        assert_eq!(animator.set_key(AnimLane::Primary, 3.75, blue(), Leave::Step), Some(2));
        let beats: Vec<f64> = animator.lane(AnimLane::Primary).keys().iter().map(|key| key.beat).collect();
        assert_eq!(beats, [0.5, 2.0, 3.75]);
        // The same beat again replaces the keyframe there, colour and leave.
        assert_eq!(animator.set_key(AnimLane::Primary, 2.0, blue(), Leave::Step), Some(1));
        assert_eq!(animator.lane(AnimLane::Primary).len(), 3);
        assert_eq!(animator.key(AnimLane::Primary, 1), Some(&Keyframe { beat: 2.0, color: blue(), leave: Leave::Step }));
        // So does a beat a hair from it: they are one beat.
        assert_eq!(animator.set_key(AnimLane::Primary, 2.0000001, red(), Leave::Fade), Some(1));
        assert_eq!(animator.lane(AnimLane::Primary).len(), 3);
        assert_eq!(animator.lane(AnimLane::Primary).find(1.9999999), Some(1));
        // Outside the loop, or no number: refused, nothing changes.
        let before = animator.clone();
        for beat in [4.0, 4.5, -0.25, 100.0, f64::NAN, f64::INFINITY, 3.99999999] {
            assert_eq!(animator.set_key(AnimLane::Primary, beat, red(), Leave::Fade), None, "{beat}");
        }
        assert_eq!(animator, before);
        // A nought with a sign is the loop's start.
        assert_eq!(animator.set_key(AnimLane::Tertiary, -0.0, red(), Leave::Fade), Some(0));
        assert_eq!(animator.lane(AnimLane::Tertiary).find(0.0), Some(0));
        assert!(animator.key(AnimLane::Tertiary, 0).unwrap().beat.is_sign_positive());
        // Every other lane is left alone.
        assert!(animator.lane(AnimLane::Secondary).is_empty() && animator.lane(AnimLane::Ground).is_empty());
        holds_its_rules(&animator);
    }

    #[test]
    fn a_press_adds_the_colour_the_lane_gave_there_so_nothing_jumps() {
        let mut animator = one_bar();
        // On an empty lane, the hand-set colour.
        assert_eq!(animator.insert_at(AnimLane::Secondary, 1.0, &hand()), Some(0));
        assert_eq!(animator.key(AnimLane::Secondary, 0).unwrap().color, hand().0[2]);
        assert_eq!(animator.key(AnimLane::Secondary, 0).unwrap().leave, Leave::Fade);
        // Between two keyframes, the colour of the gradient at that beat.
        animator.set_key(AnimLane::Primary, 0.0, red(), Leave::Fade);
        animator.set_key(AnimLane::Primary, 2.0, blue(), Leave::Step);
        let there = primary(&animator, 1.0);
        let before = animator.gives(1.0, &hand());
        assert_eq!(animator.insert_at(AnimLane::Primary, 1.0, &hand()), Some(1));
        let key = *animator.key(AnimLane::Primary, 1).unwrap();
        assert_eq!(key, Keyframe { beat: 1.0, color: there, leave: Leave::Fade });
        assert_eq!(animator.gives(1.0, &hand()), before);
        // Inside a step's hold, the held colour.
        assert_eq!(animator.insert_at(AnimLane::Primary, 3.0, &hand()), Some(3));
        assert_eq!(animator.key(AnimLane::Primary, 3).unwrap().color, blue());
        // On a keyframe's own beat: that keyframe, unchanged.
        let before = animator.clone();
        assert_eq!(animator.insert_at(AnimLane::Primary, 2.0, &hand()), Some(2));
        assert_eq!(animator, before);
        // Outside the loop: nothing.
        assert_eq!(animator.insert_at(AnimLane::Primary, 4.0, &hand()), None);
        assert_eq!(animator, before);
    }

    #[test]
    fn a_dragged_keyframe_lands_on_the_grid_and_never_passes_its_neighbours() {
        let mut animator = one_bar();
        for beat in [0.0, 2.0, 3.0] {
            animator.set_key(AnimLane::Primary, beat, red(), Leave::Fade);
        }
        let beat = |animator: &PaletteAnimator, index: usize| animator.key(AnimLane::Primary, index).unwrap().beat;
        // The middle one, toward its right neighbour: it stops a line short.
        assert_eq!(animator.move_key(AnimLane::Primary, 1, 2.6, Snap::Beat), Some(2.0));
        assert_eq!(animator.move_key(AnimLane::Primary, 1, 9.0, Snap::Beat), Some(2.0));
        // Toward its left neighbour: the first line after it.
        assert_eq!(animator.move_key(AnimLane::Primary, 1, 0.4, Snap::Beat), Some(1.0));
        assert_eq!(animator.move_key(AnimLane::Primary, 1, -5.0, Snap::Beat), Some(1.0));
        // A finer grid lets it closer.
        assert_eq!(animator.move_key(AnimLane::Primary, 1, 2.9, Snap::Quarter), Some(2.75));
        assert_eq!(animator.move_key(AnimLane::Primary, 1, 1.3, Snap::Half), Some(1.5));
        assert_eq!(beat(&animator, 1), 1.5);
        // The first keyframe stops at the loop's start, the last one on the
        // last line before its end.
        assert_eq!(animator.move_key(AnimLane::Primary, 0, -3.0, Snap::Beat), Some(0.0));
        assert_eq!(animator.move_key(AnimLane::Primary, 2, 10.0, Snap::Beat), Some(3.0));
        assert_eq!(animator.move_key(AnimLane::Primary, 2, 10.0, Snap::Quarter), Some(3.75));
        // The order holds throughout, and the lane gives from where they are.
        holds_its_rules(&animator);
        let beats: Vec<f64> = animator.lane(AnimLane::Primary).keys().iter().map(|key| key.beat).collect();
        assert_eq!(beats, [0.0, 1.5, 3.75]);
        // No line free between its neighbours: it stays where it is, off the
        // grid or not.
        let mut tight = one_bar();
        for beat in [0.0, 0.5, 1.0] {
            tight.set_key(AnimLane::Ground, beat, red(), Leave::Fade);
        }
        assert_eq!(tight.move_key(AnimLane::Ground, 1, 3.0, Snap::Beat), Some(0.5));
        assert_eq!(tight.move_key(AnimLane::Ground, 1, 0.3, Snap::Quarter), Some(0.25));
        // A drag to no number moves nothing; no such keyframe answers none.
        assert_eq!(tight.move_key(AnimLane::Ground, 1, f64::NAN, Snap::Quarter), Some(0.25));
        assert_eq!(tight.move_key(AnimLane::Ground, 3, 1.0, Snap::Beat), None);
        assert_eq!(tight.move_key(AnimLane::Primary, 0, 1.0, Snap::Beat), None);
        // A lone keyframe goes anywhere on the grid inside the loop.
        let mut lone = one_bar();
        lone.set_key(AnimLane::Tertiary, 1.0, red(), Leave::Fade);
        assert_eq!(lone.move_key(AnimLane::Tertiary, 0, 3.4, Snap::Beat), Some(3.0));
        assert_eq!(lone.move_key(AnimLane::Tertiary, 0, 3.9, Snap::Beat), Some(3.0));
        assert_eq!(lone.move_key(AnimLane::Tertiary, 0, 3.9, Snap::Bar), Some(0.0));
    }

    #[test]
    fn a_keyframe_held_at_its_own_beat_stays_there_on_the_grid_or_off_it() {
        let mut animator = one_bar();
        for beat in [0.0, 2.5, 3.5] {
            animator.set_key(AnimLane::Primary, beat, red(), Leave::Fade);
        }
        // Half a beat off the BEAT grid, as a finer grid or the remote
        // surface left it: held where it stands, it stays there.
        assert_eq!(animator.move_key(AnimLane::Primary, 1, 2.5, Snap::Beat), Some(2.5));
        assert_eq!(animator.move_key(AnimLane::Primary, 1, 2.5 + 1e-5, Snap::Beat), Some(2.5));
        assert_eq!(animator.key(AnimLane::Primary, 1).unwrap().beat, 2.5);
        // Moved off its beat, it lands on the grid.
        assert_eq!(animator.move_key(AnimLane::Primary, 1, 2.4, Snap::Beat), Some(2.0));
        assert_eq!(animator.move_key(AnimLane::Primary, 1, 2.6, Snap::Beat), Some(3.0));
        holds_its_rules(&animator);
    }

    #[test]
    fn a_keyframe_takes_a_colour_a_leave_and_its_removal() {
        let mut animator = one_bar();
        animator.set_key(AnimLane::Primary, 0.0, red(), Leave::Fade);
        animator.set_key(AnimLane::Primary, 2.0, blue(), Leave::Fade);
        animator.set_key(AnimLane::Ground, 1.0, green(), Leave::Fade);
        assert!(animator.set_color(AnimLane::Primary, 1, green()));
        assert!(animator.set_leave(AnimLane::Primary, 1, Leave::Step));
        assert_eq!(animator.key(AnimLane::Primary, 1), Some(&Keyframe { beat: 2.0, color: green(), leave: Leave::Step }));
        // No such keyframe: false, nothing changes.
        let before = animator.clone();
        assert!(!animator.set_color(AnimLane::Primary, 2, red()));
        assert!(!animator.set_leave(AnimLane::Secondary, 0, Leave::Step));
        assert_eq!(animator.remove(AnimLane::Primary, 5), None);
        assert!(!animator.remove_at(AnimLane::Primary, 1.0));
        assert_eq!(animator, before);
        // Removed by place or by beat.
        assert_eq!(animator.remove(AnimLane::Primary, 0).map(|key| key.color), Some(red()));
        assert!(animator.remove_at(AnimLane::Primary, 2.0));
        assert!(animator.lane(AnimLane::Primary).is_empty());
        // The emptied lane gives the hand-set colour again.
        assert_eq!(primary(&animator, 1.0), hand().0[1]);
        // A lane cleared, then all of them.
        animator.set_key(AnimLane::Secondary, 3.0, red(), Leave::Fade);
        animator.clear(AnimLane::Ground);
        assert!(animator.lane(AnimLane::Ground).is_empty());
        assert!(!animator.lane(AnimLane::Secondary).is_empty());
        animator.clear_all();
        assert!(animator.is_empty());
        assert_eq!(animator.bars(), 1, "a clear keeps the loop");
    }

    #[test]
    fn a_shorter_loop_drops_the_keyframes_past_its_end_for_good() {
        let mut animator = PaletteAnimator::default();
        assert!(animator.set_bars(2));
        for beat in [0.0, 3.75, 4.0, 5.0, 7.75] {
            animator.set_key(AnimLane::Primary, beat, red(), Leave::Fade);
        }
        animator.set_key(AnimLane::Ground, 6.0, blue(), Leave::Step);
        assert!(animator.set_bars(1));
        assert_eq!(animator.loop_beats(), 4.0);
        let beats: Vec<f64> = animator.lane(AnimLane::Primary).keys().iter().map(|key| key.beat).collect();
        assert_eq!(beats, [0.0, 3.75]);
        assert!(animator.lane(AnimLane::Ground).is_empty());
        // Longer again: the dropped ones do not come back.
        assert!(animator.set_bars(32));
        assert_eq!(animator.loop_beats(), 128.0);
        assert_eq!(animator.lane(AnimLane::Primary).len(), 2);
        assert!(animator.lane(AnimLane::Ground).is_empty());
        // Only the header's choices are lengths.
        let before = animator.clone();
        for bars in [0, 3, 5, 64, u32::MAX] {
            assert!(!animator.set_bars(bars), "{bars}");
        }
        assert_eq!(animator, before);
        for bars in BAR_CHOICES {
            assert!(animator.set_bars(bars));
            assert_eq!(animator.loop_beats(), (bars * 4) as f64);
        }
    }

    #[test]
    fn the_grid_snaps_to_bars_beats_halves_and_quarters() {
        assert_eq!(Snap::ALL.map(Snap::beats), [4.0, 1.0, 0.5, 0.25]);
        assert_eq!(Snap::Bar.snap(5.9), 4.0);
        assert_eq!(Snap::Bar.snap(6.0), 8.0);
        assert_eq!(Snap::Beat.snap(1.4), 1.0);
        assert_eq!(Snap::Beat.snap(1.5), 2.0);
        assert_eq!(Snap::Half.snap(1.2), 1.0);
        assert_eq!(Snap::Half.snap(1.3), 1.5);
        assert_eq!(Snap::Quarter.snap(1.1), 1.0);
        assert_eq!(Snap::Quarter.snap(1.13), 1.25);
        assert_eq!(Snap::Beat.snap(-0.4), 0.0);
        assert!(Snap::Beat.snap(-0.4).is_sign_positive());
        assert_eq!(Snap::Quarter.snap(f64::NAN), 0.0);
        // Placed inside a loop: never on or past its end, never before its start.
        assert_eq!(Snap::Beat.place(3.7, 4.0), 3.0);
        assert_eq!(Snap::Quarter.place(3.9, 4.0), 3.75);
        assert_eq!(Snap::Quarter.place(3.8, 4.0), 3.75);
        assert_eq!(Snap::Beat.place(-2.0, 4.0), 0.0);
        assert_eq!(Snap::Bar.place(3.0, 4.0), 0.0);
        assert_eq!(Snap::Bar.place(3.0, 8.0), 4.0);
        assert_eq!(Snap::Bar.place(99.0, 128.0), 100.0);
        assert_eq!(Snap::Half.place(f64::INFINITY, 4.0), 0.0);
        for snap in Snap::ALL {
            for bars in BAR_CHOICES {
                let loop_beats = (bars * 4) as f64;
                for beat in [-1.0, 0.0, 0.3, loop_beats * 0.5, loop_beats - 0.01, loop_beats, loop_beats + 3.0] {
                    let placed = snap.place(beat, loop_beats);
                    assert!((0.0..loop_beats).contains(&placed), "{snap:?} {beat} in {loop_beats}: {placed}");
                    assert_eq!(snap.snap(placed), placed, "on the grid");
                }
            }
        }
    }

    #[test]
    fn a_beat_reads_as_bar_and_beat() {
        assert_eq!(beat_readout(0.0), "1.1");
        assert_eq!(beat_readout(6.0), "2.3");
        assert_eq!(beat_readout(3.0), "1.4");
        assert_eq!(beat_readout(4.0), "2.1");
        assert_eq!(beat_readout(0.5), "1.1.3");
        assert_eq!(beat_readout(0.25), "1.1.2");
        assert_eq!(beat_readout(127.75), "32.4.4");
        // Read to the nearest sixteenth; nothing that is no beat panics.
        assert_eq!(beat_readout(1.02), "1.2");
        assert_eq!(beat_readout(f64::NAN), "1.1");
        assert_eq!(beat_readout(-3.0), "1.1");
    }

    #[test]
    fn the_file_round_trips() {
        let mut animator = PaletteAnimator::default();
        assert!(animator.set_bars(8));
        animator.snap = Snap::Quarter;
        animator.set_key(AnimLane::Primary, 0.0, red(), Leave::Fade);
        animator.set_key(AnimLane::Primary, 5.25, rgb("#12345678"), Leave::Step);
        animator.set_key(AnimLane::Secondary, 0.1, green(), Leave::Fade);
        animator.set_key(AnimLane::Ground, 31.75, blue(), Leave::Step);
        let text = animator.encode();
        assert!(text.starts_with("bars 8\nsnap quarter\n"), "{text}");
        assert!(text.contains("key primary 5.25 #12345678 step\n"), "{text}");
        assert!(text.contains("key secondary 0.1 #20e040ff fade\n"), "{text}");
        assert_eq!(PaletteAnimator::decode(&text), animator);
        assert_eq!(PaletteAnimator::decode(&text).encode(), text);
        // A new animator writes its two facts and reads back as new.
        let fresh = PaletteAnimator::default();
        assert_eq!(fresh.encode(), "bars 4\nsnap beat\n");
        assert_eq!(PaletteAnimator::decode(&fresh.encode()), fresh);
        assert_eq!(PaletteAnimator::decode(""), fresh);
    }

    /// A keyframe's colour is written by the palette files' own writer:
    /// every value of every channel reads back to the bit.
    #[test]
    fn every_byte_of_a_keyframes_colour_reads_back_unchanged() {
        let mut animator = PaletteAnimator::default();
        assert!(animator.set_bars(32));
        for channel in 0..4u32 {
            let shift = 24 - 8 * channel;
            for byte in 0..=255u32 {
                let packed = (0x3366_99ff & !(0xff << shift)) | (byte << shift);
                let beat = (channel * 256 + byte) as f64 / 8.0;
                let color = super::super::palette::from_packed(packed);
                animator.set_key(AnimLane::ALL[channel as usize], beat, color, Leave::Step).unwrap();
            }
        }
        assert_eq!(PaletteAnimator::decode(&animator.encode()), animator);
    }

    #[test]
    fn a_broken_file_gives_what_it_still_holds() {
        let text = "bogus line\n\
                    bars 3\n\
                    bars 2\n\
                    snap sideways\n\
                    key primary 1 #ff2020ff fade\n\
                    key primary 2 #ff2020ff\n\
                    key primary two #ff2020ff fade\n\
                    key purple 1 #ff2020ff fade\n\
                    key secondary 1 #zzzzzzff fade\n\
                    key secondary 1.5 #2040ffff slide\n\
                    key tertiary nan #2040ffff fade\n\
                    key tertiary inf #2040ffff fade\n\
                    key tertiary -1 #2040ffff fade\n\
                    key ground 8 #2040ffff step\n\
                    key ground 7.75 #2040ffff step extra words\n\
                    key primary 1 #20e040ff step\n\
                    key ground 3 #2040ff";
        let read = PaletteAnimator::decode(text);
        holds_its_rules(&read);
        assert_eq!(read.bars(), 2);
        assert_eq!(read.snap, Snap::Beat);
        // Of two lines at one beat the later stands.
        assert_eq!(read.lane(AnimLane::Primary).keys(), &[Keyframe { beat: 1.0, color: green(), leave: Leave::Step }]);
        assert!(read.lane(AnimLane::Secondary).is_empty());
        assert!(read.lane(AnimLane::Tertiary).is_empty());
        // Past the loop's end is dropped; the cut last line is skipped.
        assert_eq!(read.lane(AnimLane::Ground).keys(), &[Keyframe { beat: 7.75, color: blue(), leave: Leave::Step }]);
        // Keyframes before the loop's length in the file still find their loop.
        let read = PaletteAnimator::decode("key primary 30 #ff2020ff fade\nbars 8\n");
        assert_eq!(read.lane(AnimLane::Primary).len(), 1);
        // Whatever the bytes, the read never panics and keeps the rules.
        let noise = [
            "\u{0}\u{1}\u{2}",
            "bars",
            "key",
            "key primary",
            "key primary 1",
            "bars 99999999999999999999",
            "key primary 1e308 #ff2020ff fade",
            "key primary 0.0000000001 #ff2020ff fade\nkey primary 0 #2040ffff step",
            "\r\n\r\nbars 1\r\nkey ground 3.5 #ff2020ff step\r\n",
            "snap\nsnap quarter quarter\n",
        ];
        for text in noise {
            let read = PaletteAnimator::decode(text);
            holds_its_rules(&read);
        }
        // A beat a hair from nought is the loop's start: the second line
        // replaces the first.
        let read = PaletteAnimator::decode(noise[7]);
        assert_eq!(read.lane(AnimLane::Primary).keys(), &[Keyframe { beat: 0.0, color: blue(), leave: Leave::Step }]);
        // Line ends of either kind.
        let read = PaletteAnimator::decode(noise[8]);
        assert_eq!((read.bars(), read.lane(AnimLane::Ground).len()), (1, 1));
        assert_eq!(PaletteAnimator::decode(noise[9]).snap, Snap::Quarter);
    }
}
