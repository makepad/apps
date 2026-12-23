//! The taught poses, and what a press of the arm's flange button does with them. The sidebar and
//! the button both work on this one list.
use crate::pose::{clamp_pose_wire, flange_arc, flange_tip, max_delta, Point, Pose};

pub const MAX_SLOTS: usize = 6;
const MIN_SLOTS: usize = 2;
/// Poses closer than this are the same pose taught twice.
const SAME_POSE_RAD: f64 = 0.01;

/// What the next flange button press saves.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum TeachPhase {
    #[default]
    Idle,
    WaitingPose1,
    WaitingPose2,
}

/// What the app does after a flange button press.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Press {
    /// Interrupt anything running and let the operator move the arm.
    EnterFreeDrive,
    SavedPose1,
    /// Pose 2 is saved: loop Pose 1 and Pose 2.
    PlayLoop,
    /// Pose 2 is where Pose 1 is; nothing was saved.
    SamePose,
}

pub struct Teach {
    pub slots: Vec<Option<Pose>>,
    pub phase: TeachPhase,
}

impl Default for Teach {
    fn default() -> Self {
        Self { slots: vec![None; MIN_SLOTS], phase: TeachPhase::Idle }
    }
}

impl Teach {
    /// A press teaches only while the arm is in Free-drive; otherwise it starts a new teach.
    pub fn press(&mut self, joints: Pose, free_drive: bool, playing: bool) -> Press {
        if playing || !free_drive {
            self.phase = TeachPhase::WaitingPose1;
            return Press::EnterFreeDrive;
        }
        match (self.phase, self.slots[0]) {
            (TeachPhase::WaitingPose2, Some(first)) => {
                let second = clamp_pose_wire(joints);
                if max_delta(first, second) < SAME_POSE_RAD {
                    return Press::SamePose;
                }
                self.slots[1] = Some(second);
                self.phase = TeachPhase::Idle;
                Press::PlayLoop
            }
            _ => {
                self.set(0, joints, true);
                Press::SavedPose1
            }
        }
    }

    /// Saves `joints`. Saving Pose 1 in Free-drive makes the next press save Pose 2.
    pub fn set(&mut self, slot: usize, joints: Pose, free_drive: bool) {
        self.slots[slot] = Some(clamp_pose_wire(joints));
        self.phase = if slot == 0 && free_drive { TeachPhase::WaitingPose2 } else { TeachPhase::Idle };
    }

    /// Empties Pose 1 or Pose 2, removes any later slot.
    pub fn clear(&mut self, slot: usize) {
        if slot < MIN_SLOTS {
            self.slots[slot] = None;
        } else {
            self.slots.remove(slot);
        }
        if slot == 0 && self.phase == TeachPhase::WaitingPose2 {
            self.phase = TeachPhase::WaitingPose1;
        }
    }

    pub fn add_slot(&mut self) {
        if self.slots.len() < MAX_SLOTS {
            self.slots.push(None);
        }
    }

    pub fn is_empty(&self) -> bool {
        self.slots.len() == MIN_SLOTS && self.set_slots().next().is_none()
    }

