
    use super::*;
    use crate::curve::curve::CurveKind;
    use crate::curve::line::Line;

    fn k() -> Kernel {
        Kernel::default()
    }

    /// Read from the code, not from a run: an empty surface has no generator, so its
    /// make fails in `gen()`, and its NURB has degree 0 and no weights; a domain past the
    /// natural one is the caller's trim.
    #[test]
    fn empty_surface_and_oversized_trim_name_their_causes() {
        let k = k();
        let mut empty = SurfOfRevolution::empty();
        let mut unit = Extent2d::new();
        unit.add_point(Point2::new(0.0, 0.0));
        unit.add_point(Point2::new(1.0, 1.0));
        let e = empty.reparameterize(&k, &unit).unwrap_err();
        assert_eq!(e.operation(), OP_REPARAM);
        assert_eq!(e.surface_failure(), Some(&SurfaceFailure::NurbNotMade));
        assert_eq!(e.sm_status(), Some(SM_ERR_NULL_POINTER));
        assert_eq!(
            e.cause().and_then(SolidError::surface_failure),
            Some(&SurfaceFailure::SurfaceWithoutGenerator)
        );

        let e = SurfOfRevolution::empty()
            .rebuild_step_from_nurb_parameters(&k)
            .unwrap_err();
        assert_eq!(
            e.surface_failure(),
            Some(&SurfaceFailure::NurbNotAnalytic {
                check: AnalyticCheck::DegreeAndRationality
            })
        );

        let mut s = cone();
        let mut big = s.base().natural_uv_domain();
        big.expand_absolute(1.0);
        let e = s.trim_with_domain(&k, &big).unwrap_err();
        assert_eq!(
            e.surface_failure(),
            Some(&SurfaceFailure::TrimDomainOutside)
        );
        assert_eq!(
            e.upstream_status(),
            Some(crate::error::SM_ERR_OUTSIDE_OF_DOMAIN)
        );
    }

    fn cone() -> SurfOfRevolution {
        let mut l = Line::from_points(Vec3::new(2.0, 0.0, 0.0), Vec3::new(1.0, 0.0, 3.0), 3);
        l.make_nurb().unwrap();
        SurfOfRevolution::create_canonical(
            &k(),
            Curve::from(l),
            Vec3::ZERO,
            Vec3::new(0.0, 0.0, 1.0),
            false,
        )
        .unwrap()
    }

    fn cylinder(r: f64, z0: f64, z1: f64) -> SurfOfRevolution {
        let mut l = Line::from_points(Vec3::new(r, 0.0, z0), Vec3::new(r, 0.0, z1), 3);
        l.make_nurb().unwrap();
        SurfOfRevolution::create_canonical(&k(), Curve::from(l), Vec3::ZERO, Vec3::Z, false)
            .unwrap()
    }

    #[derive(Debug, Clone, Copy, PartialEq)]
    struct Me(Extent2d);

    impl SolutionObject for Me {
        fn kind(&self) -> ObjectKind {
            ObjectKind::Surface
        }
        fn natural_uv_domain(&self) -> Option<Extent2d> {
            Some(self.0)
        }
    }

    #[test]
    fn step_to_nurbs_round_trip() {
        let k = k();
        let s = cone();
        let nurbs = s
            .convert_uv_from_step_to_nurbs(&k, Point2::new(90.0, 0.5))
            .unwrap();
        let back = s.convert_uv_from_nurbs_to_step(&k, nurbs).unwrap();
        assert!((back.x - 90.0).abs() < 1e-9 && (back.y - 0.5).abs() < 1e-12);
        let d = s
            .convert_domain_from_nurbs_to_step(&k, &s.base().natural_uv_domain())
            .unwrap();
        assert!((d.max().x - 360.0).abs() < 1e-9);
    }

    #[test]
    fn drop_point_onto_the_cone() {
        let k = k();
        let s = cone();
        let dom = s.base().natural_uv_domain();
        let me = Me(dom);
        let sols = s
            .drop_point_fast(
                &k,
                &dom,
                SolverOperation::Minimize,
                Vec3::new(0.0, 3.0, 1.5),
                None,
                1e-6,
                None,
                SolutionRequested::All,
                Some(me),
            )
            .unwrap();
        assert!(!sols.is_empty());
        let best = sols.get_at(0).unwrap();
        let p = s
            .base()
            .evaluate_point(Point2::new(
                best.start.parameters[0],
                best.start.parameters[1],
            ))
            .unwrap();
        assert!(p.x.abs() < 1e-9 && p.y > 1.0);
        // a non-planar test is not this one's job: a point outside the sweep fails
        let mut half = cone();
        half.anal_uv_domain = Extent2d::from_bounds(0.0, 0.0, 90.0, 1.0);
        let e = half
            .drop_point_fast::<Me>(
                &k,
                &dom,
                SolverOperation::Minimize,
                Vec3::new(0.0, -3.0, 1.5),
                None,
                1e-6,
                None,
                SolutionRequested::All,
                None,
            )
            .unwrap_err();
        assert_eq!(
            e.surface_failure(),
            Some(&SurfaceFailure::PointOutsideSweep)
        );
        assert_eq!(e.sm_status(), Some(crate::error::SM_ERR));
    }

    /// The inversion answers a point off the surface (status `SM_ERR_NOT_WITHIN_TOLERANCE`,
    /// with the generator's miss as its cause) and a point outside the sweep by name; the
    /// construction refuses a tolerance that is no distance and a generator on the axis.
    #[test]
    fn inversion_answers_and_construction_refusals_are_named() {
        let k = k();
        let s = cone();
        let e = s
            .step_inversion(
                &k,
                &s.step_uv_domain(),
                Vec3::new(5.0, 0.0, 1.0),
                1e-9,
                None,
            )
            .unwrap_err();
        assert_eq!(e.surface_failure(), Some(&SurfaceFailure::PointOffSurface));
        assert_eq!(
            e.upstream_status(),
            Some(crate::error::SM_ERR_NOT_WITHIN_TOLERANCE)
        );
        assert_eq!(
            e.cause().and_then(SolidError::surface_failure),
            Some(&SurfaceFailure::PointNotOnGenerator)
        );
        let mut half = cone();
        half.anal_uv_domain = Extent2d::from_bounds(0.0, 0.0, 90.0, 3.0);
        let r = 2.0 - 1.0 / 3.0;
        let e = half
            .step_inversion(
                &k,
                &half.step_uv_domain(),
                Vec3::new(-r, 0.0, 1.0),
                1e-9,
                None,
            )
            .unwrap_err();
        assert_eq!(
            e.surface_failure(),
            Some(&SurfaceFailure::PointOutsideSweep)
        );
        assert_eq!(
            e.upstream_status(),
            Some(crate::error::SM_ERR_OUTSIDE_OF_DOMAIN)
        );
        let line = |a: Vec3, b: Vec3| {
            let mut l = Line::from_points(a, b, 3);
            l.make_nurb().unwrap();
            Curve::from(l)
        };
        let e = SurfOfRevolution::create_canonical_off_axis(
            &k,
            line(Vec3::new(2.0, 0.0, 0.0), Vec3::new(1.0, 0.0, 3.0)),
            Vec3::ZERO,
            Vec3::Z,
            false,
            f64::NAN,
        )
        .unwrap_err();
        assert_eq!(
            e.surface_failure(),
            Some(&SurfaceFailure::ToleranceNotADistance)
        );
        let e = SurfOfRevolution::create_canonical_off_axis(
            &k,
            line(Vec3::new(0.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 3.0)),
            Vec3::ZERO,
            Vec3::Z,
            false,
            1e-9,
        )
        .unwrap_err();
        assert_eq!(e.surface_failure(), Some(&SurfaceFailure::GeneratorOnAxis));
        assert_eq!(e.kind(), crate::error::ErrorKind::InvalidInput);
    }

    #[test]
    fn coaxial_cylinders_meet_in_a_circle_region() {
        let k = k();
        let a = cylinder(2.0, 0.0, 2.0);
        let b = cylinder(2.0, 1.0, 3.0);
        let (more, x) = a
            .intersect_with_surf_of_revolution(
                &k,
                &a.base().natural_uv_domain(),
                &b,
                &b.base().natural_uv_domain(),
                Some(1e-6),
            )
            .unwrap();
        assert!(!more);
        assert!(!x.curves_3d.is_empty());
        assert_eq!(x.curves_3d.len(), x.surface1_uv_curves.len());
        // a cone meets the cylinder r = 1.5 in one circle
        let c = cone();
        let d = cylinder(1.5, -1.0, 4.0);
        let (more, x) = c
            .intersect_with_surf_of_revolution(
                &k,
                &c.base().natural_uv_domain(),
                &d,
                &d.base().natural_uv_domain(),
                Some(1e-6),
            )
            .unwrap();
        assert!(!more);
        assert_eq!(x.curve_types, vec![TsectCurveType::Crossing]);
        // the same surface needs the general intersector
        let (more, _) = c
            .intersect_with_surf_of_revolution(
                &k,
                &c.base().natural_uv_domain(),
                &c,
                &c.base().natural_uv_domain(),
                Some(1e-6),
            )
            .unwrap();
        assert!(more);
        // no tolerance: from the bounding box (no face, so no zone tolerance)
        let (more, x) = c
            .intersect_with_surf_of_revolution(
                &k,
                &c.base().natural_uv_domain(),
                &d,
                &d.base().natural_uv_domain(),
                None,
            )
            .unwrap();
        assert!(!more);
        assert_eq!(x.curve_types, vec![TsectCurveType::Crossing]);
    }

    #[test]
    fn rebuild_reparameterize_and_transform() {
        let k = k();
        let mut s = cone();
        s.rebuild_step_from_nurb_parameters(&k).unwrap();
        assert!(s.have_polar_conversion());
        assert!(matches!(
            s.gen_curve().unwrap().kind(),
            CurveKind::BSpline(_)
        ));
        let mut r = cone();
        r.reparameterize(&k, &Extent2d::from_bounds(0.0, 0.0, 2.0, 3.0))
            .unwrap();
        let d = r.base().natural_uv_domain();
        assert_eq!((d.max().x, d.max().y), (2.0, 3.0));
        let mut t = cone();
        let mut rf = Axis2Placement::IDENTITY;
        rf.rotate_about_axis_at_point(PI / 2.0, Vec3::ZERO, Vec3::X);
        t.transform(&k, &rf, Some(Vec3::new(2.0, 2.0, 2.0)))
            .unwrap();
        assert!(t.position().z_axis().y.abs() > 0.99);
        let e = t
            .transform(&k, &rf, Some(Vec3::new(1.0, 2.0, 1.0)))
            .unwrap_err();
        assert_eq!(e.surface_failure(), Some(&SurfaceFailure::ScaleNotUniform));
        assert_eq!(e.sm_status(), Some(crate::error::SM_ERR));
        let c = s.copy();
        assert!(c.approx_eq(&k, &s).unwrap());
    }

    #[test]
    fn update_analytical_domain_follows_the_nurb() {
        let k = k();
        let mut s = cone();
        let d = s.base().natural_uv_domain();
        s.update_analytical_domain(&k, &d).unwrap();
        let a = s.step_uv_domain();
        assert!((a.max().x - 360.0).abs() < 1e-9 && (a.max().y - 1.0).abs() < 1e-12);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
