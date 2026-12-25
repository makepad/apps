
    use super::*;
    use crate::blend::fillet_executive::session::{FilletObject, FilletSession};
    use crate::blend::fillet_executive::{FilletLaw, FilletLawKind};
    use crate::kernel::CancelToken;
    use crate::nurbs::b_spline_curve::{BSplineCurve, BSplineCurveForm, CanonicalData, KnotType};
    use crate::primitive::api_primitives::create_box;

    #[test]
    fn oblique_side_linearity_uses_the_whole_polygon_in_local_coordinates() {
        // A straight quadratic displaced far from the origin. Its stored points
        // are exactly collinear, though sampled curve positions can round off line.
        let far = 1.0e12;
        let line = Curve::from(
            BSplineCurve::create_canonical(&CanonicalData {
                dim: 3,
                degree: 2,
                control_points: &[
                    Point3::new(far, 0.0, 0.0),
                    Point3::new(far + 0.5, 0.5, 0.0),
                    Point3::new(far + 1.0, 1.0, 0.0),
                ],
                form: BSplineCurveForm::Unspecified,
                knot_multiplicities: &[3, 3],
                knots: &[0.0, 1.0],
                knot_type: KnotType::Unspecified,
                weights: None,
                trim: None,
            })
            .unwrap(),
        );
        assert!(straight_side(&line, det::sqrt(2.0)));

        // A bump supported strictly between the samples at 1/9 and 2/9.
        let bump = Curve::from(
            BSplineCurve::create_canonical(&CanonicalData {
                dim: 3,
                degree: 1,
                control_points: &[
                    Point3::ZERO,
                    Point3::new(0.12, 0.0, 0.0),
                    Point3::new(0.16, 0.01, 0.0),
                    Point3::new(0.20, 0.0, 0.0),
                    Point3::X,
                ],
                form: BSplineCurveForm::Unspecified,
                knot_multiplicities: &[2, 1, 1, 1, 2],
                knots: &[0.0, 0.12, 0.16, 0.20, 1.0],
                knot_type: KnotType::Unspecified,
                weights: None,
                trim: None,
            })
            .unwrap(),
        );
        assert!(!straight_side(&bump, 1.0));
    }

    /// #21908: a law evaluation that fails is the error, not its status number (1001)
    /// taken as the radius, which set a reach of `(2 / tan(45 deg) + 1) * 1001` across the
    /// edge. The solver's construction refuses a law with no radius at its middle, so the
    /// law is swapped after it; no public path reaches the failing branch, so this calls
    /// the crate function on a live session's solver.
    #[test]
    fn a_failed_law_evaluation_is_its_error_not_a_reach() {
        let mut k = Kernel::default();
        k.fixes.fillet_trace_reaches_rails = true;
        let mut b = create_box(&mut k, Point3::new(0.0, 0.0, 0.0), 10.0, 20.0, 30.0).unwrap();
        // the top edge at x = 0, 20 long
        let e = b
            .edges()
            .ids()
            .find(|&e| {
                let ivl = edge::interval(&b, e).unwrap();
                let c = edge::curve(&b, e).unwrap().unwrap();
                [ivl.min(), ivl.max()].into_iter().all(|t| {
                    let p = c.evaluate_point(&k, t).unwrap();
                    p.z == 30.0 && p.x == 0.0
                })
            })
            .unwrap();
        let mut session = FilletSession::new(&mut k, &mut b).unwrap();
        session
            .prepare_variable_radius_edges(
                &mut k,
                &[e],
                2.0,
                FilletLaw::linear(2.0, 10.0, None),
                1,
                1,
            )
            .unwrap();
        let Some(&FilletObject::Solver(id)) = session.executive().solvers.first() else {
            panic!("no solver");
        };
        let objects = &mut session.objects;
        let solver = objects.solvers[id.0 as usize].as_mut().unwrap();
        let SolverObject::VariableRadius(vr) = &mut *solver else {
            panic!("not a variable-radius solver");
        };
        // a base law has no value anywhere (LawHasNoValue, SM_ERR = 1001)
        vr.law = FilletLaw::new(FilletLawKind::Base);
        let result = extend_trace_to_its_rails(&k, objects.target, solver);
        assert!(
            matches!(
                result.as_ref().map_err(SolidError::blend_failure),
                Err(Some(BlendFailure::LawHasNoValue))
            ),
            "{result:?}"
        );
        assert_eq!(solver.base().trace_reach, 0.0);
    }

    #[test]
    fn oblique_end_corner_sets_along_edge_trace_reach() {
        use crate::sweep::api_brep::create_linear_sweep;

        let mut k = Kernel::default();
        k.fixes.fillet_trace_reaches_rails = true;

        // Orthogonal box corner: no side edge runs backward past either end vertex.
        let mut bx = create_box(&mut k, Point3::new(0.0, 0.0, 0.0), 10.0, 20.0, 30.0).unwrap();
        let box_edge = bx
            .edges()
            .ids()
            .find(|&e| {
                let ivl = edge::interval(&bx, e).unwrap();
                let c = edge::curve(&bx, e).unwrap().unwrap();
                [ivl.min(), ivl.max()].into_iter().all(|t| {
                    let p = c.evaluate_point(&k, t).unwrap();
                    p.z == 30.0 && p.x == 0.0
                })
            })
            .unwrap();
        let mut box_session = FilletSession::new(&mut k, &mut bx).unwrap();
        box_session
            .prepare_constant_radius_edges(&mut k, &[box_edge], 1.0, 1, 1, 1.0)
            .unwrap();
        let Some(&FilletObject::Solver(box_sid)) = box_session.executive().solvers.first() else {
            panic!("no solver");
        };
        let box_objects = &mut box_session.objects;
        let box_solver = box_objects.solvers[box_sid.0 as usize].as_mut().unwrap();
        extend_trace_to_its_rails(&k, box_objects.target, box_solver).unwrap();
        assert_eq!(box_solver.base().trace_reach_along, 0.0);

        // Extruded polygon with a 3x45° chamfer meeting a sloped outer wall (-24,40)-(0,3):
        // cot(theta) = 61/13 ≈ 4.6923, exceeding half the chamfer's 4.2426 length.
        let pts = [
            Point3::new(-24.0, 40.0, 0.0),
            Point3::new(0.0, 3.0, 0.0),
            Point3::new(3.0, 0.0, 0.0),
            Point3::new(45.0, 0.0, 0.0),
            Point3::new(45.0, 40.0, 0.0),
        ];
        let segs: Vec<Curve> = (0..pts.len())
            .map(|i| {
                Curve::from(
                    BSplineCurve::create_line_segment(3, pts[i], pts[(i + 1) % pts.len()]).unwrap(),
                )
            })
            .collect();
        let refs: Vec<Option<&Curve>> = segs.iter().map(Some).collect();
        let mut bar =
            create_linear_sweep(&mut k, &refs, Vec3::new(0.0, 0.0, 1.0), 50.0, true).unwrap();
        let chamfer_top = bar
            .edges()
            .ids()
            .find(|&e| {
                let ivl = edge::interval(&bar, e).unwrap();
                let c = edge::curve(&bar, e).unwrap().unwrap();
                let mid = c.evaluate_point(&k, ivl.evaluate(0.5)).unwrap();
                (mid.x - 1.5).abs() < 1e-4
                    && (mid.y - 1.5).abs() < 1e-4
                    && (mid.z - 50.0).abs() < 1e-4
            })
            .unwrap();
        let cancelled = CancelToken::new();
        cancelled.cancel();
        k.set_cancel_token(cancelled);
        assert!(matches!(
            oblique_end_reach(&k, &bar, chamfer_top, [None, None], 1.0, 1.0),
            Err(SolidError::Cancelled { .. })
        ));
        k.clear_cancel_token();

        let mut session = FilletSession::new(&mut k, &mut bar).unwrap();
        session
            .prepare_constant_radius_edges(&mut k, &[chamfer_top], 1.0, 1, 1, 1.0)
            .unwrap();
        let Some(&FilletObject::Solver(sid)) = session.executive().solvers.first() else {
            panic!("no solver");
        };
        let objects = &mut session.objects;
        let solver = objects.solvers[sid.0 as usize].as_mut().unwrap();
        extend_trace_to_its_rails(&k, objects.target, solver).unwrap();
        let expected_min = 2.0 * (61.0 / 13.0) + 1.0 - 1e-6;
        assert!(
            solver.base().trace_reach_along >= expected_min,
            "trace_reach_along = {}, expected >= {expected_min}",
            solver.base().trace_reach_along
        );
        assert!(
            solver.base().trace_along.iter().flatten().any(|&flag| flag),
            "trace_along = {:?}",
            solver.base().trace_along
        );
    }

    #[test]
    fn oblique_end_reach_handles_large_supports_and_shallow_angles() {
        use crate::sweep::api_brep::create_linear_sweep;

        let sweep_poly = |k: &mut Kernel, pts: &[Point3]| -> Brep {
            let segs: Vec<Curve> = (0..pts.len())
                .map(|i| {
                    Curve::from(
                        BSplineCurve::create_line_segment(3, pts[i], pts[(i + 1) % pts.len()])
                            .unwrap(),
                    )
                })
                .collect();
            let refs: Vec<Option<&Curve>> = segs.iter().map(Some).collect();
            create_linear_sweep(k, &refs, Vec3::new(0.0, 0.0, 1.0), 50.0, true).unwrap()
        };
        let eval_along_reach = |k: &mut Kernel, mut b: Brep, mid_target: Point3, r: f64| -> f64 {
            let e = b
                .edges()
                .ids()
                .find(|&e| {
                    let ivl = edge::interval(&b, e).unwrap();
                    let c = edge::curve(&b, e).unwrap().unwrap();
                    let mid = c.evaluate_point(k, ivl.evaluate(0.5)).unwrap();
                    mid.distance(mid_target) < 1e-4
                })
                .unwrap();
            let mut session = FilletSession::new(k, &mut b).unwrap();
            session
                .prepare_constant_radius_edges(k, &[e], r, 1, 1, 1.0)
                .unwrap();
            let Some(&FilletObject::Solver(sid)) = session.executive().solvers.first() else {
                panic!("no solver");
            };
            let objects = &mut session.objects;
            let solver = objects.solvers[sid.0 as usize].as_mut().unwrap();
            extend_trace_to_its_rails(k, objects.target, solver).unwrap();
            solver.base().trace_reach_along
        };

        let mut k = Kernel::default();
        k.fixes.fillet_trace_reaches_rails = true;

        // 1. Support surfaces already larger than `along_reach` (`factor * 4.24 = 2.12 > 2.08`
        //    at r = 0.2): `trace_reach_along` must still be stored for cylinder axial extension.
        let bar_pts = [
            Point3::new(-24.0, 40.0, 0.0),
            Point3::new(0.0, 3.0, 0.0),
            Point3::new(3.0, 0.0, 0.0),
            Point3::new(45.0, 0.0, 0.0),
            Point3::new(45.0, 40.0, 0.0),
        ];
        let bar = sweep_poly(&mut k, &bar_pts);
        let reach_small_r = eval_along_reach(&mut k, bar, Point3::new(1.5, 1.5, 50.0), 0.2);
        let want_small_r = 2.0 * 0.2 * (61.0 / 13.0) + 0.2;
        assert!(
            (reach_small_r - want_small_r).abs() < 1e-6,
            "got {reach_small_r}, want {want_small_r}"
        );

        // 2. Shallow 0.5° oblique corner (below 1°, above `EFF_ZERO_RAD`): computes a finite
        //    positive `trace_reach_along`.
        let half_deg = 0.5_f64.to_radians();
        let shallow_pts = [
            Point3::new(-10.0 * det::cos(half_deg), 10.0 * det::sin(half_deg), 0.0),
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(4.0, 0.0, 0.0),
            Point3::new(4.0, 20.0, 0.0),
            Point3::new(-10.0, 20.0, 0.0),
        ];
        let shallow = sweep_poly(&mut k, &shallow_pts);
        let reach_shallow = eval_along_reach(&mut k, shallow, Point3::new(2.0, 0.0, 50.0), 1.0);
        let want_shallow = 2.0 / det::tan(half_deg) + 1.0;
        assert!(
            reach_shallow.is_finite() && (reach_shallow - want_shallow).abs() < 1e-3,
            "got {reach_shallow}, want {want_shallow}"
        );

        // 3. Truly collinear continuation (0°, within `EFF_ZERO_RAD`): excluded (`0.0`).
        let collinear_pts = [
            Point3::new(-10.0, 0.0, 0.0),
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(4.0, 0.0, 0.0),
            Point3::new(4.0, 20.0, 0.0),
            Point3::new(-10.0, 20.0, 0.0),
        ];
        let collinear = sweep_poly(&mut k, &collinear_pts);
        let reach_collinear = eval_along_reach(&mut k, collinear, Point3::new(2.0, 0.0, 50.0), 1.0);
        assert_eq!(reach_collinear, 0.0);
    }

    /// tangency-labs/solidcraft#38190: a variable round's reach along the edge comes from the
    /// law where its rail meets the side edges, not from the largest radius of the run-on.
    ///
    /// The edge is 40 long and both sides leave its ends 3 back for every 1 off it. A radius
    /// of `r` at the far end growing by `g` a unit has its rail on the side `s` past that end,
    /// `s = 3 (r + g s)`, so `s = 3 r / (1 - 3 g)`.
    #[test]
    fn a_variable_round_reaches_as_far_as_its_rails_meet_the_sides() {
        use crate::sweep::api_brep::create_linear_sweep;

        let mut k = Kernel::default();
        k.fixes.fillet_trace_reaches_rails = true;
        let pts = [
            Point3::new(-30.0, 10.0, 0.0),
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(40.0, 0.0, 0.0),
            Point3::new(70.0, 10.0, 0.0),
        ];
        let mut reach_of = |r0: f64, r1: f64| -> f64 {
            let segs: Vec<Curve> = (0..pts.len())
                .map(|i| {
                    Curve::from(
                        BSplineCurve::create_line_segment(3, pts[i], pts[(i + 1) % pts.len()])
                            .unwrap(),
                    )
                })
                .collect();
            let refs: Vec<Option<&Curve>> = segs.iter().map(Some).collect();
            let mut bar =
                create_linear_sweep(&mut k, &refs, Vec3::new(0.0, 0.0, 1.0), 50.0, true).unwrap();
            let e = bar
                .edges()
                .ids()
                .find(|&e| {
                    let ivl = edge::interval(&bar, e).unwrap();
                    let c = edge::curve(&bar, e).unwrap().unwrap();
                    let mid = c.evaluate_point(&k, ivl.evaluate(0.5)).unwrap();
                    mid.distance(Point3::new(20.0, 0.0, 50.0)) < 1e-4
                })
                .unwrap();
            let mut session = FilletSession::new(&mut k, &mut bar).unwrap();
            session
                .prepare_variable_radius_edges(
                    &mut k,
                    &[e],
                    r0,
                    FilletLaw::linear(r0, r1, None),
                    1,
                    1,
                )
                .unwrap();
            let Some(&FilletObject::Solver(sid)) = session.executive().solvers.first() else {
                panic!("no solver");
            };
            let objects = &mut session.objects;
            let solver = objects.solvers[sid.0 as usize].as_mut().unwrap();
            extend_trace_to_its_rails(&k, objects.target, solver).unwrap();
            solver.base().trace_reach_along
        };

        // 1 to 3 grows 0.05 a unit: the rail meets the side 9 / 0.85 = 10.59 past the end, at
        // the radius 3 / 0.85. The reach is twice 3 radii and one more, of that radius or a
        // little over; the run-on's largest radius, 8 at 100 past the end, gives 56.
        let meets = 7.0 * 3.0 / 0.85;
        let got = reach_of(1.0, 3.0);
        assert!(
            got >= meets && got < 1.1 * meets,
            "got {got}, meets {meets}"
        );

        // 1 to 15 grows 0.35 a unit, faster than the side comes back (3 * 0.35 > 1): the rail
        // never meets it, and the run-on's largest radius, 15 + 0.35 * 100 = 50, stays.
        let got = reach_of(1.0, 15.0);
        assert!((got - 350.0).abs() < 1e-6, "got {got}, want 350");
    }

    #[test]
    fn curved_side_end_reach_follows_bore_rim_and_seam_splits() {
        use crate::boolean::api_brep::{boolean_difference, boolean_union};
        use crate::geom::axis2_placement::Axis2Placement;
        use crate::primitive::api_primitives::create_cylinder;
        use crate::topology::brep::p5::transform;

        let mut k = Kernel::default();
        k.fixes.fillet_trace_reaches_rails = true;

        // Build a hollow barrel (R_in = 20, R_out = 25) with a flat web on x <= 0 and a slot
        // cut on x >= 0, z in [40, 60]. Test both unrotated (seam at +X) and rotated seams
        // (seam splits the bore rim inside the first quadrant).
        for seam_angle in [0.0_f64, 0.45_f64] {
            let mut barrel = create_cylinder(&mut k, Point3::ZERO, 25.0, 100.0).unwrap();
            let mut bore =
                create_cylinder(&mut k, Point3::new(0.0, 0.0, -5.0), 20.0, 110.0).unwrap();
            if seam_angle != 0.0 {
                let mut rot = Axis2Placement::default();
                rot.rotate_about_axis(seam_angle, Vec3::Z);
                transform(&mut k, &mut barrel, &rot, None, false).unwrap();
                transform(&mut k, &mut bore, &rot, None, false).unwrap();
            }
            let web =
                create_box(&mut k, Point3::new(-20.0, -25.0, 0.0), 20.0, 50.0, 100.0).unwrap();
            let body = boolean_union(&mut k, barrel, web).unwrap();
            let body = boolean_difference(&mut k, body, bore).unwrap();
            let slot = create_box(&mut k, Point3::new(0.0, -35.0, 40.0), 35.0, 70.0, 20.0).unwrap();
            let mut body = boolean_difference(&mut k, body, slot).unwrap();

            let picked = body
                .edges()
                .ids()
                .find(|&e| {
                    let ivl = edge::interval(&body, e).unwrap();
                    let c = edge::curve(&body, e).unwrap().unwrap();
                    let mid = c.evaluate_point(&k, ivl.evaluate(0.5)).unwrap();
                    mid.distance(Point3::new(0.0, 22.5, 40.0)) < 1e-3
                })
                .unwrap();
            let mut session = FilletSession::new(&mut k, &mut body).unwrap();
            session
                .prepare_constant_radius_edges(&mut k, &[picked], 16.0, 1, 1, 1.0)
                .unwrap();
            let Some(&FilletObject::Solver(sid)) = session.executive().solvers.first() else {
                panic!("no solver");
            };
            let objects = &mut session.objects;
            let solver = objects.solvers[sid.0 as usize].as_mut().unwrap();
            extend_trace_to_its_rails(&k, objects.target, solver).unwrap();
            // At r = 16 on bore R_in = 20: backward excursion is 20 - sqrt(20^2 - 16^2) = 8.0,
            // so `2 * 8.0 + 16.0 = 32.0`.
            let want = 2.0 * (20.0 - (400.0_f64 - 256.0).sqrt()) + 16.0;
            assert!(
                (solver.base().trace_reach_along - want).abs() < 0.2,
                "seam_angle={seam_angle}: got {}, want ~{want}",
                solver.base().trace_reach_along
            );
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
