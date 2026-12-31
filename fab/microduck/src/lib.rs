//! A small walking duck: fourteen XL330 servos that walk and look about, a fifteenth in the beak, an
//! IMU in the body and one in the head, a Radxa Zero 3W and a printed body.
//!
//! One crate for Fab and for the robot, with no dependencies. [`cad`] makes the printable parts and
//! the kinematic tree from one set of dimensions, and [`sim`] walks that tree under [`control`],
//! the same control step the robot runs: [`imu`] and [`dynamixel`] readings in, a [`policy`] or the
//! built-in gait, limited joint goals out, under the modes and commands of [`behavior`].
//!
//! [`policy_set`] runs the policies the stock robot ships with and [`fall_recovery`] gets it up after a
//! fall. They are trained on that robot's legs, whose knees bend the other way than [`cad`]'s:
//! [`alpha`] is its body for the simulator.
//!
//! Units: the drawing side ([`cad`]'s dimensions and meshes) is in mm; everything that moves is in
//! m, kg, s and rad. Axes: x forward, y left, z up.

#![forbid(unsafe_code)]

pub mod alpha;
pub mod behavior;
pub mod cad;
pub mod control;
pub mod dynamixel;
pub mod fall_recovery;
pub mod imu;
mod math;
pub mod policy;
pub mod policy_set;
pub mod sim;

/// The number of joints a policy sees and moves: legs, neck and head.
pub const JOINTS: usize = 14;
/// The beak's servo on the bus. It opens the lower jaw and is no joint of the policies.
pub const BEAK_SERVO_ID: u8 = 15;
/// Every servo on the bus: the joints' in their order, then the beak's.
pub const SERVOS: usize = 15;
const _: () = assert!(SERVOS == JOINTS + 1 && BEAK_SERVO_ID as usize == SERVOS);
