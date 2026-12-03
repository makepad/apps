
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

    /// #13790: a typed `SM_ERR` that replaced the inversion's off-generator `Upstream` is
    /// the same answer (the cone's trim intervals and intersections read it too).
    #[test]
    fn off_generator_reads_the_status_of_a_typed_failure() {
        use crate::error::replaced_upstream_samples::{native_failures, replaced_upstream};
        assert!(is_off_generator(&SolidError::sm_err(OP_STEP_INV)));
        for typed in replaced_upstream(OP_STEP_INV, crate::error::SM_ERR, None) {
            assert!(is_off_generator(&typed), "{typed:?}");
        }
        for other in replaced_upstream(OP_STEP_INV, crate::error::SM_ERR_NOT_WITHIN_TOLERANCE, None)
            .into_iter()
            .chain(replaced_upstream(OP_ADJUST, crate::error::SM_ERR, None))
            .chain(native_failures(OP_STEP_INV, crate::error::SM_ERR))
        {
            assert!(!is_off_generator(&other), "{other:?}");
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
