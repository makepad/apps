
    use super::*;
    use solidcore::geom::certified::next_down;
    use solidcore_record::brep::Curve2;
    #[test]
    fn raw_source_size_and_work_are_checked_before_homogeneous_conversion() {
        let curve = Curve2::Spline {
            knots: vec![0.0, 0.0, 1.0, 1.0],
            points: vec![[0.0, 0.0], [1.0, 0.0]],
        };
        assert_eq!(
            pcurve_pieces(&curve, [0.0, 1.0], &mut 0).unwrap_err(),
            QueryError::Budget
        );
        // The record passes its 12-unit conversion; extracting the span then exhausts the same account.
        assert_eq!(
            pcurve_pieces(&curve, [0.0, 1.0], &mut 12).unwrap_err(),
            QueryError::Budget
        );
        let count = MAX_CONTROLS - 1;
        let mut knots = vec![0.0, 0.0];
        knots.extend((1..count - 1).map(|k| k as f64));
        knots.extend([count as f64 - 1.0; 2]);
        let oversized = Curve2::Spline {
            knots: knots.clone(),
            points: (0..count).map(|k| [k as f64, 0.0]).collect(),
        };
        let mut budget = usize::MAX;
        assert_eq!(
            pcurve_pieces(&oversized, [0.0, 1.0], &mut budget)
                .unwrap_err()
                .to_string(),
            "raw Form pcurve exceeds its borrowed-size budget"
        );
        assert_eq!(budget, usize::MAX);
        let plane = Surface::Plane {
            origin: [0.0; 3],
            u_axis: [1.0, 0.0, 0.0],
            v_axis: [0.0, 1.0, 0.0],
        };
        assert!(preflight_surface(&plane, &mut 0).is_err());
        let oversized = Surface::Spline {
            u_knots: knots,
            v_knots: vec![0., 0., 1., 1.],
            points: (0..count)
                .map(|k| vec![[k as f64, 0., 0.], [k as f64, 1., 0.]])
                .collect(),
        };
        assert_eq!(
            preflight_surface(&oversized, &mut budget)
                .unwrap_err()
                .to_string(),
            "raw Form tensor exceeds its borrowed-size budget"
        );
        assert_eq!(budget, usize::MAX);
        let ragged = Surface::Spline {
            u_knots: vec![0.0, 0.0, 1.0, 1.0],
            v_knots: vec![0.0, 0.0, 1.0, 1.0],
            points: vec![vec![[0.0; 3]], vec![[0.0; 3]; 2]],
        };
        assert_eq!(
            preflight_surface(&ragged, &mut budget)
                .unwrap_err()
                .to_string(),
            "raw Form tensor has an invalid or excessive coefficient shape"
        );
        assert_eq!(budget, usize::MAX);
    }

    #[test]
    fn prepare_retains_the_original_surface_evaluation_error() {
        use solidcore::eval::EvalError;
        use solidcore_record::brep::{Face, VERSION};
        use std::error::Error;

        // A 2x2 net needs at least four U knots for a degree-one surface.
        // The size/shape checks pass so that the surface evaluator sees it.
        let face = Face {
            surface: Surface::Spline {
                u_knots: vec![0.0, 1.0],
                v_knots: vec![0.0, 0.0, 1.0, 1.0],
                points: vec![vec![[0.0; 3]; 2]; 2],
            },
            nurbs: None,
            domain: [[0.0, 1.0]; 2],
            loops: vec![Loop::Edges { edges: Vec::new() }],
        };
        let body = Brep {
            version: VERSION,
            tolerance: 1e-6,
            regions: Vec::new(),
            shells: Vec::new(),
            faces: vec![face],
            edges: Vec::new(),
            vertices: Vec::new(),
        };
        let error = prepare(&body, 0, &mut 1_000).err().unwrap();
        let cause = error
            .source()
            .and_then(|cause| cause.downcast_ref::<EvalError>());
        assert_eq!(cause, Some(&EvalError::Invalid("spline degree".into())));
    }

    #[test]
    fn rational_pcurve_preserves_normal_weights_and_refuses_subnormals_before_use() {
        let line = |w| Curve2::RationalSpline {
            knots: vec![0., 0., 1., 1.],
            homogeneous: vec![[0., 0., w], [w, 0., w]],
        };
        let w = f64::MIN_POSITIVE;
        let pieces = pcurve_pieces(&line(w), [0., 1.], &mut 128).unwrap();
        assert_eq!(pieces.len(), 1);
        assert_eq!(
            pieces[0].nominal_controls(),
            &[[0., 0., 0., w], [w, 0., 0., w]]
        );
        assert!(pcurve_pieces(&line(next_down(w)), [0., 1.], &mut 128).is_err());
        assert!(pcurve_pieces(&line(w), [2., 3.], &mut 128).is_err());
        assert!(pcurve_pieces(&line(w), [1., 0.], &mut 128).is_err());
    }
    #[test]
    fn native_pcurve_knot_insertion_preserves_a_constant_subnormal_coordinate() {
        let s = f64::from_bits(1);
        let curve = Curve2::Spline {
            knots: vec![0., 0., 0., 0.5, 1., 1., 1.],
            points: [0., 0.25, 0.75, 1.].map(|y| [s, y]).to_vec(),
        };
        let (left, right) = match pcurve_pieces(&curve, [0., 1.], &mut 100_000)
            .unwrap()
            .as_slice()
        {
            [left, right] => (
                *left.nominal_controls().last().unwrap(),
                right.nominal_controls()[0],
            ),
            _ => panic!("expected two native spans"),
        };
        assert_eq!(left[0], s);
        assert_eq!(right[0], s);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
