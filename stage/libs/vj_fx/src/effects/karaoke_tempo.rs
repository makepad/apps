//! THE KARAOKE TEMPO LAW: an effect whose words come from karaoke takes its
//! BEAT from the music deck the lyrics belong to, not from the house clock,
//! so pulses, pick cadences and the scramble decode run in time with the
//! singing (donor `karaoke_tempo.rs`, deleted in ef48f3d9).
//!
//! Which deck: `lyrics_a` (and its `_next`, `_window`, `_words` forms) is
//! music deck A, `lyrics_b` deck B, the unsuffixed lyric channels the live
//! deck. What counts is the effect's EFFECTIVE source: the document's own
//! under the console override when one is set. The beat is that deck's
//! analysed grid at its playback position, the tempo the grid's at the
//! deck's rate; a deck with no grid, or not playing, leaves the effect on
//! its own clock.
//!
//! A CHANGE OF AXIS NEVER RUNS THE BEAT BACKWARDS ([`Splice`]): as the deck
//! beat takes over (or comes back after a gap) it is moved by a whole number
//! of bars so it continues from where the effect's beat stood, at most one
//! bar ahead; phase, pulse and bar stay the song's.
//!
//! Pure: no widget, no clock.

use super::text_feed::{apply_override, split_deck, TextOverride, TextRequest};

/// Beats per bar: a splice moves a beat by whole bars only.
pub const SPLICE_BEATS: f64 = 4.0;

/// The music deck a lyric source belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LyricDeck {
    A,
    B,
    /// The deck the room hears.
    Live,
}

/// The lyric deck a text source reads; `None` for every non-lyric source.
pub fn lyric_deck(source: &str) -> Option<LyricDeck> {
    let (base, suffix) = split_deck(source.trim());
    if !matches!(base, "lyrics" | "lyrics_next" | "lyrics_window" | "lyrics_words") {
        return None;
    }
    Some(match suffix {
        "_a" => LyricDeck::A,
        "_b" => LyricDeck::B,
        _ => LyricDeck::Live,
    })
}

/// An effect's effective text source: the document's own under the
/// console override when one is set. `None` for one that shows no text.
pub fn effective_source(own: Option<&TextRequest>, over: Option<&TextOverride>) -> Option<String> {
    let own = own?;
    Some(match over {
        Some(over) => apply_override(own, over).source,
        None => own.source.clone(),
    })
}

/// One music deck's beat this moment.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DeckBeatReading {
    /// The grid's beat at the playback position (0 on a downbeat).
    pub beat: f64,
    /// The grid's tempo at the deck's rate.
    pub bpm: f64,
    pub playing: bool,
    pub has_grid: bool,
}

/// The beat an effect reading `source` takes: `Some((beat, bpm))` from its
/// lyric deck while that deck plays on a grid, else `None` (its own clock).
/// `live` is the deck the room hears (0 = A, 1 = B).
pub fn host_beat(source: Option<&str>, live: usize, decks: &[DeckBeatReading; 2]) -> Option<(f64, f64)> {
    let deck = match lyric_deck(source?)? {
        LyricDeck::A => 0,
        LyricDeck::B => 1,
        LyricDeck::Live => live.min(1),
    };
    let reading = decks[deck];
    let sound = reading.bpm.is_finite() && reading.bpm > 0.0 && reading.beat.is_finite();
    (reading.has_grid && sound && reading.playing).then_some((reading.beat, reading.bpm))
}

/// The whole-bar offset that puts `reading` at or just after `last`
/// (within one bar), keeping its phase in the bar.
pub fn splice_offset(reading: f64, last: f64) -> f64 {
    if !reading.is_finite() || !last.is_finite() {
        return 0.0;
    }
    ((last - reading) / SPLICE_BEATS).ceil() * SPLICE_BEATS
}

/// One effect's memory of its deck beat: the splice that keeps a change of
/// axis from running the beat backwards.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Splice {
    offset: f64,
    /// The deck beat drove the effect last frame.
    on: bool,
}

impl Splice {
    /// The beat to hand the effect (`None`: leave its own clock running).
    /// `last` is the effect's own beat position as it stands.
    pub fn beat(&mut self, reading: Option<(f64, f64)>, last: f64) -> Option<(f64, f64)> {
        let Some((beat, bpm)) = reading else {
            self.on = false;
            return None;
        };
        if !self.on {
            self.offset = splice_offset(beat, last);
            self.on = true;
        }
        Some((beat + self.offset, bpm))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decks() -> [DeckBeatReading; 2] {
        [
            DeckBeatReading { beat: 33.5, bpm: 96.0, playing: true, has_grid: true },
            DeckBeatReading { beat: 70.75, bpm: 128.0, playing: true, has_grid: true },
        ]
    }

    #[test]
    fn each_lyric_source_takes_its_own_deck() {
        assert_eq!(host_beat(Some("lyrics_a"), 1, &decks()), Some((33.5, 96.0)));
        assert_eq!(host_beat(Some("lyrics_window_b"), 0, &decks()), Some((70.75, 128.0)));
        assert_eq!(host_beat(Some("lyrics"), 1, &decks()), Some((70.75, 128.0)), "the live deck");
        assert_eq!(host_beat(Some("title_a"), 0, &decks()), None, "not karaoke");
        assert_eq!(host_beat(None, 0, &decks()), None);
        let mut stopped = decks();
        stopped[0].playing = false;
        assert_eq!(host_beat(Some("lyrics_a"), 0, &stopped), None);
        let mut gridless = decks();
        gridless[1].has_grid = false;
        assert_eq!(host_beat(Some("lyrics_b"), 0, &gridless), None);
    }

    #[test]
    fn the_effective_source_is_the_documents_under_the_override() {
        let own = TextRequest { source: "lyrics_window".into(), ..Default::default() };
        let over = TextOverride { source: "lyrics_b".into(), ..Default::default() };
        assert_eq!(effective_source(Some(&own), Some(&over)).as_deref(), Some("lyrics_window_b"), "a window stays a window");
        assert_eq!(effective_source(Some(&own), None).as_deref(), Some("lyrics_window"));
        assert_eq!(effective_source(None, Some(&over)), None);
    }

    #[test]
    fn a_splice_never_runs_the_beat_backwards_and_keeps_the_bar_phase() {
        let mut splice = Splice::default();
        // The effect stood at beat 101.2; the deck reads 33.5.
        let (beat, bpm) = splice.beat(Some((33.5, 96.0)), 101.2).unwrap();
        assert_eq!(bpm, 96.0);
        assert!(beat >= 101.2 && beat < 101.2 + SPLICE_BEATS, "{beat}");
        assert_eq!((beat - 33.5) % SPLICE_BEATS, 0.0, "whole bars");
        // The offset holds while the deck drives it.
        assert_eq!(splice.beat(Some((34.0, 96.0)), beat).unwrap().0, 34.0 + (beat - 33.5));
        // A gap, then the deck again: spliced afresh from where it stood.
        assert_eq!(splice.beat(None, 200.0), None);
        let again = splice.beat(Some((34.5, 96.0)), 200.0).unwrap().0;
        assert!(again >= 200.0 && again < 204.0, "{again}");
    }
}
