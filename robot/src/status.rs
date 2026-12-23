//! What the arm is doing and what the operator can do next, in words.
use crate::controller::{FlangeButtonMode, Link, Sample};
use crate::playback::Leg;
use crate::teach::TeachPhase;

/// The status pill's word, in one of four tones.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Tone {
    Quiet,
    Good,
    Busy,
    Bad,
}

/// Workflow state the guide line depends on besides the controller's report.
#[derive(Clone, Copy)]
pub struct ArmContext {
    pub flange: FlangeButtonMode,
    pub holding: bool,
    pub locking: bool,
    pub phase: TeachPhase,
}

/// `arm` is the last report: a mode change leaves the link `Connecting` for a moment.
pub fn badge(link: &Link, arm: Option<&Sample>, playing: bool) -> (Tone, &'static str) {
    let s = match (link, arm) {
        (Link::Disconnected, _) => return (Tone::Quiet, "Offline"),
        (Link::Fault(_), None) => return (Tone::Bad, "Not connected"),
        (Link::Fault(_), Some(_)) => return (Tone::Bad, "Link lost"),
        (Link::Connecting, None) | (Link::Live(_), None) => return (Tone::Busy, "Connecting"),
        (Link::Connecting | Link::Live(_), Some(s)) => s,
    };
    if s.error != 0 {
        (Tone::Bad, "Error")
    } else if playing {
        (Tone::Good, "Playing")
    } else if s.in_free_drive() {
        (Tone::Good, "Free-drive")
    } else if s.state == 1 {
        (Tone::Good, "Moving")
    } else if s.move_ready() {
        (Tone::Good, "Ready")
    } else if s.busy {
        (Tone::Busy, "Working")
    } else {
        (Tone::Busy, "Stopped")
    }
}

/// "Playing Pose 1 → Pose 2 · loop 3", with `slots` the pose slot of each playback index.
pub fn playing_text(leg: Option<Leg>, slots: &[usize], looping: bool) -> String {
    let Some(leg) = leg else { return "Getting ready to play…".into() };
    let name = |i: usize| slots.get(i).map_or(i, |&slot| slot) + 1;
    let route = match leg.from {
        Some(from) => format!("Playing Pose {} → Pose {}", name(from), name(leg.to)),
        None => format!("Moving to Pose {}", name(leg.to)),
    };
    if looping { format!("{route} · loop {}", leg.cycle) } else { route }
}

/// The controller error in full, with why the last recovery was refused, if it was.
pub fn arm_problem(s: &Sample) -> String {
    let detail = error_detail(s.error, s.servo_errors);
    match refusal(s) {
        Some(reason) => format!("{detail} — {reason}"),
        None => detail,
    }
}

fn refusal(s: &Sample) -> Option<&str> {
    s.notice.strip_prefix("Unconfirmed: ")
}

/// The guide line while the arm is connected and nothing plays.
pub fn arm_guide(s: &Sample, ctx: &ArmContext) -> String {
    use FlangeButtonMode::{AbLoop, HoldToMove, Off};
    if s.error != 0 {
        // A fault latched in the servo drive may outlast a clear.
        if servo_fault(s.error, s.servo_errors).is_some() || refusal(s).is_some() {
            return "Press Clear Err. If that fails, restart the control box or cycle the E-stop.".into();
        }
        return match ctx.flange {
            HoldToMove => "Hold the flange button or press Clear Err to recover.",
            AbLoop => "Press the flange button or Clear Err to recover.",
            Off => "Press Clear Err to recover.",
        }
        .into();
    }
    let free = s.in_free_drive();
    if ctx.holding {
        return if free {
            "Free-drive is on. Move the arm by hand; release the flange button to lock it."
        } else {
            "Entering Free-drive…"
        }
        .into();
    }
    if ctx.locking {
        return "Locking the arm…".into();
    }
    let guide = match (ctx.phase, ctx.flange) {
        (TeachPhase::WaitingPose1, _) if !free && s.busy => "Entering Free-drive…",
        (TeachPhase::WaitingPose2, AbLoop) if free => {
            "Pose 1 saved. Move the arm to Pose 2, then press the flange button to start the loop."
        }
        (_, AbLoop) if free => {
            "Free-drive is on. Move the arm to Pose 1, then press the flange button."
        }
        _ if free => "Free-drive is on. Move the arm by hand, then press Set on a pose.",
        (_, AbLoop) => "Press the flange button to move the arm by hand and teach Pose 1.",
        (_, HoldToMove) => "Hold the flange button to move the arm, then press Set on a pose.",
        (_, Off) => "Press Free-drive to move the arm by hand, then Set on a pose.",
    };
    guide.into()
}

fn error_name(code: u8) -> String {
    match code {
        1 => "Error 1 (E-stop)".into(),
        2 => "Error 2 (Emergency IO)".into(),
        c @ 11..=16 => format!("Error {c} (Joint {} Servo Error)", c - 10),
        23 => "Error 23 (Joint limit)".into(),
        31 => "Error 31 (Collision)".into(),
        32 => "Error 32 (Over-speed)".into(),
        37 => "Error 37 (Collision)".into(),
        c => format!("Error {c}"),
    }
}

/// A UF850 joint servo fault code from the reg 106 servo report.
fn servo_error_name(code: u8) -> String {
    let name = match code {
        10 => "Current detect",
        11 => "Joint overcurrent",
        12 => "Joint overspeed",
        14 => "Position command over-limit",
        15 => "Joints overload",
        16 => "Self-collision",
        18 => "Over-temperature",
        20 => "Hall/encoder error",
        21 => "Encoder error",
        26 => "Motor phase",
        33 => "Drive fault",
        39 => "Overvoltage (back-EMF)",
        52 => "Motor lock/brake",
        _ => return format!("S{code}"),
    };
    format!("S{code} {name}")
}

