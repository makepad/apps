
    use super::*;
    use crate::eval::Frame;

    fn spline(points: &[[f64; 3]]) -> Curve {
        let n = points.len();
        let mut knots = vec![0.0; 4];
        knots.extend((1..n - 3).map(|i| i as f64 / (n - 3) as f64));
        knots.extend([1.0; 4]);
        Curve::Spline {
            knots,
            points: points.to_vec(),
        }
    }

    #[test]
    fn a_spline_and_a_line_in_one_plane_give_it() {
        let wave = spline(&[
            [0.0, 0.0, 5.0],
            [10.0, 4.0, 5.0],
            [20.0, -3.0, 5.0],
            [30.0, 2.0, 5.0],
        ]);
        let line = Curve::Line {
            start: [30.0, 2.0, 5.0],
            end: [0.0, 0.0, 5.0],
        };
        let plane = plane_of(&[wave, line], 1e-6).unwrap().unwrap();
        assert_eq!(plane.origin, Point3::new(0.0, 0.0, 5.0));
        assert!(plane.normal.z.abs() > 1.0 - 1e-15, "{:?}", plane.normal);
        assert!(plane.deviation < 1e-12, "{}", plane.deviation);
    }

    #[test]
    fn a_twisted_spline_is_no_plane_unless_the_tolerance_takes_it() {
        let twisted = spline(&[
            [0.0, 0.0, 0.0],
            [10.0, 0.0, 0.0],
            [10.0, 10.0, 0.0],
            [0.0, 10.0, 1.0],
        ]);
        assert_eq!(
            plane_of(std::slice::from_ref(&twisted), 1e-6).unwrap(),
            None
        );
        let slightly = spline(&[
            [0.0, 0.0, 0.0],
            [10.0, 0.0, 0.0],
            [10.0, 10.0, 0.0],
            [0.0, 10.0, 1e-8],
        ]);
        let plane = plane_of(&[slightly], 1e-6).unwrap().unwrap();
        assert!(plane.deviation <= 1e-6 && plane.deviation >= 0.0);
        assert!(plane_of(&[twisted], 2.0).unwrap().is_some());
    }

    #[test]
    fn collinear_curves_or_one_point_span_no_plane() {
        let a = Curve::Line {
            start: [0.0, 0.0, 0.0],
            end: [1.0, 1.0, 1.0],
        };
        let b = Curve::Polyline {
            points: vec![[2.0, 2.0, 2.0], [5.0, 5.0, 5.0]],
        };
        assert_eq!(plane_of(&[a, b], 1e-6).unwrap(), None);
        let dot = Curve::Line {
            start: [1.0, 2.0, 3.0],
            end: [1.0, 2.0, 3.0],
        };
        assert_eq!(plane_of(&[dot], 1e-6).unwrap(), None);
    }

    #[test]
    fn a_circle_lies_in_its_frames_plane() {
        let s = std::f64::consts::FRAC_1_SQRT_2;
        let frame = Frame {
            origin: [1.0, 2.0, 3.0],
            x_axis: [s, s, 0.0],
            y_axis: [-0.5, 0.5, s],
        };
        let circle = Curve::Circle { frame, radius: 4.0 };
        let plane = plane_of(&[circle], 1e-9).unwrap().unwrap();
        // the frame's z: x cross y
        let z = Vec3::new(s * s, -s * s, s * 0.5 + s * 0.5);
        let along = plane.normal.dot(z).abs() / z.length();
        assert!((along - 1.0).abs() < 1e-12, "{:?}", plane.normal);
    }

    #[test]
    fn curves_too_large_for_the_bound_are_refused_not_read_as_a_plane() {
        // finite points whose chords' cross product overflows: no finite normal
        let huge = Curve::Polyline {
            points: vec![[0.0; 3], [1e200, 0.0, 0.0], [0.0, 1e200, 0.0]],
        };
        let e = plane_of(&[huge], 1e-6).unwrap_err();
        assert_eq!(e.query_failure(), Some(&QueryFailure::BoundOverflows));
        assert_eq!(e.sm_status(), Some(crate::error::SM_ERR));
    }

    #[test]
    fn bad_input_is_refused() {
        assert!(plane_of(&[], 1e-6).is_err());
        let line = Curve::Line {
            start: [0.0; 3],
            end: [1.0, 0.0, 0.0],
        };
        assert!(plane_of(std::slice::from_ref(&line), 0.0).is_err());
        assert!(plane_of(&[line], f64::NAN).is_err());
        let bad = Curve::RationalSpline {
            knots: vec![0.0, 0.0, 1.0, 1.0],
            homogeneous: vec![[0.0, 0.0, 0.0, 1.0], [1.0, 0.0, 0.0, -1.0]],
        };
        assert!(plane_of(&[bad], 1e-6).is_err());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
