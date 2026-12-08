
    #![allow(clippy::unwrap_used)] // test helpers
    use super::*;

    fn curve(points: &[[f64; 4]], degree: usize, knots: &[f64]) -> NurbCurve {
        let pw = points
            .iter()
            .map(|&[x, y, z, w]| CPoint::new(x * w, y * w, z * w, w))
            .collect();
        NurbCurve::new(pw, degree, knots.to_vec()).unwrap()
    }

    /// A quarter circle about the z axis (rational, exact) turns one way: counter-clockwise
    /// seen from +z, clockwise seen from -z, and the other way when it runs backwards.
    #[test]
    fn a_quarter_circle_turns_one_way_round_its_axis() {
        let h = core::f64::consts::FRAC_1_SQRT_2;
        let pts = [
            [1.0, 0.0, 3.0, 1.0],
            [1.0, 1.0, 3.0, h],
            [0.0, 1.0, 3.0, 1.0],
        ];
        let knots = [0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
        let c = curve(&pts, 2, &knots);
        let (o, z) = (Point3::new(0.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 1.0));
        assert_eq!(turn_about_axis(&c, o, z, [0.0, 1.0]).unwrap(), Some(1.0));
        assert_eq!(
            turn_about_axis(&c, o, z * -2.0, [0.0, 1.0]).unwrap(),
            Some(-1.0)
        );
        assert_eq!(turn_about_axis(&c, o, z, [0.25, 0.5]).unwrap(), Some(1.0));
        let mut back = pts;
        back.reverse();
        let b = curve(&back, 2, &knots);
        assert_eq!(turn_about_axis(&b, o, z, [0.0, 1.0]).unwrap(), Some(-1.0));
    }

    /// A curve that swings round the axis and comes back (as a radial hole's rim does about
    /// the wall's axis) is not proved, nor is a line through the axis, which stands still
    /// about it; the part before the turn is.
    #[test]
    fn a_curve_that_turns_back_or_stands_still_is_not_proved() {
        let (o, z) = (Point3::new(0.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 1.0));
        let knots = [0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
        // from angle 0 up past 60 degrees and back to about 27
        let back = curve(
            &[
                [1.0, 0.0, 0.0, 1.0],
                [0.0, 3.0, 0.0, 1.0],
                [1.0, 0.5, 0.0, 1.0],
            ],
            2,
            &knots,
        );
        assert_eq!(turn_about_axis(&back, o, z, [0.0, 1.0]).unwrap(), None);
        assert_eq!(turn_about_axis(&back, o, z, [0.0, 0.2]).unwrap(), Some(1.0));
        let radial = curve(
            &[[1.0, 0.0, 0.0, 1.0], [2.0, 0.0, 1.0, 1.0]],
            1,
            &[0.0, 0.0, 1.0, 1.0],
        );
        assert_eq!(turn_about_axis(&radial, o, z, [0.0, 1.0]).unwrap(), None);
        assert!(turn_about_axis(&radial, o, z, [1.0, 0.0]).is_err());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
