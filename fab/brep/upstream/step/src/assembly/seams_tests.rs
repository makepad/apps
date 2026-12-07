
    use super::*;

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

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
