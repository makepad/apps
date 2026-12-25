
    use super::*;
    use crate::sweep::{extrude, Curve, DraftCorner};
    use crate::{make_box, make_cone, make_cylinder, session};

    fn all_fixes() {
        session::set_thread_fixes(solidcore::kernel::UpstreamFixes::NAMES.iter().copied()).unwrap();
    }

    /// The line from `a` to `b` swept `distance` along `direction`: a sheet of one face.
    fn sheet(a: [f64; 3], b: [f64; 3], direction: [f64; 3], distance: f64) -> Body {
        let line = [Curve::Line { start: a, end: b }];
        extrude(
            &line,
            direction,
            distance,
            0.0,
            DraftCorner::Curvature,
            false,
        )
        .unwrap()
    }

    /// The kept walls' area and their highest level.
    fn area_and_top(s: &Stopped) -> (f64, f64) {
        let (b, _) = Body::from_record(&s.record, true).unwrap();
        (b.area(1e-9).unwrap(), b.bounds().unwrap().1[2])
    }

    /// A wall at y = 0 from x = 0 to 10, swept from z = 0 to 50, stops where it first runs into
    /// a body, each body's faces as they are. The areas are worked out from the shapes: 10 wide,
    /// up to the first body's underside.
    #[test]
    fn walls_stop_at_the_first_body_in_their_way() {
        all_fixes();
        let up = [0.0, 0.0, 1.0];
        let wall = sheet([0.0; 3], [10.0, 0.0, 0.0], up, 50.0);
        let (_, order) = wall.to_record().unwrap();
        let starts = [[0.0; 3]];
        let close = |a: f64, b: f64| (a - b).abs() <= 1e-8 * b.abs().max(1.0);
        // A slab across the wall from z = 20 to 22: 10 x 20 is left, ending at z = 20, each
        // kept face a piece of the wall's one face.
        let slab = make_box([-1.0, -1.0, 20.0], [12.0, 2.0, 2.0]).unwrap();
        let s = stop_at_bodies(&wall, &order, &[&slab], &starts, up)
            .unwrap()
            .unwrap();
        let (area, top) = area_and_top(&s);
        assert!(close(area, 200.0) && close(top, 20.0), "{area} {top}");
        assert!(
            !s.from.is_empty() && s.from.iter().all(|f| *f == 0),
            "{:?}",
            s.from
        );
        // A direction of another length is the same direction.
        let s = stop_at_bodies(&wall, &order, &[&slab], &starts, [0.0, 0.0, 2.0])
            .unwrap()
            .unwrap();
        let (area, top) = area_and_top(&s);
        assert!(close(area, 200.0) && close(top, 20.0), "{area} {top}");
        // A surface body across it at z = 8 is nearer, whichever body comes first: 10 x 8.
        let lid = sheet([-1.0, -1.0, 8.0], [11.0, -1.0, 8.0], [0.0, 1.0, 0.0], 2.0);
        for bodies in [[&slab, &lid], [&lid, &slab]] {
            let s = stop_at_bodies(&wall, &order, &bodies, &starts, up)
                .unwrap()
                .unwrap();
            let (area, top) = area_and_top(&s);
            assert!(close(area, 80.0) && close(top, 8.0), "{area} {top}");
        }
        // A body out of the way cuts nothing.
        let aside = make_box([40.0, 40.0, 0.0], [10.0, 10.0, 10.0]).unwrap();
        assert!(stop_at_bodies(&wall, &order, &[&aside], &starts, up)
            .unwrap()
            .is_none());
        // A block over the left half only, from z = 20 to 22, under a sheet across at z = 30:
        // the piece beside the block runs on over it up to z = 30. That is refused, never kept.
        let half = make_box([-1.0, -1.0, 20.0], [6.0, 2.0, 2.0]).unwrap();
        let high = sheet([-1.0, -1.0, 30.0], [11.0, -1.0, 30.0], [0.0, 1.0, 0.0], 2.0);
        let e = stop_at_bodies(&wall, &order, &[&half, &high], &starts, up).unwrap_err();
        assert!(matches!(e, Error::Unsupported(_)), "{e}");
        // The walls and the bodies are unchanged.
        assert!(close(wall.area(1e-9).unwrap(), 500.0));
        assert_eq!(slab.counts().unwrap()[0], 6);
    }

    /// The side of an edge is proved along all of it, not at points. A plate bounded at the top
    /// by the cubic Bezier through (0, 10), (3.1535, 11), (0.682, 12), (2.5855, 13): its `x'` is
    /// `30 (t - 0.53) (t - 0.595)`, so the curve turns back (x falling as y rises) only for t in
    /// (0.53, 0.595), between the old sample points 1/2 and 5/8. There the plate runs on past the
    /// curve along +y: at t = 0.5625 the binormal into it is `(y', -x') / |T|` with `x' =
    /// -0.0317`, `y' = 3`, a part of 0.0106 along +y. At the samples t = k/8 that part is at most
    /// -0.0285, so a check at them passes it. The same plate under a curve that never turns back
    /// (the middle points (1, 11), (2, 12)) is within.
    #[test]
    fn the_side_of_a_cut_edge_is_proved_along_all_of_it() {
        all_fixes();
        let plate = |p1: [f64; 2], p2: [f64; 2]| {
            let at = |p: [f64; 2]| [p[0], p[1], 0.0];
            let profile = [
                Curve::Nurbs {
                    degree: 3,
                    points: [[0.0, 10.0], p1, p2, [2.5855, 13.0]]
                        .iter()
                        .map(|p| [p[0], p[1], 0.0, 1.0])
                        .collect(),
                    knots: vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
                },
                Curve::Line {
                    start: at([2.5855, 13.0]),
                    end: at([2.5855, 0.0]),
                },
                Curve::Line {
                    start: at([2.5855, 0.0]),
                    end: at([0.0, 0.0]),
                },
                Curve::Line {
                    start: at([0.0, 0.0]),
                    end: at([0.0, 10.0]),
                },
            ];
            extrude(
                &profile,
                [0.0, 0.0, 1.0],
                1.0,
                0.0,
                DraftCorner::Curvature,
                true,
            )
            .unwrap()
        };
        // The test's curve itself, in plain numbers: along +y, the plate's binormal into it has
        // the part `-x' / |T|`, so its sign is the sign of `-x'`. At the old samples t = k/8,
        // `x'` is at least 0.0855 (the part at most -0.0285); at t = 0.5625 it is -0.0317 (the
        // part 0.0106): the samples pass the edge, the plate runs on between them.
        let x_rate = |t: f64| {
            let [a, b, c, e] = [0.0, 3.1535, 0.682, 2.5855];
            let u = 1.0 - t;
            3.0 * (u * u * (b - a) + 2.0 * u * t * (c - b) + t * t * (e - c))
        };
        for k in 1..8 {
            let t = f64::from(k) / 8.0;
            assert!(x_rate(t) > 0.085, "{t} {}", x_rate(t));
        }
        assert!(x_rate(0.5625) < -0.03, "{}", x_rate(0.5625));
        // each use of the curve's edge on the plate at z = 0 (the side face's use runs along +z,
        // square to +y): the proof's answer
        let along = Vec3::new(0.0, 1.0, 0.0);
        let answers = |body: &Body| {
            with_body("test", body, |k, b| {
                let mut out = Vec::new();
                for e in b.edge_list().to_vec() {
                    let curved = edge::curve(b, e)?.is_some_and(|c| {
                        !matches!(c.kind(), solidcore::curve::curve::CurveKind::Line(_))
                    });
                    let ivl = edge::interval(b, e)?;
                    let mid = edge::curve(b, e)?
                        .map(|c| c.evaluate_point(k, 0.5 * (ivl.min() + ivl.max())))
                        .transpose()?;
                    if !curved || mid.is_none_or(|p| p.z.abs() > 1e-9) {
                        continue;
                    }
                    let mut uses = Vec::new();
                    for f in b.face_list().to_vec() {
                        if face::edges(b, f, None, false, None)?.contains(&e) {
                            uses.extend(edge::edgeuse_of_face(b, e, Some(f))?);
                        }
                    }
                    for eu in uses {
                        out.push(side_along(k, b, eu, along, ON_PAST)?);
                    }
                }
                Ok(Some(out))
            })
            .unwrap()
            .unwrap()
        };
        let folded = answers(&plate([3.1535, 11.0], [0.682, 12.0]));
        assert!(!folded.is_empty());
        assert!(
            folded
                .iter()
                .any(|side| matches!(side, SideAlong::RunsOn { at } if (0.53..0.595).contains(at))),
            "{folded:?}"
        );
        let plain = answers(&plate([1.0, 11.0], [2.0, 12.0]));
        assert!(!plain.is_empty());
        assert!(
            plain.iter().all(|side| *side == SideAlong::Within),
            "{plain:?}"
        );
    }

    /// A chain of lines through `points` (x, z) at y = `-half`, swept 2 `half` along y: a sheet
    /// with one face a line.
    fn folded(points: &[[f64; 2]], half: f64) -> Body {
        let at = |p: &[f64; 2]| [p[0], -half, p[1]];
        let lines: Vec<Curve> = points
            .windows(2)
            .map(|w| Curve::Line {
                start: at(&w[0]),
                end: at(&w[1]),
            })
            .collect();
        extrude(
            &lines,
            [0.0, 1.0, 0.0],
            2.0 * half,
            0.0,
            DraftCorner::Curvature,
            false,
        )
        .unwrap()
    }

    /// The ring of radius 5 about Z, from z = 0 up `height`.
    fn ring(height: f64) -> Body {
        let circle = [Curve::Arc {
            center: [0.0; 3],
            axis: [0.0, 0.0, 1.0],
            reference: [1.0, 0.0, 0.0],
            radius: 5.0,
            start: 0.0,
            end: std::f64::consts::TAU,
        }];
        extrude(
            &circle,
            [0.0, 0.0, 1.0],
            height,
            0.0,
            DraftCorner::Curvature,
            false,
        )
        .unwrap()
    }

    /// An extension up to a whole body stops on every face of it that is in the way. A ring of
    /// radius 5 under the roof z = 20 - |x| / 2 is 20 high less the mean of |x| / 2 round it:
    /// its area is 2 pi 5 * 20 - (1/2) * integral of |x| ds = 200 pi - (1/2) * 25 * 4
    /// = 200 pi - 50, reaching z = 20 at x = 0 (one slope's plane alone would give 200 pi).
    #[test]
    fn an_extension_stops_on_every_face_of_the_body() {
        all_fixes();
        let (short, long) = (ring(2.0), ring(100.0));
        let (_, order) = long.to_record().unwrap();
        let inside = [[5.0 * 0.6, 5.0 * 0.8, 1.0]];
        let roof = folded(&[[-20.0, 10.0], [0.0, 20.0], [20.0, 10.0]], 20.0);
        let s = stop_extension(&long, &order, &short, &inside, &roof)
            .unwrap()
            .unwrap();
        let (area, top) = area_and_top(&s);
        let want = 200.0 * std::f64::consts::PI - 50.0;
        assert!((area - want).abs() < 1e-6 * want, "{area} vs {want}");
        assert!((top - 20.0).abs() < 1e-6, "{top}");
        // Half the roof leaves half the ring with nothing to stop at; a roof beside it, all of it.
        let half = folded(&[[-20.0, 10.0], [0.0, 20.0]], 20.0);
        let aside = folded(&[[40.0, 10.0], [60.0, 20.0]], 20.0);
        for body in [&half, &aside] {
            assert!(stop_extension(&long, &order, &short, &inside, body)
                .unwrap()
                .is_none());
        }
        // A roof through the ring itself.
        let low = folded(&[[-20.0, 1.0], [20.0, 1.0]], 20.0);
        let e = stop_extension(&long, &order, &short, &inside, &low).unwrap_err();
        assert!(matches!(e, Error::Unsupported(_)), "{e}");
        // The bodies are unchanged.
        assert_eq!(roof.counts().unwrap()[0], 2);
    }

    /// An extension whose sides leave the surface's corners at an angle (a law strip's end
    /// rulings) is no far end there: the square 0..10 x 0..10 with a strip sewn on its edge
    /// x = 10 splaying out to y -20..30 at x = 100 (each side 2/9 out per unit), stopped at the
    /// wall x = 30, keeps the square and the strip to x = 30, 10 + 2 * 20 * 2/9 = 18.889 wide
    /// there: 100 + 20 * (10 + 18.889) / 2 = 300 + 800/9. A wall at x = 30 only from y = 0 to
    /// 5 leaves most of the strip with nothing to stop at.
    #[test]
    fn an_extension_splaying_from_the_corners_stops_at_the_body() {
        all_fixes();
        let short = sheet([0.0; 3], [10.0, 0.0, 0.0], [0.0, 1.0, 0.0], 10.0);
        let line =
            |start: [f64; 3], end: [f64; 3]| solidcore_record::brep::Curve::Line { start, end };
        let strip = crate::surface::ruled(
            &line([10.0, 0.0, 0.0], [10.0, 10.0, 0.0]),
            &line([100.0, -20.0, 0.0], [100.0, 30.0, 0.0]),
            false,
        )
        .unwrap();
        let (strip, _) = Body::from_record(&strip, true).unwrap();
        let long = crate::stitch::sew(&[&short, &strip], 1e-6).unwrap().body;
        let (_, order) = long.to_record().unwrap();
        let inside = [[5.0, 5.0, 0.0]];
        let wall = make_box([30.0, -50.0, -5.0], [10.0, 100.0, 10.0]).unwrap();
        let s = stop_extension(&long, &order, &short, &inside, &wall)
            .unwrap()
            .unwrap();
        let (b, _) = Body::from_record(&s.record, true).unwrap();
        let area = b.area(1e-9).unwrap();
        let want = 300.0 + 800.0 / 9.0;
        assert!((area - want).abs() < 1e-6 * want, "{area} vs {want}");
        assert!((b.bounds().unwrap().1[0] - 30.0).abs() < 1e-6);
        let part = make_box([30.0, 0.0, -5.0], [10.0, 5.0, 10.0]).unwrap();
        assert!(stop_extension(&long, &order, &short, &inside, &part)
            .unwrap()
            .is_none());
    }

    /// An edge through corners of the surface is the far end where nothing plainly far meets it:
    /// the far meridian of a sphere's lune runs from pole to pole. Drawn flat, the square
    /// 0..10 x 0..10 with a pointed piece sewn on its edge x = 10, its far edge one polyline from
    /// the corner (10, 0) out to (20, 5) and back to the corner (10, 10). A wall from x = 15 across
    /// only y -1..4 cuts off the piece's lower corner (it spans y 2.5..7.5 at x = 15) and leaves
    /// the rest of that far edge kept: part of the extension never meets the wall.
    #[test]
    fn a_far_edge_from_corner_to_corner_stays_the_far_end() {
        all_fixes();
        let short = sheet([0.0; 3], [10.0, 0.0, 0.0], [0.0, 1.0, 0.0], 10.0);
        let piece = crate::surface::ruled(
            &solidcore_record::brep::Curve::Line {
                start: [10.0, 0.0, 0.0],
                end: [10.0, 10.0, 0.0],
            },
            &solidcore_record::brep::Curve::Polyline {
                points: vec![[10.0, 0.0, 0.0], [20.0, 5.0, 0.0], [10.0, 10.0, 0.0]],
            },
            false,
        )
        .unwrap();
        let (piece, _) = Body::from_record(&piece, true).unwrap();
        let long = crate::stitch::sew(&[&short, &piece], 1e-6).unwrap().body;
        let (_, order) = long.to_record().unwrap();
        let wall = make_box([15.0, -1.0, -5.0], [10.0, 5.0, 10.0]).unwrap();
        assert!(
            stop_extension(&long, &order, &short, &[[5.0, 5.0, 0.0]], &wall)
                .unwrap()
                .is_none()
        );
    }

    /// A wall 10 wide and 2 high, extended under a stair (5 of it at z = 20, 5 at z = 30) is
    /// 5 * 20 + 5 * 30 = 250. Under a stair whose riser leans back over the lower step, the wall
    /// would run on over that step: refused.
    #[test]
    fn an_extension_runs_past_no_side_of_the_body() {
        all_fixes();
        let up = [0.0, 0.0, 1.0];
        let short = sheet([0.0; 3], [10.0, 0.0, 0.0], up, 2.0);
        let long = sheet([0.0; 3], [10.0, 0.0, 0.0], up, 100.0);
        let (_, order) = long.to_record().unwrap();
        let inside = [[3.0, 0.0, 1.0]];
        let stair = folded(&[[-1.0, 20.0], [5.0, 20.0], [5.0, 30.0], [11.0, 30.0]], 1.0);
        let s = stop_extension(&long, &order, &short, &inside, &stair)
            .unwrap()
            .unwrap();
        let (area, top) = area_and_top(&s);
        assert!((area - 250.0).abs() < 1e-6, "{area}");
        assert!((top - 30.0).abs() < 1e-6, "{top}");
        let lean = folded(&[[-1.0, 20.0], [6.0, 20.0], [3.0, 30.0], [11.0, 30.0]], 1.0);
        let e = stop_extension(&long, &order, &short, &inside, &lean).unwrap_err();
        assert!(matches!(e, Error::Unsupported(_)), "{e}");
        // Hostile points.
        for inside in [&[][..], &[[f64::NAN, 0.0, 1.0]][..]] {
            assert_eq!(
                stop_extension(&long, &order, &short, inside, &stair).unwrap_err(),
                Error::Argument
            );
        }
    }

    /// The sheet 0..20 x 0..20 at z = 0 extended to x = 100 meets the box x 30..34, y 5..11,
    /// z -2..2 (#31077) first on its face x = 30: that face alone, not its far face x = 34 (the
    /// extension runs on past it) nor its sides y = 5 and y = 11 (the extension runs along
    /// them), with points along x = 30 from y = 5 to 11. The extension meets only part of the
    /// box, so [`stop_extension`] finds it missed; the face met first is the same for a box
    /// across the whole edge. A box beside the extension is met nowhere.
    #[test]
    fn the_faces_an_extension_meets_first() {
        all_fixes();
        let across = [1.0, 0.0, 0.0];
        let short = sheet([0.0; 3], [0.0, 20.0, 0.0], across, 20.0);
        let long = sheet([0.0; 3], [0.0, 20.0, 0.0], across, 100.0);
        let (_, order) = long.to_record().unwrap();
        let inside = [[10.0, 10.0, 0.0]];
        let faces = |m: &[MetFirst]| m.iter().map(|m| m.face).collect::<Vec<_>>();
        let stop = make_box([30.0, 5.0, -2.0], [4.0, 6.0, 4.0]).unwrap();
        let (_, stop_order) = stop.to_record().unwrap();
        assert!(stop_extension(&long, &order, &short, &inside, &stop)
            .unwrap()
            .is_none());
        let near = stop
            .face_at(&stop_order, [30.0, 8.0, 0.0], 1e-6)
            .unwrap()
            .unwrap();
        let met = faces_met_first(&long, &order, &short, &inside, &stop, &stop_order).unwrap();
        assert_eq!(faces(&met), vec![near]);
        let points = &met[0].points;
        assert!(!points.is_empty());
        for p in points {
            assert!(
                (p[0] - 30.0).abs() < 1e-9 && p[1] > 5.0 && p[1] < 11.0 && p[2].abs() < 1e-9,
                "{p:?}"
            );
        }
        let wide = make_box([30.0, -5.0, -2.0], [4.0, 30.0, 4.0]).unwrap();
        let (_, wide_order) = wide.to_record().unwrap();
        let near = wide
            .face_at(&wide_order, [30.0, 8.0, 0.0], 1e-6)
            .unwrap()
            .unwrap();
        let met = faces_met_first(&long, &order, &short, &inside, &wide, &wide_order).unwrap();
        assert_eq!(faces(&met), vec![near]);
        let aside = make_box([30.0, 40.0, -2.0], [4.0, 6.0, 4.0]).unwrap();
        let (_, aside_order) = aside.to_record().unwrap();
        let met = faces_met_first(&long, &order, &short, &inside, &aside, &aside_order).unwrap();
        assert!(met.is_empty(), "{met:?}");
        assert_eq!(
            faces_met_first(&long, &order, &short, &[], &stop, &stop_order).unwrap_err(),
            Error::Argument
        );
    }

    /// A sheet that ends inside the extension cuts it only along a slit (the imprint places an
    /// edge but cuts no face): the wall x = 30, y 5..11, z -2..2 in front of the same sheet is
    /// still met first, on its one face, along x = 30. The side of the slit facing the sheet
    /// counts; the other, facing away, does not keep it out.
    #[test]
    fn a_sheet_ending_inside_the_extension_is_met_first() {
        all_fixes();
        let across = [1.0, 0.0, 0.0];
        let short = sheet([0.0; 3], [0.0, 20.0, 0.0], across, 20.0);
        let long = sheet([0.0; 3], [0.0, 20.0, 0.0], across, 100.0);
        let (_, order) = long.to_record().unwrap();
        let inside = [[10.0, 10.0, 0.0]];
        let wall = sheet([30.0, 5.0, -2.0], [30.0, 11.0, -2.0], [0.0, 0.0, 1.0], 4.0);
        let (_, wall_order) = wall.to_record().unwrap();
        let met = faces_met_first(&long, &order, &short, &inside, &wall, &wall_order).unwrap();
        assert_eq!(met.iter().map(|m| m.face).collect::<Vec<_>>(), vec![0]);
        for p in &met[0].points {
            assert!(
                (p[0] - 30.0).abs() < 1e-9 && p[1] > 5.0 && p[1] < 11.0,
                "{p:?}"
            );
        }
    }

    /// Hostile input is refused, not a crash.
    #[test]
    fn hostile_stops_are_refused() {
        all_fixes();
        let up = [0.0, 0.0, 1.0];
        let wall = sheet([0.0; 3], [10.0, 0.0, 0.0], up, 50.0);
        let (_, order) = wall.to_record().unwrap();
        let slab = make_box([-1.0, -1.0, 20.0], [12.0, 2.0, 2.0]).unwrap();
        let starts = [[0.0; 3]];
        for (starts, along) in [
            (&[][..], up),
            (&starts[..], [0.0; 3]),
            (&starts[..], [f64::INFINITY, 0.0, 1.0]),
            (&starts[..], [f64::NAN, 0.0, 1.0]),
            (&[[f64::NAN, 0.0, 0.0]][..], up),
        ] {
            assert_eq!(
                stop_at_bodies(&wall, &order, &[&slab], starts, along).unwrap_err(),
                Error::Argument
            );
        }
    }

    /// What [`extrude_to_next`] kept, or the test fails with what it found.
    fn next_of(prism: &Body, bodies: &[&Body], along: [f64; 3]) -> ToNext {
        let (_, order) = prism.to_record().unwrap();
        let orders: Vec<Order> = bodies.iter().map(|b| b.to_record().unwrap().1).collect();
        let with: Vec<(&Body, &Order)> = bodies.iter().copied().zip(orders.iter()).collect();
        extrude_to_next(prism, &order, &with, along).unwrap()
    }

    /// The kept solid's volume, its hit bodies and whether it started inside.
    #[track_caller]
    fn kept(t: ToNext) -> (f64, Vec<usize>, bool) {
        let ToNext::Stopped(n) = t else {
            panic!("not stopped: {t:?}");
        };
        let (b, _) = Body::from_record(&n.record, true).unwrap();
        assert_eq!(n.from.len(), n.record.faces.len());
        (b.volume(1e-9).unwrap(), n.hit, n.inside)
    }

    /// A 10 x 10 column from z = 0 run up To Next ends on the first face it meets: the volumes
    /// are its section times the height up to that face.
    #[test]
    fn a_prism_to_next_ends_at_the_first_face_in_its_way() {
        all_fixes();
        let close = |a: f64, b: f64| (a - b).abs() <= 1e-6 * b.abs().max(1.0);
        let up = [0.0, 0.0, 1.0];
        let column = make_box([0.0; 3], [10.0, 10.0, 50.0]).unwrap();
        // A slab across it at z = 20 to 22: 10 x 10 x 20, the end on the slab.
        let slab = make_box([-1.0, -1.0, 20.0], [12.0, 12.0, 2.0]).unwrap();
        let (v, hit, inside) = kept(next_of(&column, &[&slab], up));
        assert!(close(v, 2000.0) && hit == [0] && !inside, "{v} {hit:?}");
        // A nearer slab at z = 8 ends it there, whichever comes first.
        let low = make_box([-1.0, -1.0, 8.0], [12.0, 12.0, 1.0]).unwrap();
        let (v, hit, _) = kept(next_of(&column, &[&slab, &low], up));
        assert!(close(v, 800.0) && hit == [1], "{v} {hit:?}");
        let (v, hit, _) = kept(next_of(&column, &[&low, &slab], up));
        assert!(close(v, 800.0) && hit == [0], "{v} {hit:?}");
        // Run down from z = 30 over a block stepped from a top at 20 (x < 5) to one at 10:
        // 5 x 10 x 10 + 5 x 10 x 20.
        let down = [0.0, 0.0, -1.0];
        let column = make_box([0.0, 0.0, -20.0], [10.0, 10.0, 50.0]).unwrap();
        let step = union_all(vec![
            make_box([-1.0, -1.0, 0.0], [12.0, 12.0, 10.0]).unwrap(),
            make_box([-1.0, -1.0, 0.0], [6.0, 12.0, 20.0]).unwrap(),
        ])
        .unwrap();
        let (v, hit, _) = kept(next_of(&column, &[&step], down));
        assert!(close(v, 1500.0) && hit == [0], "{v} {hit:?}");
        // A round column of radius 7 down from z = 30 onto a frustum, radius 10 at z = 0 to 5
        // at z = 10 (its side at z = 2 (10 - r)): 20 x 25 pi = 500 pi over the top disc and
        // 2 pi r (10 + 2 r) dr from 5 to 7 = 1592 pi / 3 over the ring, 3092 pi / 3 in all.
        let round = make_cylinder([0.0, 0.0, -20.0], 7.0, 50.0).unwrap();
        let cone = make_cone([0.0; 3], 10.0, 5.0, 10.0).unwrap();
        let (v, hit, _) = kept(next_of(&round, &[&cone], down));
        assert!(
            close(v, 3092.0 * std::f64::consts::PI / 3.0) && hit == [0],
            "{v}"
        );
        // The prism and the bodies are unchanged.
        assert_eq!(slab.counts().unwrap()[0], 6);
    }

    /// A profile that starts inside a body runs on to the face it leaves by; one that starts
    /// partly inside, or that meets no body somewhere, or that runs on past a body's side, is
    /// refused.
    #[test]
    fn a_prism_to_next_from_inside_and_its_refusals() {
        all_fixes();
        let close = |a: f64, b: f64| (a - b).abs() <= 1e-6 * b.abs().max(1.0);
        let up = [0.0, 0.0, 1.0];
        let column = make_box([0.0; 3], [10.0, 10.0, 50.0]).unwrap();
        // Inside a block from z = -5 to 15: kept up to 15, 10 x 10 x 15.
        let block = make_box([-1.0, -1.0, -5.0], [12.0, 12.0, 20.0]).unwrap();
        let (v, _, inside) = kept(next_of(&column, &[&block], up));
        assert!(close(v, 1500.0) && inside, "{v}");
        // Started on the block's bottom face, z = 0 to 15: the same.
        let flush = make_box([-1.0, -1.0, 0.0], [12.0, 12.0, 15.0]).unwrap();
        let (v, _, inside) = kept(next_of(&column, &[&flush], up));
        assert!(close(v, 1500.0) && inside, "{v}");
        // Inside a block under half of it only (x < 5): refused as mixed.
        let half_in = make_box([-1.0, -1.0, -5.0], [6.0, 12.0, 20.0]).unwrap();
        assert!(matches!(next_of(&column, &[&half_in], up), ToNext::Mixed));
        // A slab over half of it only: the other half runs on to the far cap at z = 50.
        let half = make_box([-1.0, -1.0, 20.0], [6.0, 12.0, 2.0]).unwrap();
        match next_of(&column, &[&half], up) {
            ToNext::Missed { near } => assert!(close(near[2], 50.0), "{near:?}"),
            t => panic!("{t:?}"),
        }
        // That slab under a whole one at z = 30: the half beside the slab runs on past its
        // side, over its top face (which faces away from the start). Refused, naming that face.
        let lid = make_box([-1.0, -1.0, 30.0], [12.0, 12.0, 2.0]).unwrap();
        let (record, order) = half.to_record().unwrap();
        match next_of(&column, &[&half, &lid], up) {
            ToNext::RunsOnPast { body, face } => {
                assert_eq!(body, 0);
                let angle = half
                    .face_normal_angle_interval(&order, face, up)
                    .unwrap()
                    .unwrap();
                assert!(
                    angle[0] < std::f64::consts::FRAC_PI_2,
                    "{angle:?} {}",
                    record.faces.len()
                );
            }
            t => panic!("{t:?}"),
        }
        // No body, or a direction of no length: an argument error.
        let (_, order) = column.to_record().unwrap();
        assert_eq!(
            extrude_to_next(&column, &order, &[], up).unwrap_err(),
            Error::Argument
        );
        let (_, border) = block.to_record().unwrap();
        assert_eq!(
            extrude_to_next(&column, &order, &[(&block, &border)], [0.0; 3]).unwrap_err(),
            Error::Argument
        );
    }

    /// A prism run perpendicular to a ring torus's axis stops on its near side and even at an
    /// exact 90-degree tangent crest on a circular fillet blend, while a prism that runs past the
    /// crest over the body is refused.
    #[test]
    fn a_prism_to_next_stops_on_a_ring_torus_and_its_tangent_crest() {
        all_fixes();
        let close = |a: f64, b: f64| (a - b).abs() <= 1e-5 * b.abs().max(1.0);
        let right = [1.0, 0.0, 0.0];
        // Box x -30..0, y -4..4, z 0.5..5.5 run +X onto the -X side of a ring torus about +Z
        // (major 20, minor 6): integral over [-4, 4] x [0.5, 5.5] of
        // 30 - sqrt((20 + sqrt(36 - z^2))^2 - y^2) = 208.535821...
        let torus = crate::make_torus([0.0; 3], 20.0, 6.0).unwrap();
        let column = make_box([-30.0, -4.0, 0.5], [30.0, 8.0, 5.0]).unwrap();
        let (v, hit, inside) = kept(next_of(&column, &[&torus], right));
        assert!(
            close(v, 208.535_821_195) && hit == [0] && !inside,
            "{v} {hit:?}"
        );

        // Cylinder r = 20, z 0..20 with its top edge rounded at R = 6 (ring torus major 14,
        // minor 6, centred at z = 14). A horizontal cylinder of radius 6 centred at (y = 0,
        // z = 14) run +X from x = -30 grazes the torus crest at (-14, 0, 20) where the outward
        // normal is +Z (exact 90 degrees to +X): integral over the disc y^2 + (z - 14)^2 <= 36 of
        // 30 - sqrt(r(z)^2 - y^2) with r(z) = 20 (z <= 14) and 14 + sqrt(36 - (z - 14)^2)
        // (z > 14) = 1208.407224...
        let filleted = make_cylinder([0.0; 3], 20.0, 20.0).unwrap();
        let (rec, order) = filleted.to_record().unwrap();
        let top_edges: Vec<usize> = (0..rec.edges.len())
            .filter(|&e| (filleted.edge_middle(&order, e).unwrap()[2] - 20.0).abs() < 1e-6)
            .collect();
        assert!(!top_edges.is_empty());
        crate::blend::blend_ordered(
            &filleted,
            &order,
            crate::blend::Blend::Round,
            &top_edges,
            &vec![6.0; top_edges.len()],
            &[],
            crate::blend::Corners::Filled,
            crate::blend::BlendOptions::default(),
        )
        .unwrap();
        let horiz_cyl = |zc: f64, len: f64| {
            let c = make_cylinder([0.0; 3], 6.0, len).unwrap();
            c.transform(&[
                [0.0, 0.0, -1.0, 0.0],
                [0.0, 1.0, 0.0, 0.0],
                [1.0, 0.0, 0.0, 0.0],
                [-30.0, 0.0, zc, 1.0],
            ])
            .unwrap();
            c
        };
        let tangent_boss = horiz_cyl(14.0, 40.0);
        let (v, hit, inside) = kept(next_of(&tangent_boss, &[&filleted], right));
        assert!(
            close(v, 1_208.407_224_228) && hit == [0] && !inside,
            "{v} {hit:?}"
        );

        // Shifted up by 2 mm (top at z = 22 > 20), the boss runs over the torus crest: missed
        // against the filleted cylinder alone, and runs-on-past when a backstop wall catches it
        // behind the cylinder.
        let high_boss = horiz_cyl(16.0, 40.0);
        assert!(matches!(
            next_of(&high_boss, &[&filleted], right),
            ToNext::Missed { .. }
        ));
        let long_high_boss = horiz_cyl(16.0, 60.0);
        let backstop = make_box([25.0, -15.0, 0.0], [5.0, 30.0, 30.0]).unwrap();
        assert!(matches!(
            next_of(&long_high_boss, &[&filleted, &backstop], right),
            ToNext::RunsOnPast { body: 0, .. }
        ));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
