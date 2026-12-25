
    use super::*;
    use crate::surface::ruled;
    use solidcore::nurbs::knots::Side;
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
        assert_eq!(rebuild(&s, 3, 3, 1, 1, f64::NAN), Err(Error::Argument));
        assert_eq!(
            rebuild(&s, 3, 3, 4094, 1, 1.0),
            Err(Error::Argument),
            "4097 points"
        );
    }

    /// The bilinear patch of one span each way (two control points each way, the least a
    /// B-spline has) is a rebuild like any other: it runs through the corners and is refused
    /// only by its bound.
    #[test]
    fn a_one_span_bilinear_rebuild_runs_through_the_corners() {
        let s = bicubic();
        assert!(matches!(
            rebuild(&s, 1, 1, 1, 1, 1e-6),
            Err(Error::PastTolerance { bound }) if bound > 1e-6
        ));
        let (r, bound) = rebuild(&s, 1, 1, 1, 1, 100.0).unwrap();
        let net = control_net(&r).unwrap();
        assert_eq!((net.rows, net.cols), (2, 2));
        for (u, v) in [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)] {
            let (p, q) = (at(&s, u, v), at(&r, u, v));
            assert!(
                p.iter().zip(q).all(|(x, y)| (x - y).abs() <= 1e-12),
                "{p:?} {q:?}"
            );
        }
        assert!(bound > 0.0);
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

    /// [`sheet`] with the pcurve on one side of its box moved `by` into the box.
    fn inside(by: f64) -> Brep {
        let mut s = sheet();
        let face = &mut s.faces[0];
        let [[u0, _], [v0, _]] = face.domain;
        let Loop::Edges { edges } = &mut face.loops[0] else {
            panic!("a sheet's loop of edges")
        };
        let mut moved = 0;
        for used in edges {
            let Curve2::Spline { points, .. } = &mut used.pcurve else {
                panic!("a spline pcurve")
            };
            for (k, at) in [(0, u0), (1, v0)] {
                if moved == 0 && points.iter().all(|p| p.get(k) == Some(&at)) {
                    for p in points.iter_mut() {
                        p[k] += by;
                    }
                    moved += 1;
                }
            }
        }
        assert_eq!(moved, 1);
        s
    }

    /// An edge fitted on its own lies a fit's accuracy off its surface's side, here 2 x 10⁻⁸ of
    /// a box of [0, 1] on a patch a few mm across, which is no trim: the face reads as untrimmed
    /// and its net as the exact sheet's. A boundary 10⁻³ inside is a trim.
    #[test]
    fn a_boundary_a_fit_off_a_side_is_no_trim() {
        let fitted = inside(2e-8);
        assert!(!face_surface_net(&fitted, 0, 1000).unwrap().trimmed);
        assert_eq!(control_net(&fitted), control_net(&sheet()));
        let cut = inside(1e-3);
        assert!(face_surface_net(&cut, 0, 1000).unwrap().trimmed);
        assert_eq!(control_net(&cut), Err(Error::Unsupported("a trimmed face")));
    }

    /// A ruled sheet between two cubic Béziers reads as a 4 by 2 net (or 2 by 4: the kernel
    /// picks which way u runs): degree 3 along the curves on the knots 0, 0, 0, 0, 1, 1, 1, 1
    /// and degree 1 across them on 0, 0, 1, 1, both clamped, neither periodic, on the box
    /// [0, 1] x [0, 1]; one face, untrimmed, polynomial, used by its shell.
    #[test]
    fn a_ruled_sheets_face_net_reports_its_knots_and_degrees() {
        let s = sheet();
        let read = face_surface_net(&s, 0, 1000).unwrap();
        let net = &read.net;
        let along_u = net.rows == 4;
        assert_eq!(
            (net.rows, net.cols),
            if along_u { (4, 2) } else { (2, 4) },
            "{net:?}"
        );
        let (cubic, linear) = (
            vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
            vec![0.0, 0.0, 1.0, 1.0],
        );
        if along_u {
            assert_eq!(net.degree, [3, 1]);
            assert_eq!(net.knots, [cubic, linear]);
        } else {
            assert_eq!(net.degree, [1, 3]);
            assert_eq!(net.knots, [linear, cubic]);
        }
        assert_eq!(net.clamped, [true, true]);
        assert_eq!(net.periodic, [false, false]);
        assert_eq!(net.domain, [[0.0, 1.0], [0.0, 1.0]]);
        assert!(net.weights.is_empty() && net.ties.is_empty(), "{net:?}");
        assert!(!read.rational && !read.trimmed, "{read:?}");
        assert!(read.same_sense.is_some(), "its shell uses it");
        // the same net the edits read
        let edit = control_net(&s).unwrap();
        assert_eq!(*net, edit);
    }

    /// A trimmed face's net reads (its whole surface's), flagged trimmed; a face on a plane is
    /// refused by its kind, a net past the cap by its size, a face past the list by its index;
    /// a surface on periodic knots says so.
    #[test]
    fn a_face_net_reads_trimmed_faces_and_refuses_by_kind_and_size() {
        let mut smaller = sheet();
        smaller.faces[0].domain[0][1] *= 0.5;
        let read = face_surface_net(&smaller, 0, 1000).unwrap();
        assert!(read.trimmed);
        assert_eq!(read.edit_refusal(), Some(NetRefusal::Trimmed));
        assert_eq!(
            face_surface_net(&sheet(), 0, 1000).unwrap().edit_refusal(),
            None
        );
        assert_eq!(read.net, face_surface_net(&sheet(), 0, 1000).unwrap().net);
        assert_eq!(
            face_surface_net(&sheet(), 0, 7),
            Err(NetRefusal::TooLarge { count: 8, max: 7 })
        );
        assert_eq!(
            face_surface_net(&sheet(), 1, 1000),
            Err(NetRefusal::NoFace { face: 1, faces: 1 })
        );
        let cube = crate::make_box([0.0; 3], [1.0, 2.0, 3.0])
            .unwrap()
            .to_record()
            .unwrap()
            .0;
        assert_eq!(
            face_surface_net(&cube, 0, 1000),
            Err(NetRefusal::NotSpline { kind: "plane" })
        );
        let mut unclamped = bicubic();
        let Surface::Spline { u_knots, .. } = &mut unclamped.faces[0].surface else {
            panic!("a spline sheet")
        };
        *u_knots = vec![-3.0, -2.0, -1.0, 0.0, 1.0, 2.0, 3.0, 4.0];
        let read = face_surface_net(&unclamped, 0, 1000).unwrap();
        assert_eq!(read.edit_refusal(), Some(NetRefusal::Periodic));
        let net = read.net;
        assert_eq!(
            (net.clamped, net.periodic, net.domain),
            ([false, true], [true, false], [[0.0, 1.0], [0.0, 1.0]])
        );
    }

    /// The bicubic's net with the knot 0.5 inserted once along u (Boehm's insertion into a
    /// cubic Bézier: every new point halfway between two old ones, *The NURBS Book* §5.2):
    /// five rows on the u knots 0, 0, 0, 0, 0.5, 1, 1, 1, 1, the same surface exactly.
    fn bicubic_refined() -> Brep {
        let mut s = bicubic();
        let Surface::Spline {
            u_knots, points, ..
        } = &mut s.faces[0].surface
        else {
            panic!("a spline sheet")
        };
        let half = |a: [f64; 3], b: [f64; 3]| {
            [
                0.5 * (a[0] + b[0]),
                0.5 * (a[1] + b[1]),
                0.5 * (a[2] + b[2]),
            ]
        };
        let p = points.clone();
        let cols = p[0].len();
        let row = |f: &dyn Fn(usize) -> [f64; 3]| (0..cols).map(f).collect::<Vec<[f64; 3]>>();
        *points = vec![
            row(&|j| p[0][j]),
            row(&|j| half(p[0][j], p[1][j])),
            row(&|j| half(p[1][j], p[2][j])),
            row(&|j| half(p[2][j], p[3][j])),
            row(&|j| p[3][j]),
        ];
        *u_knots = vec![0.0, 0.0, 0.0, 0.0, 0.5, 1.0, 1.0, 1.0, 1.0];
        s
    }

    /// A smooth net has nothing to say: no near points, no creases, no knot to remove (the
    /// bicubic has none inside).
    #[test]
    fn a_smooth_bicubic_checks_clean() {
        let check = face_net_check(&bicubic(), 0, 1000, 0.2).unwrap();
        assert!(
            check.findings.near.is_empty() && check.findings.creases.is_empty(),
            "{check:?}"
        );
        assert_eq!(check.knots, KnotCheck::NoneRemovable);
        assert!(check.findings.spacing > 0.0);
    }

    /// The bicubic with a knot inserted is over-specified: the kernel removes the inserted knot
    /// again, back to 4 by 4 points, within rounding of the surface (its certified bound), and
    /// at either preset tolerance.
    #[test]
    fn an_inserted_knot_is_removable_within_the_tolerance() {
        let s = bicubic_refined();
        let read = face_surface_net(&s, 0, 1000).unwrap();
        assert_eq!((read.net.rows, read.net.cols), (5, 4));
        assert!(!read.trimmed, "{read:?}");
        for tol in [0.2, 0.05] {
            let check = face_net_check(&s, 0, 1000, tol).unwrap();
            let KnotCheck::Removable {
                removed,
                count,
                bound,
            } = check.knots
            else {
                panic!("removable at {tol}: {check:?}")
            };
            assert_eq!(count, [4, 4]);
            assert_eq!(
                removed,
                [
                    vec![RemovedKnot {
                        value: 0.5,
                        times: 1
                    }],
                    vec![]
                ]
            );
            assert!((0.0..1e-9).contains(&bound), "{bound}");
        }
        // a tolerance that is no positive number checks no knots, and says so
        for tol in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            assert_eq!(
                face_net_check(&s, 0, 1000, tol).unwrap().knots,
                KnotCheck::Skipped(KnotSkip::Tolerance)
            );
        }
        // refusals as the net's read
        assert_eq!(
            face_net_check(&s, 0, 19, 0.2),
            Err(NetRefusal::TooLarge { count: 20, max: 19 })
        );
        assert_eq!(
            face_net_check(&s, 3, 1000, 0.2),
            Err(NetRefusal::NoFace { face: 3, faces: 1 })
        );
    }

    /// A knot whose removal moves the surface past the tolerance stays: the bent bicubic refined
    /// and then one inner point moved by 1 is no longer a cubic Bézier within 0.05.
    #[test]
    fn a_needed_knot_is_not_removable() {
        let mut s = bicubic_refined();
        let Surface::Spline { points, .. } = &mut s.faces[0].surface else {
            panic!("a spline sheet")
        };
        points[2][1][2] += 1.0;
        let check = face_net_check(&s, 0, 1000, 0.05).unwrap();
        assert_eq!(check.knots, KnotCheck::NoneRemovable, "{check:?}");
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
