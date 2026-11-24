//! Placement foundations: a board snapshot with movable and fixed pins, and incremental
//! wirelength and ratsnest-crossing costs. The legaliser and constructive placer build on
//! this model and use the board's shared placement checks for candidate poses.

mod cost;
mod problem;

pub use cost::{Cost, CostTerms};
pub use problem::{BodyShape, Movable, Obstacle, PNet, PinRef, PlaceProblem, Pose};

#[cfg(test)]
mod tests;
