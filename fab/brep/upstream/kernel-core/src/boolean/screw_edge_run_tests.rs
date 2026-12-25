
    use super::{section_is_bent_square_to_axis, section_is_straight_or_circular};
    use crate::geom::axis2_placement::Axis2Placement;
    use crate::math::{Point3, Vec3};
    use crate::nurbs::b_spline_curve::{BSplineCurve, NurbCircleParam};
    use crate::nurbs::math::{CPoint, NOW};

    /// A clamped curve of `degree` over `points` (x, y, z and a weight; `None` stores the point
    /// unweighted) and `knots`.
    fn curve(degree: usize, points: &[([f64; 3], Option<f64>)], knots: &[f64]) -> BSplineCurve {
        let cpts: Vec<CPoint> = points
            .iter()
            .map(|&([x, y, z], w)| match w {
                Some(w) => CPoint::new(x * w, y * w, z * w, w),
                None => CPoint::new(x, y, z, NOW),
            })
            .collect();
        BSplineCurve::from_data(3, cpts.len() - 1, knots.len() - 1, degree, &cpts, knots).unwrap()
    }

    const CUBIC: [f64; 8] = [0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0];

    /// A cubic flank bowed off its chord: freeform, however its weights are stored (all one,
    /// all equal, or varying), so the rule reads its wall.
    #[test]
    fn a_bowed_section_is_freeform_whatever_its_weights() {
        let at = [
            [4.0, 0.0, -1.0],
            [4.2, 0.0, -0.3],
            [4.2, 0.0, 0.3],
            [4.0, 0.0, 1.0],
        ];
        for weights in [
            [None; 4],
            [Some(1.0); 4],
            [Some(2.0); 4],
            [Some(1.0), Some(3.0), Some(3.0), Some(1.0)],
            [Some(1.0), Some(0.5), Some(2.0), Some(1.0)],
        ] {
            let points: Vec<_> = at.iter().copied().zip(weights).collect();
            assert!(
                !section_is_straight_or_circular(&curve(3, &points, &CUBIC), 1e-6).unwrap(),
                "{weights:?}"
            );
        }
    }

    /// The control points are read, not samples. A cubic whose middle control points sit 1e-3
    /// off its chord on opposite sides leaves the chord by up to about 2.9e-4 (3e-3 t (1 - t)
    /// (1 - 2t) at t = 0.21): freeform. Control points within the tolerance of the chord hold
    /// the curve there (the convex hull): straight, weighted or not.
    #[test]
    fn a_nearly_straight_cubic_is_freeform_unless_its_control_points_are_on_the_chord() {
        let wiggle = [
            ([0.0, 0.0, 0.0], None),
            ([1.0, 1e-3, 0.0], None),
            ([2.0, -1e-3, 0.0], None),
            ([3.0, 0.0, 0.0], None),
        ];
        assert!(!section_is_straight_or_circular(&curve(3, &wiggle, &CUBIC), 1e-6).unwrap());
        // the same points within tolerance of the chord: straight, stored with weights or not
        for w in [None, Some(1.0), Some(2.0)] {
            let straight = [
                ([0.0, 0.0, 0.0], w),
                ([1.0, 1e-7, 0.0], w),
                ([2.0, -1e-7, 0.0], w),
                ([3.0, 0.0, 0.0], w),
            ];
            assert!(section_is_straight_or_circular(&curve(3, &straight, &CUBIC), 1e-6).unwrap());
        }
    }

    /// A circle is told apart by its plane alone: square to the screw axis, or not (a plane
    /// through the axis, beside it, or oblique). A line never counts.
    #[test]
    fn only_a_circle_square_to_the_axis_is_held_to_the_partner() {
        let disc = BSplineCurve::create_circle_segment(
            3,
            &Axis2Placement::new(Point3::new(10.0, 0.0, 0.0), Vec3::X, Vec3::Y),
            1.0,
            0.0,
            360.0,
            NurbCircleParam::Quadratic,
        )
        .unwrap();
        assert!(section_is_straight_or_circular(&disc, 1e-6).unwrap());
        assert!(section_is_bent_square_to_axis(&disc, Vec3::Z, 1e-6).unwrap());
        assert!(section_is_bent_square_to_axis(&disc, -Vec3::Z, 1e-6).unwrap());
        for axis in [Vec3::X, Vec3::Y, Vec3::new(0.0, 1.0, 1.0)] {
            assert!(!section_is_bent_square_to_axis(&disc, axis, 1e-6).unwrap());
        }
        let line = curve(
            1,
            &[([1.0, 0.0, 0.0], None), ([2.0, 0.0, 0.0], None)],
            &[0.0, 0.0, 1.0, 1.0],
        );
        assert!(!section_is_bent_square_to_axis(&line, Vec3::Z, 1e-6).unwrap());
    }

    /// Circles and arcs as the kernel makes them pass; an ellipse's quarter, a conic but no
    /// circle, and a quadratic whose middle weight is not the circle's are freeform.
    #[test]
    fn circular_arcs_pass_and_other_conics_do_not() {
        for (start, end) in [(0.0, 360.0), (0.0, 90.0), (-30.0, 200.0), (10.0, 20.0)] {
            let arc = BSplineCurve::create_circle_segment(
                3,
                &Axis2Placement::default(),
                2.5,
                start,
                end,
                NurbCircleParam::Quadratic,
            )
            .unwrap();
            assert!(
                section_is_straight_or_circular(&arc, 1e-6).unwrap(),
                "{start}..{end}"
            );
        }
        let quadratic = [0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
        let h = core::f64::consts::FRAC_1_SQRT_2;
        // a quarter of the ellipse x²/4 + y² = 1: the circle's quarter scaled by 2 along x
        let ellipse = [
            ([2.0, 0.0, 0.0], Some(1.0)),
            ([2.0, 1.0, 0.0], Some(h)),
            ([0.0, 1.0, 0.0], Some(1.0)),
        ];
        assert!(!section_is_straight_or_circular(&curve(2, &ellipse, &quadratic), 1e-6).unwrap());
        // the unit circle's quarter with the middle weight 0.8, not cos 45°
        let off = [
            ([1.0, 0.0, 0.0], Some(1.0)),
            ([1.0, 1.0, 0.0], Some(0.8)),
            ([0.0, 1.0, 0.0], Some(1.0)),
        ];
        assert!(!section_is_straight_or_circular(&curve(2, &off, &quadratic), 1e-6).unwrap());
        let quarter = [
            ([1.0, 0.0, 0.0], Some(1.0)),
            ([1.0, 1.0, 0.0], Some(h)),
            ([0.0, 1.0, 0.0], Some(1.0)),
        ];
        assert!(section_is_straight_or_circular(&curve(2, &quarter, &quadratic), 1e-6).unwrap());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
