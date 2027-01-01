//! Performing a behavior on a duck that balances by itself, the robot or the simulated one.
//!
//! It goes the way that the pose sliders go: as poses of the head and the body, for the duck's present
//! session alone, inside the ranges that an operator has. The duck's own controller keeps the balance.
//! DuckLink takes no goals for single joints, so a behavior that hops or stands on one foot is refused.
use super::motion::MotionKind;
use super::trainer::{GATE, GATE_NEEDS};
use super::{Program, Proof};
use crate::companion::gaze::{clamped, for_body};
use crate::types::{DuckSnapshot, DuckSource, FallRecoveryBadge, OperatorStop, UiCmd};
use fab_microduck::behavior::DuckMode;
use fab_microduck::control::CONTROL_PERIOD;
use std::sync::Arc;

/// How far the body goes: height in m, roll and pitch in rad. As the sliders.
const BODY_LOW: [f32; 3] = [-0.03, -0.0873, -0.1222];
const BODY_HIGH: [f32; 3] = [0.008, 0.0873, 0.1222];

pub struct Performance {
    proof: Arc<Proof>,
    began: f64,
    /// The tick sent last.
    sent: Option<usize>,
    source: DuckSource,
    session: u32,
}

/// What to do now.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Step {
    Wait,
    /// The head's pose, and the body's where the duck takes one.
    Pose(UiCmd, Option<UiCmd>),
    /// It is through: back to the middle.
    Ends(UiCmd, Option<UiCmd>),
    /// The duck is not as it was, or is stopped. Nothing more is sent.
    Breaks(&'static str),
}

/// Why this duck does not perform now.
fn objection(duck: &DuckSnapshot, stopped: bool, docked: bool) -> Option<&'static str> {
    Some(if duck.source == DuckSource::LiveLink && !duck.connected {
        "Elvis is not connected."
    } else if stopped || duck.operator_stop != OperatorStop::None || duck.stop.is_some() {
        "The duck is stopped. Go back to Live, then press Init and Enable."
    } else if duck.fallen || duck.picked_up || duck.recovery != FallRecoveryBadge::Armed {
        "He must stand on his own feet first."
    } else if duck.mode != DuckMode::Stand || duck.skill.is_some() {
        "He must stand still first."
    } else if docked {
        "Desk mode: only his head moves. Set Desk Idle to Full or Still first."
    } else {
        return None;
    })
}

impl Performance {
    /// Whether that may be performed by this duck now; else why not.
    pub fn check(program: &Program, proof: Option<&Proof>, duck: &DuckSnapshot, stopped: bool, docked: bool) -> Result<(), String> {
        let Some(proof) = proof else { return Err("It has not been tried yet.".into()) };
        if let Some(motion) = program.motions().find(|motion| !motion.is_pose()) {
            return Err(format!("`{}` needs single joints, and the link to Elvis takes poses of head and body alone. It runs on the 3D twin.", motion.name()));
        }
        if !proof.is_ready() {
            return Err(format!("It came through {} of {GATE} randomized tries and needs {GATE_NEEDS}: train it on.", proof.passed));
        }
        if duck.is_bridge && program.motions().any(|motion| !matches!(motion, MotionKind::Balance | MotionKind::Head)) {
            return Err("Elvis's stock system takes poses of his head alone.".into());
        }
        objection(duck, stopped, docked).map_or(Ok(()), |why| Err(why.into()))
    }

    pub fn new(proof: Arc<Proof>, duck: &DuckSnapshot, now: f64) -> Self {
        Self { proof, began: now, sent: None, source: duck.source, session: duck.session }
    }

    /// As if it were through.
    pub fn end(&mut self) {
        self.began = f64::NEG_INFINITY;
    }

    pub fn step(&mut self, now: f64, duck: &DuckSnapshot, stopped: bool, docked: bool, hands: bool) -> Step {
        if duck.source != self.source || duck.session != self.session {
            return Step::Breaks("It ended: this is another duck now.");
        }
        if let Some(why) = objection(duck, stopped, docked) {
            return Step::Breaks(why);
        }
        // Elvis's stock system refuses poses of the body, and takes no roll of the head.
        let pose = |mut head: [f32; 4], body: [f32; 3]| {
            if duck.is_bridge {
                head[3] = 0.;
            }
            let body = [0, 1, 2].map(|i| if body[i].is_finite() { body[i].clamp(BODY_LOW[i], BODY_HIGH[i]) } else { 0. });
            (UiCmd::Head(for_body(clamped(head), duck.is_stock_body)), (!duck.is_bridge).then_some(UiCmd::BodyPose(body)))
        };
        let at = ((now - self.began).max(0.) / f64::from(CONTROL_PERIOD)) as usize;
        let Some(frame) = self.proof.tape.get(at).filter(|_| !hands) else {
            let (head, body) = pose([0.; 4], [0.; 3]);
            return Step::Ends(head, body);
        };
        if self.sent == Some(at) {
            return Step::Wait;
        }
        self.sent = Some(at);
        let (head, body) = pose(frame.head, frame.body);
        Step::Pose(head, body)
    }
}
