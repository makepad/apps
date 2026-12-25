
    use super::*;
    use crate::geom::vector3d::Vec3;
    use crate::nurbs::b_spline_curve::BSplineCurve;
    use crate::nurbs::crv_basic::Curve as NurbCurve;
    use crate::nurbs::math::{CPoint, NOW};

    /// The end points of the offset surface's generator.
    fn end_points(k: &Kernel, offset: &SurfOfRevolution) -> [Point3; 2] {
        let gen = offset.gen().unwrap();
        let ivl = gen.natural_interval();
        [ivl.min(), ivl.max()].map(|t| gen.evaluate_point(k, t).unwrap())
    }

    /// tangency-labs/solidcore#973: a surface of revolution about +z through the origin
    /// whose generator (in the x-z plane, from the axis at z = -1 out to (4, 0, -5)) lies
    /// below the frame's origin. Offset to one side, the generator crosses the axis below
    /// the origin too: upstream's axis segment, which runs from the origin along +z only,
    /// misses the crossing, and the offset generator is left reaching past the axis (a
    /// negative radius). The axis segment spans the offset on both sides of the origin, so
    /// it is cut at the axis (WR-343).
    #[test]
    fn issue_973_offset_cut_at_axis_below_origin() {
        let gen = Curve::from(BSplineCurve::from_nurb(
            NurbCurve::new(
                vec![
                    CPoint::new(0.0, 0.0, -1.0, NOW),
                    CPoint::new(4.0, 0.0, -5.0, NOW),
                ],
                1,
                vec![0.0, 0.0, 1.0, 1.0],
            )
            .unwrap(),
            3,
            false,
        ));
        let k = Kernel::default();
        let mut surface = SurfOfRevolution::new(
            &k,
            gen,
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Extent2d::from_bounds(0.0, 0.0, 360.0, 1.0),
            false,
        )
        .unwrap();
        surface.make_nurb(&k).unwrap();
        // the generator (0, 0, -1)-(4, 0, -5) moved by 1 along (1, 0, 1)/sqrt(2) either
        // way: the one moved towards -x crosses the axis at z = -1 - sqrt(2) and is cut
        // there, its end on the axis (upstream keeps it reaching to x = -1/sqrt(2))
        let h = std::f64::consts::FRAC_1_SQRT_2;
        let ends: Vec<Point3> = [1.0, -1.0]
            .into_iter()
            .flat_map(|d| end_points(&k, &surface.create_offset_surface(&k, d, 1e-6).unwrap()))
            .collect();
        let want = [
            Vec3::new(h, 0.0, -1.0 + h),
            Vec3::new(4.0 + h, 0.0, -5.0 + h),
            Vec3::new(0.0, 0.0, -1.0 - 2.0 * h),
            Vec3::new(4.0 - h, 0.0, -5.0 - h),
        ];
        assert_eq!(ends.len(), 4);
        for w in want {
            assert!(
                ends.iter().any(|e| e.distance(w) <= 1e-6),
                "{w:?} is no end of {ends:?}"
            );
        }
    }

    /// solidcraft#28696: a generator from the axis back to the axis, the quadratic Bézier
    /// (0, 0, 0), (4, 0, 0), (0, 0, 8) in the x-z plane about +z: it leaves the axis square
    /// to it (a smooth pole, curvature radius 4 there) and comes back to it at a sharp tip
    /// whose tangent (-4, 0, 8) makes the half angle a with sin(a) = 1/sqrt(5). Offset by 1
    /// away from the axis it runs from (0, 0, -1) to the tip moved along (2, 0, 1)/sqrt(5)
    /// and meets the axis once, at its start. Offset by 1 towards it, it starts on the axis
    /// at (0, 0, 1) and crosses it again short of the tip, where it is cut: past it the
    /// offset ran on to the tip moved along -(2, 0, 1)/sqrt(5), a negative radius, which
    /// swept a surface folded through the axis (one crossing besides the end's was not cut).
    /// The crossing: c(t) = (8t(1 - t), 0, 8t^2), c'(t) = (8 - 16t, 0, 16t), and the offset
    /// c + n with n = (-16t, 0, 8 - 16t)/|c'| has radius 0 where |c'| (1 - t) = 2, at
    /// t = 0.86728... (the root in (1/2, 1), by bisection), z = 8t^2 + (8 - 16t)/|c'|
    /// = 5.62746..., short of 8 - sqrt(5), where the straight cone of the tip's tangent
    /// would meet it.
    #[test]
    fn issue_28696_offset_from_axis_to_axis_cut_at_second_crossing() {
        let gen = Curve::from(BSplineCurve::from_nurb(
            NurbCurve::new(
                vec![
                    CPoint::new(0.0, 0.0, 0.0, NOW),
                    CPoint::new(4.0, 0.0, 0.0, NOW),
                    CPoint::new(0.0, 0.0, 8.0, NOW),
                ],
                2,
                vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            )
            .unwrap(),
            3,
            false,
        ));
        let k = Kernel::default();
        let mut surface = SurfOfRevolution::new(
            &k,
            gen,
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Extent2d::from_bounds(0.0, 0.0, 360.0, 1.0),
            false,
        )
        .unwrap();
        surface.make_nurb(&k).unwrap();
        let s = 5.0_f64.sqrt();
        let speed = |t: f64| {
            let (a, b) = (8.0 - 16.0 * t, 16.0 * t);
            (a * a + b * b).sqrt()
        };
        let (mut lo, mut hi) = (0.5_f64, 1.0_f64);
        for _ in 0..200 {
            let mid = 0.5 * (lo + hi);
            if speed(mid) * (1.0 - mid) > 2.0 {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        let t = 0.5 * (lo + hi);
        let crossing = 8.0 * t * t + (8.0 - 16.0 * t) / speed(t);
        let ends: Vec<Point3> = [1.0, -1.0]
            .into_iter()
            .flat_map(|d| end_points(&k, &surface.create_offset_surface(&k, d, 1e-6).unwrap()))
            .collect();
        let want = [
            Vec3::new(0.0, 0.0, -1.0),
            Vec3::new(2.0 / s, 0.0, 8.0 + 1.0 / s),
            Vec3::new(0.0, 0.0, 1.0),
            Vec3::new(0.0, 0.0, crossing),
        ];
        assert_eq!(ends.len(), 4);
        for w in want {
            assert!(
                ends.iter().any(|e| e.distance(w) <= 1e-6),
                "{w:?} is no end of {ends:?}"
            );
        }
    }

    /// The inversion's miss of its generator is its cause, a point not on the generator.
    /// Another failure the inversion reports with the same status is no miss.
    #[test]
    fn off_generator_is_the_inversions_generator_miss() {
        let miss = |op| SolidError::surface(op, SurfaceFailure::PointNotOnGenerator);
        assert!(is_off_generator(&miss(OP_STEP_INV)));
        assert!(!is_off_generator(&miss(OP_ADJUST)));
        assert!(!is_off_generator(&SolidError::surface(
            OP_STEP_INV,
            SurfaceFailure::PointOnAxis
        )));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
