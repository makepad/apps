//! Slides that come with the app, one or two for each engine, and the examples that a model learns the
//! dialects from. The tests run every one of them through its engine.
use super::{LoopMode, ModelDialect, ProjectorContent};

pub const SOLAR_SYSTEM: &str = include_str!("presets/solar_system.splash");
pub const ROCKET: &str = include_str!("presets/rocket.splash");
pub const DUCK_BADGE: &str = include_str!("presets/duck_badge.splash");
pub const CHIPTUNE: &str = include_str!("presets/chiptune.splash");

/// Short and whole programs, for the tools' descriptions.
pub const HINT_MOTION: &str = include_str!("presets/hint_motion.splash");
pub const HINT_SANDBOX: &str = include_str!("presets/hint_sandbox.splash");
pub const HINT_FAB: &str = include_str!("presets/hint_fab.splash");
pub const HINT_SCORE: &str = include_str!("presets/hint_score.splash");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Preset {
    SolarSystem,
    Rocket,
    DuckBadge,
    Chiptune,
    Web,
}

impl Preset {
    pub const ALL: [Self; 5] = [Self::SolarSystem, Self::Rocket, Self::DuckBadge, Self::Chiptune, Self::Web];

    /// `to_robot`: the tune sounds from the robot's own loudspeaker.
    pub fn content(self, to_robot: bool) -> ProjectorContent {
        match self {
            Self::SolarSystem => ProjectorContent::Motion {
                title: "Our Solar System".into(),
                splash_code: SOLAR_SYSTEM.into(),
                caption: "A film with a 3D scene, drawn live".into(),
                duration_s: None,
                loop_mode: LoopMode::Loop,
            },
            Self::Rocket => ProjectorContent::Model3d {
                title: "Rocket".into(),
                dialect: ModelDialect::Sandbox,
                splash_code: ROCKET.into(),
                caption: "Drag to turn it, scroll to come closer".into(),
            },
            Self::DuckBadge => ProjectorContent::Model3d {
                title: "Duck Badge".into(),
                dialect: ModelDialect::Fab,
                splash_code: DUCK_BADGE.into(),
                caption: "Solid parts in mm, ready to print".into(),
            },
            Self::Chiptune => ProjectorContent::Synth {
                title: "Robot Parade".into(),
                splash_score: CHIPTUNE.into(),
                caption: "Four bars, played by code".into(),
                to_robot,
            },
            Self::Web => ProjectorContent::Web {
                title: "Makepad".into(),
                url: "https://makepad.nl/".into(),
                caption: "Type any address above the picture".into(),
                typed: false,
            },
        }
    }
}
