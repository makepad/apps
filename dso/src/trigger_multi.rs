//! Edits of the multi-input analog triggers. A pattern channel's threshold and state are
//! edited independently of the front-panel vertical dial focus.
use crate::{
    trigger_family::Family,
    trigger_panel::TriggerCmd,
    trigger_qualifier::{self as q, Change, Values},
    *,
};

/// The logic state an input can hold: a duration has no edges.
pub(super) fn pattern_bit(family: Family, bit: u8) -> u8 {
    if family == Family::Duration && bit >= 3 { 2 } else { bit }
}

/// What `cmd` changes in the qualifier read back for `family`, if it applies there. `pad` is the
/// pattern input being edited, `step` an input's threshold step.
pub(super) fn multi_change(cmd: &TriggerCmd, family: Option<Family>, now: Values, pad: usize, step: impl Fn(usize) -> Option<f64>) -> Option<Change> {
    let signed = |step: f64, up: bool| if up { step } else { -step };
    Some(match (cmd, now) {
        (TriggerCmd::Bit, Values::Pattern(f, bits, _)) if family == Some(f) => {
            let count = if f == Family::Duration { 3 } else { 5 };
            Change::BitAt(pad as u8, (bits[pad].min(count - 1) + 1) % count)
        }
        (&TriggerCmd::PadLevel(up), Values::Pattern(f, _, levels)) if family == Some(f) =>
            Change::LevelAt(pad as u8, levels[pad] + signed(step(pad)?, up)),
        (_, Values::Delay(b)) if family == Some(Family::Delay) => return second_change(cmd, b, step),
        (&TriggerCmd::Setup(up), Values::SetupHold(_, setup, _)) if family == Some(Family::SetupHold) => Change::Setup(step_125(setup.max(1e-12), up)),
        (&TriggerCmd::Hold(up), Values::SetupHold(_, _, hold)) if family == Some(Family::SetupHold) => Change::Hold(step_125(hold.max(1e-12), up)),
        (_, Values::SetupHold(b, _, _)) if family == Some(Family::SetupHold) => return second_change(cmd, b, step),
        _ => return None,
    })
}

fn second_change(cmd: &TriggerCmd, b: q::Secondary, step: impl Fn(usize) -> Option<f64>) -> Option<Change> {
    let input = q::ANALOG.iter().position(|s| *s == b.source);
    Some(match cmd {
        TriggerCmd::SecondSource => Change::Source2(input.map_or(q::ANALOG[0], |i| q::ANALOG[(i + 1) % 4])),
        TriggerCmd::SecondSlope => Change::Slope2(q::next(&q::EDGES, b.slope)),
        &TriggerCmd::SecondLevel(up) => Change::Level2(b.volts + step(input?)? * if up { 1. } else { -1. }),
        _ => return None,
    })
}