/// The servo fault code behind a joint servo error (11..=16), once reg 106 has reported it.
fn servo_fault(error: u8, servo_errors: [u8; 6]) -> Option<u8> {
    let joint = error.checked_sub(11).filter(|&j| j < 6)?;
    Some(servo_errors[joint as usize]).filter(|&code| code != 0)
}

/// The controller error, with the joint's servo fault when it is known.
fn error_detail(error: u8, servo_errors: [u8; 6]) -> String {
    match servo_fault(error, servo_errors) {
        Some(code) => format!(
            "Error {error} (Joint {} Servo Error · {})",
            error - 10,
            servo_error_name(code)
        ),
        None => error_name(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn error_names_cover_uf850_servo_and_collision_codes() {
        assert_eq!(error_name(11), "Error 11 (Joint 1 Servo Error)");
        assert_eq!(error_name(16), "Error 16 (Joint 6 Servo Error)");
        assert_eq!(error_name(37), "Error 37 (Collision)");
        assert_eq!(error_name(31), "Error 31 (Collision)");
        assert_eq!(error_name(17), "Error 17");
    }

    #[test]
    fn servo_errors_name_the_joint_fault_behind_errors_11_to_16() {
        assert_eq!(
            error_detail(11, [39, 0, 0, 0, 0, 0]),
            "Error 11 (Joint 1 Servo Error · S39 Overvoltage (back-EMF))"
        );
        assert_eq!(error_detail(16, [0, 0, 0, 0, 0, 99]), "Error 16 (Joint 6 Servo Error · S99)");
        // Only the erroring joint's code counts, and only for joint servo errors.
        assert_eq!(error_detail(12, [39, 0, 0, 0, 0, 0]), "Error 12 (Joint 2 Servo Error)");
        assert_eq!(error_detail(37, [39, 0, 0, 0, 0, 0]), "Error 37 (Collision)");
        let mut s = sample(0, 4, 11, "");
        s.servo_errors[0] = 39;
        assert_eq!(arm_problem(&s), "Error 11 (Joint 1 Servo Error · S39 Overvoltage (back-EMF))");
        assert!(arm_guide(&s, &context()).contains("cycle the E-stop"));
    }

    fn sample(mode: u8, state: u8, error: u8, notice: &str) -> Sample {
        Sample {
            joints: [0.0; 6],
            tcp_mm: [0.0; 3],
            mode,
            state,
            rich_state: state,
            error,
            warning: 0,
            servo_errors: [0; 6],
            slow: None,
            busy: false,
            notice: notice.into(),
        }
    }

    fn context() -> ArmContext {
        ArmContext {
            flange: FlangeButtonMode::AbLoop,
            holding: false,
            locking: false,
            phase: TeachPhase::Idle,
        }
    }

    #[test]
    fn nothing_claims_free_drive_before_the_controller_reports_it() {
        let (locked, free) = (sample(0, 2, 0, ""), sample(2, 2, 0, ""));
        let mut entering = locked.clone();
        entering.busy = true;
        let claims = |text: &str| text.contains("Free-drive is on");
        for flange in FlangeButtonMode::ALL {
            for phase in [TeachPhase::Idle, TeachPhase::WaitingPose1, TeachPhase::WaitingPose2] {
                for holding in [false, true] {
                    let ctx = ArmContext { flange, phase, holding, ..context() };
                    assert!(!claims(&arm_guide(&locked, &ctx)) && !claims(&arm_guide(&entering, &ctx)));
                }
            }
            assert!(claims(&arm_guide(&free, &ArmContext { flange, ..context() })));
        }
        let waiting = ArmContext { phase: TeachPhase::WaitingPose1, ..context() };
        assert_eq!(arm_guide(&entering, &waiting), "Entering Free-drive…");
        assert_eq!(badge(&Link::Live(locked.clone()), Some(&locked), false), (Tone::Good, "Ready"));
        assert_eq!(badge(&Link::Live(free.clone()), Some(&free), false), (Tone::Good, "Free-drive"));
        // Only the A-B mode teaches with presses.
        let second = ArmContext { phase: TeachPhase::WaitingPose2, ..context() };
        assert!(arm_guide(&free, &second).starts_with("Pose 1 saved."));
        let off = ArmContext { flange: FlangeButtonMode::Off, ..context() };
        assert!(!arm_guide(&locked, &off).contains("flange button"));
    }

    #[test]
    fn a_rejected_recovery_names_the_controllers_reason() {
        let rejected = "Unconfirmed: Controller rejected reg 11 (error); check E-stop or power-cycle the control box";
        let refused = sample(2, 2, 11, rejected);
        assert!(arm_guide(&refused, &context()).contains("cycle the E-stop"));
        assert_eq!(
            arm_problem(&refused),
            "Error 11 (Joint 1 Servo Error) — Controller rejected reg 11 (error); check E-stop or power-cycle the control box"
        );
        let collided = sample(0, 4, 37, "Controller acknowledged stop request");
        assert_eq!(arm_problem(&collided), "Error 37 (Collision)");
        assert_eq!(arm_guide(&collided, &context()), "Press the flange button or Clear Err to recover.");
    }

    #[test]
    fn playing_text_names_the_slots_that_hold_the_poses() {
        let leg = Leg { from: Some(0), to: 1, cycle: 3 };
        assert_eq!(playing_text(Some(leg), &[0, 3], true), "Playing Pose 1 → Pose 4 · loop 3");
        assert_eq!(playing_text(Some(Leg { from: None, ..leg }), &[0, 3], false), "Moving to Pose 4");
    }
}
