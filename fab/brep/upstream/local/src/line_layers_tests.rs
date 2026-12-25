
    use super::{layers, line};
    use crate::math::Vec3;

    const UP: Vec3 = Vec3::new(0.0, 0.0, 1.0);
    const DOWN: Vec3 = Vec3::new(0.0, 0.0, -1.0);

    /// A line up through a plate 5 thick with a bore from 1.5 to 3.5 in it, then with a pocket
    /// whose floor (facing up) is at 0.5 but whose bore stayed whole.
    #[test]
    fn a_bore_left_whole_in_a_pocket_is_a_layer_too_few() {
        let bored = [(10.0, DOWN), (15.0, UP), (11.5, UP), (13.5, DOWN)];
        assert_eq!(layers(UP, &bored, 1e-6), Some([0, 1]));
        let sunk = [(10.0, DOWN), (10.5, UP), (11.5, UP), (13.5, DOWN)];
        assert_eq!(layers(UP, &sunk, 1e-6), Some([-1, 1]));
        // a boss raised through a plate from 13 to 14 fills it twice
        let raised = [(10.0, DOWN), (16.0, UP), (13.0, DOWN), (14.0, UP)];
        assert_eq!(layers(UP, &raised, 1e-6), Some([0, 2]));
    }

    /// The pocket sunk onto the underside itself: floor and underside, back to back at 10,
    /// change nothing, and a bore left whole above them still is a layer too few.
    #[test]
    fn two_faces_back_to_back_change_nothing() {
        let onto = [(10.0, DOWN), (10.0, UP), (11.5, UP), (13.5, DOWN)];
        assert_eq!(layers(UP, &onto, 1e-6), Some([-1, 0]));
        assert_eq!(layers(UP, &onto[..2], 1e-6), Some([0, 0]));
        let three = [(10.0, DOWN), (10.0, UP), (10.0, UP), (13.5, DOWN)];
        assert_eq!(layers(UP, &three, 1e-6), None);
    }

    #[test]
    fn a_line_that_does_not_tell_has_no_answer() {
        let side = Vec3::new(1.0, 0.0, 0.0);
        assert_eq!(
            layers(UP, &[(1.0, DOWN), (2.0, side), (3.0, UP)], 1e-6),
            None
        );
        let leaning = Vec3::new(0.1, 0.0, 1.0);
        assert_eq!(layers(UP, &[(1.0, DOWN), (1.0, leaning)], 1e-6), None);
        assert_eq!(
            layers(UP, &[(1.0, DOWN), (1.0, DOWN), (2.0, UP)], 1e-6),
            None
        );
        assert_eq!(layers(UP, &[(1.0, DOWN)], 1e-6), None);
        assert_eq!(layers(UP, &[(f64::NAN, DOWN), (1.0, UP)], 1e-6), None);
        assert_eq!(layers(UP, &[(1.0, Vec3::ZERO), (2.0, UP)], 1e-6), None);
        assert_eq!(layers(UP, &[], 1e-6), Some([0, 0]));
        assert_eq!(line(Vec3::ZERO, Vec3::ZERO, 1.0), None);
        assert_eq!(line(Vec3::ZERO, UP * 2.0, f64::NAN), None);
        assert_eq!(
            line(Vec3::ZERO, UP * 2.0, 3.0).map(|l| l.start),
            Some(DOWN * 3.0)
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
