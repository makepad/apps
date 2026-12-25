
    use super::*;
    use crate::error::sweep::SweepFailure;
    use cad_values::{Plane, Vec2, Vec3 as V};

    fn v(x: f64, y: f64, z: f64) -> V {
        V::new(x, y, z)
    }

    fn line(a: V, b: V) -> PathSpan {
        PathSpan::Line { a, b }
    }

    /// The polyline through `pts`, one line a piece.
    fn polyline(pts: &[V]) -> SpaceSection {
        SpaceSection {
            spans: pts.windows(2).map(|w| line(w[0], w[1])).collect(),
        }
    }

    fn point(piece: usize, fraction: f64) -> SectionPoint {
        SectionPoint { piece, fraction }
    }

    fn near(a: V, b: V) -> bool {
        v3(a).distance(v3(b)) < 1e-9
    }

    /// Each matched section's vertices: its pieces' starts and the last one's end.
    fn vertices(s: &SpaceMatchedSection) -> Vec<V> {
        let mut out: Vec<V> = s.spans.iter().map(PathSpan::start).collect();
        out.extend(s.spans.last().map(PathSpan::end));
        out
    }

    fn assert_vertices(s: &SpaceMatchedSection, want: &[V]) {
        let got = vertices(s);
        assert_eq!(got.len(), want.len(), "{got:?}");
        for (g, w) in got.iter().zip(want) {
            assert!(near(*g, *w), "{got:?} != {want:?}");
        }
        // end to end
        for w in s.spans.windows(2) {
            assert!(near(w[0].end(), w[1].start()), "{:?}", s.spans);
        }
    }

    /// Two open zig-zag polylines in space, A through (0,0,0), (10,0,2), (20,0,0), (30,0,2),
    /// (40,0,0) and B the same at y = 20, with one connector from A's second vertex (the end of
    /// piece 0) to B's third (the end of piece 1). The connector bounds two strips: before it A
    /// has one run and B two, so A's is halved at (5,0,1); after it A has three and B two, so
    /// B's longer run is halved (both are 2 √26 long: the last of equal ones, from (30,20,2) to
    /// (40,20,0), at (35,20,1)). The matched sections have five pieces each, and their vertex 2
    /// pairs A's (10,0,2) with B's (20,20,0), which the loft's edge then joins.
    #[test]
    fn a_connector_pairs_zig_zags_in_space_strip_by_strip() {
        let a = polyline(&[
            v(0., 0., 0.),
            v(10., 0., 2.),
            v(20., 0., 0.),
            v(30., 0., 2.),
            v(40., 0., 0.),
        ]);
        let b = polyline(&[
            v(0., 20., 0.),
            v(10., 20., 2.),
            v(20., 20., 0.),
            v(30., 20., 2.),
            v(40., 20., 0.),
        ]);
        let m = match_open_space_loft_sections(
            &[a, b],
            &[],
            &[vec![point(0, 1.0), point(1, 1.0)]],
            100,
        )
        .unwrap();
        assert_vertices(
            &m.sections[0],
            &[
                v(0., 0., 0.),
                v(5., 0., 1.),
                v(10., 0., 2.),
                v(20., 0., 0.),
                v(30., 0., 2.),
                v(40., 0., 0.),
            ],
        );
        assert_vertices(
            &m.sections[1],
            &[
                v(0., 20., 0.),
                v(10., 20., 2.),
                v(20., 20., 0.),
                v(30., 20., 2.),
                v(35., 20., 1.),
                v(40., 20., 0.),
            ],
        );
        // Each piece is part of the given piece it says.
        assert_eq!(
            m.sections[0].from,
            vec![vec![0], vec![0], vec![1], vec![2], vec![3]]
        );
        assert_eq!(
            m.sections[1].from,
            vec![vec![0], vec![1], vec![2], vec![3], vec![3]]
        );
        assert!(m.sections.iter().all(|s| s.joins.iter().all(|j| !j)));
        // The connector is shown at vertex 2, at its points as given.
        let c = m.shown.iter().find(|c| c.connector == Some(0)).unwrap();
        assert_eq!(c.vertex, 2);
        assert_eq!(c.points, vec![point(0, 1.0), point(1, 1.0)]);
    }

    /// The planar match's own case (`open_sections_pair_strip_by_strip_at_a_connector`: a line
    /// cut in two at x = 60 on z = 0 and one line on z = 40, a connector at 0.5 of the first's
    /// first piece and 0.25 of the second) given as spans in space matches as it does there: the
    /// connector at (30, 0) and (20, 12.5), the second section's rest halved at (50, 16.25).
    #[test]
    fn spans_in_space_match_as_the_planar_sections_they_are() {
        let first = polyline(&[v(0., 0., 0.), v(60., 0., 0.), v(100., 0., 0.)]);
        let second = polyline(&[v(0., 10., 40.), v(80., 20., 40.)]);
        let m = match_open_space_loft_sections(
            &[first, second],
            &[],
            &[vec![point(0, 0.5), point(0, 0.25)]],
            100,
        )
        .unwrap();
        assert_vertices(
            &m.sections[0],
            &[
                v(0., 0., 0.),
                v(30., 0., 0.),
                v(60., 0., 0.),
                v(100., 0., 0.),
            ],
        );
        assert_vertices(
            &m.sections[1],
            &[
                v(0., 10., 40.),
                v(20., 12.5, 40.),
                v(50., 16.25, 40.),
                v(80., 20., 40.),
            ],
        );
    }

    /// A quarter circle of radius 10 round the z axis from (10,0,0), cut by a connector at half
    /// its parameter, is cut at 45°, (5√2, 5√2, 0): two arcs of π/4 each, the second starting
    /// there; the other section, a line from (0,0,30) to (0,10,30), is cut at its half, (0,5,30).
    #[test]
    fn an_arc_is_cut_by_its_angle() {
        let arc = SpaceSection {
            spans: vec![PathSpan::Arc {
                a: v(10., 0., 0.),
                center: v(0., 0., 0.),
                axis: v(0., 0., 1.),
                angle: std::f64::consts::FRAC_PI_2,
            }],
        };
        let other = polyline(&[v(10., 0., 30.), v(0., 10., 30.)]);
        let m = match_open_space_loft_sections(
            &[arc, other],
            &[],
            &[vec![point(0, 0.5), point(0, 0.5)]],
            100,
        )
        .unwrap();
        let h = 5.0 * 2f64.sqrt();
        assert_vertices(
            &m.sections[0],
            &[v(10., 0., 0.), v(h, h, 0.), v(0., 10., 0.)],
        );
        for s in &m.sections[0].spans {
            let PathSpan::Arc { angle, center, .. } = s else {
                panic!("{s:?}")
            };
            assert!((angle - std::f64::consts::FRAC_PI_4).abs() < 1e-12);
            assert!(near(*center, v(0., 0., 0.)));
        }
        assert_vertices(
            &m.sections[1],
            &[v(10., 0., 30.), v(5., 5., 30.), v(0., 10., 30.)],
        );
    }

    /// A cubic Bézier span cut at half its parameter is cut at its de Casteljau midpoint,
    /// (P0 + 3 P1 + 3 P2 + P3) / 8, and the halves are exactly its halves: the first's control
    /// points P0, (P0 + P1)/2, (P0 + 2 P1 + P2)/4 and the midpoint.
    #[test]
    fn a_bezier_span_is_cut_by_de_casteljau() {
        let p = [
            v(0., 0., 0.),
            v(10., 0., 10.),
            v(20., 10., 10.),
            v(30., 10., 0.),
        ];
        let bez = SpaceSection {
            spans: vec![PathSpan::Bezier(SpaceBezier::cubic(p).unwrap())],
        };
        let other = polyline(&[v(0., 40., 0.), v(30., 40., 0.)]);
        let m = match_open_space_loft_sections(
            &[bez, other],
            &[],
            &[vec![point(0, 0.5), point(0, 0.5)]],
            100,
        )
        .unwrap();
        let mid = (p[0] + p[1] * 3.0 + p[2] * 3.0 + p[3]) * 0.125;
        assert_vertices(&m.sections[0], &[p[0], mid, p[3]]);
        let PathSpan::Bezier(first) = m.sections[0].spans[0] else {
            panic!()
        };
        let want = [
            p[0],
            (p[0] + p[1]) * 0.5,
            (p[0] + p[1] * 2.0 + p[2]) * 0.25,
            mid,
        ];
        for (q, w) in first.ctrl().iter().zip(want) {
            assert!(near(q.project().unwrap(), w), "{:?}", first.ctrl());
        }
    }

    /// A section given the other way round is turned to run as the one before it, and its
    /// connector's place turned with it: B from (40,20,0) back to (0,20,0) with the connector
    /// at the end of its piece 2 (the vertex (20,20,0)) matches as the forward B does with the
    /// connector at the end of piece 1.
    #[test]
    fn a_section_given_backwards_is_turned_with_its_connector() {
        let a = polyline(&[
            v(0., 0., 0.),
            v(10., 0., 2.),
            v(20., 0., 0.),
            v(30., 0., 2.),
            v(40., 0., 0.),
        ]);
        let back = polyline(&[
            v(40., 20., 0.),
            v(30., 20., 2.),
            v(20., 20., 0.),
            v(10., 20., 2.),
            v(0., 20., 0.),
        ]);
        let m = match_open_space_loft_sections(
            &[a, back],
            &[],
            &[vec![point(0, 1.0), point(2, 0.0)]],
            100,
        )
        .unwrap();
        assert_vertices(
            &m.sections[1],
            &[
                v(0., 20., 0.),
                v(10., 20., 2.),
                v(20., 20., 0.),
                v(30., 20., 2.),
                v(35., 20., 1.),
                v(40., 20., 0.),
            ],
        );
        assert_eq!(
            m.shown
                .iter()
                .find(|c| c.connector == Some(0))
                .unwrap()
                .vertex,
            2
        );
    }

    /// Zig-zags A of two lines and B of three without connectors: A's last (as long as its first)
    /// is halved at (15,0,1), so B's (20,20,0) pairs with that; every joint between runs is
    /// shown. Half way along B's last line, (25,20,1), lies half way along A's last half, at
    /// three quarters of its second line, (17.5,0,0.5). B drawn from its far end pairs alike.
    #[test]
    fn a_point_is_paired_as_the_loft_pairs_it() {
        let a = polyline(&[v(0., 0., 0.), v(10., 0., 2.), v(20., 0., 0.)]);
        let b = [
            v(0., 20., 0.),
            v(10., 20., 2.),
            v(20., 20., 0.),
            v(30., 20., 2.),
        ];
        let mut back = b;
        back.reverse();
        for (b, piece) in [(polyline(&b), 2), (polyline(&back), 0)] {
            let both = [a.clone(), b];
            let shown = match_open_space_loft_sections(&both, &[], &[], 100)
                .unwrap()
                .shown;
            assert_eq!(
                shown.iter().map(|c| c.vertex).collect::<Vec<_>>(),
                [0, 1, 2, 3]
            );
            let pair = space_paired_points(&both, &[], &[], 1, point(piece, 0.5), 100)
                .unwrap()
                .unwrap();
            assert_eq!((pair[0].piece, pair[1]), (1, point(piece, 0.5)), "{pair:?}");
            assert!((pair[0].fraction - 0.75).abs() < 1e-12, "{pair:?}");
            assert!(space_paired_points(&both, &[], &[], 1, point(7, 0.5), 100)
                .unwrap()
                .is_none());
            assert!(space_paired_points(&both, &[], &[], 1, point(0, f64::NAN), 100).is_err());
        }
    }

    /// The cubic with control points (24,-9), (-8,13), (-8,-13), (24,9) is at (6,0) at a quarter
    /// and at three quarters of its parameter. Each pairs with its own share of a line beside it,
    /// also turned round, and so does the line's with the curve's.
    #[test]
    fn a_point_where_a_section_crosses_itself_is_paired_on_its_own_pass() {
        let ctrl = [(24., -9.), (-8., 13.), (-8., -13.), (24., 9.)]
            .map(|(x, y)| HPoint::weighted(v(x, y, 0.), 1.));
        let ring = PathSpan::Bezier(SpaceBezier::new(&ctrl).unwrap());
        for t in [0.25, 0.75] {
            assert!(near(ring.point_at(t), v(6., 0., 0.)), "{t}");
        }
        let beside = [v(0., 0., 50.), v(32., 0., 50.)];
        for ring_back in [false, true] {
            let curve = if ring_back { ring.reversed() } else { ring };
            for line_back in [false, true] {
                let [a, b] = beside;
                let line = if line_back { line(b, a) } else { line(a, b) };
                let both = [curve, line].map(|s| SpaceSection { spans: vec![s] });
                for t in [0.25, 0.5, 0.75, 0.9] {
                    let pair = space_paired_points(&both, &[], &[], 0, point(0, t), 100)
                        .unwrap()
                        .unwrap();
                    let u = pair[1].fraction;
                    let back = space_paired_points(&both, &[], &[], 1, point(0, u), 100)
                        .unwrap()
                        .unwrap();
                    assert!(
                        (back[0].fraction - t).abs() < 1e-6,
                        "{t}: {pair:?} {back:?}"
                    );
                    // the ends pair one way round or the other, whichever way the match turns
                    assert!(
                        (u - t).abs() < 1e-6 || (u - (1.0 - t)).abs() < 1e-6,
                        "{t}: {pair:?}"
                    );
                }
                let quarter = |t: f64| {
                    space_paired_points(&both, &[], &[], 0, point(0, t), 100)
                        .unwrap()
                        .unwrap()[1]
                        .fraction
                };
                assert!((quarter(0.25) + quarter(0.75) - 1.0).abs() < 1e-6);
                assert!((quarter(0.25) - quarter(0.75)).abs() > 0.49);
            }
        }
    }

    /// Two connectors in one order on A and the other on B are refused as crossing, as on
    /// planar sections.
    #[test]
    fn crossing_connectors_are_refused_in_space_too() {
        let a = polyline(&[v(0., 0., 0.), v(10., 0., 2.), v(20., 0., 0.)]);
        let b = polyline(&[v(0., 20., 0.), v(10., 20., 2.), v(20., 20., 0.)]);
        let e = match_open_space_loft_sections(
            &[a, b],
            &[],
            &[
                vec![point(0, 0.5), point(1, 0.5)],
                vec![point(1, 0.5), point(0, 0.5)],
            ],
            100,
        )
        .unwrap_err();
        assert!(
            matches!(
                e.failure().map(|f| &f.reason),
                Some(crate::error::Reason::Sweep(
                    SweepFailure::LoftConnectorsCross { .. }
                ))
            ),
            "{e:?}"
        );
    }

    /// A sketch arc on a tilted plane is the arc in space: cut at half its parameter at its
    /// angle's half. The plane through the origin with x = (1,0,0) and y = (0,√½,√½); the arc of
    /// radius 10 round the plane's origin from local (10, 0) a quarter turn: cut at local
    /// (5√2, 5√2), in space (5√2, 5, 5).
    #[test]
    fn a_sketch_curve_is_matched_as_the_curve_in_space() {
        let r = 0.5f64.sqrt();
        let plane = Plane {
            origin: v(0., 0., 0.),
            x: v(1., 0., 0.),
            y: v(0., r, r),
        };
        let seg = SketchSeg::Arc {
            center: Vec2::new(0., 0.),
            radius: 10.,
            start: 0.,
            sweep: std::f64::consts::FRAC_PI_2,
        };
        let tilted = SpaceSection {
            spans: vec![PathSpan::Curve { plane, seg }],
        };
        let other = polyline(&[v(10., 0., 30.), v(0., 10., 30.)]);
        let m = match_open_space_loft_sections(
            &[tilted, other],
            &[],
            &[vec![point(0, 0.5), point(0, 0.5)]],
            100,
        )
        .unwrap();
        let h = 5.0 * 2f64.sqrt();
        assert_vertices(
            &m.sections[0],
            &[v(10., 0., 0.), v(h, 5., 5.), v(0., 10. * r, 10. * r)],
        );
    }

    /// The nearest point of a section: on a line from (0,0,0) to (10,0,0) followed by one to
    /// (10,10,0), the point (3, 4, 0) is nearest piece 0 at 0.3, 4 away; (10, 7, 2) is on piece
    /// 1 at 0.7, 2 away; a point that is not finite is refused.
    #[test]
    fn the_nearest_point_of_a_section_in_space() {
        let s = polyline(&[v(0., 0., 0.), v(10., 0., 0.), v(10., 10., 0.)]);
        let (p, d) = space_section_point_nearest(&s, v(3., 4., 0.))
            .unwrap()
            .unwrap();
        assert_eq!(p.piece, 0);
        assert!(
            (p.fraction - 0.3).abs() < 1e-12 && (d - 4.0).abs() < 1e-12,
            "{p:?} {d}"
        );
        let (p, d) = space_section_point_nearest(&s, v(10., 7., 2.))
            .unwrap()
            .unwrap();
        assert_eq!(p.piece, 1);
        assert!(
            (p.fraction - 0.7).abs() < 1e-12 && (d - 2.0).abs() < 1e-12,
            "{p:?} {d}"
        );
        assert!(space_section_point_nearest(&s, v(f64::NAN, 0., 0.)).is_err());
        // A piece that runs to a point that is not finite does not evaluate, wherever it is.
        let bad = SpaceSection {
            spans: vec![
                line(v(0., 0., 0.), v(f64::NAN, 0., 0.)),
                line(v(0., 0., 0.), v(10., 0., 0.)),
            ],
        };
        assert!(space_section_point_nearest(&bad, v(3., 4., 0.)).is_err());
        assert!(
            space_section_point_nearest(&SpaceSection { spans: vec![] }, v(0., 0., 0.))
                .unwrap()
                .is_none()
        );
    }

    /// A curve drawn as two lines, (0,0,0) to (10,0,0) to (10,10,0), takes half the fraction
    /// each: 0.25 is the first's middle (5,0,0), 0.75 the second's (10,5,0), 1 the end; a
    /// fraction that is not a number, or no spans, has no point.
    #[test]
    fn a_curves_point_at_a_fraction_shares_it_among_its_spans() {
        let s = polyline(&[v(0., 0., 0.), v(10., 0., 0.), v(10., 10., 0.)]);
        assert!(near(
            space_curve_point(&s.spans, 0.25).unwrap(),
            v(5., 0., 0.)
        ));
        assert!(near(
            space_curve_point(&s.spans, 0.75).unwrap(),
            v(10., 5., 0.)
        ));
        assert!(near(
            space_curve_point(&s.spans, 1.0).unwrap(),
            v(10., 10., 0.)
        ));
        assert!(space_curve_point(&s.spans, f64::NAN).is_none());
        assert!(space_curve_point(&[], 0.5).is_none());
    }

    /// A curve drawn as two lines, (0,0,0) to (10,0,0) to (10,10,0): the point (5, 3, 0) is
    /// nearest the first's middle, fraction 0.5 · 1/2 = 0.25, 3 away; (12, 7.5, 0) the second's
    /// three quarters, (1 + 0.75)/2 = 0.875, 2 away; the end is 1. Each fraction's point is the
    /// point again ([`space_curve_point`]). No spans: none; a point that is not finite: refused.
    #[test]
    fn a_curves_fraction_nearest_a_point_is_its_points_inverse() {
        let s = polyline(&[v(0., 0., 0.), v(10., 0., 0.), v(10., 10., 0.)]);
        for (p, want, gap) in [
            (v(5., 3., 0.), 0.25, 3.0),
            (v(12., 7.5, 0.), 0.875, 2.0),
            (v(10., 10., 0.), 1.0, 0.0),
        ] {
            let (f, d) = space_curve_fraction(&s.spans, p).unwrap().unwrap();
            assert!(
                (f - want).abs() < 1e-12 && (d - gap).abs() < 1e-12,
                "{f} {d}"
            );
            let back = space_curve_point(&s.spans, f).unwrap();
            assert!(v3(back).distance(v3(p)) <= gap + 1e-12);
        }
        assert!(space_curve_fraction(&[], v(0., 0., 0.)).unwrap().is_none());
        assert!(space_curve_fraction(&s.spans, v(f64::NAN, 0., 0.)).is_err());
    }

    /// Each end of a piece has its own direction. The cubic with control points (0,0,0) twice,
    /// (10,0,0) and (20,0,0) has no derivative at its start (3 (P1 - P0) = 0), so its start runs
    /// towards the first control point apart from it, along +x; its end's derivative is
    /// 3 (P3 - P2) = (30,0,0), along +x too. A line's ends both run along it, and a line of no
    /// length has no direction.
    #[test]
    fn each_end_of_a_piece_in_space_has_its_own_direction() {
        let x = Vec3::new(1.0, 0.0, 0.0);
        let close = |a: Vec3, b: Vec3| a.distance(b) < 1e-12;
        let c = PathSpan::Bezier(
            SpaceBezier::cubic([v(0., 0., 0.), v(0., 0., 0.), v(10., 0., 0.), v(20., 0., 0.)])
                .unwrap(),
        );
        assert!(close(c.direction(false), x), "{:?}", c.direction(false));
        assert!(close(c.direction(true), x), "{:?}", c.direction(true));
        let l = line(v(1., 2., 3.), v(1., 2., 7.));
        let z = Vec3::new(0.0, 0.0, 1.0);
        assert!(close(l.direction(false), z) && close(l.direction(true), z));
        let dot = line(v(1., 2., 3.), v(1., 2., 3.));
        assert!(close(dot.direction(false), Vec3::new(0.0, 0.0, 0.0)));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