    /// The slots that hold a pose, in playing order.
    pub fn set_slots(&self) -> impl Iterator<Item = usize> + '_ {
        (0..self.slots.len()).filter(|&i| self.slots[i].is_some())
    }

    /// The slot the operator is about to teach.
    pub fn next_slot(&self, free_drive: bool) -> Option<usize> {
        match self.phase {
            TeachPhase::WaitingPose1 => Some(0),
            TeachPhase::WaitingPose2 => Some(1),
            TeachPhase::Idle if free_drive => self.slots.iter().position(Option::is_none),
            TeachPhase::Idle => None,
        }
    }

    /// Whether playing `slots` would move the arm between different poses.
    pub fn moves_between(&self, slots: &[usize]) -> bool {
        let poses: Vec<Pose> = slots.iter().filter_map(|&i| self.slots[i]).collect();
        poses.windows(2).any(|pair| max_delta(pair[0], pair[1]) >= SAME_POSE_RAD)
    }

    pub fn tips(&self) -> Vec<(usize, Point)> {
        self.set_slots().filter_map(|i| Some((i, flange_tip(self.slots[i]?)))).collect()
    }

    /// The flange tip's path through the poses; three or more close their loop.
    pub fn trail(&self) -> Vec<Point> {
        let poses: Vec<Pose> = self.slots.iter().copied().flatten().collect();
        let closing = (poses.len() > 2).then(|| [poses[poses.len() - 1], poses[0]]);
        poses
            .windows(2)
            .map(|pair| [pair[0], pair[1]])
            .chain(closing)
            .flat_map(|[a, b]| flange_arc(a, b))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: Pose = [0.1, -0.3, -1.0, 0.0, 0.2, 0.0];
    const B: Pose = [0.6, 0.2, -1.5, 0.0, 0.4, 0.0];

    #[test]
    fn three_presses_from_a_locked_arm_teach_both_poses_and_loop() {
        let mut t = Teach::default();
        assert_eq!(t.press(A, false, false), Press::EnterFreeDrive);
        assert_eq!((t.phase, t.next_slot(false)), (TeachPhase::WaitingPose1, Some(0)));
        // Pressing again before Free-drive engages saves nothing.
        assert_eq!(t.press(A, false, false), Press::EnterFreeDrive);
        assert!(t.is_empty());
        assert_eq!(t.press(A, true, false), Press::SavedPose1);
        assert_eq!((t.phase, t.next_slot(true)), (TeachPhase::WaitingPose2, Some(1)));
        // The arm has not moved: keep waiting for a different Pose 2.
        assert_eq!(t.press(A, true, false), Press::SamePose);
        assert_eq!(t.slots, [Some(A), None]);
        assert_eq!(t.press(B, true, false), Press::PlayLoop);
        assert_eq!(t.slots, [Some(A), Some(B)]);
        // A press while playing takes over at once, whatever mode the last report shows.
        assert_eq!(t.press(A, true, true), Press::EnterFreeDrive);
        assert_eq!(t.phase, TeachPhase::WaitingPose1);
        assert_eq!(t.slots, [Some(A), Some(B)]); // kept until taught again
    }

    #[test]
    fn two_presses_teach_when_the_arm_is_already_in_free_drive() {
        let mut t = Teach::default();
        assert_eq!(t.press(A, true, false), Press::SavedPose1);
        assert_eq!(t.press(B, true, false), Press::PlayLoop);
        // Locked half-way: the next press starts over instead of saving a pose.
        let mut t = Teach::default();
        t.press(A, true, false);
        assert_eq!(t.press(B, false, false), Press::EnterFreeDrive);
        assert_eq!(t.phase, TeachPhase::WaitingPose1);
    }

    #[test]
    fn sidebar_and_button_teach_the_same_list() {
        let mut t = Teach::default();
        t.set(0, A, true); // Set in the sidebar, then finish on the arm
        assert_eq!(t.press(B, true, false), Press::PlayLoop);
        t.set(0, A, true);
        t.clear(0); // Pose 1 is gone, so the next press saves it again
        assert_eq!(t.press(B, true, false), Press::SavedPose1);
        // Offline there is no button to wait for.
        t.set(0, A, false);
        assert_eq!(t.phase, TeachPhase::Idle);
    }

    #[test]
    fn slots_grow_to_six_and_never_shrink_below_two() {
        let mut t = Teach::default();
        for _ in 0..9 {
            t.add_slot();
        }
        assert_eq!(t.slots.len(), MAX_SLOTS);
        t.set(0, A, false);
        t.set(3, B, false);
        assert_eq!(t.set_slots().collect::<Vec<_>>(), [0, 3]);
        assert!(t.moves_between(&[0, 3]) && !t.moves_between(&[0]));
        t.clear(2);
        t.clear(0);
        assert_eq!(t.slots, [None, None, Some(B), None, None]);
        assert_eq!(t.next_slot(true), Some(0));
        t.set(0, A, false);
        t.set(1, A, false);
        assert!(!t.moves_between(&[0, 1]));
        let open = t.trail().len();
        t.set(3, STUDIO, false);
        assert!(t.trail().len() > open);
    }

    const STUDIO: Pose = crate::pose::STUDIO_POSE;
}
