//! The piece of music of a slide as it is heard: from this computer, or from the robot's loudspeaker.
//!
//! What was sent to the robot is some way ahead of what sounds. So each playback has a number, and when
//! the piece is paused, begun anew or taken off, the next number throws away whatever is still on its way.
use super::synth::{Music, Track, Tune};
use super::Playhead;
use std::sync::Arc;

/// The robot's loudspeaker, as far as a tune is sent there.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Speaker {
    /// This computer's.
    #[default]
    Here,
    /// The robot's, in this session of it.
    Robot(u32),
}

pub struct Playback {
    music: Music,
    track: Option<Arc<Track>>,
    tune: Option<Tune>,
    speaker: Speaker,
    /// Whether it was last told to go on.
    sounds: bool,
    /// Of what the robot gets. It only ever grows.
    number: u64,
    /// The order that the projector was given last, as far as this has seen it.
    order: u64,
}

impl Playback {
    pub fn new(music: Music) -> Self {
        Self { music, track: None, tune: None, speaker: Speaker::Here, sounds: false, number: 1, order: 0 }
    }

    pub fn speaker(&self) -> Speaker {
        self.speaker
    }

    pub fn track(&self) -> Option<&Arc<Track>> {
        self.track.as_ref()
    }

    /// The number of the playback: sound for the robot of any other one is not to be heard any more.
    pub fn number(&self) -> u64 {
        self.number
    }

    /// Another piece, or none, which order `order` brought. `robot`: the session of a robot that may play it.
    pub fn take_in(&mut self, track: Option<Arc<Track>>, robot: Option<u32>, order: u64) {
        self.cut(0.);
        (self.tune, self.speaker, self.sounds, self.order) = (None, Speaker::Here, false, order);
        if let (Some(track), Some(session)) = (track.as_ref().filter(|track| !track.robot.is_empty()), robot) {
            (self.tune, self.speaker) = (Some(Tune::new(track.clone())), Speaker::Robot(session));
        }
        self.track = track;
        self.music.load(self.track.clone().filter(|_| self.speaker == Speaker::Here));
    }

    /// Throws away what the robot has not played yet. The piece goes on from `at` s.
    fn cut(&mut self, at: f64) {
        if let Some(tune) = &mut self.tune {
            self.number += 1;
            tune.seek(at);
        }
    }

    /// Begins it anew.
    pub fn rewind(&mut self) {
        self.music.seek(0);
        self.cut(0.);
    }

    /// The robot cannot play it, or is gone: it goes on here.
    fn sound_here(&mut self, at: f64) {
        self.cut(at);
        (self.tune, self.speaker, self.sounds) = (None, Speaker::Here, false);
        if let Some(track) = &self.track {
            self.music.load(Some(track.clone()));
            self.music.seek((at * f64::from(track.rate)) as u64);
        }
    }

