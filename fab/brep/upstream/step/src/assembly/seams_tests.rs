
    use super::*;

    /// An arc that runs past the whole turn over the first arcs takes them in, and with them
    /// every arc its far end reaches: [−30°, 120°] over [0°, 6°] and [30°, 36°]. Beside
    /// [150°, 290°] that leaves 120° to 150° and 290° to 330° clear, so the widest clear range
    /// has its middle at 310°. The arc at 30° was left standing as the start of a range from
    /// 36° to 150°, whose middle, 93°, lies in the first arc (found in review of #7075).
    #[test]
    fn the_widest_clear_range_is_clear_of_an_arc_that_wraps_over_others() {
        let arcs: Vec<[f64; 2]> = [[-30.0_f64, 120.0], [0.0, 6.0], [30.0, 36.0], [150.0, 290.0]].iter().map(|a| a.map(f64::to_radians)).collect();
        for turn in 0..4 {
            let mut arcs = arcs.clone();
            arcs.rotate_left(turn);
            let blocked = Blocked { arcs };
            let middle = blocked.widest_clear().unwrap();
            assert!(blocked.clear(middle), "{turn}: {} degrees lies in an arc", middle.to_degrees());
            assert!((middle - 310.0_f64.to_radians()).abs() < 1e-12, "{turn}: {} degrees", middle.to_degrees());
        }
    }

    #[test]
    fn a_spline_rim_with_an_excursion_between_eighths_is_not_a_pole() {
        // The lower rim is at the origin except for a linear out-and-back between 1/32
        // and 3/32. The displacement at the middle knot is 1e-4 mm, above the 1e-9 mm
        // pole tolerance at the origin. None of the eighths is inside that interval.
        let surface = |excursion| BSurface::Spline {
            u_knots: vec![0.0, 0.0, 1.0 / 32.0, 1.0 / 16.0, 3.0 / 32.0, 0.5, 1.0, 1.0],
            v_knots: vec![0.0, 0.0, 1.0, 1.0],
            points: vec![
                vec![[0.0; 3], [1.0, 0.0, 1.0]],
                vec![[0.0; 3], [0.5, 0.5, 1.0]],
                vec![[excursion, 0.0, 0.0], [0.0, 1.0, 1.0]],
                vec![[0.0; 3], [-1.0, 0.0, 1.0]],
                vec![[0.0; 3], [0.0, -1.0, 1.0]],
                vec![[0.0; 3], [1.0, 0.0, 1.0]],
            ],
        };
        for (excursion, pole) in [(0.0, Some(Vec3::new(0.0, 0.0, 0.0))), (1e-4, None)] {
            let s = surface(excursion);
            let eval = SurfaceEval::new(&s).unwrap();
            assert_eq!(eval.point([1.0 / 16.0, 0.0]), Some(Vec3::new(excursion, 0.0, 0.0)));
            assert_eq!(spline_axis(&s, &eval).unwrap().unwrap().poles, [pole, None]);
        }
    }

    #[test]
    fn a_rational_spline_rim_inside_pole_tolerance_can_have_controls_outside() {
        // The middle control is 3r from the origin with weight 1/4. Its rational basis
        // coefficient peaks at 1/5 at u = 1/2, so the entire rim stays within 3r/5.
        let r = 1e-9;
        let s = BSurface::RationalSpline {
            u_knots: vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            v_knots: vec![0.0, 0.0, 1.0, 1.0],
            homogeneous: vec![
                vec![[0.0, 0.0, 0.0, 1.0], [1.0, 0.0, 1.0, 1.0]],
                vec![[0.75 * r, 0.0, 0.0, 0.25], [-1.0, 0.0, 1.0, 1.0]],
                vec![[0.0, 0.0, 0.0, 1.0], [1.0, 0.0, 1.0, 1.0]],
            ],
        };
        let origin = Vec3::new(0.0, 0.0, 0.0);
        let eval = SurfaceEval::new(&s).unwrap();
        let middle = eval.point([0.5, 0.0]).unwrap();
        assert!((middle.x - 0.6 * r).abs() <= f64::EPSILON * r);
        assert_eq!(spline_axis(&s, &eval).unwrap().unwrap().poles, [Some(origin), None]);
    }

    #[test]
    fn a_rational_spline_rim_with_unequal_weights_can_be_an_exact_pole() {
        // The entire lower rim is (1, 0, 0): its homogeneous rows are all (w, 0, 0, w).
        // The small weight changes neither that point nor the upper rim's weights.
        let w = det::powi(2.0, -30);
        let s = BSurface::RationalSpline {
            u_knots: vec![0.0, 0.0, 0.25, 0.5, 0.75, 1.0, 1.0],
            v_knots: vec![0.0, 0.0, 1.0, 1.0],
            homogeneous: vec![
                vec![[1.0, 0.0, 0.0, 1.0], [2.0, 0.0, 1.0, 1.0]],
                vec![[w, 0.0, 0.0, w], [1.0, 1.0, 1.0, 1.0]],
                vec![[1.0, 0.0, 0.0, 1.0], [0.0, 0.0, 1.0, 1.0]],
                vec![[1.0, 0.0, 0.0, 1.0], [1.0, -1.0, 1.0, 1.0]],
                vec![[1.0, 0.0, 0.0, 1.0], [2.0, 0.0, 1.0, 1.0]],
            ],
        };
        let eval = SurfaceEval::new(&s).unwrap();
        let centre = Vec3::new(1.0, 0.0, 0.0);
        assert_eq!(eval.iso_reach([0.0, 0.0], 0, (0.0, 1.0), centre, 2e-9).unwrap(), Some(true));
        assert_eq!(spline_axis(&s, &eval).unwrap().unwrap().poles, [Some(Vec3::new(1.0, 0.0, 0.0)), None]);
    }

    #[test]
    fn near_miss_restart_requires_exact_seam_closure() {
        // Degree-1 closed loop along u with a 1e-8 seam gap between first and last rows.
        let u_knots = vec![0.0, 0.0, 0.25, 0.5, 0.75, 1.0, 1.0];
        let v_knots = vec![0.0, 0.0, 1.0, 1.0];
        let mut points = vec![
            vec![[10.0, 0.0, 0.0], [10.0, 0.0, 10.0]],
            vec![[0.0, 10.0, 0.0], [0.0, 10.0, 10.0]],
            vec![[-10.0, 0.0, 0.0], [-10.0, 0.0, 10.0]],
            vec![[0.0, -10.0, 0.0], [0.0, -10.0, 10.0]],
            vec![[10.0, 1e-8, 0.0], [10.0, 1e-8, 10.0]],
        ];
        let s_gap = BSurface::Spline { u_knots: u_knots.clone(), v_knots: v_knots.clone(), points: points.clone() };
        assert!(restarted(&s_gap, 0.75, 1.0, true).is_none());
        points[4] = points[0].clone();
        let s_exact = BSurface::Spline { u_knots, v_knots, points };
        assert!(restarted(&s_exact, 0.75, 1.0, true).is_some());
    }

    #[test]
    fn near_miss_restart_preserves_and_remaps_supplied_pcurves() {
        let knots_u = vec![0.0, 0.0, 0.0, 0.25, 0.25, 0.5, 0.5, 0.75, 0.75, 1.0, 1.0, 1.0];
        let knots_v = vec![0.0, 0.0, 1.0, 1.0];
        let r = 10.0_f64;
        let s2 = std::f64::consts::FRAC_1_SQRT_2;
        let qpts = [
            [r, 0.0, 1.0],
            [r * s2, r * s2, s2],
            [0.0, r, 1.0],
            [-r * s2, r * s2, s2],
            [-r, 0.0, 1.0],
            [-r * s2, -r * s2, s2],
            [0.0, -r, 1.0],
            [r * s2, -r * s2, s2],
            [r, 0.0, 1.0],
        ];
        let hom: Vec<Vec<[f64; 4]>> = qpts.into_iter().map(|[x, y, w]| vec![[x, y, 0.0, w], [x, y, 10.0 * w, w]]).collect();
        let surface = BSurface::RationalSpline { u_knots: knots_u, v_knots: knots_v, homogeneous: hom };
        let eval = SurfaceEval::new(&surface).unwrap();

        let p00 = eval.point([0.01, 0.0]).unwrap();
        let p10 = eval.point([0.4, 0.0]).unwrap();
        let p11 = eval.point([0.4, 1.0]).unwrap();
        let p01 = eval.point([0.01, 1.0]).unwrap();

        let mut asm = Assembly::new(1e-3, None);
        let v00 = asm.add_vertex([p00.x, p00.y, p00.z]).unwrap();
        let v10 = asm.add_vertex([p10.x, p10.y, p10.z]).unwrap();
        let v11 = asm.add_vertex([p11.x, p11.y, p11.z]).unwrap();
        let v01 = asm.add_vertex([p01.x, p01.y, p01.z]).unwrap();

        let line = |a: Vec3, b: Vec3| BCurve::Line { start: [a.x, a.y, a.z], end: [b.x, b.y, b.z] };
        let (e0, a0) = asm.add_edge(1, line(p00, p10), [0.0, 1.0], [v00, v10]).unwrap();
        let (e1, a1) = asm.add_edge(2, line(p10, p11), [0.0, 1.0], [v10, v11]).unwrap();
        let (e2, a2) = asm.add_edge(3, line(p11, p01), [0.0, 1.0], [v11, v01]).unwrap();
        let (e3, a3) = asm.add_edge(4, line(p01, p00), [0.0, 1.0], [v01, v00]).unwrap();

        let curved_pcurve = Curve2::Spline { knots: vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0], points: vec![[0.01, 0.0], [0.205, 0.05], [0.4, 0.0]] };
        let straight = |[u0, v0]: [f64; 2], [u1, v1]: [f64; 2]| Curve2::Spline { knots: vec![0.0, 0.0, 1.0, 1.0], points: vec![[u0, v0], [u1, v1]] };
        let uses = vec![(e0, a0), (e1, a1), (e2, a2), (e3, a3)];
        let pcs = vec![
            Some(curved_pcurve),
            Some(straight([0.4, 0.0], [0.4, 1.0])),
            Some(straight([0.4, 1.0], [0.01, 1.0])),
            Some(straight([0.01, 1.0], [0.01, 0.0])),
        ];
        let fi = asm.add_face_with_pcurves(10, surface, vec![Bound::Edges(uses)], Some(0), true, vec![pcs]).unwrap();
        let turned = asm.start_splines_clear_of_faces().unwrap();
        assert_eq!(turned, 1);
        let f = &asm.faces[fi as usize];
        let given = f.given.as_ref().expect("remapped pcurves preserved");
        assert_eq!(given.surface, f.surface);
        let new_u0 = match &f.surface {
            BSurface::RationalSpline { u_knots, .. } => Some(u_knots[2]),
            _ => None,
        }
        .expect("restarted surface should remain a rational spline");
        assert!(new_u0 > 0.4);
        let shifted_pc = given.pcurves[0][0].as_ref().unwrap();
        assert_eq!(super::super::pcurve_span(shifted_pc, 0), Some([1.01, 1.4]));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
