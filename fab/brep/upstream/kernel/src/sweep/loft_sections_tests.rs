
    use std::f64::consts::PI;

    use super::*;

    fn p(x: f64, y: f64) -> Vec2 {
        Vec2::new(x, y)
    }

    fn line(a: (f64, f64), b: (f64, f64)) -> Seg2 {
        Seg2::Line {
            a: p(a.0, a.1),
            b: p(b.0, b.1),
        }
    }

    #[test]
    fn ordered_section_ends_respect_the_sketch_join_tolerance() {
        let first = line((0.0, 0.0), (1.0, 0.0));
        let last = |dy| line((1.0, 0.0), (6e-7, dy));
        assert!(section_ends_meet(&first, &last(7e-7), 1e-6));
        assert!(!section_ends_meet(&first, &last(9e-7), 1e-6));
        assert!(!section_ends_meet(&first, &last(f64::NAN), 1e-6));
    }

    /// The closed polygon through `pts`.
    fn poly(pts: &[(f64, f64)]) -> Vec<Seg2> {
        (0..pts.len())
            .map(|i| line(pts[i], pts[(i + 1) % pts.len()]))
            .collect()
    }

    /// A counter-clockwise arc about `c` from `a` to `b`.
    fn arc(c: (f64, f64), a: (f64, f64), b: (f64, f64)) -> Seg2 {
        let start = det::atan2(a.1 - c.1, a.0 - c.0);
        let sweep = (det::atan2(b.1 - c.1, b.0 - c.0) - start).rem_euclid(2.0 * PI);
        Seg2::Arc {
            center: p(c.0, c.1),
            radius: len(p(a.0 - c.0, a.1 - c.1)),
            start,
            sweep,
        }
    }

    /// A section on the plane z = `z`, sketch axes along X and Y.
    fn at(z: f64, segs: Vec<Seg2>) -> LoftSection {
        LoftSection {
            origin: Vec3::new(0.0, 0.0, z),
            x: Vec3::new(1.0, 0.0, 0.0),
            y: Vec3::new(0.0, 1.0, 0.0),
            segs,
        }
    }

    fn starts(m: &MatchedSection) -> Vec<Vec2> {
        m.segs.iter().map(Seg2::start).collect()
    }

    fn near(a: Vec2, b: (f64, f64)) -> bool {
        dist(a, p(b.0, b.1)) < 1e-9
    }

    /// The vertex of the second section that vertex `a` of the first runs to.
    fn partner(m: &[MatchedSection], a: (f64, f64)) -> Vec2 {
        let k = starts(&m[0]).iter().position(|q| near(*q, a)).unwrap();
        starts(&m[1])[k]
    }

    /// Every segment has length, and each runs over at least one given segment.
    fn sound(m: &[MatchedSection]) {
        for s in m {
            assert_eq!(s.segs.len(), s.from.len());
            assert!(s.segs.iter().all(|x| length(x) > 0.0), "{:?}", s.segs);
            assert!(s.from.iter().all(|f| !f.is_empty()));
        }
    }

    /// The next number of a fixed sequence, in [0, 1).
    fn next(seed: &mut u64) -> f64 {
        *seed = seed
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (*seed >> 11) as f64 / (1u64 << 53) as f64
    }

    /// A counter-clockwise polygon of `n` vertices round `centre`, each at its own angle and
    /// distance (so the polygon is star-shaped but neither convex nor regular).
    fn random_polygon(seed: &mut u64, n: usize, centre: Vec2) -> Vec<Seg2> {
        let pts: Vec<(f64, f64)> = (0..n)
            .map(|k| {
                let a = (k as f64 + 0.8 * next(seed)) * std::f64::consts::TAU / n as f64;
                let q = centre + from_angle(a) * (5.0 + 10.0 * next(seed));
                (q.x, q.y)
            })
            .collect();
        poly(&pts)
    }

    /// The pairing's view of `l`, in the plane's own axes.
    fn side(l: &[Seg2]) -> Side<'_> {
        let frame = Frame::new(p(1.0, 0.0), p(0.0, 1.0), l);
        Side::new(l, frame).unwrap()
    }

    /// The search between neighbouring starts' walks finds a walk as cheap as trying every start
    /// over the whole grid.
    #[test]
    fn the_search_over_starts_is_as_good_as_trying_every_start() {
        let mut seed = 11u64;
        for _ in 0..80 {
            let m = 3 + (next(&mut seed) * 10.0) as usize;
            let n = 3 + (next(&mut seed) * 10.0) as usize;
            let a = random_polygon(&mut seed, m, Vec2::ZERO);
            let offset = p(next(&mut seed) * 4.0, next(&mut seed) * 4.0);
            let b = random_polygon(&mut seed, n, offset);
            let g = Grid {
                a: side(&a),
                b: side(&b),
            };
            let fast = best_walk(&g).unwrap();
            let slow = (0..n)
                .filter_map(|s| walk(&g, s, &vec![0; m + 1], &vec![2 * n; m + 1]))
                .map(|w| w.cost)
                .fold(f64::INFINITY, f64::min);
            assert!(
                (fast.cost - slow).abs() <= 1e-9 * slow.max(1.0),
                "{m} by {n}: {} against {slow}",
                fast.cost
            );
            // Its steps use every vertex of both loops once.
            let count = |s: Step| fast.steps.iter().filter(|x| **x == s).count();
            assert_eq!(count(Step::Pair) + count(Step::A), m);
            assert_eq!(count(Step::Pair) + count(Step::B), n);
        }
    }

    /// A 25 × 15 rectangle ending in a point (two tangent arcs meeting at (37, 7.5)) lofted 15 up
    /// to a 40.4 × 25 slot, both symmetric about y = 7.5. The slot's four segments have to become
    /// five: each slot vertex pairs with the corner it lines up with and the point with the
    /// middle of the round end (splitting the slot's longest segment in half split a long side).
    #[test]
    fn a_point_pairs_with_the_middle_of_a_round_end() {
        let tip = (37.0, 7.5);
        let point = vec![
            line((0.0, 0.0), (25.0, 0.0)),
            arc((25.0, 13.35), (25.0, 0.0), tip),
            arc((25.0, 1.65), tip, (25.0, 15.0)),
            line((25.0, 15.0), (0.0, 15.0)),
            line((0.0, 15.0), (0.0, 0.0)),
        ];
        let x = 35.4;
        let slot = vec![
            line((-5.0, 20.0), (-5.0, -5.0)),
            line((-5.0, -5.0), (x, -5.0)),
            arc((x, 7.5), (x, -5.0), (x, 20.0)),
            line((x, 20.0), (-5.0, 20.0)),
        ];
        let m = match_loft_sections(&[at(0.0, point), at(15.0, slot)], 100).unwrap();
        sound(&m);
        assert_eq!((m[0].segs.len(), m[1].segs.len()), (5, 5));
        assert!(
            near(partner(&m, tip), (x + 12.5, 7.5)),
            "{:?}",
            partner(&m, tip)
        );
        for (a, b) in [
            ((0.0, 0.0), (-5.0, -5.0)),
            ((25.0, 0.0), (x, -5.0)),
            ((25.0, 15.0), (x, 20.0)),
            ((0.0, 15.0), (-5.0, 20.0)),
        ] {
            assert!(
                near(partner(&m, a), b),
                "{a:?} runs to {:?}",
                partner(&m, a)
            );
        }
    }

    /// Two hood profiles (a thin band with a hooked lip at each end): 17 and 18 vertices, and
    /// each has a vertex the other lacks, on a straight side or nearly so (the second's right side
    /// has a point on it at (27.6, 40.8), its left side one at (-22.8, 41.25); the first's arch one
    /// at (-11.25, 48.47)).
    const HOOD_A: [(f64, f64); 17] = [
        (22.275732672046672, 42.4194875370215),
        (24.15373450104431, 42.5852135407361),
        (24.15373450104431, 46.40321410660799),
        (13.601185077757782, 48.265425651573544),
        (-7.956143139645345, 49.24551439515723),
        (-11.252079715296125, 48.4718337596306),
        (-18.555464567800477, 45.80523471830436),
        (-18.50202907367915, 43.007831671402265),
        (-17.2, 42.906809746055835),
        (-17.2, 41.46),
        (-18.723959594727756, 41.251188115959096),
        (-22.8, 41.251188115959096),
        (-22.8, 52.6),
        (27.600000000000005, 52.6),
        (27.600000000000005, 40.800000000000004),
        (24.1, 40.800000000000004),
        (22.31070331305888, 40.957898711557526),
    ];

    /// The second hood profile ([`HOOD_A`]).
    const HOOD_B: [(f64, f64); 18] = [
        (-22.8, 41.251188115959096),
        (-22.8, 52.6),
        (27.600000000000005, 52.6),
        (27.600000000000005, 40.800000000000004),
        (27.600000000000005, 38.0),
        (24.0, 38.0),
        (22.405477280919964, 38.20705014188878),
        (22.405477280919964, 39.550000000000004),
        (24.924192673472707, 39.772267172447684),
        (24.924192673472707, 42.84813511542108),
        (15.250770475114546, 45.97354789328374),
        (-9.315605172301247, 47.10818298471791),
        (-19.42968353817282, 42.3110290048853),
        (-19.42968353817282, 40.25972628736644),
        (-17.525020629683333, 40.10220901755372),
        (-17.525020629683333, 38.64960388282376),
        (-19.327507117348198, 38.51668382378396),
        (-22.398563727493077, 38.51668382378396),
    ];

    /// A hood profile on the plane x = `x` (sketch x along Y, sketch y along Z).
    fn hood(x: f64, pts: &[(f64, f64)]) -> LoftSection {
        LoftSection {
            origin: Vec3::new(x, 0.0, 0.0),
            x: Vec3::new(0.0, 1.0, 0.0),
            y: Vec3::new(0.0, 0.0, 1.0),
            segs: poly(pts),
        }
    }

    /// Each corner of the first hood profile runs to the corner of the second it lines up with,
    /// and each of the three vertices only one has splits the other's side where it lands: 19
    /// vertices in each section. Splitting the one with fewer vertices to 18 shifted one of the
    /// lips by a vertex.
    #[test]
    fn corners_pair_when_each_profile_has_a_vertex_the_other_lacks() {
        let m = match_loft_sections(&[hood(29.0, &HOOD_A), hood(50.0, &HOOD_B)], 100).unwrap();
        sound(&m);
        assert_eq!((m[0].segs.len(), m[1].segs.len()), (19, 19));
        let pairs = [
            (0, 7),
            (1, 8),
            (2, 9),
            (3, 10),
            (4, 11),
            (6, 12),
            (7, 13),
            (8, 14),
            (9, 15),
            (10, 16),
            (11, 17),
            (12, 1),
            (13, 2),
            (14, 4),
            (15, 5),
            (16, 6),
        ];
        for (i, j) in pairs {
            assert!(
                near(partner(&m, HOOD_A[i]), HOOD_B[j]),
                "{:?} runs to {:?}",
                HOOD_A[i],
                partner(&m, HOOD_A[i])
            );
        }
        let back = |b: (f64, f64)| {
            let k = starts(&m[1]).iter().position(|q| near(*q, b)).unwrap();
            starts(&m[0])[k]
        };
        // The second profile's point on its left side splits the first's left side, and its point
        // on the right side the first's right side.
        let q = back(HOOD_B[0]);
        assert!(
            (q.x + 22.8).abs() < 1e-9 && q.y > 41.25 && q.y < 52.6,
            "{q:?}"
        );
        let q = back(HOOD_B[3]);
        assert!(
            (q.x - 27.6).abs() < 1e-9 && q.y > 40.8 && q.y < 52.6,
            "{q:?}"
        );
        // The first profile's vertex on its arch splits the second's arch between the corners
        // either side of it.
        let (r, a, b) = (
            partner(&m, HOOD_A[5]),
            p(HOOD_B[11].0, HOOD_B[11].1),
            p(HOOD_B[12].0, HOOD_B[12].1),
        );
        let along = dot(r - a, b - a) / len2(b - a);
        assert!(
            ((r.x - a.x) * (b.y - a.y) - (r.y - a.y) * (b.x - a.x)).abs() < 1e-9 * len2(b - a)
                && along > 0.0
                && along < 1.0,
            "{r:?}"
        );
        // The sections given the other way round pair the same points.
        let r = match_loft_sections(&[hood(50.0, &HOOD_B), hood(29.0, &HOOD_A)], 100).unwrap();
        let mut ab: Vec<(Vec2, Vec2)> = starts(&m[0]).into_iter().zip(starts(&m[1])).collect();
        let mut ba: Vec<(Vec2, Vec2)> = starts(&r[1]).into_iter().zip(starts(&r[0])).collect();
        let key = |x: &(Vec2, Vec2)| (x.0.x, x.0.y);
        ab.sort_by(|x, y| key(x).partial_cmp(&key(y)).unwrap());
        ba.sort_by(|x, y| key(x).partial_cmp(&key(y)).unwrap());
        assert_eq!(ab.len(), ba.len());
        for (x, y) in ab.iter().zip(&ba) {
            assert!(
                dist(x.0, y.0) < 1e-9 && dist(x.1, y.1) < 1e-9,
                "{x:?} vs {y:?}"
            );
        }
    }

    /// Three sections, the first hood profile, the second, then the first again: the middle one
    /// gains the vertex only the outer ones have, so all three get the same 19 vertices and the
    /// outer two are cut alike.
    #[test]
    fn three_sections_pair_each_with_the_next() {
        let m = match_loft_sections(
            &[
                hood(29.0, &HOOD_A),
                hood(50.0, &HOOD_B),
                hood(71.0, &HOOD_A),
            ],
            100,
        )
        .unwrap();
        sound(&m);
        let counts: Vec<usize> = m.iter().map(|s| s.segs.len()).collect();
        assert_eq!(counts, [19, 19, 19]);
        for (a, b) in starts(&m[0]).iter().zip(starts(&m[2])) {
            assert!(dist(*a, b) < 1e-9, "{a:?} vs {b:?}");
        }
        for (i, j) in [(15, 5), (10, 16), (14, 4)] {
            assert!(near(partner(&m, HOOD_A[i]), HOOD_B[j]));
        }
    }

    /// A rectangle with a point in the middle of its left side lofted to one with a point in the
    /// middle of its right side: each point splits the other rectangle's side, so every vertex
    /// runs straight up (pairing the five vertices in turn joined the left point to a corner).
    #[test]
    fn a_point_only_the_other_section_has_splits_a_straight_side() {
        let left = poly(&[
            (0.0, 0.0),
            (40.0, 0.0),
            (40.0, 20.0),
            (0.0, 20.0),
            (0.0, 10.0),
        ]);
        let right = poly(&[
            (0.0, 0.0),
            (40.0, 0.0),
            (40.0, 10.0),
            (40.0, 20.0),
            (0.0, 20.0),
        ]);
        let m = match_loft_sections(&[at(0.0, left), at(30.0, right)], 100).unwrap();
        sound(&m);
        assert_eq!(m[0].segs.len(), 6);
        for (a, b) in starts(&m[0]).iter().zip(starts(&m[1])) {
            assert!(dist(*a, b) < 1e-9, "{a:?} runs to {b:?}");
        }
    }

    /// The rectangle with a point on its left side and the one with a point on its right side
    /// ([`a_point_only_the_other_section_has_splits_a_straight_side`]), the second on a plane
    /// tilted 30 degrees about X, then on a plane facing back (its sketch y down, the profile
    /// drawn mirrored so it is the same in space): the frame carried from plane to plane pairs
    /// the same points.
    #[test]
    fn tilted_and_turned_planes_pair_the_same_points() {
        let left = poly(&[
            (0.0, 0.0),
            (40.0, 0.0),
            (40.0, 20.0),
            (0.0, 20.0),
            (0.0, 10.0),
        ]);
        let right = [
            (0.0, 0.0),
            (40.0, 0.0),
            (40.0, 10.0),
            (40.0, 20.0),
            (0.0, 20.0),
        ];
        let (c, s) = (det::cos(PI / 6.0), det::sin(PI / 6.0));
        let tilted = LoftSection {
            origin: Vec3::new(0.0, 0.0, 30.0),
            x: Vec3::new(1.0, 0.0, 0.0),
            y: Vec3::new(0.0, c, s),
            segs: poly(&right),
        };
        let mirrored: Vec<(f64, f64)> = right.iter().map(|&(x, y)| (x, -y)).collect();
        let turned = LoftSection {
            origin: Vec3::new(0.0, 0.0, 30.0),
            x: Vec3::new(1.0, 0.0, 0.0),
            y: Vec3::new(0.0, -1.0, 0.0),
            segs: poly(&mirrored),
        };
        for (second, flip) in [(tilted, 1.0), (turned, -1.0)] {
            let m = match_loft_sections(&[at(0.0, left.clone()), second], 100).unwrap();
            sound(&m);
            assert_eq!((m[0].segs.len(), m[1].segs.len()), (6, 6));
            for (a, b) in starts(&m[0]).iter().zip(starts(&m[1])) {
                assert!(dist(*a, p(b.x, flip * b.y)) < 1e-9, "{a:?} runs to {b:?}");
            }
        }
    }

    /// A rectangle lofted to the same rectangle with its corners rounded (radius 4), both orders:
    /// each corner runs to a point near the middle of its rounded corner, and the rounded
    /// corners' ends split the rectangle's sides next to the corners (12 vertices each).
    #[test]
    fn a_corner_runs_to_the_middle_of_a_rounded_corner() {
        let (w, h, r) = (40.0, 20.0, 4.0);
        let corner = |c: (f64, f64), start: f64| Seg2::Arc {
            center: p(c.0, c.1),
            radius: r,
            start,
            sweep: PI / 2.0,
        };
        let rounded = vec![
            line((r, 0.0), (w - r, 0.0)),
            corner((w - r, r), -PI / 2.0),
            line((w, r), (w, h - r)),
            corner((w - r, h - r), 0.0),
            line((w - r, h), (r, h)),
            corner((r, h - r), PI / 2.0),
            line((0.0, h - r), (0.0, r)),
            corner((r, r), PI),
        ];
        let square = poly(&[(0.0, 0.0), (w, 0.0), (w, h), (0.0, h)]);
        for flip in [false, true] {
            let secs = if flip {
                [at(0.0, rounded.clone()), at(20.0, square.clone())]
            } else {
                [at(0.0, square.clone()), at(20.0, rounded.clone())]
            };
            let m = match_loft_sections(&secs, 100).unwrap();
            sound(&m);
            assert!(m.iter().all(|s| s.segs.len() == 12));
            let (sq, ro) = if flip { (&m[1], &m[0]) } else { (&m[0], &m[1]) };
            for (x, y, cx, cy) in [
                (0.0, 0.0, r, r),
                (w, 0.0, w - r, r),
                (w, h, w - r, h - r),
                (0.0, h, r, h - r),
            ] {
                let k = starts(sq).iter().position(|q| near(*q, (x, y))).unwrap();
                let (c, diagonal) = (p(cx, cy), p(x - cx, y - cy));
                let d = starts(ro)[k] - c;
                assert!(
                    (len(d) - r).abs() < 1e-9
                        && dot(d, diagonal) / (len(d) * len(diagonal))
                            > det::cos(10f64.to_radians()),
                    "corner ({x}, {y}) runs to {:?}",
                    starts(ro)[k]
                );
            }
        }
    }

    /// A circle between two squares: it splits at the squares' corner directions (four arcs) and
    /// starts at the one the squares' first corner points to.
    #[test]
    fn a_circle_between_two_sections_splits_at_their_corners() {
        let square = poly(&[(-10.0, -10.0), (10.0, -10.0), (10.0, 10.0), (-10.0, 10.0)]);
        let circle = vec![Seg2::Arc {
            center: Vec2::ZERO,
            radius: 10.0,
            start: 0.0,
            sweep: 2.0 * PI,
        }];
        let m = match_loft_sections(
            &[at(0.0, square.clone()), at(20.0, circle), at(40.0, square)],
            100,
        )
        .unwrap();
        sound(&m);
        let counts: Vec<usize> = m.iter().map(|s| s.segs.len()).collect();
        assert_eq!(counts, [4, 4, 4]);
        for (q, c) in starts(&m[0]).iter().zip(starts(&m[1])) {
            assert!(
                dist(*q * (1.0 / len(*q)) * 10.0, c) < 1e-9,
                "{q:?} runs to {c:?}"
            );
        }
        assert!(m[1].from.iter().all(|f| f == &[0]));
    }

    /// A segment of no length (a corner drawn twice) has no vertex of its own: the loft pairs the
    /// rest, and the piece before it runs over it.
    #[test]
    fn a_segment_of_no_length_is_left_out() {
        let mut twice = poly(&[(0.0, 0.0), (40.0, 0.0), (40.0, 20.0), (0.0, 20.0)]);
        twice.insert(1, line((40.0, 0.0), (40.0, 0.0)));
        let plain = poly(&[(0.0, 0.0), (40.0, 0.0), (40.0, 20.0), (0.0, 20.0)]);
        for secs in [
            [at(0.0, twice.clone()), at(10.0, plain.clone())],
            [at(0.0, plain.clone()), at(10.0, twice.clone())],
        ] {
            let m = match_loft_sections(&secs, 100).unwrap();
            sound(&m);
            assert_eq!((m[0].segs.len(), m[1].segs.len()), (4, 4));
            let with = if secs[0].segs.len() == 5 {
                &m[0]
            } else {
                &m[1]
            };
            assert!(with.from.iter().any(|f| f == &[0, 1]), "{:?}", with.from);
            for (a, b) in starts(&m[0]).iter().zip(starts(&m[1])) {
                assert!(dist(*a, b) < 1e-9, "{a:?} runs to {b:?}");
            }
        }
    }

    /// A section with no area (a slit, there and back along one line) still pairs.
    #[test]
    fn a_section_with_no_area_pairs() {
        let slit = vec![
            line((-10.0, 0.0), (10.0, 0.0)),
            line((10.0, 0.0), (-10.0, 0.0)),
        ];
        let square = poly(&[(-10.0, -5.0), (10.0, -5.0), (10.0, 5.0), (-10.0, 5.0)]);
        let m = match_loft_sections(&[at(0.0, slit), at(10.0, square)], 100).unwrap();
        sound(&m);
        assert_eq!(m[0].segs.len(), m[1].segs.len());
    }

    /// Two lone vertices that land past the end of one segment of the other loop (two vertices a
    /// tenth of a nanometre before a corner) are cut apart along it, in order, not refused: to
    /// [`MIN_EDGE`] apart and from the corner, so the other loop gets no edge shorter than that.
    #[test]
    fn lone_vertices_landing_on_one_point_are_spread_apart() {
        let close = poly(&[
            (0.0, 0.0),
            (40.0 - 2e-10, 0.0),
            (40.0 - 1e-10, 0.0),
            (40.0, 0.0),
            (40.0, 20.0),
            (0.0, 20.0),
        ]);
        let plain = poly(&[(0.0, 0.0), (40.0, 0.0), (40.0, 20.0), (0.0, 20.0)]);
        let m = match_loft_sections(&[at(0.0, close), at(10.0, plain)], 100).unwrap();
        sound(&m);
        assert_eq!((m[0].segs.len(), m[1].segs.len()), (6, 6));
        for (a, b) in starts(&m[0]).iter().zip(starts(&m[1])) {
            assert!(dist(*a, b) < 2.0 * MIN_EDGE + 1e-9, "{a:?} runs to {b:?}");
        }
        let shortest = m[1].segs.iter().map(length).fold(f64::INFINITY, f64::min);
        assert!(
            shortest >= MIN_EDGE * (1.0 - 1e-9),
            "shortest edge {shortest}"
        );
    }

    /// The regular `n`-gon of radius `r` about the origin, its first vertex on +x.
    fn gon(n: usize, r: f64) -> Vec<Seg2> {
        let pts: Vec<(f64, f64)> = (0..n)
            .map(|k| {
                let q = from_angle(k as f64 * std::f64::consts::TAU / n as f64) * r;
                (q.x, q.y)
            })
            .collect();
        poly(&pts)
    }

    /// Sections whose grid would be past [`MAX_CELLS`] are paired through a band of it, not
    /// refused: two 5000-gons pair vertex for vertex, and a 3000-gon lofted to a 5000-gon of the
    /// same radius runs each vertex to the point of the other in about its direction.
    #[test]
    fn sections_too_large_for_the_whole_grid_are_paired_in_a_band() {
        let m = match_loft_sections(
            &[at(0.0, gon(5000, 10.0)), at(10.0, gon(5000, 20.0))],
            20_000,
        )
        .unwrap();
        sound(&m);
        assert_eq!((m[0].segs.len(), m[1].segs.len()), (5000, 5000));
        for (a, b) in starts(&m[0]).iter().zip(starts(&m[1])) {
            assert!(dist(*a * 2.0, b) < 1e-9, "{a:?} runs to {b:?}");
        }
        let m = match_loft_sections(
            &[at(0.0, gon(3000, 10.0)), at(10.0, gon(5000, 10.0))],
            20_000,
        )
        .unwrap();
        sound(&m);
        assert_eq!(m[0].segs.len(), m[1].segs.len());
        for (a, b) in starts(&m[0]).iter().zip(starts(&m[1])) {
            let turn = (angle(b) - angle(*a)).rem_euclid(2.0 * PI);
            assert!(
                turn.min(2.0 * PI - turn) < 2.0 * PI / 3000.0,
                "{a:?} runs to {b:?}"
            );
        }
        // Past the caller's bound, refused.
        assert!(
            match_loft_sections(&[at(0.0, gon(3000, 10.0)), at(10.0, gon(5000, 10.0))], 4000)
                .is_err()
        );
    }

    /// The 40 x 20 rectangle in 5000 segments, `split` of them along its bottom side or along its
    /// top side.
    fn split_rectangle(top: bool, split: usize) -> Vec<Seg2> {
        let mut pts = vec![(0.0, 0.0)];
        let along = |k: usize| 40.0 * k as f64 / split as f64;
        if top {
            pts.extend([(40.0, 0.0), (40.0, 20.0)]);
            pts.extend((1..split).map(|k| (40.0 - along(k), 20.0)));
            pts.push((0.0, 20.0));
        } else {
            pts.extend((1..split).map(|k| (along(k), 0.0)));
            pts.extend([(40.0, 0.0), (40.0, 20.0), (0.0, 20.0)]);
        }
        poly(&pts)
    }

    /// Two 5000-segment rectangles past [`MAX_CELLS`], one split along its bottom and the other
    /// along its top, pair all four corners: their vertex numbers differ by about 5000 at two of
    /// them, which no one turn of the numbering (lofts before the pairing) can line up.
    #[test]
    fn corners_pair_in_sections_too_large_for_the_whole_grid() {
        let (a, b) = (split_rectangle(false, 4997), split_rectangle(true, 4997));
        assert_eq!((a.len(), b.len()), (5000, 5000));
        let m = match_loft_sections(&[at(0.0, a), at(10.0, b)], 20_000).unwrap();
        sound(&m);
        assert_eq!(m[0].segs.len(), m[1].segs.len());
        for c in [p(0.0, 0.0), p(40.0, 0.0), p(40.0, 20.0), p(0.0, 20.0)] {
            let k = starts(&m[0])
                .iter()
                .position(|q| dist(*q, c) < 1e-12)
                .unwrap();
            assert!(
                dist(starts(&m[1])[k], c) < 1e-9,
                "{c:?} runs to {:?}",
                starts(&m[1])[k]
            );
        }
    }

    /// The `w` x `h` rectangle from (0, 0), its bottom, right, top and left sides each cut into
    /// `cuts` equal segments.
    fn cut_rectangle(w: f64, h: f64, cuts: [usize; 4]) -> Vec<Seg2> {
        let corners = [(0.0, 0.0), (w, 0.0), (w, h), (0.0, h)];
        let mut pts = Vec::new();
        for (k, &c) in cuts.iter().enumerate() {
            let (a, b) = (corners[k], corners[(k + 1) % 4]);
            for q in 0..c {
                let t = q as f64 / c as f64;
                pts.push((a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t));
            }
        }
        poly(&pts)
    }

    /// The band past [`MAX_CELLS`] finds the least-cost walk from its start over the whole grid
    /// where that walk is far from where the shares put it: a 10 x 1 and a 1.5 x 1 rectangle in
    /// 498 and 500 segments of about equal length (their corners at 45% and 30% of their
    /// perimeters), paired through a band of a hundredth of their grid (h = 39) and moved onto
    /// the walk, cost what the walk from the same start through the whole grid costs. (The search
    /// over every start finds one 1.8% cheaper here: the band keeps its one start.)
    #[test]
    fn the_band_finds_the_whole_grids_walk_from_its_start() {
        let a = cut_rectangle(10.0, 1.0, [227, 22, 227, 22]);
        let b = cut_rectangle(1.5, 1.0, [150, 100, 150, 100]);
        let frame = |segs: &[Seg2]| Frame::new(p(1.0, 0.0), p(0.0, 1.0), segs);
        let g = Grid {
            a: Side::new(&a, frame(&a)).unwrap(),
            b: Side::new(&b, frame(&b)).unwrap(),
        };
        let banded = banded_walk(&g, true, 40_000).unwrap();
        let (m, n) = (g.a.count(), g.b.count());
        let whole = walk(&g, banded.start, &vec![0; m + 1], &vec![2 * n; m + 1]).unwrap();
        assert!(
            (banded.cost - whole.cost).abs() <= 1e-9 * whole.cost,
            "band {} whole grid {}",
            banded.cost,
            whole.cost
        );
        let every = best_walk(&g).unwrap();
        assert!(every.cost <= banded.cost);
    }

    /// A square lofted to a diamond (a square turned 45 degrees, its corners on the axes) with a
    /// vertex in the middle of each side, where the square's corners point: each corner of the
    /// square runs straight up to the vertex in its direction, as lofts did before the pairing,
    /// not to a corner of the diamond (a turn of 45 degrees).
    #[test]
    fn a_square_to_a_diamond_runs_its_corners_straight_up() {
        let r = std::f64::consts::SQRT_2;
        let h = r / 2.0;
        let square = poly(&[(1.0, 1.0), (-1.0, 1.0), (-1.0, -1.0), (1.0, -1.0)]);
        let diamond = poly(&[
            (r, 0.0),
            (h, h),
            (0.0, r),
            (-h, h),
            (-r, 0.0),
            (-h, -h),
            (0.0, -r),
            (h, -h),
        ]);
        let m = match_loft_sections(&[at(0.0, square), at(10.0, diamond)], 100).unwrap();
        sound(&m);
        for c in [(1.0, 1.0), (-1.0, 1.0), (-1.0, -1.0), (1.0, -1.0)] {
            let q = partner(&m, c);
            assert!(near(q, (c.0 * h, c.1 * h)), "{c:?} runs to {q:?}");
        }
    }

    /// A stadium (two half circles of radius 0.5 joined by straight sides `side` long) as a
    /// polygon of `n` vertices at equal lengths along it.
    fn stadium(side: f64, n: usize) -> Vec<Seg2> {
        let r = 0.5;
        let total = 2.0 * side + 2.0 * PI * r;
        let at_length = |d: f64| -> (f64, f64) {
            let half = side / 2.0;
            let arc = PI * r;
            if d < side {
                (-half + d, -r)
            } else if d < side + arc {
                let a = -PI / 2.0 + (d - side) / r;
                (half + r * det::cos(a), r * det::sin(a))
            } else if d < 2.0 * side + arc {
                (half - (d - side - arc), r)
            } else {
                let a = PI / 2.0 + (d - 2.0 * side - arc) / r;
                (-half + r * det::cos(a), r * det::sin(a))
            }
        };
        let pts: Vec<(f64, f64)> = (0..n)
            .map(|k| at_length(total * k as f64 / n as f64))
            .collect();
        poly(&pts)
    }

    /// Stadiums of 14 000 and of 12 000 vertices each, of different proportions (straight sides
    /// 9 against 0.5, and 30 against 0.5), past [`MAX_CELLS`]: lofts built them before the
    /// pairing, and the pairing builds them, within the kernel's 20 000 segments.
    #[test]
    fn large_stadiums_of_different_proportions_pair() {
        for (n, side) in [(14_000, 9.0), (12_000, 30.0)] {
            let m = match_loft_sections(
                &[at(0.0, stadium(side, n)), at(10.0, stadium(0.5, n))],
                20_000,
            )
            .unwrap();
            sound(&m);
            assert_eq!(m[0].segs.len(), m[1].segs.len());
            assert!(m[0].segs.len() <= 20_000, "{}", m[0].segs.len());
        }
    }

    /// A `w` x 1 rectangle whose bottom is a comb of `teeth` teeth 0.1 deep: every vertex of the
    /// comb a sharp corner.
    fn comb(w: f64, teeth: usize) -> Vec<Seg2> {
        let mut pts: Vec<(f64, f64)> = (0..2 * teeth)
            .map(|k| {
                (
                    w * k as f64 / (2 * teeth) as f64,
                    if k % 2 == 1 { -0.1 } else { 0.0 },
                )
            })
            .collect();
        pts.extend([(w, 0.0), (w, 1.0), (0.0, 1.0)]);
        poly(&pts)
    }

    /// A 10-wide and a 1.5-wide comb of 1100 teeth (2203 corners each, so even the grid of the
    /// polygons through their corners is past [`MAX_CELLS`]) pair every tooth with its tooth and
    /// the four corners of the rectangles with each other.
    #[test]
    fn combs_of_more_corners_than_the_grid_bound_pair_tooth_by_tooth() {
        let teeth = 1100;
        let (a, b) = (comb(10.0, teeth), comb(1.5, teeth));
        assert!((a.len() + 1) * (b.len() + 1) > MAX_CELLS);
        let m = match_loft_sections(&[at(0.0, a), at(10.0, b)], 20_000).unwrap();
        sound(&m);
        assert_eq!(m[0].segs.len(), m[1].segs.len());
        let tip = |w: f64, k: usize| p(w * (2 * k + 1) as f64 / (2 * teeth) as f64, -0.1);
        let pairs = (0..teeth).map(|k| (tip(10.0, k), tip(1.5, k))).chain([
            (p(10.0, 0.0), p(1.5, 0.0)),
            (p(10.0, 1.0), p(1.5, 1.0)),
            (p(0.0, 1.0), p(0.0, 1.0)),
        ]);
        for (x, y) in pairs {
            let k = starts(&m[0])
                .iter()
                .position(|q| dist(*q, x) < 1e-12)
                .unwrap();
            assert!(
                dist(starts(&m[1])[k], y) < 1e-9,
                "{x:?} runs to {:?}",
                starts(&m[1])[k]
            );
        }
    }

    /// A 10 x 1 comb of 1100 teeth and a 1.5-wide one with sides 200 high (2203 corners each):
    /// the second's teeth take a third of its length and the first's nearly all, so where the
    /// shares put the right corner and the teeth is some 1300 vertices from where they are,
    /// three times the band's half width. Moved onto the walk it finds, the band reaches them,
    /// and every tooth and corner pairs.
    #[test]
    fn combs_of_different_proportions_pair_tooth_by_tooth() {
        let teeth = 1100;
        let a = comb(10.0, teeth);
        let mut b = comb(1.5, teeth);
        let n = b.len();
        b[n - 3] = line((1.5, 0.0), (1.5, 200.0));
        b[n - 2] = line((1.5, 200.0), (0.0, 200.0));
        b[n - 1] = line((0.0, 200.0), (0.0, 0.0));
        let m = match_loft_sections(&[at(0.0, a), at(10.0, b)], 20_000).unwrap();
        sound(&m);
        assert_eq!(m[0].segs.len(), m[1].segs.len());
        let tip = |w: f64, k: usize| p(w * (2 * k + 1) as f64 / (2 * teeth) as f64, -0.1);
        let pairs = (0..teeth).map(|k| (tip(10.0, k), tip(1.5, k))).chain([
            (p(10.0, 0.0), p(1.5, 0.0)),
            (p(10.0, 1.0), p(1.5, 200.0)),
            (p(0.0, 1.0), p(0.0, 200.0)),
        ]);
        for (x, y) in pairs {
            let k = starts(&m[0])
                .iter()
                .position(|q| dist(*q, x) < 1e-12)
                .unwrap();
            assert!(
                dist(starts(&m[1])[k], y) < 1e-9,
                "{x:?} runs to {:?}",
                starts(&m[1])[k]
            );
        }
    }

    /// A half circle and the same half circle back (arcs of one centre and radius that do not go
    /// round once) is not a full circle: matched as any other loop, it stays on its half.
    #[test]
    fn a_half_circle_and_its_reverse_is_not_a_circle() {
        let back = vec![
            Seg2::Arc {
                center: p(0.0, 0.0),
                radius: 5.0,
                start: 0.0,
                sweep: PI,
            },
            Seg2::Arc {
                center: p(0.0, 0.0),
                radius: 5.0,
                start: PI,
                sweep: -PI,
            },
        ];
        assert!(!is_circle(&back));
        let whole = |k: usize| Seg2::Arc {
            center: p(0.0, 0.0),
            radius: 5.0,
            start: k as f64 * PI,
            sweep: PI,
        };
        assert!(is_circle(&[whole(0), whole(1)]));
        let m = match_loft_sections(&[at(0.0, gon(4, 10.0)), at(10.0, back)], 100).unwrap();
        for s in &m[1].segs {
            for t in [0.0, 0.25, 0.5, 0.75, 1.0] {
                assert!(s.point_at(t).y > -1e-9, "{:?}", s.point_at(t));
            }
        }
    }

    /// A segment whose geometry is not finite, or a plane axis that is not a unit vector, is
    /// refused.
    #[test]
    fn geometry_that_is_not_finite_is_refused() {
        let mut bad = gon(4, 10.0);
        bad[1] = line((0.0, 10.0), (f64::NAN, 0.0));
        assert!(match_loft_sections(&[at(0.0, bad), at(10.0, gon(4, 10.0))], 100).is_err());
        let mut tilted = at(10.0, gon(4, 10.0));
        tilted.x = Vec3::new(2.0, 0.0, 0.0);
        assert!(match_loft_sections(&[at(0.0, gon(4, 10.0)), tilted], 100).is_err());
    }

    /// The segments' lengths, of every matched section.
    fn lengths(m: &[MatchedSection]) -> Vec<f64> {
        m.iter().flat_map(|s| s.segs.iter().map(length)).collect()
    }

    fn refused(r: &Result<Vec<MatchedSection>>) -> bool {
        matches!(r, Err(SolidError::InvalidInput { .. }))
    }

    /// Plane axes of unit length that are not perpendicular are refused.
    #[test]
    fn plane_axes_that_are_not_perpendicular_are_refused() {
        let mut skew = at(10.0, gon(4, 10.0));
        skew.y = Vec3::new(det::sin(0.01f64), det::cos(0.01f64), 0.0);
        assert!(refused(&match_loft_sections(
            &[at(0.0, gon(4, 10.0)), skew],
            100
        )));
    }

    /// A full circle of one arc is matched by its centre, radius and angles, which are not
    /// checked on the way the other sections are: one that is not finite, or of no radius (no
    /// length), is refused.
    #[test]
    fn a_circle_that_is_not_finite_is_refused() {
        let circle = |center: Vec2, radius: f64| Seg2::Arc {
            center,
            radius,
            start: 0.0,
            sweep: 2.0 * PI,
        };
        for c in [
            circle(p(f64::NAN, 0.0), 5.0),
            circle(p(0.0, 0.0), f64::NAN),
            circle(p(0.0, 0.0), 0.0),
        ] {
            assert!(refused(&match_loft_sections(
                &[at(0.0, gon(4, 10.0)), at(10.0, vec![c])],
                100
            )));
        }
    }

    /// A circle after a 40 x 20 rectangle splits at the rectangle's corner directions, and each
    /// of its vertices runs to the corner in its direction, whether the circle's plane has the
    /// rectangle's axes or its y axis turned over (its plane facing back). Before, the corners
    /// seen from the plane facing back went round clockwise, were not taken as one turn, and the
    /// circle split at its perimeter shares instead.
    #[test]
    fn a_circle_on_a_plane_facing_back_splits_at_the_corners() {
        let rect = poly(&[(-20.0, -10.0), (20.0, -10.0), (20.0, 10.0), (-20.0, 10.0)]);
        let circle = vec![Seg2::Arc {
            center: p(0.0, 0.0),
            radius: 5.0,
            start: 0.0,
            sweep: 2.0 * PI,
        }];
        for flip in [1.0, -1.0] {
            let c = LoftSection {
                origin: Vec3::new(0.0, 0.0, 10.0),
                x: Vec3::new(1.0, 0.0, 0.0),
                y: Vec3::new(0.0, flip, 0.0),
                segs: circle.clone(),
            };
            let m = match_loft_sections(&[at(0.0, rect.clone()), c], 100).unwrap();
            sound(&m);
            assert_eq!(m[1].segs.len(), 4);
            for (a, b) in starts(&m[0]).iter().zip(starts(&m[1])) {
                let world = p(b.x, flip * b.y);
                let (da, db) = (unit(*a).unwrap(), unit(world).unwrap());
                assert!(dist(da, db) < 1e-9, "flip {flip}: {a:?} runs to {world:?}");
            }
        }
    }

    /// A lone vertex lands at its share of the length between two pairs, also on a curve whose
    /// length is not proportional to its parameter: a cubic along the x axis from (0, 0) to
    /// (40, 0) with its first three control points together, so its length from the start to a
    /// point is that point's x, and half its length is at x = 20 (its parameter 0.5 is at x = 5).
    #[test]
    fn a_lone_vertex_lands_at_its_share_of_a_curves_length() {
        let a = vec![
            Seg2::Cubic {
                p0: p(0.0, 0.0),
                p1: p(0.0, 0.0),
                p2: p(0.0, 0.0),
                p3: p(40.0, 0.0),
            },
            line((40.0, 0.0), (40.0, 20.0)),
            line((40.0, 20.0), (0.0, 20.0)),
            line((0.0, 20.0), (0.0, 0.0)),
        ];
        let b = poly(&[
            (0.0, 0.0),
            (20.0, 0.0),
            (40.0, 0.0),
            (40.0, 20.0),
            (0.0, 20.0),
        ]);
        let m = match_loft_sections(&[at(0.0, a), at(10.0, b)], 100).unwrap();
        sound(&m);
        assert_eq!((m[0].segs.len(), m[1].segs.len()), (5, 5));
        let k = starts(&m[1])
            .iter()
            .position(|q| dist(*q, p(20.0, 0.0)) < 1e-12)
            .unwrap();
        let q = starts(&m[0])[k];
        assert!(
            q.y.abs() < 1e-12 && (q.x - 20.0).abs() < 1e-9,
            "(20, 0) runs to {q:?}"
        );
    }

    /// A cut carried to an earlier section lands at the same share of its segment's length, not
    /// at the same parameter (a review on #16943). Three 40 x 20 rectangles: the first's bottom the cubic
    /// above (its length from the start to a point is the point's x), the second's a line, the
    /// third's bottom in two halves. The first pairing needs no cuts; the second cuts the line at
    /// 0.5, which before cut the cubic at its parameter 0.5, x = 5. Every section's vertex is now
    /// at (20, 0).
    #[test]
    fn a_cut_carried_to_an_earlier_section_lands_at_its_share_of_the_length() {
        let cubic = vec![
            Seg2::Cubic {
                p0: p(0.0, 0.0),
                p1: p(0.0, 0.0),
                p2: p(0.0, 0.0),
                p3: p(40.0, 0.0),
            },
            line((40.0, 0.0), (40.0, 20.0)),
            line((40.0, 20.0), (0.0, 20.0)),
            line((0.0, 20.0), (0.0, 0.0)),
        ];
        let plain = poly(&[(0.0, 0.0), (40.0, 0.0), (40.0, 20.0), (0.0, 20.0)]);
        let halves = poly(&[
            (0.0, 0.0),
            (20.0, 0.0),
            (40.0, 0.0),
            (40.0, 20.0),
            (0.0, 20.0),
        ]);
        let m =
            match_loft_sections(&[at(0.0, cubic), at(10.0, plain), at(20.0, halves)], 100).unwrap();
        sound(&m);
        let k = starts(&m[2])
            .iter()
            .position(|q| dist(*q, p(20.0, 0.0)) < 1e-12)
            .unwrap();
        for (i, s) in m.iter().enumerate() {
            assert_eq!(s.segs.len(), 5, "section {i}");
            let q = starts(s)[k];
            assert!(
                q.y.abs() < 1e-12 && (q.x - 20.0).abs() < 1e-9,
                "section {i}: (20, 0) runs to {q:?}"
            );
        }
    }

    /// Where a curve's derivative is zero at an end (control points repeated there), its tangent
    /// there is the limit, towards the first control point apart (a review on #16943), not the chord: the
    /// cubic (0, 0), (0, 0), (0, 10), (10, 10) leaves along +y (the chord is the diagonal), and
    /// (0, 0), (10, 0), (10, 10), (10, 10) arrives along +y.
    #[test]
    fn a_curve_with_repeated_end_control_points_has_its_limiting_tangent() {
        let leaving = Seg2::Cubic {
            p0: p(0.0, 0.0),
            p1: p(0.0, 0.0),
            p2: p(0.0, 10.0),
            p3: p(10.0, 10.0),
        };
        let t = tangent(&leaving, 0.0);
        assert!(dist(t, p(0.0, 1.0)) < 1e-12, "{t:?}");
        let arriving = Seg2::Cubic {
            p0: p(0.0, 0.0),
            p1: p(10.0, 0.0),
            p2: p(10.0, 10.0),
            p3: p(10.0, 10.0),
        };
        let t = tangent(&arriving, 1.0);
        assert!(dist(t, p(0.0, 1.0)) < 1e-12, "{t:?}");
        // All four together: no direction but the chord's, none, so +x.
        let point = Seg2::Cubic {
            p0: p(1.0, 1.0),
            p1: p(1.0, 1.0),
            p2: p(1.0, 1.0),
            p3: p(1.0, 1.0),
        };
        assert_eq!(tangent(&point, 0.0), p(1.0, 0.0));
    }

    /// Three 40 x 20 rectangles whose first has the bottom `bottom` from (0, 0) to (40, 0), the
    /// second a line and the third its bottom in two halves: the vertex (20, 0) of the third
    /// section is carried through the second's line, cut at 0.5, to the first's `bottom`, and
    /// lands at half its length (where the pairing of a line beside a curve puts a vertex left
    /// alone), not at its parameter 0.5.
    fn carried_cut_lands_at_half_the_length(bottom: Seg2) {
        let first = vec![
            bottom,
            line((40.0, 0.0), (40.0, 20.0)),
            line((40.0, 20.0), (0.0, 20.0)),
            line((0.0, 20.0), (0.0, 0.0)),
        ];
        let plain = poly(&[(0.0, 0.0), (40.0, 0.0), (40.0, 20.0), (0.0, 20.0)]);
        let halves = poly(&[
            (0.0, 0.0),
            (20.0, 0.0),
            (40.0, 0.0),
            (40.0, 20.0),
            (0.0, 20.0),
        ]);
        let m =
            match_loft_sections(&[at(0.0, first), at(10.0, plain), at(20.0, halves)], 100).unwrap();
        sound(&m);
        let k = starts(&m[2])
            .iter()
            .position(|q| dist(*q, p(20.0, 0.0)) < 1e-12)
            .unwrap();
        for (i, s) in m.iter().enumerate() {
            assert_eq!(s.segs.len(), 5, "section {i}");
        }
        let (before, after) = (&m[0].segs[(k + 4) % 5], &m[0].segs[k]);
        assert!(
            dist(before.start(), p(0.0, 0.0)) < 1e-12 && dist(after.end(), p(40.0, 0.0)) < 1e-12
        );
        let whole = length(&bottom);
        let share = length(before) / whole;
        assert!(
            (share - 0.5).abs() < 1e-9,
            "the carried vertex is at {share} of the length, at {:?}",
            after.start()
        );
        assert!((length(before) + length(after) - whole).abs() < 1e-9 * whole);
        let at_half = bottom.point_at(0.5);
        assert!(
            dist(after.start(), at_half) > 1e-3,
            "the case cannot tell a share of length from a parameter"
        );
    }

    /// [`carried_cut_lands_at_half_the_length`] on a cubic whose length is not proportional to its
    /// parameter, with no control points repeated.
    #[test]
    fn a_cut_carried_to_a_cubic_lands_at_its_share_of_the_length() {
        carried_cut_lands_at_half_the_length(Seg2::Cubic {
            p0: p(0.0, 0.0),
            p1: p(5.0, -8.0),
            p2: p(12.0, -3.0),
            p3: p(40.0, 0.0),
        });
    }

    /// [`carried_cut_lands_at_half_the_length`] on a conic (a rational quadratic, apex off centre).
    #[test]
    fn a_cut_carried_to_a_conic_lands_at_its_share_of_the_length() {
        carried_cut_lands_at_half_the_length(Seg2::Conic {
            a: p(0.0, 0.0),
            apex: p(8.0, -10.0),
            b: p(40.0, 0.0),
            w: 2.0,
        });
    }

    /// A [`Seg2::Bezier`] whose first two control points coincide leaves towards the first one
    /// apart (the review), not along the chord, and one whose last two coincide arrives from the
    /// last one apart. The unused tail after `p[n]` is filled with a far point it must not reach.
    #[test]
    fn a_bezier_with_repeated_end_control_points_has_its_limiting_tangent() {
        let bezier = |q: &[(f64, f64)]| {
            let mut c = [p(99.0, -99.0); crate::prism::profile::MAX_BEZIER_CTRL];
            for (i, &(x, y)) in q.iter().enumerate() {
                c[i] = p(x, y);
            }
            Seg2::Bezier {
                n: (q.len() - 1) as u8,
                p: c,
            }
        };
        let leaving = bezier(&[
            (0.0, 0.0),
            (0.0, 0.0),
            (0.0, 10.0),
            (10.0, 10.0),
            (20.0, 10.0),
        ]);
        let t = tangent(&leaving, 0.0);
        assert!(dist(t, p(0.0, 1.0)) < 1e-12, "{t:?}");
        let arriving = bezier(&[(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (10.0, 10.0)]);
        let t = tangent(&arriving, 1.0);
        assert!(dist(t, p(0.0, 1.0)) < 1e-12, "{t:?}");
    }

    /// Two cuts of one conic land on the conic at their own parameters: the conic from (0, 0)
    /// through the apex (1, 2) to (2, 0) of weight 7 is at (1, 7/4) at 0.5 and at
    /// (15/13, 21/13) at 0.75. Before, the second cut was taken on the first cut's remaining
    /// piece with its end weights scaled to one, whose parameter is not the conic's moved
    /// linearly, and landed at (1.25, 35/24).
    #[test]
    fn two_cuts_of_one_conic_land_at_their_parameters() {
        let t = Traced {
            segs: vec![Seg2::Conic {
                a: p(0.0, 0.0),
                apex: p(1.0, 2.0),
                b: p(2.0, 0.0),
                w: 7.0,
            }],
            from: vec![vec![0]],
        };
        let c = t.cut(&[vec![0.5, 0.75]]).unwrap();
        assert_eq!(c.segs.len(), 3);
        assert!(dist(c.segs[1].start(), p(1.0, 1.75)) < 1e-12);
        assert!(
            dist(c.segs[2].start(), p(15.0 / 13.0, 21.0 / 13.0)) < 1e-12,
            "{:?}",
            c.segs[2].start()
        );
        assert!(dist(c.segs[2].end(), p(2.0, 0.0)) < 1e-12);
    }

    /// A vertex 8e-8 past the middle of a straight side and the tip of a V across that middle
    /// (their shares of the length between the corners differ by 2e-9) run to each other, and no
    /// matched edge is shorter than [`MIN_EDGE`].
    #[test]
    fn lone_vertices_whose_shares_nearly_agree_pair() {
        let a = poly(&[
            (0.0, 0.0),
            (20.0 + 8e-8, 0.0),
            (40.0, 0.0),
            (40.0, 20.0),
            (0.0, 20.0),
        ]);
        let b = poly(&[
            (0.0, 0.0),
            (20.0, -10.0),
            (40.0, 0.0),
            (40.0, 20.0),
            (0.0, 20.0),
        ]);
        let m = match_loft_sections(&[at(0.0, a), at(10.0, b)], 100).unwrap();
        sound(&m);
        assert_eq!((m[0].segs.len(), m[1].segs.len()), (5, 5));
        assert!(
            lengths(&m).iter().all(|l| *l >= MIN_EDGE),
            "{:?}",
            lengths(&m)
        );
        let k = starts(&m[1])
            .iter()
            .position(|q| dist(*q, p(20.0, -10.0)) < 1e-12)
            .unwrap();
        assert!(dist(starts(&m[0])[k], p(20.0 + 8e-8, 0.0)) < 1e-12);
    }

    /// The share placement pairs two lone vertices whose shares of the length between two pairs
    /// differ by 2e-9 (8e-8 along the 40-long sides), whatever the walk left them as: left apart,
    /// each lands about 8e-8 from the other, an edge that short on both loops.
    #[test]
    fn the_share_placement_pairs_lone_vertices_closer_than_an_edge() {
        let a = poly(&[
            (0.0, 0.0),
            (20.0 + 8e-8, 0.0),
            (40.0, 0.0),
            (40.0, 20.0),
            (0.0, 20.0),
        ]);
        let b = poly(&[
            (0.0, 0.0),
            (20.0, 0.0),
            (40.0, 0.0),
            (40.0, 20.0),
            (0.0, 20.0),
        ]);
        let frame = |segs: &[Seg2]| Frame::new(p(1.0, 0.0), p(0.0, 1.0), segs);
        let g = Grid {
            a: Side::new(&a, frame(&a)).unwrap(),
            b: Side::new(&b, frame(&b)).unwrap(),
        };
        let v = Place::Vertex;
        let events = [
            (v(0), v(0)),
            (v(1), Place::On(1, 0.5)),
            (Place::On(0, 0.5), v(1)),
            (v(2), v(2)),
            (v(3), v(3)),
            (v(4), v(4)),
        ];
        let out = by_share(&g, &events, &[0, 3, 4, 5]).unwrap();
        assert!(out.contains(&(v(1), v(1))), "{out:?}");
        assert_eq!(out.len(), 5);
    }

    /// A lone vertex 0.004 from a corner of a 4000-long side lands 4e-6 from the corner of the
    /// 4-long side it pairs with: it is moved to [`MIN_EDGE`] from the corner, so no matched edge
    /// is shorter than that where the sections have none.
    #[test]
    fn a_lone_vertex_landing_beside_a_corner_keeps_an_edge_away() {
        let a = poly(&[
            (0.0, 0.0),
            (0.004, 0.0),
            (4000.0, 0.0),
            (4000.0, 20.0),
            (0.0, 20.0),
        ]);
        let b = poly(&[(0.0, 0.0), (4.0, 0.0), (4.0, 20.0), (0.0, 20.0)]);
        let m = match_loft_sections(&[at(0.0, a), at(10.0, b)], 100).unwrap();
        sound(&m);
        assert_eq!((m[0].segs.len(), m[1].segs.len()), (5, 5));
        let shortest = lengths(&m).into_iter().fold(f64::INFINITY, f64::min);
        assert!(
            shortest >= MIN_EDGE * (1.0 - 1e-9),
            "shortest edge {shortest}"
        );
    }

    /// `max_segments` bounds every section: the first one on its own, and circles. The refusal
    /// is a size refusal ([`too_large`]), which a caller can build another way.
    #[test]
    fn max_segments_bounds_every_section() {
        let past = |r: &Result<Vec<MatchedSection>>| matches!(r, Err(e) if too_large(e));
        assert!(past(&match_loft_sections(&[at(0.0, gon(5, 10.0))], 3)));
        let quarters: Vec<Seg2> = (0..4u8)
            .map(|k| Seg2::Arc {
                center: p(0.0, 0.0),
                radius: 5.0,
                start: f64::from(k) * PI / 2.0,
                sweep: PI / 2.0,
            })
            .collect();
        assert!(past(&match_loft_sections(
            &[at(0.0, quarters.clone()), at(10.0, quarters)],
            3
        )));
        // Sections refused for what they are, not their size, are not size refusals.
        let r = match_loft_sections(&[at(0.0, gon(4, 10.0)), at(10.0, Vec::new())], 100);
        assert!(refused(&r) && !past(&r));
    }

    /// Plane axes are refused by how far they move the section's points: skew (the cosine
    /// between them, or a length's distance from one) times the section's extent past the zone
    /// tolerance (1e-5). A 1000 mm square takes axes within 1e-8 of a frame and no further; a
    /// 0.01 mm square takes axes off by 1e-3. A fixed bound on the skew alone (1e-6, as before)
    /// accepted the large square's points moved by 1e-3 and refused the small one's moved by
    /// 1e-8.
    #[test]
    fn plane_axes_are_refused_by_how_far_they_move_the_points() {
        // Skew `s` in the y axis's length, or in the angle between the axes.
        let long = |z: f64, r: f64, s: f64| {
            let mut a = at(z, gon(4, r));
            a.y = Vec3::new(0.0, 1.0 + s, 0.0);
            a
        };
        let turned = |z: f64, r: f64, s: f64| {
            let mut a = at(z, gon(4, r));
            a.y = Vec3::new(det::sin(det::asin(s)), det::cos(det::asin(s)), 0.0);
            a
        };
        for (r, line) in [(1000.0, 1e-8), (0.01, 1e-3)] {
            for skewed in [long, turned] {
                let near =
                    match_loft_sections(&[at(0.0, gon(4, r)), skewed(10.0, r, 0.9 * line)], 100);
                assert!(near.is_ok(), "radius {r}, skew {}: {near:?}", 0.9 * line);
                let far =
                    match_loft_sections(&[at(0.0, gon(4, r)), skewed(10.0, r, 1.1 * line)], 100);
                assert!(refused(&far), "radius {r}, skew {}: {far:?}", 1.1 * line);
            }
        }
        // Axes that are not a frame at all (parallel) are refused however small the section.
        let mut parallel = at(10.0, gon(4, 1e-9));
        parallel.y = parallel.x;
        assert!(refused(&match_loft_sections(
            &[at(0.0, gon(4, 1e-9)), parallel],
            100
        )));
    }

    /// The cubic through the control points `c`, cut where `cuts` say (each the share of what is
    /// left of its parameter), and the line back to its start: a closed section whose curved
    /// segments are one curve.
    fn arch(c: [(f64, f64); 4], cuts: &[f64]) -> Vec<Seg2> {
        let mut rest = Seg2::Cubic {
            p0: p(c[0].0, c[0].1),
            p1: p(c[1].0, c[1].1),
            p2: p(c[2].0, c[2].1),
            p3: p(c[3].0, c[3].1),
        };
        let mut segs = Vec::new();
        for &t in cuts {
            let (head, tail) = split_at(&rest, t).unwrap();
            segs.push(head);
            rest = tail;
        }
        segs.push(rest);
        segs.push(line(c[3], c[0]));
        segs
    }

    /// An arch, the same arch at 0.6 of its size, and an arch of another shape.
    const ARCH: [(f64, f64); 4] = [(20.0, 0.0), (20.0, 30.0), (-20.0, 30.0), (-20.0, 0.0)];
    const SMALL: [(f64, f64); 4] = [(12.0, 0.0), (12.0, 18.0), (-12.0, 18.0), (-12.0, 0.0)];
    const OTHER: [(f64, f64); 4] = [(12.0, 0.0), (15.0, 14.0), (-9.0, 20.0), (-12.0, 0.0)];

    /// A curve cut at the share `t` of its parameter leaves the cut `(1 - t) / t` times as fast
    /// as it arrives, on a unit each. Spans cut so in every section are one run, whether the
    /// sections are one outline at two sizes or two shapes cut alike: their speeds change by one
    /// ratio at the joint, which is all one parameter needs. The run is the whole of the spans
    /// that carry on, a joint of equal speeds within it too; the line is never of it.
    #[test]
    fn spans_whose_speeds_change_alike_in_every_section_are_one_run() {
        let quarter = [0.25];
        assert_eq!(
            one_curve_runs(&[arch(ARCH, &quarter), arch(SMALL, &quarter)]),
            [false, true, false]
        );
        assert_eq!(
            one_curve_runs(&[arch(ARCH, &quarter), arch(OTHER, &quarter)]),
            [false, true, false]
        );
        // Spans of 1/2, 1/4, 1/8 and 1/8 of the parameter: the last two meet at one speed.
        let halved = [0.5, 0.5, 0.5];
        assert_eq!(
            one_curve_runs(&[
                arch(ARCH, &halved),
                arch(SMALL, &halved),
                arch(OTHER, &halved)
            ]),
            [false, true, true, true, false]
        );
    }

    /// Spans that already meet at one speed are left as they are, and so are spans the sections
    /// do not agree on: cut at different shares, meeting at a corner, or with a control point on
    /// the joint in one section. Lines and arcs are never joined, and sections of different
    /// numbers of segments have no run.
    #[test]
    fn spans_at_one_speed_or_that_the_sections_disagree_on_are_left() {
        let none = [false, false, false];
        // Halves: one speed either side of the cut.
        assert_eq!(
            one_curve_runs(&[arch(ARCH, &[0.5]), arch(SMALL, &[0.5])]),
            none
        );
        // Cut at a quarter in one section and at two fifths in the other.
        assert_eq!(
            one_curve_runs(&[arch(ARCH, &[0.25]), arch(SMALL, &[0.4])]),
            none
        );
        // A corner at the joint of the second section: its second span leaves along +y.
        let mut cornered = arch(SMALL, &[0.25]);
        if let Some(Seg2::Cubic { p0, p1, .. }) = cornered.get_mut(1) {
            *p1 = Vec2::new(p0.x, p0.y + 3.0);
        }
        assert_eq!(one_curve_runs(&[arch(ARCH, &[0.25]), cornered]), none);
        // A control point on the joint in the second section: no derivative to carry on.
        let mut stalled = arch(SMALL, &[0.25]);
        if let Some(Seg2::Cubic { p0, p1, .. }) = stalled.get_mut(1) {
            *p1 = *p0;
        }
        assert_eq!(one_curve_runs(&[arch(ARCH, &[0.25]), stalled]), none);
        // Lines, and arcs that meet tangentially at different speeds.
        let square = poly(&[(0.0, 0.0), (4.0, 0.0), (4.0, 4.0), (0.0, 4.0)]);
        assert_eq!(
            one_curve_runs(&[square.clone(), square]),
            [false, false, false, false]
        );
        let arcs = vec![
            arc((0.0, 0.0), (5.0, 0.0), (0.0, 5.0)),
            arc((0.0, 0.0), (0.0, 5.0), (-5.0, 0.0)),
            arc((0.0, 0.0), (-5.0, 0.0), (5.0, 0.0)),
        ];
        assert_eq!(one_curve_runs(&[arcs.clone(), arcs]), none);
        // Sections that do not have the same number of segments.
        assert_eq!(
            one_curve_runs(&[arch(ARCH, &[0.25]), arch(SMALL, &[0.25, 0.5])]),
            none
        );
        assert!(one_curve_runs(&[]).is_empty());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
