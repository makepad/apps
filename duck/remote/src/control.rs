//! What the thumbs, the keys and a game controller ask for, as one drive and one head.
use makepad_duck_remote_proto::{Command, HEAD_LIMITS, STICK_MS};

/// How much of the top speed full sticks ask for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Gear { Slow, #[default] Normal, Fast }

impl Gear {
    pub const ALL: [Self; 3] = [Self::Slow, Self::Normal, Self::Fast];

    pub fn share(self) -> f32 {
        // The simulated walk stands still under about 0.6 of its top speed.
        match self { Self::Slow => 0.65, Self::Normal => 0.82, Self::Fast => 1.0 }
    }
}

/// One way to hold both sticks. Right and up are positive.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Sticks { pub left: [f32; 2], pub right: [f32; 2] }

impl Sticks {
    fn is_centred(&self) -> bool { *self == Self::default() }
}

#[derive(Debug, Default)]
pub struct Control {
    pub touch: Sticks,
    pub keys: Sticks,
    pub pad: Sticks,
    pub gear: Gear,
    /// The right stick looks around instead of turning the duck.
    pub looks: bool,
    /// The head's roll, which a slider holds.
    pub roll: f32,
    /// After an emergency stop nothing drives until everything was let go.
    must_let_go: bool,
    sent: Sent,
}

#[derive(Debug, Default)]
struct Sent { drive: [f32; 3], head: [f32; 3], at: f64 }

/// The stick's share after its dead middle, where a resting thumb asks for nothing.
pub fn past_dead_zone([x, y]: [f32; 2]) -> [f32; 2] {
    const DEAD: f32 = 0.08;
    let far = x.hypot(y);
    if !far.is_finite() || far <= DEAD { return [0.; 2]; }
    let scale = ((far - DEAD) / (1. - DEAD)).min(1.) / far;
    [x * scale, y * scale]
}

impl Control {
    /// Whichever is held: the thumbs first, then the keys, then the controller.
    fn sticks(&self) -> Sticks {
        if self.must_let_go { return Sticks::default(); }
        [self.touch, self.keys, self.pad].into_iter().find(|sticks| !sticks.is_centred()).unwrap_or_default()
    }

    /// Forward, left and the turn to the left, as shares of the top speed.
    pub fn drive(&self) -> [f32; 3] {
        let (sticks, share) = (self.sticks(), self.gear.share());
        let turn = if self.looks { 0. } else { -sticks.right[0] };
        // No negative zero, which would differ on the wire.
        [sticks.left[1], -sticks.left[0], turn].map(|value| value * share + 0.)
    }

    /// Pitch, yaw and roll in radians. A head that looks up has a negative pitch.
    pub fn head(&self) -> [f32; 3] {
        let [x, y] = self.sticks().right;
        [-y * HEAD_LIMITS[0] + 0., if self.looks { -x * HEAD_LIMITS[1] + 0. } else { 0. }, if self.looks { self.roll } else { 0. }]
    }

    pub fn stop(&mut self) {
        self.must_let_go = true;
        self.sent.drive = [0.; 3];
    }

    /// The link went down: whatever was asked for is no longer known there.
    pub fn forget(&mut self) { self.sent = Sent::default(); }

    /// What to send now. A drive is repeated as long as it lasts and ends with one zero.
    pub fn commands(&mut self, now: f64, mut send: impl FnMut(Command)) {
        if self.must_let_go && [self.touch, self.keys, self.pad].iter().all(Sticks::is_centred) { self.must_let_go = false; }
        let (drive, head) = (self.drive(), self.head());
        let ends = drive == [0.; 3] && self.sent.drive != drive;
        // A timer comes a little early or late.
        if !ends && now - self.sent.at < STICK_MS as f64 * 0.0008 { return; }
        if drive != [0.; 3] || ends {
            self.sent.drive = drive;
            self.sent.at = now;
            send(Command::Drive(drive));
        }
        if head != self.sent.head {
            self.sent.head = head;
            self.sent.at = now;
            send(Command::Head(head));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(control: &mut Control, now: f64) -> Vec<Command> {
        let mut out = Vec::new();
        control.commands(now, |command| out.push(command));
        out
    }

    #[test]
    fn a_held_stick_is_repeated_and_ends_with_one_zero() {
        let mut control = Control { gear: Gear::Fast, ..Default::default() };
        assert!(said(&mut control, 1.).is_empty());
        control.touch.left = [0., 1.];
        assert_eq!(said(&mut control, 1.05), [Command::Drive([1., 0., 0.])]);
        assert!(said(&mut control, 1.06).is_empty(), "no more often than the sticks are read");
        assert_eq!(said(&mut control, 1.1), [Command::Drive([1., 0., 0.])]);
        control.touch.left = [0.; 2];
        assert_eq!(said(&mut control, 1.101), [Command::Drive([0.; 3])], "letting go does not wait");
        assert!(said(&mut control, 1.2).is_empty());
    }

    #[test]
    fn the_right_stick_turns_or_looks() {
        let mut control = Control { gear: Gear::Slow, roll: 0.2, ..Default::default() };
        control.touch.right = [1., 0.5];
        assert_eq!((control.drive(), control.head()), ([0., 0., -0.65], [-0.5 * HEAD_LIMITS[0], 0., 0.]));
        control.looks = true;
        assert_eq!((control.drive(), control.head()), ([0.; 3], [-0.5 * HEAD_LIMITS[0], -HEAD_LIMITS[1], 0.2]));
    }

    #[test]
    fn after_a_stop_the_sticks_must_be_let_go() {
        let mut control = Control::default();
        control.touch.left = [0., 1.];
        control.keys.left = [1., 0.];
        said(&mut control, 1.);
        control.stop();
        assert!(said(&mut control, 2.).is_empty() && said(&mut control, 3.).is_empty());
        control.touch.left = [0.; 2];
        assert!(said(&mut control, 4.).is_empty(), "a key is still held");
        control.keys.left = [0.; 2];
        said(&mut control, 5.);
        control.touch.left = [0., 1.];
        assert_eq!(said(&mut control, 6.).len(), 1);
    }

    #[test]
    fn a_resting_thumb_asks_for_nothing() {
        assert_eq!(past_dead_zone([0.05, 0.05]), [0.; 2]);
        assert_eq!(past_dead_zone([f32::NAN, 0.]), [0.; 2]);
        let [x, y] = past_dead_zone([3., 4.]);
        assert!((x - 0.6).abs() < 1e-6 && (y - 0.8).abs() < 1e-6);
    }
}
