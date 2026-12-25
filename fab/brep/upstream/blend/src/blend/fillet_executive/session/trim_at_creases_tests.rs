
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]

    use super::*;
    use crate::nurbs::crv_basic::Curve as NlCurve;
    use crate::nurbs::math::{CPoint, NOW};

    /// The trim tolerance the end-construction tests pass.
    const TOL: f64 = 1e-6;

    /// The control points of `c` (a B-spline), each with its weight.
    fn control_polygon(c: &BSplineCurve) -> Vec<(Point3, f64)> {
        (0..c.number_control_points().unwrap())
            .map(|i| {
                c.control_point(ControlPointForm::EuclideanRational, i)
                    .unwrap()
            })
            .collect()
    }

    /// A certificate that `piece` is `before` with only its end control points moved: the
    /// same degree and knots, every control point and weight bit-identical but the first
    /// (where `q0` is given) and the last (where `q1` is), each of which is its meet (moved
    /// by `q - old`), its weight unchanged. A moved point is stored homogeneous (`q w`) and
    /// read back divided by `w`: equal to `q` but for that product's and quotient's
    /// rounding, 2 ulps of each coordinate (exact where `w = 1`).
    fn assert_only_ends_moved(
        before: &BSplineCurve,
        piece: &Curve,
        q0: Option<Point3>,
        q1: Option<Point3>,
    ) {
        let CurveKind::BSpline(after) = piece.kind() else {
            panic!("a B-spline piece: {:?}", piece.kind());
        };
        let (nb, na) = (before.nurb_ref().unwrap(), after.nurb_ref().unwrap());
        assert_eq!(na.degree(), nb.degree(), "the degree");
        assert_eq!(na.knots(), nb.knots(), "the knots");
        let (pb, pa) = (control_polygon(before), control_polygon(after));
        assert_eq!(pa.len(), pb.len(), "the control points' count");
        let last = pb.len() - 1;
        for (i, (&(b, wb), &(a, wa))) in pb.iter().zip(&pa).enumerate() {
            assert_eq!(wa, wb, "control point {i}'s weight");
            let want = match (i, q0, q1) {
                (0, Some(q), _) => q,
                (i, _, Some(q)) if i == last => q,
                _ => b,
            };
            if want == b {
                assert_eq!(a, b, "control point {i} unmoved");
            } else {
                for (x, y) in [(a.x, want.x), (a.y, want.y), (a.z, want.z)] {
                    let ulps = 2.0 * f64::EPSILON * y.abs().max(f64::MIN_POSITIVE);
                    assert!(
                        (x - y).abs() <= ulps,
                        "control point {i}: {a:?} on its meet {want:?}"
                    );
                }
                if wa == 1.0 {
                    assert_eq!(a, want, "control point {i}: exact at weight 1");
                }
            }
        }
    }

    /// y = 60 t²(t - 1/2)²(t - 1)² vanishes with its derivative at all three
    /// line samples. The seam bows more than 0.13 away at the quarter point.
    #[test]
    fn a_seam_tangent_to_its_chord_at_all_three_samples_is_still_curved() {
        let k = Kernel::default();
        let seam = |h: f64| {
            let points = [0., 0., h, -1.5 * h, h, 0., 0.]
                .into_iter()
                .enumerate()
                .map(|(i, y)| CPoint::new(i as f64, y, 0., NOW))
                .collect();
            let knots = [vec![0.; 7], vec![1.; 7]].concat();
            Curve::from(BSplineCurve::from_nurb(
                NlCurve::new(points, 6, knots).unwrap(),
                3,
                false,
            ))
        };
        let bowed = seam(1.);
        let interval = bowed.natural_interval();
        assert!(bowed.evaluate_point(&k, 0.25).unwrap().y > 0.13);
        assert!(straight_seam(&k, &bowed, &interval, TOL).unwrap().is_none());
        assert!(straight_seam(&k, &seam(0.), &interval, TOL)
            .unwrap()
            .is_some());
    }

    /// A cubic S through (0, 0, 0) and (3, 0, 0) that crosses its chord at its middle:
    /// its ends and midpoint lie on the line, its quarter points `0.2887 h` off it.
    fn s_curve(h: f64) -> Curve {
        Curve::from(BSplineCurve::from_nurb(
            NlCurve::new(
                vec![
                    CPoint::new(0.0, 0.0, 0.0, NOW),
                    CPoint::new(1.0, h, 0.0, NOW),
                    CPoint::new(2.0, -h, 0.0, NOW),
                    CPoint::new(3.0, 0.0, 0.0, NOW),
                ],
                3,
                vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
            )
            .unwrap(),
            3,
            false,
        ))
    }

    /// The bound the move's gate compares with `tol` (`distance_to_line_bound`, plus
    /// `straight_ends` for the edge) is over the whole curve, not samples: a crease that
    /// meets the edge's line at its ends and middle but bows off it between is not within
    /// `tol`, and is not taken as a straight edge.
    #[test]
    fn a_crease_on_the_line_at_three_points_but_bowed_between_is_not_moved_onto_it() {
        let k = Kernel::default();
        let (h, tol) = (2e-4, 4e-5);
        let c = s_curve(h);
        let (a, b) = (Point3::new(0.0, 0.0, 0.0), Point3::new(3.0, 0.0, 0.0));
        for t in [0.0, 0.5, 1.0] {
            let p = c.evaluate_point(&k, t).unwrap();
            assert!(p.y.abs() <= 1e-15, "t {t}: {p:?} on the line");
        }
        // the true deviation, at t = 1/2 -+ sqrt(3)/6: h / (2 sqrt 3) = 0.2887 h
        let worst = (0..=1000)
            .map(|i| c.evaluate_point(&k, f64::from(i) / 1000.0).unwrap().y.abs())
            .fold(0.0_f64, f64::max);
        assert!(worst > tol, "the S bows {worst} off the line, past tol");
        let bound = distance_to_line_bound(&c, a, b).unwrap();
        assert!(
            bound >= worst,
            "bound {bound} encloses the deviation {worst}"
        );
        assert!(bound > tol, "the gate refuses: bound {bound} > tol {tol}");
        // and the S is not taken as a straight edge
        assert!(straight_ends(&k, &c).unwrap().is_none());
    }

    /// A crease that crosses the top of a box at a corner vertex ends its run at that vertex,
    /// which names no edge. The seam events still carry each edge of the top that meets the
    /// vertex, at the vertex's parameter on it, so the tangent-edge refusal sees the
    /// crossing; the vertical edge there bounds the two side faces only and is no event.
    #[test]
    fn a_crease_through_a_vertex_gives_a_seam_event_for_each_face_edge_there() {
        use crate::primitive::api_primitives::create_box;
        let mut k = Kernel::default();
        let mut b = create_box(&mut k, Point3::ZERO, 40.0, 20.0, 10.0).unwrap();
        let corner = Point3::new(40.0, 20.0, 10.0);
        let v = b
            .vertices()
            .ids()
            .find(|&v| b.vertex(v).unwrap().point.distance(corner) < 1e-9)
            .unwrap();
        // the top: the face at the corner whose two edges there both lie at z = 10
        let top = edge_faces_at(&b, v)
            .into_iter()
            .find(|&f| {
                let es = vertex::edges(&b, v, Some(f)).unwrap();
                es.len() == 2
                    && es.iter().all(|&e| {
                        let other = edge::other_vertex(&b, e, Some(v)).unwrap().unwrap();
                        (b.vertex(other).unwrap().point.z - 10.0).abs() < 1e-9
                    })
            })
            .unwrap();
        // in the plane of the top, from inside it through the corner and on past it
        let crease: Curve = Line::from_points(
            Point3::new(30.0, 10.0, 10.0),
            Point3::new(50.0, 30.0, 10.0),
            3,
        )
        .into();
        let (mut in_face, mut along) = (Vec::new(), Vec::new());
        let events =
            pieces_in_face_to_ends(&k, &crease, &mut b, top, TOL, &mut in_face, &mut along)
                .unwrap();
        let of_top = vertex::edges(&b, v, Some(top)).unwrap();
        for e in vertex::edges(&b, v, None).unwrap() {
            let range = edge::interval(&b, e).unwrap();
            let at = if edge::start_vertex(&b, e).unwrap() == Some(v) {
                range.min()
            } else {
                range.max()
            };
            assert_eq!(
                events.contains(&(e, at)),
                of_top.contains(&e),
                "edge {e:?} at the corner, parameter {at}, is a seam event exactly when it \
                 bounds the top: {events:?}"
            );
        }
    }

    /// The faces the edges at `v` lie on.
    fn edge_faces_at(b: &Brep, v: crate::topology::VertexId) -> Vec<FaceId> {
        let mut out = Vec::new();
        for e in vertex::edges(b, v, None).unwrap() {
            for f in edge::faces(b, e, None).unwrap() {
                if !out.contains(&f) {
                    out.push(f);
                }
            }
        }
        out
    }

    /// #17016, #2385: a crease that leaves the top of a cylinder through the vertex where its
    /// seam starts ends its run at that vertex, which names no edge. The seam, an edge of
    /// the side face only (tangent to itself all along), touches the top at that vertex
    /// alone and separates no face from the top: the crease leaves the top there across the
    /// top's own circle, which is sharp, so it is not refused. (Judging the seam refused
    /// #2385's disc, whose crease runs along the bottom edge through the seam's foot.)
    #[test]
    fn a_crease_through_a_seam_vertex_crosses_only_the_face_edges_there() {
        use crate::primitive::api_primitives::create_cylinder;
        let mut k = Kernel::default();
        let mut b = create_cylinder(&mut k, Point3::ZERO, 10.0, 20.0).unwrap();
        // the vertex of the top circle: the end of the seam at z = 20
        let v = b
            .vertices()
            .ids()
            .find(|&v| (b.vertex(v).unwrap().point.z - 20.0).abs() < 1e-9)
            .unwrap();
        let at = b.vertex(v).unwrap().point;
        let (mut seam, mut circle) = (None, None);
        for e in vertex::edges(&b, v, None).unwrap() {
            if edge::other_vertex(&b, e, Some(v)).unwrap() == Some(v) {
                circle = Some(e);
            } else {
                seam = Some(e);
            }
        }
        let (seam, circle) = (seam.unwrap(), circle.unwrap());
        let side = edge::faces(&b, seam, None).unwrap();
        assert!(side.iter().all(|&g| g == side[0]), "the seam has one face");
        let side = side[0];
        let top = edge::faces(&b, circle, None)
            .unwrap()
            .into_iter()
            .find(|&g| g != side)
            .unwrap();
        // in the plane of the top, from its centre out through the vertex and on past it
        let centre = Point3::new(0.0, 0.0, 20.0);
        let crease: Curve = Line::from_points(centre, centre + (at - centre) * 2.0, 3).into();
        let (mut in_face, mut along) = (Vec::new(), Vec::new());
        let events =
            pieces_in_face_to_ends(&k, &crease, &mut b, top, TOL, &mut in_face, &mut along)
                .unwrap();
        // the circle is an event at the vertex's parameter on it; the seam is none
        let range = edge::interval(&b, circle).unwrap();
        assert!(events.contains(&(circle, range.min())), "{events:?}");
        assert!(events.iter().all(|&(e, _)| e != seam), "{events:?}");
        // the fillet's default tangency, 10 degrees (`edge_refusals::DEFAULT_TANGENCY`): the
        // circle is sharp at 90 degrees, so any budget below that decides the same
        let tangency = 10.0 * (crate::math::PI / 180.0);
        let rolled_supports = BTreeSet::from([side]);
        let refused = crease_across_tangent_edge(
            &k,
            &mut b,
            top,
            &events,
            &rolled_supports,
            tangency,
            tangency,
        )
        .unwrap();
        assert!(refused.is_none(), "the circle at the vertex is sharp");
    }

    /// The leftover check refuses what a move left off and passes a body that holds
    /// together: the trim's `BadMerge` refusal (#17704) is this `true`.
    #[test]
    fn a_move_s_leftovers_are_found_on_the_geometry() {
        use crate::primitive::api_primitives::{create_box, create_cylinder};
        let mut k = Kernel::default();
        let tol = 4e-5;

        // a box's vertex: every edge at it runs through it
        let mut b = create_box(&mut k, Point3::ZERO, 40.0, 20.0, 10.0).unwrap();
        let v = b.vertices().ids().next().unwrap();
        let mut moves = MovedEdges {
            vertices: vec![v],
            ..MovedEdges::default()
        };
        assert!(!move_leftovers_kept(&k, &b, &moves, tol).unwrap());
        // the vertex moved 1e-6 off its edges (far past `tol * 1e-6`): refused
        b.vertex_mut(v).unwrap().point.x += 1e-6;
        assert!(move_leftovers_kept(&k, &b, &moves, tol).unwrap());

        // a box's edge taken as a crease piece: it lies on both its planes
        let b = create_box(&mut k, Point3::ZERO, 40.0, 20.0, 10.0).unwrap();
        let e = b.edges().ids().next().unwrap();
        moves = MovedEdges {
            pieces: vec![edge_curve(&k, &b, e).unwrap()],
            ..MovedEdges::default()
        };
        assert!(!move_leftovers_kept(&k, &b, &moves, tol).unwrap());

        // a cylinder's rim taken as a crease piece: the rim bounds the curved side, whose
        // distance no plane bound encloses: refused
        let c = create_cylinder(&mut k, Point3::ZERO, 5.0, 10.0).unwrap();
        let rim = c
            .edges()
            .ids()
            .find(|&e| {
                edge::faces(&c, e, None).unwrap().iter().any(|&g| {
                    let surface = face::p2::surface(&c, g).unwrap().unwrap();
                    plane_of(&k, surface).unwrap().is_none()
                }) && edge::faces(&c, e, None).unwrap().iter().any(|&g| {
                    let surface = face::p2::surface(&c, g).unwrap().unwrap();
                    plane_of(&k, surface).unwrap().is_some()
                })
            })
            .expect("a rim between a cap and the side");
        let moves = MovedEdges {
            pieces: vec![edge_curve(&k, &c, rim).unwrap()],
            ..MovedEdges::default()
        };
        assert!(move_leftovers_kept(&k, &c, &moves, tol).unwrap());
    }

    /// A polynomial B-spline of degree 2 through `pts` over `knots` (`pts.len() + 3`).
    fn quadratic(pts: &[(f64, f64, f64)], knots: Vec<f64>) -> Curve {
        Curve::from(BSplineCurve::from_nurb(
            NlCurve::new(
                pts.iter()
                    .map(|&(x, y, z)| CPoint::new(x, y, z, NOW))
                    .collect(),
                2,
                knots,
            )
            .unwrap(),
            3,
            false,
        ))
    }

    /// The ends of `c` over its natural interval.
    fn ends(k: &Kernel, c: &Curve) -> (Point3, Point3) {
        let ivl = c.natural_interval();
        (
            c.evaluate_point(k, ivl.min()).unwrap(),
            c.evaluate_point(k, ivl.max()).unwrap(),
        )
    }

    /// #17673 review: a line crease ends exactly on both its meets, as a line. Before, a
    /// piece that was no B-spline kept both its classified ends, short of the meets.
    #[test]
    fn a_line_crease_piece_ends_on_both_its_meets() {
        let k = Kernel::default();
        let mut line = Line::from_points(Point3::ZERO, Point3::new(10.0, 0.0, 0.0), 3);
        line.make_nurb().unwrap();
        let crease = Curve::from(line);
        let ivl = crease.natural_interval();
        let (q0, q1) = (
            Point3::new(-2e-6, 3e-7, 0.0),
            Point3::new(10.0 + 4e-6, -1e-7, 0.0),
        );
        let piece = piece_ending_at(
            &k,
            &crease,
            (ivl.min(), Some(q0)),
            (ivl.max(), Some(q1)),
            TOL,
        )
        .unwrap();
        assert!(matches!(piece.kind(), CurveKind::Line(_)), "still a line");
        let (a, z) = ends(&k, &piece);
        assert!(a.distance(q0) <= 1e-15, "start {a:?} on its meet {q0:?}");
        assert!(z.distance(q1) <= 1e-14, "end {z:?} on its meet {q1:?}");
        // one meet only: the other end stays where it was
        let piece =
            piece_ending_at(&k, &crease, (ivl.min(), None), (ivl.max(), Some(q1)), TOL).unwrap();
        let (a, z) = ends(&k, &piece);
        assert_eq!(a, Point3::ZERO);
        assert!(z.distance(q1) <= 1e-14, "end {z:?} on its meet {q1:?}");
    }

    /// #17673 review: a circular arc's end is put on its meet through the arc's exact
    /// rational B-spline: the end lands on the meet, the start stays, and no point moves
    /// farther than the meet is from the end (the moved control point's rational basis
    /// function is at most 1); the arc away from its last span is the circle still.
    #[test]
    fn a_circle_crease_piece_ends_on_its_meet() {
        let k = Kernel::default();
        let (r, centre) = (5.0, Point3::new(1.0, 2.0, 3.0));
        let place = crate::geom::axis2_placement::Axis2Placement::new(centre, Vec3::X, Vec3::Y);
        let domain = crate::geom::extent1d::Extent1d::from_min_max(0.0, 270.0);
        let circle = crate::curve::ellipse::Ellipse::create_canonical_circle(
            &k,
            &place,
            r,
            Some(&domain),
            None,
        )
        .unwrap();
        let crease = Curve::from(circle);
        let ivl = crease.natural_interval();
        let (a0, z0) = ends(&k, &crease);
        let q = z0 + Vec3::new(3e-6, -2e-6, 1e-6);
        let piece =
            piece_ending_at(&k, &crease, (ivl.min(), None), (ivl.max(), Some(q)), TOL).unwrap();
        assert!(matches!(piece.kind(), CurveKind::BSpline(_)));
        // certificate: the circle's own exact NURB, only its last control point moved
        let before = clamped_spline(crease.b_spline_base().unwrap()).unwrap();
        assert_only_ends_moved(&before, &piece, None, Some(q));
        let (a, z) = ends(&k, &piece);
        assert!(a.distance(a0) <= 1e-14, "start {a:?} stays at {a0:?}");
        assert!(z.distance(q) <= 1e-14, "end {z:?} on its meet {q:?}");
        let moved = q.distance(z0);
        let pivl = piece.natural_interval();
        // where the last span starts: the last knot below the end
        let CurveKind::BSpline(spline) = piece.kind() else {
            panic!("a B-spline");
        };
        let last_span = *spline
            .nurb_ref()
            .unwrap()
            .knots()
            .iter()
            .rev()
            .find(|&&u| u < pivl.max())
            .unwrap();
        assert!(last_span > pivl.min(), "an arc of more than one span");
        for i in 0..=400 {
            let t = pivl.min() + (pivl.max() - pivl.min()) * f64::from(i) / 400.0;
            let p = piece.evaluate_point(&k, t).unwrap();
            let off = ((p - centre).length() - r).abs();
            assert!(off <= moved + 1e-12, "t {t}: {off} off the circle");
            if t <= last_span {
                assert!(
                    off <= 1e-12,
                    "t {t}: {off} off the circle before the last span"
                );
            }
        }
    }

    /// The largest distance between `c`'s end (`at_end`: the last; else the first) and its
    /// points within `1e-9` of its parameter range of it: a curve that runs on to its end
    /// point, not one whose end is a lone control point off its last span.
    fn end_gap(k: &Kernel, c: &Curve, at_end: bool) -> f64 {
        let ivl = c.natural_interval();
        let (t, inward) = if at_end {
            (ivl.max(), -1.0)
        } else {
            (ivl.min(), 1.0)
        };
        let end = c.evaluate_point(k, t).unwrap();
        (1..=10)
            .map(|i| {
                let s = t + inward * f64::from(i) * 1e-10 * (ivl.max() - ivl.min());
                c.evaluate_point(k, s).unwrap().distance(end)
            })
            .fold(0.0, f64::max)
    }

    /// #17673 review: a B-spline unclamped at both ends is a curve over its domain
    /// `[U_p, U_{m-p}]` (the kernel's evaluation gives the end control point at `U0` and
    /// `Um`, off the end spans, and fails inside the domain). The trim clamps it first
    /// ([`crease_as_clamped`]) and ends its pieces on the clamped curve: they end on both
    /// their meets and run on to them. The unclamped curve itself is refused, naming its
    /// first met end, never ended away from its classified end.
    #[test]
    fn an_unclamped_crease_is_clamped_first_and_its_piece_ends_on_its_meets() {
        let k = Kernel::default();
        let crease = quadratic(
            &[
                (0.0, 0.0, 0.0),
                (1.0, 2.0, 0.0),
                (3.0, 2.0, 1.0),
                (4.0, 0.0, 1.0),
            ],
            vec![0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0],
        );
        let ivl = crease.natural_interval();
        let CurveKind::BSpline(spline) = crease.kind() else {
            panic!("a B-spline");
        };
        assert!(!spline_clamped(spline).unwrap());
        // the clamped curve is the curve over its domain [U_p, U_{m-p}] = [2, 4]
        let clamped = crease_as_clamped(&crease).unwrap().into_owned();
        let CurveKind::BSpline(c) = clamped.kind() else {
            panic!("a B-spline");
        };
        assert!(spline_clamped(c).unwrap());
        let civl = clamped.natural_interval();
        assert_eq!((civl.min(), civl.max()), (2.0, 4.0));
        // the uniform quadratic's closed forms (the kernel cannot evaluate the unclamped
        // crease inside its domain): (P0+P1)/2, (P0+6P1+P2)/8, (P1+P2)/2, (P1+6P2+P3)/8,
        // (P2+P3)/2 at 2, 2.5, 3, 3.5, 4
        let pts = [
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(1.0, 2.0, 0.0),
            Point3::new(3.0, 2.0, 1.0),
            Point3::new(4.0, 0.0, 1.0),
        ];
        let half = |i: usize| (pts[i] + pts[i + 1]) * 0.5;
        let mid = |i: usize| (pts[i] + pts[i + 1] * 6.0 + pts[i + 2]) * 0.125;
        for (t, want) in [
            (2.0, half(0)),
            (2.5, mid(0)),
            (3.0, half(1)),
            (3.5, mid(1)),
            (4.0, half(2)),
        ] {
            let got = clamped.evaluate_point(&k, t).unwrap();
            assert!(
                got.distance(want) <= 1e-14,
                "t {t}: {got:?} against {want:?}"
            );
        }
        // meets near the domain's ends, classified on the clamped curve
        let (d0, d1) = (Vec3::new(2e-6, 1e-6, 0.0), Vec3::new(-1e-6, 0.0, 3e-6));
        let (q0, q1) = (half(0) + d0, half(2) + d1);
        let piece = piece_ending_at(
            &k,
            &clamped,
            (civl.min(), Some(q0)),
            (civl.max(), Some(q1)),
            TOL,
        )
        .unwrap();
        // certificate: the clamped curve, only its two end control points moved
        assert_only_ends_moved(c, &piece, Some(q0), Some(q1));
        let (a, z) = ends(&k, &piece);
        assert!(a.distance(q0) <= 1e-14, "start {a:?} on its meet {q0:?}");
        assert!(z.distance(q1) <= 1e-14, "end {z:?} on its meet {q1:?}");
        for at_end in [false, true] {
            let gap = end_gap(&k, &piece, at_end);
            assert!(gap <= 1e-8, "end {at_end}: the curve {gap} off its end");
        }
        // no point moves farther than the two meets' moves together
        for i in 0..=60 {
            let t = 2.0 + 2.0 * f64::from(i) / 60.0;
            let moved = piece
                .evaluate_point(&k, t)
                .unwrap()
                .distance(clamped.evaluate_point(&k, t).unwrap());
            assert!(
                moved <= d0.length() + d1.length() + 1e-14,
                "t {t}: moved {moved}"
            );
        }
        // the unclamped curve itself: refused at its start, never ended off its
        // classified ends
        let err = piece_ending_at(
            &k,
            &crease,
            (ivl.min(), Some(q0)),
            (ivl.max(), Some(q1)),
            TOL,
        )
        .expect_err("an unclamped piece's ends are not its classified ends");
        assert_eq!(
            err.blend_failure(),
            Some(&BlendFailure::CreasePieceEndUnbuildable {
                kind: "unclamped B-spline",
                at_end: false,
                t: ivl.min(),
            }),
            "{err:?}"
        );
    }

    /// #17673 review (review comment 4587418682): a B-spline clamped at its start but not at
    /// its end, its start's meet alone. Clamped first, the end the trim records is the
    /// clamped curve's end, and the piece's un-met end is that end bit for bit, not the
    /// original end control point (4, 0, 1), 1.118 away. Both meets together are kept
    /// too; the unclamped curve itself is refused, naming its start.
    #[test]
    fn a_meet_at_one_end_of_a_crease_unclamped_at_the_other_keeps_the_recorded_end() {
        let k = Kernel::default();
        let crease = quadratic(
            &[
                (0.0, 0.0, 0.0),
                (1.0, 2.0, 0.0),
                (3.0, 2.0, 1.0),
                (4.0, 0.0, 1.0),
            ],
            vec![0.0, 0.0, 0.0, 1.0, 2.0, 3.0, 4.0],
        );
        let ivl = crease.natural_interval();
        let original_end = crease.evaluate_point(&k, ivl.max()).unwrap();
        assert_eq!(
            original_end,
            Point3::new(4.0, 0.0, 1.0),
            "the end control point"
        );
        // clamped first: the curve over its domain [U_2, U_4] = [0, 2]
        let clamped = crease_as_clamped(&crease).unwrap().into_owned();
        let civl = clamped.natural_interval();
        assert_eq!((civl.min(), civl.max()), (0.0, 2.0));
        let CurveKind::BSpline(before) = clamped.kind() else {
            panic!("a B-spline");
        };
        // the ends the trim records: the clamped curve's, evaluated
        let (a0, z0) = ends(&k, &clamped);
        // closed form: the uniform quadratic's end (P2+P3)/2
        assert!(z0.distance(Point3::new(3.5, 1.0, 1.0)) <= 1e-14, "{z0:?}");
        assert!(
            z0.distance(original_end) > 1.0,
            "the clamp moved the natural end"
        );
        let (q0, q1) = (
            a0 + Vec3::new(0.0, 2e-6, 1e-6),
            z0 + Vec3::new(1e-6, 1e-6, 0.0),
        );
        // the start's meet alone: the piece's end is the recorded end, bit for bit
        let piece = piece_ending_at(
            &k,
            &clamped,
            (civl.min(), Some(q0)),
            (civl.max(), None),
            TOL,
        )
        .unwrap();
        assert_only_ends_moved(before, &piece, Some(q0), None);
        let (a, z) = ends(&k, &piece);
        assert_eq!(a, q0, "the start's meet");
        assert_eq!(z, z0, "the un-met end is the recorded (clamped) end");
        assert_ne!(z, original_end);
        assert!(end_gap(&k, &piece, true) <= 1e-8);
        // both meets: both kept
        let piece = piece_ending_at(
            &k,
            &clamped,
            (civl.min(), Some(q0)),
            (civl.max(), Some(q1)),
            TOL,
        )
        .unwrap();
        assert_only_ends_moved(before, &piece, Some(q0), Some(q1));
        let (a, z) = ends(&k, &piece);
        assert_eq!(a, q0, "the start's meet is kept");
        assert!(z.distance(q1) <= 1e-14, "end {z:?} on its meet {q1:?}");
        for at_end in [false, true] {
            let gap = end_gap(&k, &piece, at_end);
            assert!(gap <= 1e-8, "end {at_end}: the curve {gap} off its end");
        }
        // the unclamped curve itself: refused, naming its met start, never a piece whose
        // un-met end is not the one recorded
        let err = piece_ending_at(&k, &crease, (ivl.min(), Some(q0)), (ivl.max(), None), TOL)
            .expect_err("an unclamped piece's end is not its classified end");
        assert_eq!(
            err.blend_failure(),
            Some(&BlendFailure::CreasePieceEndUnbuildable {
                kind: "unclamped B-spline",
                at_end: false,
                t: ivl.min(),
            }),
            "{err:?}"
        );
    }

    /// #17673 review: a crease piece of a curve kind with no control polygon (an offset
    /// curve) is refused with a typed error where it has a meet, never left short of it;
    /// with none it is the crease as it is.
    #[test]
    fn a_crease_piece_with_no_control_polygon_is_refused_at_a_meet() {
        let k = Kernel::default();
        let base = s_curve(0.5);
        let interval = base.natural_interval();
        let offset =
            crate::curve::offset_curve::OffsetCurve::new(3, base, interval, Vec3::Z, 0.25, true)
                .unwrap();
        let crease = Curve::from(offset);
        let ivl = crease.natural_interval();
        let (_, z0) = ends(&k, &crease);
        let q = z0 + Vec3::new(1e-6, 0.0, 0.0);
        let err = piece_ending_at(&k, &crease, (ivl.min(), None), (ivl.max(), Some(q)), TOL)
            .expect_err("no construction for its end");
        assert_eq!(
            err.blend_failure(),
            Some(&BlendFailure::CreasePieceEndUnbuildable {
                kind: "offset",
                at_end: true,
                t: ivl.max(),
            }),
            "{err:?}"
        );
        assert_eq!(err.kind(), crate::error::ErrorKind::Unsupported);
        // the first end with a meet is named: the start, where both have one
        let q0 = ends(&k, &crease).0 + Vec3::new(0.0, 1e-6, 0.0);
        let err = piece_ending_at(
            &k,
            &crease,
            (ivl.min(), Some(q0)),
            (ivl.max(), Some(q)),
            TOL,
        )
        .expect_err("no construction for its ends");
        assert_eq!(
            err.blend_failure(),
            Some(&BlendFailure::CreasePieceEndUnbuildable {
                kind: "offset",
                at_end: false,
                t: ivl.min(),
            }),
            "{err:?}"
        );
        let piece =
            piece_ending_at(&k, &crease, (ivl.min(), None), (ivl.max(), None), TOL).unwrap();
        assert!(matches!(piece.kind(), CurveKind::Offset(_)));
    }

    /// #17673 review: a trimmed circular arc's piece is the trimmed arc's own exact NURB
    /// (the conic's base follows `crease_piece`'s trim), only its end control point moved:
    /// its start is the circle's point at the trim's start, the unmoved base ends on the
    /// circle's point at the trim's end, and the piece ends on its meet.
    #[test]
    fn a_trimmed_circle_crease_piece_is_its_trimmed_arc_with_its_end_on_its_meet() {
        let k = Kernel::default();
        let (r, centre) = (5.0, Point3::new(1.0, 2.0, 3.0));
        let place = crate::geom::axis2_placement::Axis2Placement::new(centre, Vec3::X, Vec3::Y);
        let domain = crate::geom::extent1d::Extent1d::from_min_max(0.0, 270.0);
        let circle = crate::curve::ellipse::Ellipse::create_canonical_circle(
            &k,
            &place,
            r,
            Some(&domain),
            None,
        )
        .unwrap();
        let crease = Curve::from(circle);
        // 30 and 200 degrees along the 270-degree arc, in its natural parameter
        let ivl = crease.natural_interval();
        let at = |deg: f64| ivl.min() + (ivl.max() - ivl.min()) * deg / 270.0;
        let (t0, t1) = (at(30.0), at(200.0));
        let (p0, p1) = (
            crease.evaluate_point(&k, t0).unwrap(),
            crease.evaluate_point(&k, t1).unwrap(),
        );
        // the trimmed arc's exact NURB runs from the circle's point at t0 to its point at t1
        let trimmed = crease_piece(&k, &crease, t0, t1).unwrap();
        assert!(matches!(trimmed.kind(), CurveKind::Ellipse(_)));
        let base = clamped_spline(trimmed.b_spline_base().unwrap()).unwrap();
        let base_curve = Curve::from(base.clone_exact());
        let (b0, b1) = ends(&k, &base_curve);
        assert!(b0.distance(p0) <= 1e-12, "base start {b0:?} at {p0:?}");
        assert!(b1.distance(p1) <= 1e-12, "base end {b1:?} at {p1:?}");
        // and it is on the circle throughout: the base is the trimmed arc, not the 270 one
        let bivl = base_curve.natural_interval();
        for i in 0..=100 {
            let t = bivl.min() + (bivl.max() - bivl.min()) * f64::from(i) / 100.0;
            let p = base_curve.evaluate_point(&k, t).unwrap();
            let off = ((p - centre).length() - r).abs();
            assert!(off <= 1e-12, "t {t}: {off} off the circle");
        }
        let q = p1 + Vec3::new(-2e-6, 1e-6, 3e-6);
        let piece = piece_ending_at(&k, &crease, (t0, None), (t1, Some(q)), TOL).unwrap();
        assert_only_ends_moved(&base, &piece, None, Some(q));
        let (a, z) = ends(&k, &piece);
        assert!(a.distance(p0) <= 1e-12, "start {a:?} at the trim's {p0:?}");
        assert!(z.distance(q) <= 1e-14, "end {z:?} on its meet {q:?}");
    }

    /// #17673 review: a line piece whose two meets are within the trim tolerance of each
    /// other is refused as degenerate, never built as a degenerate line.
    #[test]
    fn a_line_crease_piece_whose_meets_coincide_is_refused() {
        let k = Kernel::default();
        let mut line = Line::from_points(Point3::ZERO, Point3::new(10.0, 0.0, 0.0), 3);
        line.make_nurb().unwrap();
        let crease = Curve::from(line);
        let ivl = crease.natural_interval();
        let q = Point3::new(5.0, 0.0, 0.0);
        let err = piece_ending_at(
            &k,
            &crease,
            (ivl.min(), Some(q)),
            (ivl.max(), Some(q + Vec3::new(TOL * 0.5, 0.0, 0.0))),
            TOL,
        )
        .expect_err("no line between coinciding meets");
        assert!(
            matches!(
                err,
                SolidError::Degenerate {
                    operation: OP,
                    entity: None
                }
            ),
            "{err:?}"
        );
    }

    #[test]
    fn narrow_end_cap_section_caps_oblique_bevel_step() {
        use crate::boolean::api_brep::boolean_union;
        use crate::primitive::api_primitives::create_box;
        use crate::topology::brep::p2::is_manifold_solid;

        let find_edge = |k: &Kernel, b: &Brep, mid: Point3| -> EdgeId {
            b.edges()
                .ids()
                .find(|&e| {
                    let c = edge::curve(b, e).unwrap().unwrap();
                    let ivl = edge::interval(b, e).unwrap();
                    c.evaluate_point(k, ivl.evaluate(0.5))
                        .unwrap()
                        .distance(mid)
                        < 1e-4
                })
                .unwrap()
        };
        let measure_volume = |k: &Kernel, b: &mut Brep| -> f64 {
            let store = crate::geom::attribute::AttributeStore::default();
            let attrs = crate::mass::integrator::properties::PropertyAttributes {
                store: &store,
                key_of: &|_| crate::geom::attribute::ObjectKey(0),
            };
            b.refresh_cached_topology();
            crate::mass::integrator::properties::brep_volume(k, b, 1e-8, &attrs).unwrap()
        };

        // Oblique 45-degree bevel (w = 3) meeting a narrower shank at a concave vertical edge:
        // d = 2 stays inside the bevel (2 * 60 * 2 + 2 * 8/6 = 242.6667), while d = 5 overflows
        // it and must cap at x = -63 (2 * 60 * 12.5 + 2 * 19.5 = 1539.0) without gouging x < -63.
        for (d, want_removed) in [(2.0_f64, 240.0 + 8.0 / 3.0), (5.0_f64, 1539.0)] {
            let mut k = Kernel {
                fixes: crate::kernel::UpstreamFixes::all(),
                ..Kernel::default()
            };
            let mut main_block =
                create_box(&mut k, Point3::new(-63.0, -10.0, 0.0), 63.0, 20.0, 20.0).unwrap();
            let e1 = find_edge(&k, &main_block, Point3::new(-63.0, -10.0, 10.0));
            let e2 = find_edge(&k, &main_block, Point3::new(-63.0, 10.0, 10.0));
            {
                let mut s = FilletSession::new(&mut k, &mut main_block).unwrap();
                s.prepare_constant_radius_edges(&mut k, &[e1, e2], 3.0, 0, 1, 1.0)
                    .unwrap();
                s.do_fillet(&mut k).unwrap();
            }
            let shank =
                create_box(&mut k, Point3::new(-73.0, -7.0, 0.0), 13.0, 14.0, 20.0).unwrap();
            let mut body = boolean_union(&mut k, main_block, shank).unwrap();
            let v0 = measure_volume(&k, &mut body);
            let c1 = find_edge(&k, &body, Point3::new(-30.0, -10.0, 0.0));
            let c2 = find_edge(&k, &body, Point3::new(-30.0, 10.0, 0.0));
            {
                let mut s = FilletSession::new(&mut k, &mut body).unwrap();
                s.prepare_constant_radius_edges(&mut k, &[c1, c2], d, 0, 1, 1.0)
                    .unwrap();
                s.do_fillet(&mut k).unwrap();
            }
            assert!(is_manifold_solid(&body).unwrap(), "d={d} not manifold");
            let removed = v0 - measure_volume(&k, &mut body);
            assert!(
                (removed - want_removed).abs() < 1e-4,
                "d={d}: removed={removed} want={want_removed}"
            );
        }

        // Circular round (code 1, r = 5 > w = 3) on the same oblique bevel step must also cap
        // at x = -63 instead of extending the bevel plane into the shank: per side, the removed
        // volume is 60 * r^2 * (1 - pi/4) + r^3 * (5/6 - pi/4) - sliver(r, r - w).
        {
            let mut k = Kernel {
                fixes: crate::kernel::UpstreamFixes::all(),
                ..Kernel::default()
            };
            let mut main_block =
                create_box(&mut k, Point3::new(-63.0, -10.0, 0.0), 63.0, 20.0, 20.0).unwrap();
            let e1 = find_edge(&k, &main_block, Point3::new(-63.0, -10.0, 10.0));
            let e2 = find_edge(&k, &main_block, Point3::new(-63.0, 10.0, 10.0));
            {
                let mut s = FilletSession::new(&mut k, &mut main_block).unwrap();
                s.prepare_constant_radius_edges(&mut k, &[e1, e2], 3.0, 0, 1, 1.0)
                    .unwrap();
                s.do_fillet(&mut k).unwrap();
            }
            let shank =
                create_box(&mut k, Point3::new(-73.0, -7.0, 0.0), 13.0, 14.0, 20.0).unwrap();
            let mut body = boolean_union(&mut k, main_block, shank).unwrap();
            let v0 = measure_volume(&k, &mut body);
            let c1 = find_edge(&k, &body, Point3::new(-30.0, -10.0, 0.0));
            let c2 = find_edge(&k, &body, Point3::new(-30.0, 10.0, 0.0));
            let r = 5.0_f64;
            let h = r - 3.0;
            {
                let mut s = FilletSession::new(&mut k, &mut body).unwrap();
                s.prepare_constant_radius_edges(&mut k, &[c1, c2], r, 1, 1, 1.0)
                    .unwrap();
                s.do_fillet(&mut k).unwrap();
            }
            assert!(
                is_manifold_solid(&body).unwrap(),
                "round r={r} not manifold"
            );
            let s = (r * r - h * h).sqrt();
            let sliver = 0.5 * r * h * h
                - h * (0.5 * h * s + 0.5 * r * r * crate::math::det::asin(h / r))
                + (r * r * r - s * s * s) / 3.0;
            let want_removed = 2.0
                * (60.0 * r * r * (1.0 - std::f64::consts::FRAC_PI_4)
                    + r * r * r * (5.0 / 6.0 - std::f64::consts::FRAC_PI_4)
                    - sliver);
            let removed = v0 - measure_volume(&k, &mut body);
            assert!(
                (removed - want_removed).abs() < 1e-4,
                "round r={r}: removed={removed} want={want_removed}"
            );
        }

        // Square 90-degree step (advance == 0): stays on the existing planar end-face cut,
        // removing 2 * 60 * 12.5 = 1500.0 at d = 5.
        {
            let mut k = Kernel {
                fixes: crate::kernel::UpstreamFixes::all(),
                ..Kernel::default()
            };
            let main_block =
                create_box(&mut k, Point3::new(-60.0, -10.0, 0.0), 60.0, 20.0, 20.0).unwrap();
            let shank =
                create_box(&mut k, Point3::new(-73.0, -7.0, 0.0), 13.0, 14.0, 20.0).unwrap();
            let mut body = boolean_union(&mut k, main_block, shank).unwrap();
            let v0 = measure_volume(&k, &mut body);
            let c1 = find_edge(&k, &body, Point3::new(-30.0, -10.0, 0.0));
            let c2 = find_edge(&k, &body, Point3::new(-30.0, 10.0, 0.0));
            {
                let mut s = FilletSession::new(&mut k, &mut body).unwrap();
                s.prepare_constant_radius_edges(&mut k, &[c1, c2], 5.0, 0, 1, 1.0)
                    .unwrap();
                s.do_fillet(&mut k).unwrap();
            }
            assert!(is_manifold_solid(&body).unwrap());
            let removed = v0 - measure_volume(&k, &mut body);
            assert!(
                (removed - 1500.0).abs() < 1e-4,
                "square step: removed={removed} want=1500"
            );
        }

        // Mirrored short steep bevel (PR #34279 review): chamfering d = 8 on y = -10 vs y = +10
        // of the symmetric extruded polygon must produce the identical closed-form volume 22958.5.
        {
            use crate::primitive::api_curves::create_line_segment;
            use crate::primitive::primitive_creation::p1::PrimitiveCreation;
            use crate::topology::brep::p3::new_brep;
            let pts = [
                [-63.0, -7.0],
                [-61.0, -7.0],
                [-60.0, -10.0],
                [0.0, -10.0],
                [0.0, 10.0],
                [-60.0, 10.0],
                [-61.0, 7.0],
                [-63.0, 7.0],
            ];
            for (label, y_pick) in [("y=-10", -10.0_f64), ("y=+10", 10.0_f64)] {
                let mut k = Kernel {
                    fixes: crate::kernel::UpstreamFixes::all(),
                    ..Kernel::default()
                };
                let curves: Vec<Curve> = (0..pts.len())
                    .map(|i| {
                        let [x0, y0] = pts[i];
                        let [x1, y1] = pts[(i + 1) % pts.len()];
                        Curve::from(
                            create_line_segment(Point3::new(x0, y0, 0.0), Point3::new(x1, y1, 0.0))
                                .unwrap(),
                        )
                    })
                    .collect();
                let mut body = new_brep(
                    &mut k,
                    crate::geom::tol::USE_DEFAULT,
                    crate::geom::tol::USE_DEFAULT,
                )
                .unwrap();
                PrimitiveCreation::new(body.infinite_region(), 0, true)
                    .create_linear_sweep(&mut k, &mut body, curves, Point3::Z, 20.0, true)
                    .unwrap();
                body.refresh_cached_topology();
                let e = find_edge(&k, &body, Point3::new(-30.0, y_pick, 0.0));
                {
                    let mut s = FilletSession::new(&mut k, &mut body).unwrap();
                    s.prepare_constant_radius_edges(&mut k, &[e], 8.0, 0, 1, 1.0)
                        .unwrap();
                    s.do_fillet(&mut k).unwrap();
                }
                let vol = measure_volume(&k, &mut body);
                assert!(
                    (vol - 22958.5).abs() < 1e-4,
                    "{label}: vol={vol:.6} != 22958.5"
                );
            }
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
