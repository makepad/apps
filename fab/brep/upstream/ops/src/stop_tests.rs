
    use super::*;
    use crate::sweep::{extrude, Curve, DraftCorner};
    use crate::{make_box, session};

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

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
