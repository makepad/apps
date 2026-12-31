
    use super::*;
    use crate::curve::curve::CurveKind;
    use crate::curve::line::Line;
    use crate::geom::solution_array::ObjectKind;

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

    /// The degree-1 V profile `(1, 0, -1) -> (2, 0, 0) -> (1, 0, 1)` revolved a full turn
    /// about z: a crease circle of radius 2 at `z = 0`, on the profile's knot. The profile
    /// runs in v, or in u with `swap_uv`.
    fn v_profile_revolution(k: &Kernel, swap_uv: bool) -> Surface {
        use crate::nurbs::crv_basic::Curve as NurbCurve;
        use crate::nurbs::math::{CPoint, NOW};
        let pw: Vec<CPoint> = [(1.0, 0.0, -1.0), (2.0, 0.0, 0.0), (1.0, 0.0, 1.0)]
            .iter()
            .map(|&(x, y, z)| CPoint::new(x, y, z, NOW))
            .collect();
        let profile = NurbCurve::new(pw, 1, vec![0.0, 0.0, 1.0, 2.0, 2.0]).unwrap();
        Surface::from(
            SurfOfRevolution::create_canonical(
                k,
                Curve::from(BSplineCurve::from_nurb(profile, 3, false)),
                Vec3::ZERO,
                Vec3::Z,
                swap_uv,
            )
            .unwrap(),
        )
    }

    /// The plane `x = x0 + 0.1 z` over `|y| <= 3`, `|z| <= 2`, as a bilinear B-spline, so
    /// the general intersection runs.
    fn tilted_plane(x0: f64) -> Surface {
        let on_plane = |y: f64, z: f64| Vec3::new(x0 + 0.1 * z, y, z);
        Surface::from(
            BSplineSurface::create_bilinear_surface(
                on_plane(-3.0, -2.0),
                on_plane(3.0, -2.0),
                on_plane(-3.0, 2.0),
                on_plane(3.0, 2.0),
            )
            .unwrap(),
        )
    }

    /// tangency-labs/solidcraft#18488: the V profile's revolution
    /// ([`v_profile_revolution`], the profile in v and in u) cut by the plane
    /// `x = 1.5 + 0.1 z` is one closed loop: `sqrt(x^2 + y^2) = 2 - |z|` from `z = 5/11`
    /// down to `z = -5/9`, through the crease at `(1.5, +-sqrt(7)/2, 0)`. The sweep's seam
    /// (`y = 0`, `x > 0`) parts it at its top and bottom, so it is two curves, mirror images
    /// in `y`, each from one seam point across the crease to the other: the trace turns its
    /// corner on the profile's knot line as on an extrusion's. Before, each half stopped at
    /// the crease from both sides: four curves.
    #[test]
    fn a_crease_of_a_revolved_degree_1_profile_is_crossed() {
        let k = k();
        for swap_uv in [false, true] {
            let rev = v_profile_revolution(&k, swap_uv);
            let on_plane = |y: f64, z: f64| Vec3::new(1.5 + 0.1 * z, y, z);
            let cut = tilted_plane(1.5);
            let d = rev.natural_uv_domain_with_nurb(&k).unwrap();
            let od = cut.natural_uv_domain_with_nurb(&k).unwrap();
            let (top, bottom) = (on_plane(0.0, 5.0 / 11.0), on_plane(0.0, -5.0 / 9.0));
            for tol in [1e-3, 1e-6] {
                for swap in [false, true] {
                    let r = if swap {
                        cut.global_surface_intersect(
                            &k,
                            &od,
                            &rev,
                            &d,
                            [true, true],
                            Some(tol),
                            None,
                        )
                    } else {
                        rev.global_surface_intersect(
                            &k,
                            &d,
                            &cut,
                            &od,
                            [true, true],
                            Some(tol),
                            None,
                        )
                    }
                    .unwrap();
                    let at = format!("swap_uv {swap_uv} tol {tol} swap {swap}");
                    assert_eq!(
                        r.curve_types,
                        [TsectCurveType::Crossing; 2],
                        "{at}: one curve each side of the seam"
                    );
                    let mut sides = Vec::new();
                    for c in &r.curves_3d {
                        let ivl = c.natural_interval();
                        let n = 2000;
                        let ends = [
                            c.evaluate_point(&k, ivl.min()).unwrap(),
                            c.evaluate_point(&k, ivl.max()).unwrap(),
                        ];
                        let ends_ok = |p: Vec3, q: Vec3| {
                            ends[0].distance(p) < tol && ends[1].distance(q) < tol
                        };
                        assert!(
                            ends_ok(top, bottom) || ends_ok(bottom, top),
                            "{at}: {ends:?}"
                        );
                        let (mut y_min, mut y_max) = (f64::MAX, f64::MIN);
                        for i in 0..=n {
                            let t =
                                ivl.min() + (ivl.max() - ivl.min()) * f64::from(i) / f64::from(n);
                            let p = c.evaluate_point(&k, t).unwrap();
                            let radius = (p.x * p.x + p.y * p.y).sqrt();
                            let off = (radius - (2.0 - p.z.abs()))
                                .abs()
                                .max((p.x - 1.5 - 0.1 * p.z).abs());
                            assert!(off < tol, "{at}: {p:?} is {off:e} off the loop");
                            y_min = y_min.min(p.y);
                            y_max = y_max.max(p.y);
                        }
                        // the whole half, across the crease at |y| = sqrt(7)/2
                        let crease = 7.0_f64.sqrt() / 2.0;
                        if y_min > -tol {
                            assert!((y_max - crease).abs() < 1e-2, "{at}: {y_max}");
                            sides.push(1.0);
                        } else {
                            assert!(
                                y_max < tol && (y_min + crease).abs() < 1e-2,
                                "{at}: {y_min}"
                            );
                            sides.push(-1.0);
                        }
                    }
                    sides.sort_by(f64::total_cmp);
                    assert_eq!(sides, [-1.0, 1.0], "{at}: one curve on each side of y = 0");
                }
            }
        }
    }

    /// tangency-labs/solidcraft#18488: the plane `x = 0.1 z` cuts the V profile's
    /// revolution ([`v_profile_revolution`], the profile in v and in u) in two curves,
    /// mirror images in `y`:
    /// `sqrt(x^2 + y^2) = 2 - |z|` with `x = 0.1 z`, each from the top rim
    /// `(0.1, +-sqrt(0.99), 1)` to the bottom rim `(-0.1, +-sqrt(0.99), -1)`, through the
    /// crease at `(0, +-2, 0)`, never on the seam `y = 0`. There the crease circle meets a
    /// double knot of the base's sweep circle (checked first), across which the base is
    /// smooth: the trace turns its corner on the profile's line, and the sweep's line
    /// through the same point does not hide it.
    #[test]
    fn a_crease_on_a_sweep_circle_knot_is_crossed() {
        use crate::surface::surface::p2::SurfaceKind;
        let k = k();
        for swap_uv in [false, true] {
            let rev = v_profile_revolution(&k, swap_uv);
            let SurfaceKind::SurfOfRevolution(r) = rev.kind_with_nurb(&k).unwrap() else {
                panic!("a surface of revolution");
            };
            let (_, gen) = r.gen_dir_param_extent();
            assert_eq!(gen == SurfParamType::U, swap_uv, "the profile's direction");
            let sweep = if gen == SurfParamType::U {
                SurfParamType::V
            } else {
                SurfParamType::U
            };
            let interior = |direction, least: usize| {
                let (knots, mults) = r.base().knots(direction, None).unwrap();
                let (first, last) = (knots[0], knots[knots.len() - 1]);
                knots
                    .iter()
                    .zip(&mults)
                    .filter(|&(&t, &m)| m >= least && t > first && t < last)
                    .map(|(&t, _)| t)
                    .collect::<Vec<_>>()
            };
            let [crease] = interior(gen, 1)[..] else {
                panic!("one profile knot");
            };
            let on_sweep_knots: Vec<Vec3> = interior(sweep, 2)
                .into_iter()
                .map(|t| {
                    let uv = if gen == SurfParamType::U {
                        Point2::new(crease, t)
                    } else {
                        Point2::new(t, crease)
                    };
                    rev.evaluate_point(&k, uv).unwrap()
                })
                .collect();
            for y in [2.0, -2.0] {
                let p = Vec3::new(0.0, y, 0.0);
                assert!(
                    on_sweep_knots.iter().any(|q| q.distance(p) < 1e-12),
                    "{p:?} is not on a sweep double knot: {on_sweep_knots:?}"
                );
            }
            let cut = tilted_plane(0.0);
            let d = rev.natural_uv_domain_with_nurb(&k).unwrap();
            let od = cut.natural_uv_domain_with_nurb(&k).unwrap();
            let rim = 0.99_f64.sqrt();
            for tol in [1e-3, 1e-6] {
                for swap in [false, true] {
                    let r = if swap {
                        cut.global_surface_intersect(
                            &k,
                            &od,
                            &rev,
                            &d,
                            [true, true],
                            Some(tol),
                            None,
                        )
                    } else {
                        rev.global_surface_intersect(
                            &k,
                            &d,
                            &cut,
                            &od,
                            [true, true],
                            Some(tol),
                            None,
                        )
                    }
                    .unwrap();
                    let at = format!("swap_uv {swap_uv} tol {tol} swap {swap}");
                    assert_eq!(
                        r.curve_types,
                        [TsectCurveType::Crossing; 2],
                        "{at}: one curve each side of y = 0"
                    );
                    let mut sides = Vec::new();
                    for c in &r.curves_3d {
                        let ivl = c.natural_interval();
                        let ends = [
                            c.evaluate_point(&k, ivl.min()).unwrap(),
                            c.evaluate_point(&k, ivl.max()).unwrap(),
                        ];
                        let side = ends[0].y.signum();
                        let top = Vec3::new(0.1, side * rim, 1.0);
                        let bottom = Vec3::new(-0.1, side * rim, -1.0);
                        let ends_ok = |p: Vec3, q: Vec3| {
                            ends[0].distance(p) < tol && ends[1].distance(q) < tol
                        };
                        assert!(
                            ends_ok(top, bottom) || ends_ok(bottom, top),
                            "{at}: {ends:?}"
                        );
                        let n = 2000;
                        let mut widest = 0.0_f64;
                        for i in 0..=n {
                            let t =
                                ivl.min() + (ivl.max() - ivl.min()) * f64::from(i) / f64::from(n);
                            let p = c.evaluate_point(&k, t).unwrap();
                            let radius = (p.x * p.x + p.y * p.y).sqrt();
                            let off = (radius - (2.0 - p.z.abs()))
                                .abs()
                                .max((p.x - 0.1 * p.z).abs());
                            assert!(off < tol, "{at}: {p:?} is {off:e} off the curve");
                            assert!(p.y * side > 0.0, "{at}: {p:?} crosses y = 0");
                            widest = widest.max(p.y.abs());
                        }
                        // across the crease, where |y| is largest: 2
                        assert!((widest - 2.0).abs() < 1e-2, "{at}: {widest}");
                        sides.push(side);
                    }
                    sides.sort_by(f64::total_cmp);
                    assert_eq!(sides, [-1.0, 1.0], "{at}: one curve on each side of y = 0");
                }
            }
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
