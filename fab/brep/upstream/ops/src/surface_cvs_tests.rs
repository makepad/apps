
    use super::*;
    use crate::surface::ruled;
    use solidcore_record::brep::Curve;

    /// The ruled sheet between two cubic splines, a one-face untrimmed sheet.
    fn sheet() -> Brep {
        let a = Curve::Spline {
            knots: vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
            points: vec![
                [0.0, 0.0, 0.0],
                [3.0, 0.0, 2.0],
                [6.0, 0.0, -1.0],
                [9.0, 0.0, 0.0],
            ],
        };
        let b = Curve::Spline {
            knots: vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
            points: vec![
                [0.0, 8.0, 1.0],
                [3.0, 8.0, 0.0],
                [6.0, 8.0, 2.0],
                [9.0, 8.0, 1.0],
            ],
        };
        ruled(&a, &b, false).unwrap()
    }

    /// A spline sheet is not rebuilt: `editable` hands the record back borrowed (not converted),
    /// so every net edit of a spline sheet reads and makes exactly what it did before planar
    /// sheets were taken.
    #[test]
    fn a_spline_sheet_is_edited_as_it_is() {
        let s = sheet();
        match editable(&s).unwrap() {
            Cow::Borrowed(b) => assert_eq!(b, &s),
            Cow::Owned(_) => panic!("a spline sheet was rebuilt"),
        }
    }

    #[test]
    fn a_ruled_sheets_net_is_its_two_curves() {
        let net = control_net(&sheet()).unwrap();
        assert_eq!(net.rows * net.cols, net.points.len());
        // one direction runs along the curves (4 points), the other across (2)
        assert!(
            (net.rows, net.cols) == (4, 2) || (net.rows, net.cols) == (2, 4),
            "{net:?}"
        );
        for corner in [
            [0.0, 0.0, 0.0],
            [9.0, 0.0, 0.0],
            [0.0, 8.0, 1.0],
            [9.0, 8.0, 1.0],
        ] {
            assert!(net.points.contains(&corner), "{corner:?} in {net:?}");
        }
    }

    /// The point of a sheet record's surface at `(u, v)`, by the kernel's evaluator.
    fn at(sheet: &Brep, u: f64, v: f64) -> [f64; 3] {
        let ((uk, vk), net) = untrimmed(sheet).unwrap();
        let p = kernel_surface(uk, vk, net)
            .unwrap()
            .eval(u, v, Side::Left, Side::Left)
            .unwrap();
        [p.x, p.y, p.z]
    }

    /// A ruled sheet between two cubics of six control points (interior knots 1/3 and 2/3).
    fn long_sheet() -> Brep {
        let knots = vec![0.0, 0.0, 0.0, 0.0, 1.0 / 3.0, 2.0 / 3.0, 1.0, 1.0, 1.0, 1.0];
        let row = |y: f64| Curve::Spline {
            knots: knots.clone(),
            points: (0..6)
                .map(|i| [f64::from(i) * 2.0, y, f64::from(i % 2)])
                .collect(),
        };
        ruled(&row(0.0), &row(5.0), false).unwrap()
    }

    #[test]
    fn moving_one_cv_changes_only_its_local_span() {
        let s = long_sheet();
        let net = control_net(&s).unwrap();
        // the direction along the curves has six points; the first of them reaches only the
        // first third of it
        let (along_u, first) = (net.rows == 6, (0, 0));
        let moved = move_cvs(&s, &[(first, [0.0, 0.0, 3.0])]).unwrap();
        let after = control_net(&moved).unwrap();
        assert_eq!((after.rows, after.cols), (net.rows, net.cols));
        assert_eq!(after.points[0], [0.0, 0.0, 3.0]);
        assert_eq!(&after.points[1..], &net.points[1..]);
        for i in 0..=20 {
            for j in 0..=20 {
                let (a, b) = (f64::from(i) / 20.0, f64::from(j) / 20.0);
                let along = if along_u { a } else { b };
                let (p, q) = (at(&s, a, b), at(&moved, a, b));
                if along >= 1.0 / 3.0 {
                    assert!(
                        p.iter().zip(q).all(|(x, y)| (x - y).abs() < 1e-12),
                        "moved outside its span at ({a}, {b}): {p:?} and {q:?}"
                    );
                }
            }
        }
        // the moved point's span did move
        let (a, b) = if along_u { (0.05, 0.0) } else { (0.0, 0.05) };
        assert_ne!(at(&s, a, b), at(&moved, a, b));
        // bad moves
        assert_eq!(
            move_cvs(&s, &[((net.rows, 0), [0.0; 3])]),
            Err(Error::Argument)
        );
        assert_eq!(
            move_cvs(&s, &[((0, 0), [f64::NAN, 0.0, 0.0])]),
            Err(Error::Argument)
        );
    }

    #[test]
    fn a_row_move_moves_exactly_that_row() {
        let s = long_sheet();
        let net = control_net(&s).unwrap();
        let delta = [0.0, 0.0, 1.0];
        let last = net.rows - 1;
        for falloff in [
            None,
            Some(Falloff {
                radius: 0,
                shape: Shape::Smooth,
            }),
        ] {
            let moved = move_net(&s, &Picks::Rows(vec![last]), delta, falloff).unwrap();
            let after = control_net(&moved).unwrap();
            assert_eq!((after.rows, after.cols), (net.rows, net.cols));
            for (n, (p, q)) in net.points.iter().zip(&after.points).enumerate() {
                if n / net.cols == last {
                    assert_eq!(*q, [p[0], p[1], p[2] + 1.0], "point {n}");
                } else {
                    assert_eq!(p, q, "point {n}");
                }
            }
        }
        // a column the same way
        let moved = move_net(&s, &Picks::Columns(vec![0]), delta, None).unwrap();
        let after = control_net(&moved).unwrap();
        for (n, (p, q)) in net.points.iter().zip(&after.points).enumerate() {
            if n % net.cols == 0 {
                assert_eq!(*q, [p[0], p[1], p[2] + 1.0], "point {n}");
            } else {
                assert_eq!(p, q, "point {n}");
            }
        }
    }

    #[test]
    fn falloff_weights_are_one_at_the_pick_zero_past_the_radius_and_monotone() {
        assert_eq!(falloff_weight(None, 0), 1.0);
        assert_eq!(falloff_weight(None, 1), 0.0);
        for shape in [Shape::Linear, Shape::Smooth] {
            let f = Some(Falloff { radius: 3, shape });
            let w: Vec<f64> = (0..8).map(|d| falloff_weight(f, d)).collect();
            assert_eq!(w[0], 1.0, "{shape:?}");
            assert!(
                w[1..=3].iter().all(|&x| x > 0.0 && x < 1.0),
                "{shape:?}: {w:?}"
            );
            assert!(w[4..].iter().all(|&x| x == 0.0), "{shape:?}: {w:?}");
            assert!(
                w.windows(2).all(|p| p[1] < p[0] || p[1] == 0.0),
                "{shape:?}: {w:?}"
            );
            // the table: a point pick's distance is its square ring on the net
            let table = net_weights(9, 7, &Picks::Cvs(vec![(4, 3)]), f).unwrap();
            assert_eq!(table.len(), 63);
            for i in 0..9_usize {
                for j in 0..7_usize {
                    let d = i.abs_diff(4).max(j.abs_diff(3));
                    assert_eq!(table[i * 7 + j], w[d], "{shape:?} at ({i}, {j})");
                }
            }
        }
        // the smooth shape is flat at the pick: it falls less over the first step
        let (linear, smooth) = (
            falloff_weight(
                Some(Falloff {
                    radius: 3,
                    shape: Shape::Linear,
                }),
                1,
            ),
            falloff_weight(
                Some(Falloff {
                    radius: 3,
                    shape: Shape::Smooth,
                }),
                1,
            ),
        );
        assert!(smooth > linear, "{smooth} {linear}");
        // rows and columns by their one index
        let rows = net_weights(
            5,
            3,
            &Picks::Rows(vec![0]),
            Some(Falloff {
                radius: 1,
                shape: Shape::Linear,
            }),
        )
        .unwrap();
        assert_eq!(
            rows,
            vec![1.0, 1.0, 1.0, 0.5, 0.5, 0.5, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]
        );
        // bad picks
        assert_eq!(
            net_weights(5, 3, &Picks::Rows(vec![]), None),
            Err(Error::Argument)
        );
        assert_eq!(
            net_weights(5, 3, &Picks::Rows(vec![5]), None),
            Err(Error::Argument)
        );
        assert_eq!(
            net_weights(5, 3, &Picks::Columns(vec![3]), None),
            Err(Error::Argument)
        );
        assert_eq!(
            net_weights(5, 3, &Picks::Cvs(vec![(0, 3)]), None),
            Err(Error::Argument)
        );
        assert_eq!(
            net_weights(0, 3, &Picks::Rows(vec![0]), None),
            Err(Error::Argument)
        );
    }

    #[test]
    fn a_soft_move_moves_each_point_by_its_weight() {
        let s = bicubic();
        let net = control_net(&s).unwrap();
        let f = Some(Falloff {
            radius: 1,
            shape: Shape::Linear,
        });
        let picks = Picks::Cvs(vec![(1, 1)]);
        let moved = move_net(&s, &picks, [0.0, 0.0, 2.0], f).unwrap();
        let after = control_net(&moved).unwrap();
        let weights = net_weights(net.rows, net.cols, &picks, f).unwrap();
        for (n, ((p, q), w)) in net
            .points
            .iter()
            .zip(&after.points)
            .zip(&weights)
            .enumerate()
        {
            assert_eq!((q[0], q[1]), (p[0], p[1]), "point {n}");
            assert!(
                (q[2] - (p[2] + 2.0 * w)).abs() <= 1e-15 * (1.0 + p[2].abs()),
                "point {n}: {p:?} to {q:?}, weight {w}"
            );
        }
        // the pick by the whole delta, its ring by half, the rest not at all
        assert_eq!(weights[5], 1.0);
        assert_eq!(weights[0], 0.5);
        assert_eq!(weights[3 * 4 + 3], 0.0);
        assert_eq!(after.points[15], net.points[15]);
        // bad moves
        assert_eq!(
            move_net(&s, &picks, [f64::NAN, 0.0, 0.0], f),
            Err(Error::Argument)
        );
        assert_eq!(
            move_net(&s, &Picks::Cvs(vec![(4, 0)]), [0.0; 3], f),
            Err(Error::Argument)
        );
    }

    /// The Coons sheet of four bent cubic Bézier sides: a bicubic Bézier patch.
    fn bicubic() -> Brep {
        let side = |points: [[f64; 3]; 4]| Curve::Spline {
            knots: vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
            points: points.to_vec(),
        };
        crate::surface::boundary(&[
            side([
                [0.0, 0.0, 0.0],
                [3.0, 0.0, 2.0],
                [6.0, 0.0, -1.0],
                [9.0, 0.0, 0.0],
            ]),
            side([
                [9.0, 0.0, 0.0],
                [9.0, 3.0, 1.0],
                [9.0, 6.0, -2.0],
                [9.0, 9.0, 0.0],
            ]),
            side([
                [9.0, 9.0, 0.0],
                [6.0, 9.0, 2.0],
                [3.0, 9.0, 1.0],
                [0.0, 9.0, 0.0],
            ]),
            side([
                [0.0, 9.0, 0.0],
                [0.0, 6.0, -1.0],
                [0.0, 3.0, 2.0],
                [0.0, 0.0, 0.0],
            ]),
        ])
        .unwrap()
    }

    #[test]
    fn a_bicubic_rebuilt_into_its_own_space_is_itself() {
        let s = bicubic();
        let net = control_net(&s).unwrap();
        assert_eq!((net.rows, net.cols), (4, 4), "{net:?}");
        let (r, bound) = rebuild(&s, 3, 3, 1, 1, 1e-9).unwrap();
        assert!(bound < 1e-9, "{bound}");
        for i in 0..=10 {
            for j in 0..=10 {
                let (a, b) = (f64::from(i) / 10.0, f64::from(j) / 10.0);
                let (p, q) = (at(&s, a, b), at(&r, a, b));
                assert!(p.iter().zip(q).all(|(x, y)| (x - y).abs() <= bound));
            }
        }
    }

    #[test]
    fn a_rebuild_past_the_tolerance_is_refused_with_its_bound() {
        let s = bicubic();
        // the bent patch is no bilinear one
        assert!(matches!(
            rebuild(&s, 1, 1, 2, 2, 1e-6),
            Err(Error::PastTolerance { bound }) if bound > 1e-6
        ));
        // and a looser tolerance takes the same fit
        let (_, bound) = rebuild(&s, 2, 2, 2, 2, 100.0).unwrap();
        assert!(bound > 0.0 && bound <= 100.0);
        // bad arguments
        assert_eq!(rebuild(&s, 0, 3, 1, 1, 1.0), Err(Error::Argument));
        assert_eq!(rebuild(&s, 3, 3, 0, 1, 1.0), Err(Error::Argument));
        assert_eq!(rebuild(&s, 1, 1, 1, 1, 1.0), Err(Error::Argument));
        assert_eq!(rebuild(&s, 3, 3, 1, 1, f64::NAN), Err(Error::Argument));
    }

    #[test]
    fn a_surface_on_unclamped_knots_is_not_sampled() {
        // the bicubic's u knots made unclamped on the same domain [0, 1]: its face, box and
        // sides unchanged, so it reads as untrimmed, but its ends are no clamped ends
        let mut s = bicubic();
        let Surface::Spline { u_knots, .. } = &mut s.faces[0].surface else {
            panic!("a spline sheet")
        };
        *u_knots = vec![-3.0, -2.0, -1.0, 0.0, 1.0, 2.0, 3.0, 4.0];
        assert!(control_net(&s).is_ok());
        assert_eq!(rebuild(&s, 3, 3, 1, 1, 1.0), Err(Error::Argument));
    }

    #[test]
    fn a_record_of_other_faces_or_a_trimmed_face_is_refused() {
        let mut two = sheet();
        let face = two.faces[0].clone();
        two.faces.push(face);
        assert_eq!(control_net(&two), Err(Error::Argument));
        let mut smaller = sheet();
        smaller.faces[0].domain[0][1] *= 0.5;
        assert_eq!(
            control_net(&smaller),
            Err(Error::Unsupported("a trimmed face"))
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
