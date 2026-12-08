
    use super::*;
    use crate::blend::fillet_executive::session::{FilletObject, FilletSession};
    use crate::blend::fillet_executive::{FilletLaw, FilletLawKind};
    use crate::primitive::api_primitives::create_box;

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
        use crate::curve::curve::Curve;
        use crate::nurbs::b_spline_curve::BSplineCurve;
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
        use crate::curve::curve::Curve;
        use crate::nurbs::b_spline_curve::BSplineCurve;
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

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
