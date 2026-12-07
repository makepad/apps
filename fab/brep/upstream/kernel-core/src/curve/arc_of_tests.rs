
    use super::*;
    use crate::math::det;

    fn frame(x: [f64; 3], y: [f64; 3]) -> Frame {
        Frame {
            origin: [1.0, 2.0, 3.0],
            x_axis: x,
            y_axis: y,
        }
    }

    #[test]
    fn a_circle_is_the_arc_about_x_cross_y_from_x() {
        let f = frame([0.0, 1.0, 0.0], [0.0, 0.0, 1.0]);
        let arc = arc_of_circle(&f, 5.0, [0.25, 2.0]).unwrap();
        assert_eq!(arc.centre, Vec3::new(1.0, 2.0, 3.0));
        assert_eq!(arc.axis, Vec3::new(1.0, 0.0, 0.0));
        assert_eq!(arc.reference, Vec3::new(0.0, 1.0, 0.0));
        assert_eq!((arc.radius, arc.start, arc.end), (5.0, 0.25, 2.0));
        // the arc's points are the record circle's: origin + r (cos t x + sin t y)
        for t in [0.25, 1.0, 2.0] {
            let p = arc.point_at(t).unwrap();
            let want = Vec3::new(1.0, 2.0 + 5.0 * det::cos(t), 3.0 + 5.0 * det::sin(t));
            assert!((p - want).length() < 1e-12, "{p:?} at {t}");
        }
        // a whole turn is an arc
        assert!(arc_of_circle(&f, 5.0, [0.0, TAU]).is_ok());
    }

    #[test]
    fn bad_circles_and_intervals_are_refused() {
        let f = frame([1.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
        let refused = |f: &Frame, r: f64, i: [f64; 2]| {
            matches!(arc_of_circle(f, r, i), Err(SolidError::InvalidInput { .. }))
        };
        assert!(refused(&f, 0.0, [0.0, 1.0]));
        assert!(refused(&f, f64::NAN, [0.0, 1.0]));
        assert!(refused(&f, 1.0, [1.0, 1.0]));
        assert!(refused(&f, 1.0, [1.0, 0.0]));
        assert!(refused(&f, 1.0, [0.0, TAU + 1e-9]));
        assert!(refused(&f, 1.0, [0.0, f64::INFINITY]));
        // parallel axes: no axis
        assert!(refused(
            &frame([1.0, 0.0, 0.0], [1.0, 0.0, 0.0]),
            1.0,
            [0.0, 1.0]
        ));
        // axes not square, or not unit
        let w = std::f64::consts::FRAC_1_SQRT_2;
        assert!(refused(
            &frame([1.0, 0.0, 0.0], [w, w, 0.0]),
            1.0,
            [0.0, 1.0]
        ));
        assert!(refused(
            &frame([2.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
            1.0,
            [0.0, 1.0]
        ));
        // nearly square (within 1e-9) is not the record's circle at a large radius: at 1e6 its
        // point at a quarter turn is 5e-4 off the arc's
        assert!(refused(
            &frame([1.0, 0.0, 0.0], [5e-10, 1.0, 0.0]),
            1e6,
            [0.0, 2.0]
        ));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
