//! A small walking duck: fourteen XL330 servos, a BNO085, a Radxa Zero 3W and a printed body.
//!
//! One crate for Fab and for the robot, with no dependencies. [`cad`] makes the printable parts and
//! the kinematic tree from one set of dimensions, and [`sim`] walks that tree under [`control`],
//! the same control step the robot runs: [`imu`] and [`dynamixel`] readings in, a [`policy`] or the
//! built-in gait, limited joint goals out, under the modes and commands of [`behavior`].
//!
//! Units: the drawing side ([`cad`]'s dimensions and meshes) is in mm; everything that moves is in
//! m, kg, s and rad. Axes: x forward, y left, z up.

#![forbid(unsafe_code)]

pub mod behavior;
pub mod cad;
pub mod control;
pub mod dynamixel;
pub mod imu;
mod math;
pub mod policy;
pub mod sim;

/// The number of joints.
pub const JOINTS: usize = 14;
