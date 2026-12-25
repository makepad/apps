
    use super::*;

    /// The issue's wall: the pocket's side x = 7.1 from its corner at y = 0 to the hole of
    /// radius 8 about (-0.3, 3.7). Inset by `d`, its ends are at y = -d and at
    /// 3.7 - sqrt((8 + d)^2 - (7.4 - d)^2), so it is empty from the `d` with
    /// (8 + d)^2 - (7.4 - d)^2 = (3.7 + d)^2, that is d^2 - 23.4 d + 4.45 = 0.
    #[test]
    fn a_pockets_short_side_beside_a_hole_closes_at_its_distance() {
        let corner = 3.7 - (64.0_f64 - 7.4 * 7.4).sqrt();
        let wall = |swap: bool| {
            let side = Section::Line {
                n: [1.0, 0.0],
                c: 7.1,
            };
            let bottom = Section::Line {
                n: [0.0, 1.0],
                c: 0.0,
            };
            let hole = Section::Circle {
                at: [-0.3, 3.7],
                r: 8.0,
                out: -1.0,
            };
            let q = [[7.1, 0.0], [7.1, corner]];
            if swap {
                Wall::new(side, [hole, bottom], [q[1], q[0]], 1e-3).unwrap()
            } else {
                Wall::new(side, [bottom, hole], q, 1e-3).unwrap()
            }
        };
        let event = (23.4 - (23.4_f64 * 23.4 - 4.0 * 4.45).sqrt()) / 2.0;
        for w in [wall(false), wall(true)] {
            assert!(!w.closes(event - 1e-4, 1e-6, 1e-3));
            assert!(w.closes(event + 1e-4, 1e-6, 1e-3));
            assert!(w.closes(3.6, 1e-6, 1e-3));
            let (length, _) = w.length(3.6, 1e-6).unwrap();
            let want = 3.7 - (11.6_f64 * 11.6 - 3.8 * 3.8).sqrt() + 3.6;
            assert!((length - want).abs() < 1e-9, "{length} not {want}");
        }
    }

    /// A hole of radius 6.4 about (-3.28, 6.3256) across the side x = 0 of a pocket whose
    /// bottom is y = 0. It reaches 0.0744 below the bottom, outside the pocket. Inset 4.6 its
    /// wall, 11 round, meets the side's at y = 6.3256 - sqrt(121 - 1.32^2) = -4.5949, above the
    /// corner at -4.6, and passes the bottom's at x = -3.28 - 1.277 and -3.28 + 1.277, both past
    /// the corner at -4.6. Inset 1, it meets the side's at -0.714 and stays above the bottom's
    /// beyond it: 6.3256 - 7.4 is -1.0744, at x = -3.28, before the corner at -1.
    #[test]
    fn a_hole_that_comes_back_out_past_the_corner_is_seen() {
        let side = Section::Line {
            n: [1.0, 0.0],
            c: 0.0,
        };
        let bottom = Section::Line {
            n: [0.0, 1.0],
            c: 0.0,
        };
        let hole = Section::Circle {
            at: [-3.28, 6.3256],
            r: 6.4,
            out: -1.0,
        };
        let corner = 6.3256 - (6.4_f64 * 6.4 - 3.28 * 3.28).sqrt();
        let up = Wall::new(side, [bottom, hole], [[0.0, 0.0], [0.0, corner]], 1e-3).unwrap();
        let down = Wall::new(side, [hole, bottom], [[0.0, corner], [0.0, 0.0]], 1e-3).unwrap();
        for w in [up, down] {
            assert!(w.comes_back_out(4.6, 1e-6));
            assert!(!w.comes_back_out(1.0, 1e-6));
            assert!(!w.closes(4.6, 1e-6, 1e-3));
            assert!(w.closes(3.0, 1e-6, 1e-3));
        }
    }

    /// The part of the disc of radius 2 about (0, 1) below y = 0 is 1 deep and reaches
    /// x = +-sqrt(3). Two discs of radius 1.5 about (+-1, -0.3) hold it only together: each
    /// misses the far end, and they cross at (0, -0.3 +- 1.118), above the line and below the
    /// part's lowest point y = -1, so the sliver under their lower crossing is inside neither
    /// only where y < -1.418. A side whose wall is y <= -0.5 holds the bottom alone.
    #[test]
    fn a_piece_of_a_hole_is_covered_by_two_walls_together() {
        let disc = |x: f64| {
            vec![Section::Circle {
                at: [x, -0.3],
                r: 1.5,
                out: -1.0,
            }]
        };
        let part = |covers: &[Vec<Section>], leads: &[P2]| {
            covered([0.0, 1.0], 2.0, [0.0, 1.0], 0.0, covers, None, leads, 1e-6)
        };
        assert!(part(&[disc(-1.0), disc(1.0)], &[]));
        assert!(!part(&[disc(-1.0)], &[]));
        assert!(!part(&[disc(1.0)], &[]));
        let below = |y: f64| {
            vec![Section::Line {
                n: [0.0, -1.0],
                c: -y,
            }]
        };
        assert!(!part(&[below(-0.5)], &[]));
        assert!(part(&[below(0.5)], &[]));
        assert!(!part(&[], &[]));
        // below y = -0.5 is held, which leaves a run down each side of the arc; each is led to
        // from its lower end, at x = +-sqrt(4 - 1.5^2)
        let x = 1.75_f64.sqrt();
        assert!(!part(&[below(-0.5)], &[[-x, -0.5]]));
        assert!(part(&[below(-0.5)], &[[-x, -0.5], [x, -0.5]]));
    }

    fn line(n: P2, c: f64) -> Section {
        Section::Line { n, c }
    }

    fn holds(cover: &[Section], x: P2) -> bool {
        cover.iter().all(|s| s.past(x) > 0.0)
    }

    /// Two sides of a pocket that meet at `turn` in the origin, one along x, moved by 2.7: they meet
    /// at 2.7 / sin(turn / 2) from it, straight away from the void. The kite ends there, and beside
    /// the ends of both strips. Round a corner of the material there is none.
    #[test]
    fn the_wall_past_a_pockets_corner_is_the_kite_between_its_strips() {
        for turn in [PI / 3.0, PI / 2.0, 2.0 * PI / 3.0] {
            let (sin, cos) = det::sin_cos(turn);
            let end = |n: P2, into: P2| End {
                n,
                c: 0.0,
                q: [0.0, 0.0],
                into,
                corners: &[],
            };
            let a = end([0.0, 1.0], [1.0, 0.0]);
            let b = end([sin, -cos], [cos, sin]);
            let cover = kite(&a, &b, 2.7, 1e-6, 1e-3).unwrap();
            let (half_sin, half_cos) = det::sin_cos(0.5 * turn);
            let out = |far: f64| [-far * half_cos, -far * half_sin];
            let tip = 2.7 / half_sin;
            assert!(holds(&cover, out(0.997 * tip)), "{turn}");
            assert!(!holds(&cover, out(1.003 * tip)), "{turn}");
            // beside it are the strips of the two sides
            assert!(holds(&cover, [-0.01, -2.57]), "{turn}");
            assert!(!holds(&cover, [0.01, -2.57]), "{turn}");

            let c = end([0.0, -1.0], [1.0, 0.0]);
            let e = end([-sin, cos], [cos, sin]);
            assert!(kite(&c, &e, 2.7, 1e-6, 1e-3).is_none(), "{turn}");
        }
    }

    /// The side along x from the corner at the origin is 1.3 long and turns down there by `turn`,
    /// round a corner of the material. Moved by 2.7 that end is at 1.3 - 2.7 tan(turn / 2): -1.4 for
    /// a quarter turn, before the point (-2.7, -2.7) where the side meets the one along y, and -3.38
    /// for a third of a turn, past it, so that point is no corner of the wall.
    #[test]
    fn a_pockets_corner_that_a_short_side_no_longer_reaches_has_no_kite() {
        for (turn, stands) in [(PI / 2.0, true), (2.0 * PI / 3.0, false)] {
            let (sin, cos) = det::sin_cos(turn);
            let corners = [Corner {
                at: [1.3, 0.0],
                beyond: Some([
                    line([sin, cos], 1.3 * sin),
                    line([sin, cos], 1.3 * sin - 2.7),
                ]),
            }];
            let a = End {
                n: [0.0, 1.0],
                c: 0.0,
                q: [0.0, 0.0],
                into: [1.0, 0.0],
                corners: &corners,
            };
            let b = End {
                n: [1.0, 0.0],
                c: 0.0,
                q: [0.0, 0.0],
                into: [0.0, 1.0],
                corners: &[],
            };
            assert_eq!(kite(&a, &b, 2.7, 1e-6, 1e-3).is_some(), stands, "{turn}");
            assert_eq!(kite(&b, &a, 2.7, 1e-6, 1e-3).is_some(), stands, "{turn}");
        }
    }

    /// A quarter round of radius 1.3 at a pocket's corner, and three quarters of a turn, moved in:
    /// what is within 3.5 of the axis between the rays through the round's ends.
    #[test]
    fn the_wall_round_a_rounded_corner_lies_between_its_ends() {
        let quarter = bands([0.0, 0.0], 1.3, [PI, 1.5 * PI], 2.2, 1e-6);
        assert_eq!(quarter.len(), 1);
        assert!(holds(&quarter[0], [-2.0, -2.0]));
        assert!(!holds(&quarter[0], [-2.6, -2.6]));
        assert!(!holds(&quarter[0], [-2.0, 0.1]));
        assert!(!holds(&quarter[0], [0.1, -2.0]));

        let most = bands([0.0, 0.0], 3.4, [0.0, 1.5 * PI], 1.7, 1e-6);
        for i in 0..24 {
            let along = (f64::from(i) + 0.5) * PI / 12.0;
            let (sin, cos) = det::sin_cos(along);
            let held = |r: f64| most.iter().any(|c| holds(c, [r * cos, r * sin]));
            assert_eq!(held(5.03), along < 1.5 * PI, "{along}");
            assert_eq!(held(1.77), along < 1.5 * PI, "{along}");
            assert!(!held(5.17) && !held(1.63), "{along}");
        }
    }

    /// A blind hole whose floor at 7.4 moves down to 3.5 in a plate up to 14.6, open at the top:
    /// it covers from 3.9 up, the plate's floor moved, but not from 2.3. The same upside down. A flat
    /// side that such a hole takes a piece out of covers beside that piece.
    #[test]
    fn a_wall_covers_from_its_moved_floor_and_beside_a_gap() {
        let hole = Section::Circle {
            at: [0.0, 0.0],
            r: 2.6,
            out: -1.0,
        };
        let rim = |span: [f64; 2], height: f64, moved: f64| Rim {
            span,
            height,
            moved,
        };
        let all = [1.0, 1.0 + 2.0 * PI];
        let up = [rim(all, 7.4, 3.5), rim(all, 14.6, 14.6)];
        assert_eq!(stretches(hole, &up, [3.9, 14.6], 1e-6).len(), 1);
        assert!(stretches(hole, &up, [2.3, 14.6], 1e-6).is_empty());
        let down = [rim(all, 7.2, 11.1), rim(all, 0.0, 0.0)];
        assert_eq!(stretches(hole, &down, [0.0, 10.7], 1e-6).len(), 1);
        assert!(stretches(hole, &down, [0.0, 12.3], 1e-6).is_empty());

        // over the angle 0, in one piece
        let part = [5.63, 7.17];
        let arc = [rim(part, 0.0, 3.9), rim(part, 14.6, 14.6)];
        let found = stretches(hole, &arc, [3.9, 14.6], 1e-6);
        assert_eq!(found.len(), 1);
        assert!((found[0][0] - 5.63).abs() < 1e-9 && (found[0][1] - 7.17).abs() < 1e-9);

        let side = line([0.0, 1.0], 0.0);
        let notched = [
            rim([0.0, 10.4], 0.0, 3.9),
            rim([0.0, 3.3], 14.6, 14.6),
            rim([3.3, 6.2], 7.4, 3.5),
            rim([6.2, 10.4], 14.6, 14.6),
        ];
        let found = stretches(side, &notched, [3.9, 14.6], 1e-6);
        assert_eq!(found, [[0.0, 3.3], [6.2, 10.4]]);
    }

    /// A square pocket of side 10 with a round post of radius 1 in its middle: void between the
    /// two, not in the post or beyond the sides, and nowhere where the walls stand too low.
    #[test]
    fn what_a_pocket_leaves_open_is_void() {
        let outline = |top: f64| {
            let post = Section::Circle {
                at: [5.0, 5.0],
                r: 1.0,
                out: 1.0,
            };
            // each side's length runs a quarter turn on from its normal, into the pocket
            let sides = [
                (line([0.0, 1.0], 0.0), [-10.0, 0.0]),
                (line([1.0, 0.0], 0.0), [0.0, 10.0]),
                (line([0.0, -1.0], -10.0), [0.0, 10.0]),
                (line([-1.0, 0.0], -10.0), [-10.0, 0.0]),
                (post, [0.0, 2.0 * PI]),
            ];
            let walls = sides
                .into_iter()
                .map(|(section, span)| {
                    let rims = vec![
                        Rim {
                            span,
                            height: 0.0,
                            moved: 1.0,
                        },
                        Rim {
                            span,
                            height: top,
                            moved: top,
                        },
                    ];
                    Standing {
                        section,
                        stretches: stretches(section, &rims, [1.0, 9.0], 1e-6),
                        rims,
                        corners: Vec::new(),
                    }
                })
                .collect();
            Outline { walls }
        };
        let whole = outline(9.0);
        assert!(whole.void([2.0, 5.0], 1e-6));
        assert!(whole.void([9.0, 9.0], 1e-6));
        assert!(!whole.void([5.2, 5.0], 1e-6));
        assert!(!outline(8.0).void([2.0, 5.0], 1e-6));
    }

    /// Two convex corners are a strip of the neighbours' wedge, two reentrant ones the end of a
    /// slot, which grows: neither is this event.
    #[test]
    fn a_wall_between_two_corners_of_one_kind_is_left_alone() {
        let side = Section::Line {
            n: [1.0, 0.0],
            c: 0.0,
        };
        let q = [[0.0, 0.0], [0.0, 1.0]];
        for s in [1.0, -1.0] {
            let below = Section::Line {
                n: [0.0, -s],
                c: 0.0,
            };
            let above = Section::Line { n: [0.0, s], c: s };
            assert!(Wall::new(side, [below, above], q, 1e-3).is_none());
        }
    }

    /// The short piece of a second hole's wall between a pocket's side and the first hole.
    #[test]
    fn a_short_round_wall_closes_too() {
        // the round wall of radius 5 about the origin, from the line y = 0 (the void above
        // it) to a hole of radius 3 that meets it 0.1 rad further on at a turn of 0.4 rad.
        // Inset by d, the ends are at the angles -asin(d / R) and, by the triangle of the two
        // centres, a - acos((D^2 + R^2 - r^2) / (2 D R)), with R = 5 + d and r = 3 + d
        let round = Section::Circle {
            at: [0.0, 0.0],
            r: 5.0,
            out: -1.0,
        };
        let line = Section::Line {
            n: [0.0, 1.0],
            c: 0.0,
        };
        let end = [5.0 * det::cos(0.1), 5.0 * det::sin(0.1)];
        let at = [end[0] + 3.0 * det::cos(0.5), end[1] + 3.0 * det::sin(0.5)];
        let hole = Section::Circle {
            at,
            r: 3.0,
            out: -1.0,
        };
        let w = Wall::new(round, [line, hole], [[5.0, 0.0], end], 1e-3).unwrap();
        let apart = dot(at, at).sqrt();
        for d in [0.0_f64, 0.1, 0.5, 2.0] {
            let (big, small) = (5.0 + d, 3.0 + d);
            let second = det::atan2(at[1], at[0])
                - det::acos((apart * apart + big * big - small * small) / (2.0 * apart * big));
            let want = big * (second + det::asin(d / big));
            let (length, _) = w.length(d, 1e-6).unwrap();
            assert!((length - want).abs() < 1e-9, "{d}: {length} not {want}");
            assert_eq!(w.closes(d, 1e-6, 1e-3), want < 0.0, "{d}");
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