    /// Goes on by a frame, and moves the playhead to what sounds now. `order`: the projector's last one.
    /// `robot` as for [`Self::take_in`]; `send` hands it samples of the playback with that number.
    pub fn advance(&mut self, head: &mut Playhead, order: u64, robot: Option<u32>, send: impl FnOnce(u64, &[i16]) -> usize) {
        if matches!(self.speaker, Speaker::Robot(session) if robot != Some(session)) {
            self.sound_here(head.at);
        }
        if std::mem::replace(&mut self.order, order) != order && self.tune.is_some() {
            // Another slide is on its way, and this one is not to sound into it.
            head.plays = false;
        }
        if self.sounds != head.plays {
            self.sounds = head.plays;
            self.music.play(head.plays && self.speaker == Speaker::Here);
            if !head.plays {
                self.cut(head.at);
            }
        }
        self.music.flush();
        let Some(track) = &self.track else { return };
        head.at = match &mut self.tune {
            Some(tune) => {
                if head.plays {
                    let number = self.number;
                    tune.feed(head.at, |pcm| send(number, pcm));
                }
                head.at.min(track.seconds())
            }
            None => self.music.at() as f64 / f64::from(track.rate),
        };
        if head.plays && head.at >= track.seconds() {
            // Its end: the robot plays what it has.
            (head.plays, self.sounds) = (false, false);
            self.music.play(false);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::synth::{for_robot, music, MusicOut, WAVE};
    use super::*;
    use crate::audio::SPEECH_RATE;
    use crate::daemon::{channels, Ends, Worker};
    use crate::types::DuckSource;
    use makepad_widgets::makepad_platform::audio::AudioBuffer;

    fn track(level: f32) -> Arc<Track> {
        let side = vec![level; 96_000];
        let mut track = Track { left: side.clone(), right: side, rate: 48_000., wave: [level; WAVE], robot: Vec::new() };
        track.robot = for_robot(&track);
        Arc::new(track)
    }

    struct Stage {
        playback: Playback,
        out: MusicOut,
        head: Playhead,
        order: u64,
        worker: Worker,
        ends: Ends,
    }

    impl Stage {
        /// A piece under way on the robot, with sound that it has not taken yet.
        fn new(level: f32) -> Self {
            let (music, out) = music();
            let (worker, ends) = channels(DuckSource::LiveLink);
            let mut stage = Self { playback: Playback::new(music), out, head: Playhead { at: 0., plays: true }, order: 1, worker, ends };
            stage.playback.take_in(Some(track(level)), Some(7), 1);
            stage.step(Some(7));
            assert_eq!(stage.playback.speaker(), Speaker::Robot(7));
            stage
        }

        fn step(&mut self, robot: Option<u32>) {
            if self.head.plays {
                self.head.at += 1. / 60.;
            }
            let Self { playback, head, order, worker, .. } = self;
            playback.advance(head, *order, robot, |number, pcm| worker.play(number, pcm));
            worker.turn_to(playback.number());
        }

        /// What the robot's link finds to send.
        fn heard(&mut self) -> Vec<i16> {
            let mut out = vec![0; SPEECH_RATE as usize];
            let count = self.ends.take_sound(&mut out);
            out.truncate(count);
            out
        }

        fn here(&mut self) -> f32 {
            let mut out = AudioBuffer::new_with_size(512, 2);
            self.out.mix(48_000., &mut out);
            out.channel(0).iter().fold(0., |most, v| v.abs().max(most))
        }
    }

    /// Each thing that ends what sounds, and whether the piece goes on by itself after it.
    const CUTS: [(&str, fn(&mut Stage), bool); 6] = [
        ("pause", |stage| stage.head.plays = false, false),
        ("the emergency stop", |stage| stage.head.plays = false, false),
        ("replay", |stage| { stage.head.at = 0.; stage.playback.rewind() }, true),
        ("another slide is asked for", |stage| stage.order += 1, false),
        ("another slide is there", |stage| { stage.order += 1; stage.playback.take_in(None, Some(7), stage.order) }, false),
        ("clear", |stage| { stage.head = Playhead::default(); stage.playback.take_in(None, Some(7), 1) }, false),
    ];

    #[test]
    fn whatever_ends_a_tune_throws_away_what_the_robot_has_not_played() {
        for (name, cut, goes_on) in CUTS {
            let mut stage = Stage::new(0.5);
            let before = stage.playback.number();
            cut(&mut stage);
            stage.step(Some(7));
            assert!(stage.playback.number() > before, "{name}");
            let heard = stage.heard();
            if goes_on {
                // From its beginning, and only once.
                assert!(heard.len() > 4_000 && heard[..] == track(0.5).robot[..heard.len()], "{name}: {}", heard.len());
            } else {
                assert!(heard.is_empty(), "{name}: {} samples", heard.len());
                stage.step(Some(7));
                assert!(stage.heard().is_empty() && stage.here() == 0., "{name}");
            }
        }
    }

    #[test]
    fn a_new_tune_has_nothing_of_the_last_one_before_it() {
        let mut stage = Stage::new(0.5);
        let old = stage.playback.number();
        (stage.order, stage.head) = (2, Playhead { at: 0., plays: true });
        stage.playback.take_in(Some(track(-0.25)), Some(7), 2);
        stage.step(Some(7));
        assert!(stage.head.plays, "its own order does not stop it");
        let heard = stage.heard();
        assert!(stage.playback.number() > old && heard.len() > 4_000 && heard.iter().all(|v| *v <= 0));
    }

    #[test]
    fn a_pause_goes_on_where_it_was_and_an_end_plays_out() {
        let mut stage = Stage::new(0.5);
        (0..30).for_each(|_| stage.step(Some(7)));
        stage.heard();
        let at = stage.head.at;
        stage.head.plays = false;
        stage.step(Some(7));
        assert_eq!((stage.head.at, stage.heard().len()), (at, 0));
        stage.head.plays = true;
        stage.step(Some(7));
        // What is sent is a quarter of a second from there, not what was sent before.
        assert!((stage.heard().len() as f64 / f64::from(SPEECH_RATE) - 0.25).abs() < 0.03);
        let number = stage.playback.number();
        let mut sent = 0;
        while stage.head.plays {
            stage.step(Some(7));
            sent += stage.heard().len();
        }
        assert!(sent > SPEECH_RATE as usize);
        stage.step(Some(7));
        assert_eq!(stage.playback.number(), number, "its last notes are not cut off");
    }

    #[test]
    fn without_its_robot_it_goes_on_here() {
        let mut stage = Stage::new(0.5);
        (0..30).for_each(|_| stage.step(Some(7)));
        let at = stage.head.at;
        stage.step(None);
        assert_eq!(stage.playback.speaker(), Speaker::Here);
        assert!(stage.heard().is_empty() && stage.here() > 0.1);
        stage.step(None);
        assert!(stage.head.at >= at && stage.head.at < at + 0.1);
    }
}
