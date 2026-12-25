
    use super::*;

    fn pt(p: [f64; 3], w: f64) -> CPoint {
        CPoint {
            x: p[0] * w,
            y: p[1] * w,
            z: p[2] * w,
            w,
        }
    }

    fn non_rational(p: [f64; 3]) -> CPoint {
        CPoint {
            x: p[0],
            y: p[1],
            z: p[2],
            w: NOW,
        }
    }

    #[test]
    fn join_pieces_preserves_geometry_when_adjacent_endpoint_weights_differ() {
        let k = Kernel::default();
        // Piece 0: a quarter-circle rational quadratic trimmed inside its span so its
        // end control point has weight != 1.0 (specifically w = 0.5 + 0.5 * FRAC_1_SQRT_2).
        let w_mid = std::f64::consts::FRAC_1_SQRT_2;
        let mut arc = bspline(
            &[
                pt([1.0, 0.0, 0.0], 1.0),
                pt([1.0, 1.0, 0.0], w_mid),
                pt([0.0, 1.0, 0.0], 1.0),
            ],
            2,
            &[0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        )
        .unwrap();
        let mut interval = Extent1d::from_min_max(0.0, 0.5);
        arc.trim(&k, &mut interval, TrimMode::Silent).unwrap();
        let joint = arc.evaluate_point(arc.natural_interval().max()).unwrap();
        let joint_end_w = arc.control_points().unwrap().last().unwrap().w;
        assert!(
            (joint_end_w - 1.0).abs() > 0.1,
            "trimmed rational arc should have non-unit end weight, got {joint_end_w}"
        );

        // Piece 1: a non-rational line segment continuing from `joint` (explicit weight 1.0).
        let mid_end = [joint.x - 1.0, joint.y + 1.0, 0.0];
        let line = bspline(
            &[
                non_rational([joint.x, joint.y, joint.z]),
                non_rational(mid_end),
            ],
            1,
            &[0.0, 0.0, 1.0, 1.0],
        )
        .unwrap();

        // Piece 2: a rational quadratic with distinct non-unit start, middle, and end weights.
        let p2 = bspline(
            &[
                pt(mid_end, 2.5),
                pt([mid_end[0] - 1.0, mid_end[1] + 0.5, 0.0], 1.25),
                pt([mid_end[0] - 2.0, mid_end[1] + 0.2, 0.0], 0.75),
            ],
            2,
            &[0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        )
        .unwrap();

        let (joined, pieces) = join_pieces(vec![arc, line, p2]).unwrap();
        for (i, piece) in pieces.iter().enumerate() {
            for s in 0..=20 {
                let t = i as f64 + f64::from(s) / 20.0;
                let a = joined.evaluate_point(t).unwrap();
                let b = piece.evaluate_point(t).unwrap();
                let err = (a - b).length();
                assert!(
                    err < 1e-12,
                    "span {i} t={t}: joined {a:?} != piece {b:?} (err={err:.3e})"
                );
            }
        }

        // Also check the cap surface boundary S(u, 0) stays on each outline piece.
        let meridian = elliptical_meridian(2.0);
        let surface = cap_surface(&joined, [0.0, 0.0, 0.0], [0.0, 0.0, 1.0], &meridian).unwrap();
        for (i, piece) in pieces.iter().enumerate() {
            for s in 0..=20 {
                let u = i as f64 + f64::from(s) / 20.0;
                let on_surface = surface
                    .evaluate_point(crate::geom::vector2d::Point2::new(u, 0.0))
                    .unwrap();
                let on_piece = piece.evaluate_point(u).unwrap();
                let err = (on_surface - on_piece).length();
                assert!(
                    err < 1e-12,
                    "cap_surface span {i} u={u}: surface {on_surface:?} != piece {on_piece:?} (err={err:.3e})"
                );
            }
        }
    }

    #[test]
    fn join_pieces_preserves_geometry_with_interior_trimmed_rational_arc_between_lines() {
        let k = Kernel::default();
        let w_mid = std::f64::consts::FRAC_1_SQRT_2;
        let mut arc = bspline(
            &[
                pt([1.0, 0.0, 0.0], 1.0),
                pt([1.0, 1.0, 0.0], w_mid),
                pt([0.0, 1.0, 0.0], 1.0),
            ],
            2,
            &[0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        )
        .unwrap();
        let mut interval = Extent1d::from_min_max(0.25, 0.75);
        arc.trim(&k, &mut interval, TrimMode::Silent).unwrap();
        let ctrl = arc.control_points().unwrap();
        assert!((ctrl.first().unwrap().w - 1.0).abs() > 0.05);
        assert!((ctrl.last().unwrap().w - 1.0).abs() > 0.05);

        let arc_start = arc.evaluate_point(arc.natural_interval().min()).unwrap();
        let arc_end = arc.evaluate_point(arc.natural_interval().max()).unwrap();
        let before = bspline(
            &[
                non_rational([arc_start.x + 1.0, arc_start.y - 1.0, 0.0]),
                non_rational([arc_start.x, arc_start.y, arc_start.z]),
            ],
            1,
            &[0.0, 0.0, 1.0, 1.0],
        )
        .unwrap();
        let after = bspline(
            &[
                non_rational([arc_end.x, arc_end.y, arc_end.z]),
                non_rational([arc_end.x - 1.0, arc_end.y + 1.0, 0.0]),
            ],
            1,
            &[0.0, 0.0, 1.0, 1.0],
        )
        .unwrap();

        let (joined, pieces) = join_pieces(vec![before, arc, after]).unwrap();
        for (i, piece) in pieces.iter().enumerate() {
            for s in 0..=20 {
                let t = i as f64 + f64::from(s) / 20.0;
                let a = joined.evaluate_point(t).unwrap();
                let b = piece.evaluate_point(t).unwrap();
                let err = (a - b).length();
                assert!(
                    err < 1e-12,
                    "span {i} t={t}: joined {a:?} != piece {b:?} (err={err:.3e})"
                );
            }
        }
    }

    #[test]
    fn join_pieces_rejects_non_positive_or_non_finite_weights() {
        let p0 = bspline(
            &[pt([0.0, 0.0, 0.0], 1.0), pt([1.0, 0.0, 0.0], 1.0)],
            1,
            &[0.0, 0.0, 1.0, 1.0],
        )
        .unwrap();
        for bad_w in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            let bad = bspline(
                &[
                    CPoint {
                        x: 1.0,
                        y: 0.0,
                        z: 0.0,
                        w: bad_w,
                    },
                    pt([2.0, 0.0, 0.0], 1.0),
                ],
                1,
                &[0.0, 0.0, 1.0, 1.0],
            );
            if let Ok(p1) = bad {
                let err = join_pieces(vec![p0.clone(), p1]);
                assert!(
                    err.is_err(),
                    "bad_w={bad_w} must be rejected by join_pieces"
                );
            }
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
