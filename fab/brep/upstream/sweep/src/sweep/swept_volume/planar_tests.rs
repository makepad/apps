
    use super::super::Motion;
    use super::*;
    use crate::math::det;

    fn loops_area(loops: &[Vec<Seg>]) -> f64 {
        let mut a = 0.0;
        for lp in loops {
            let pts: Vec<P2> = lp
                .iter()
                .flat_map(|s| {
                    let c = super::super::arrange::cubic(s);
                    (0..256).map(move |k| bezier(&c, f64::from(k) / 256.0))
                })
                .collect();
            for (i, p) in pts.iter().enumerate() {
                let q = pts[(i + 1) % pts.len()];
                a += 0.5 * (p[0] * q[1] - p[1] * q[0]);
            }
        }
        a
    }

    /// A square [4, 6] × [−1, 1] turned a quarter turn about the origin: its region's area by
    /// an independent integral, `∫ r (2α(r) + π/2) dr` over `r` from 4 to √37 (α(r) the
    /// square's half-angle at radius r, `asin(min(1, √(r² − 16)) / r)`), 20.6038625.
    #[test]
    fn a_turned_square_s_region() {
        let moves = Moves {
            steps: vec![Motion::Turn {
                point: [0.0; 3],
                axis: [0.0, 0.0, 1.0],
                angle: core::f64::consts::FRAC_PI_2,
            }],
        };
        let plane = Plane {
            origin: [0.0; 3],
            x: [1.0, 0.0, 0.0],
            y: [0.0, 1.0, 0.0],
        };
        let square = [[4.0, -1.0], [6.0, -1.0], [6.0, 1.0], [4.0, 1.0]];
        let (loops, error) = region_loops(&moves, plane, &square, 1e-7).unwrap();
        assert_eq!(loops.len(), 1);
        assert!(error <= 1e-7, "{error}");
        let a = loops_area(&loops);
        assert!((a - 20.603_862_5).abs() <= 1e-5, "{a}");
    }

    fn square_turned() -> (Moves, Plane, [P2; 4]) {
        let moves = Moves {
            steps: vec![Motion::Turn {
                point: [0.0; 3],
                axis: [0.0, 0.0, 1.0],
                angle: core::f64::consts::FRAC_PI_2,
            }],
        };
        let plane = Plane {
            origin: [0.0; 3],
            x: [1.0, 0.0, 0.0],
            y: [0.0, 1.0, 0.0],
        };
        let square = [[4.0, -1.0], [6.0, -1.0], [6.0, 1.0], [4.0, 1.0]];
        (moves, plane, square)
    }

    /// A square [d, d + 2] × [−1, 1] turned a whole turn about the origin sweeps the annulus
    /// between d and √((d + 2)² + 1), its area π(4d + 5). The hole is cut into pieces each some
    /// d/15 long: from shorter than the joining tolerance (`100 × 4.5e-7`), through shorter than
    /// the gap a join may have (ten of it), to longer. It is built or the region refused, never
    /// filled in; from a hole whose pieces are longer than the joining tolerance on, built.
    #[test]
    fn a_small_hole_is_built_or_refused_never_filled_in() {
        let (tolerance, eps) = (4.5e-7, 4.5e-5);
        let moves = Moves {
            steps: vec![Motion::Turn {
                point: [0.0; 3],
                axis: [0.0, 0.0, 1.0],
                angle: 2.0 * core::f64::consts::PI,
            }],
        };
        let (_, plane, _) = square_turned();
        for k in [
            0.02, 0.3, 0.7, 1.0, 1.4, 3.0, 8.0, 14.0, 17.0, 25.0, 44.0, 100.0, 150.0, 160.0, 400.0,
        ] {
            let d = k * eps;
            let square = [[d, -1.0], [d + 2.0, -1.0], [d + 2.0, 1.0], [d, 1.0]];
            match region_loops(&moves, plane, &square, tolerance) {
                Ok((loops, _)) => {
                    assert_eq!(loops.len(), 2, "{k}");
                    // the holes' area alone, so a small one is not lost in the whole's rounding
                    let hole: f64 = loops
                        .iter()
                        .map(|lp| loops_area(std::slice::from_ref(lp)))
                        .filter(|a| *a < 0.0)
                        .sum();
                    let exact = -core::f64::consts::PI * d * d;
                    assert!((hole / exact - 1.0).abs() <= 0.05, "{k}: {hole} {exact}");
                }
                Err(e) => {
                    assert_eq!(e, Refusal::Region, "{k}");
                    assert!(k < 20.0, "{k} refused");
                }
            }
        }
    }

    /// A triangle a unit wide turned a turn and a half about a point beside it while it slides:
    /// it leaves two long thin holes (0.013 by 0.0001, and three times as wide), each bounded
    /// by three curves. Their pieces were once let go of as too short to matter, and the holes
    /// filled in. Each hole's area is by an independent count: the cell centres of a 900 by 900
    /// grid over it that no instant covers, the deepest of 1501 instants and those refined
    /// between them by thirds.
    #[test]
    fn two_small_holes_of_few_pieces_are_built() {
        let (_, plane, _) = square_turned();
        let triangle = [[-0.5, -0.3], [0.5, -0.3], [0.0, 0.5]];
        for (away, tolerance, area) in [
            (1.014_847_502, 4.5e-7, 1.941e-7),
            (1.014_957_055, 3e-6, 3.287e-6),
        ] {
            let moves = Moves {
                steps: vec![
                    Motion::Turn {
                        point: [-away, 0.0, 0.0],
                        axis: [0.0, 0.0, 1.0],
                        angle: 3.0 * core::f64::consts::PI,
                    },
                    Motion::Slide {
                        by: [4.0, 1.0, 0.0],
                    },
                ],
            };
            let (loops, _) = region_loops(&moves, plane, &triangle, tolerance).unwrap();
            let holes: Vec<f64> = loops
                .iter()
                .map(|l| loops_area(std::slice::from_ref(l)))
                .filter(|a| *a < 0.0)
                .collect();
            assert_eq!(holes.len(), 2, "{away}: {holes:?}");
            for hole in holes {
                assert!((hole / -area - 1.0).abs() <= 0.01, "{away}: {hole}");
            }
        }
    }

    /// A six-sided bar far from the origin turned a whole turn about an axis `d` beside the
    /// middle of one side leaves a hole of radius `d`: built with it or refused, never filled in,
    /// though the numbers the motion is given by leave only some digits of `d`.
    #[test]
    fn a_small_hole_far_from_the_origin_is_never_filled_in() {
        for (c, w, d) in [
            ([-577_466.0, 845_114.0], 235.0, 6.2e-4),
            ([-4_703.0, -29_883.0], 25.0, 9.2e-5),
            ([-16_463.0, 2_623.0], 32.0, 1.3e-6),
            ([848_487.0, 910_962.0], 100.0, 4.6e-2),
            ([848_487.0, 910_962.0], 100.0, 1.0),
            ([3e6, -7e6], 1.0, 1e-5),
        ] {
            let at = |k: i32, r: f64| {
                let a = f64::from(k) * core::f64::consts::PI / 6.0 + 0.3;
                [c[0] + r * det::cos(a), c[1] + r * det::sin(a)]
            };
            let hexagon: Vec<P2> = (0..6).map(|k| at(2 * k, w)).collect();
            let axis = at(1, w * det::cos(core::f64::consts::PI / 6.0) + d);
            let moves = Moves {
                steps: vec![Motion::Turn {
                    point: [axis[0], axis[1], 0.0],
                    axis: [0.0, 0.0, 1.0],
                    angle: 2.0 * core::f64::consts::PI,
                }],
            };
            let (_, plane, _) = square_turned();
            match region_loops(&moves, plane, &hexagon, 1e-7 * 4.0 * w) {
                Ok((loops, _)) => assert_eq!(loops.len(), 2, "{c:?} {d}"),
                Err(e) => {
                    let lost = c[0] > 1e6;
                    let why = if lost {
                        Refusal::FarFromOrigin
                    } else {
                        Refusal::Region
                    };
                    assert_eq!(e, why, "{c:?} {d}");
                    assert!(d < 1e-2, "{c:?} {d} refused");
                }
            }
        }
    }

    /// A block `[-1, 1] × [0, 3]` with a slot `2g` wide from `y = 1` up, slid 1 along it, sweeps
    /// `[-1, 1] × [0, 4]` less a slit from `y = 2` to 4. With a tolerance of 5e-7 the loops may be
    /// `20 · 5e-7 = 1e-5` off and a slit of 2e-5 can be closed; `g` 1.5e-4 makes this one 3e-4
    /// wide, so it is built open, `8 - 4g` in area, and nothing is reported. Slid as a square,
    /// with no slot at all, nothing is either.
    #[test]
    fn an_open_slit_and_a_plain_slide_report_nothing() {
        let tolerance = 5e-7;
        let g = 1.5e-4;
        let (_, plane, square) = square_turned();
        let block = [
            [-1.0, 0.0],
            [1.0, 0.0],
            [1.0, 3.0],
            [g, 3.0],
            [g, 1.0],
            [-g, 1.0],
            [-g, 3.0],
            [-1.0, 3.0],
        ];
        let moves = Moves {
            steps: vec![Motion::Slide {
                by: [0.0, 1.0, 0.0],
            }],
        };
        let rigid = moves.rigid().unwrap();
        for polygon in [&block[..], &square[..]] {
            let (loops, _) = region_loops(&moves, plane, polygon, tolerance).unwrap();
            let found = closed_slits(&rigid, plane, polygon, tolerance, &loops, &|| false);
            assert_eq!(found.unwrap(), Vec::new());
        }
    }

    /// A block `[-1, 1] × [0, 3]` with a step 0.5 wide and 7e-6 deep in its top, slid 1 up, sweeps
    /// `[-1, 1] × [0, 4]` less that step. With a tolerance of 5e-7 the loops may be `20 · 5e-7 =
    /// 1e-5` off, more than the step is deep, so they can pass over it however wide it is; this
    /// one is 25000 times as wide as the 2e-5 of the widest slit that can close. It is deeper than
    /// the 5e-6 left unsaid, so it is reported, in the step, and with the 1e-5 the loops may be
    /// off, which says nothing of its width. (Its floor is gone over in pieces of 5e-7, too many
    /// to finish, so the look also gives up: one more entry, with no point.)
    #[test]
    fn a_wide_shallow_step_is_reported_by_how_far_the_loops_may_be_off() {
        let (tolerance, g, deep) = (5e-7, 0.25, 7e-6);
        let (_, plane, _) = square_turned();
        let block = [
            [-1.0, 0.0],
            [1.0, 0.0],
            [1.0, 3.0],
            [g, 3.0],
            [g, 3.0 - deep],
            [-g, 3.0 - deep],
            [-g, 3.0],
            [-1.0, 3.0],
        ];
        let moves = Moves {
            steps: vec![Motion::Slide {
                by: [0.0, 1.0, 0.0],
            }],
        };
        let rigid = moves.rigid().unwrap();
        let (loops, _) = region_loops(&moves, plane, &block, tolerance).unwrap();
        let found = closed_slits(&rigid, plane, &block, tolerance, &loops, &|| false).unwrap();
        assert!(found.iter().any(|slit| slit.at.is_some()));
        for slit in found {
            assert!((slit.off - 1e-5).abs() < 1e-15, "{slit:?}");
            let Some(p) = slit.at else { continue };
            assert!(p[0].abs() <= g + slit.off, "{p:?}");
            assert!(p[1] >= 4.0 - deep - slit.off && p[1] <= 4.0, "{p:?}");
        }
    }

    /// A block with a slot in it slid along the slot leaves a slit as wide as the slot: built with
    /// it or refused, never closed up, from a hundredth of the distance the loops may be off by to
    /// a thousand of it; and built from three of it on.
    #[test]
    fn a_thin_slit_is_built_or_refused_never_closed_up() {
        let tolerance = 5e-7;
        let near = NEAR * tolerance;
        let (_, plane, _) = square_turned();
        for k in [
            0.01, 0.5, 0.8, 1.2, 1.6, 2.0, 2.5, 3.0, 4.0, 5.0, 30.0, 1000.0,
        ] {
            let g = 0.5 * k * near;
            let block = [
                [-1.0, 0.0],
                [1.0, 0.0],
                [1.0, 3.0],
                [g, 3.0],
                [g, 1.0],
                [-g, 1.0],
                [-g, 3.0],
                [-1.0, 3.0],
            ];
            let moves = Moves {
                steps: vec![Motion::Slide {
                    by: [0.0, 1.0, 0.0],
                }],
            };
            match region_loops(&moves, plane, &block, tolerance) {
                Ok((loops, _)) => {
                    assert_eq!(loops.len(), 1, "{k}");
                    let slit = 8.0 - loops_area(&loops);
                    assert!((slit / (4.0 * g) - 1.0).abs() <= 0.2, "{k}: {slit}");
                }
                Err(e) => {
                    assert_eq!(e, Refusal::Region, "{k}");
                    assert!(k < 3.0, "{k} refused");
                }
            }
        }
    }

    /// Told to stop, a motion that takes long gives up at the next ask.
    #[test]
    fn a_long_motion_stops_when_told_to() {
        let (_, plane, square) = square_turned();
        let moves = Moves {
            steps: vec![
                Motion::Turn {
                    point: [0.0; 3],
                    axis: [0.0, 0.0, 1.0],
                    angle: 80.0 * core::f64::consts::PI,
                },
                Motion::Slide {
                    by: [30.0, 0.0, 0.0],
                },
            ],
        };
        for n in [1, 5, 40] {
            let asked = Cell::new(0);
            let stop = || {
                asked.set(asked.get() + 1);
                asked.get() >= n
            };
            assert_eq!(
                region_loops_of(&moves.rigid().unwrap(), plane, &square, 3e-6, &stop).err(),
                Some(Refusal::Cancelled)
            );
            assert_eq!(asked.get(), n, "asked once more after it said to stop");
        }
    }

    /// A plane whose axes are not unit (skewing `flat` and `lift`), or nearly parallel (its
    /// normal near zero, so any motion would pass as keeping it), is refused, not built from.
    #[test]
    fn a_plane_not_unit_or_square_is_refused() {
        let (moves, plane, square) = square_turned();
        let long = Plane {
            x: [2.0, 0.0, 0.0],
            ..plane
        };
        assert_eq!(
            region_loops(&moves, long, &square, 1e-7).err(),
            Some(Refusal::Section)
        );
        let degenerate = Plane {
            y: [1.0, 1e-9, 0.0],
            ..plane
        };
        assert_eq!(
            region_loops(&moves, degenerate, &square, 1e-7).err(),
            Some(Refusal::Section)
        );
        let lost = Plane {
            origin: [f64::NAN, 0.0, 0.0],
            ..plane
        };
        assert_eq!(
            region_loops(&moves, lost, &square, 1e-7).err(),
            Some(Refusal::Section)
        );
        // a slide out of a degenerate plane's (near-zero) normal is refused for the plane, not
        // taken as keeping it
        let slide = Moves {
            steps: vec![Motion::Slide {
                by: [0.0, 0.0, 1.0],
            }],
        };
        assert_eq!(
            region_loops(&slide, degenerate, &square, 1e-7).err(),
            Some(Refusal::Section)
        );
    }

    /// A tolerance that is not finite and positive (a NaN would pass every fitted piece
    /// unchecked), or a corner that is not finite, is refused.
    #[test]
    fn a_tolerance_or_corner_not_finite_is_refused() {
        let (moves, plane, square) = square_turned();
        for tolerance in [f64::NAN, f64::INFINITY, 0.0, -1e-7] {
            assert_eq!(
                region_loops(&moves, plane, &square, tolerance).err(),
                Some(Refusal::Section),
                "{tolerance}"
            );
        }
        let mut corners = square;
        corners[2] = [f64::NAN, 1.0];
        assert_eq!(
            region_loops(&moves, plane, &corners, 1e-7).err(),
            Some(Refusal::Section)
        );
        corners[2] = [6.0, f64::INFINITY];
        assert_eq!(
            region_loops(&moves, plane, &corners, 1e-7).err(),
            Some(Refusal::Section)
        );
    }

    fn polygon(points: &[P2]) -> Vec<Seg> {
        (0..points.len())
            .map(|k| Seg::Line(points[k], points[(k + 1) % points.len()]))
            .collect()
    }

    /// A hole lies in its outer loop; a hole that lies in no outer loop is refused, never
    /// dropped.
    #[test]
    fn a_hole_in_no_outer_loop_is_refused() {
        let outer = polygon(&[[0.0, 0.0], [4.0, 0.0], [4.0, 4.0], [0.0, 4.0]]);
        let hole = polygon(&[[1.0, 1.0], [1.0, 3.0], [3.0, 3.0], [3.0, 1.0]]);
        let away = polygon(&[[6.0, 1.0], [6.0, 3.0], [8.0, 3.0], [8.0, 1.0]]);
        assert_eq!(
            regions_of(&[outer.clone(), hole.clone()]),
            Ok(vec![(0, vec![1])])
        );
        assert_eq!(
            regions_of(&[outer, hole, away.clone()]),
            Err(Refusal::Region)
        );
        assert_eq!(regions_of(&[away]), Err(Refusal::Region));
    }

    /// A square carried two, three and four whole turns about a point beside it sweeps the ring it
    /// sweeps in one, between its nearest and furthest points' circles: after each turn an edge is
    /// back where it was, and is not taken not to have moved.
    #[test]
    fn whole_turns_more_than_one_leave_the_hole_one_does() {
        let (_, plane, square) = square_turned();
        for turns in [1.0, 2.0, 3.0, 4.0] {
            // about a point 0.3 past the middle of the square's right side
            let (x, y) = square
                .iter()
                .fold((f64::MIN, 0.0), |(x, y), p| (p[0].max(x), y + 0.25 * p[1]));
            let c = [x + 0.3, y];
            let spun = Moves {
                steps: vec![Motion::Turn {
                    point: [c[0], c[1], 0.0],
                    axis: [0.0, 0.0, 1.0],
                    angle: turns * core::f64::consts::TAU,
                }],
            };
            let (loops, _) = region_loops(&spun, plane, &square, 1e-7).unwrap();
            let r = square.iter().map(|p| dist2(*p, c)).fold(0.0, f64::max);
            let area = core::f64::consts::PI * (r * r - 0.09);
            assert_eq!(loops.len(), 2, "{turns}");
            let got = loops_area(&loops);
            assert!((got - area).abs() <= 1e-5, "{turns}: {got} {area}");
        }
    }

    /// A motion that turns further than the most intervals can follow (each at most π/12) is
    /// refused, not cut into too few for its edges' sweeps to stay one-to-one.
    #[test]
    fn a_motion_turning_past_the_most_intervals_is_refused() {
        let (_, plane, square) = square_turned();
        let spun = Moves {
            steps: vec![Motion::Turn {
                point: [0.0; 3],
                axis: [0.0, 0.0, 1.0],
                // 4097 intervals' worth
                angle: 4097.0 * core::f64::consts::PI / 12.0,
            }],
        };
        assert_eq!(
            region_loops(&spun, plane, &square, 1e-7).err(),
            Some(Refusal::TurnsTooMuch)
        );
    }

    /// A key carried along a line, half round a small arc and back along a line leaves a slit
    /// between its two passes as wide as the arc's diameter less the key's width: built with it or
    /// refused, never closed up, from a tenth of the distance the loops may be off by to a hundred
    /// of it; and built from three of it on.
    #[test]
    fn two_passes_that_almost_touch_keep_the_slit_between_them() {
        let (_, plane, _) = square_turned();
        let key = [[-0.2, -0.5], [0.2, -0.5], [0.2, 0.5], [-0.2, 0.5]];
        let tolerance = 5e-7;
        let near = NEAR * tolerance;
        for k in [0.1, 0.5, 0.8, 1.2, 1.6, 2.0, 2.5, 3.0, 4.0, 5.0, 100.0] {
            let gap = k * near;
            let r = 0.5 + 0.5 * gap;
            let (l, w) = (3.0, core::f64::consts::FRAC_1_SQRT_2);
            let points = [
                [0.0, 0.0, 1.0],
                [0.5 * l, 0.0, 1.0],
                [l, 0.0, 1.0],
                [l + r, 0.0, w],
                [l + r, r, 1.0],
                [l + r, 2.0 * r, w],
                [l, 2.0 * r, 1.0],
                [0.5 * l, 2.0 * r, 1.0],
                [0.0, 2.0 * r, 1.0],
            ]
            .map(|[x, y, w]| [x, y, 0.0, w]);
            let q = 0.5 * core::f64::consts::PI * r;
            let (a, b, c, d) = (l, l + q, l + 2.0 * q, 2.0 * l + 2.0 * q);
            let knots = [0.0, 0.0, 0.0, a, a, b, b, c, c, d, d, d];
            let f = super::super::moves::Framed::new(2, &knots, &points, [0.0, 0.0, 1.0]).unwrap();
            match region_loops_of(&f, plane, &key, tolerance, &|| false) {
                Ok((loops, _)) => {
                    // the slit's middle, a hundred places along it
                    for m in 0..100 {
                        let p = [f64::from(m) / 100.0 * (l - 0.1), r];
                        let inside = loops
                            .iter()
                            .any(|lp| super::super::certify::Alone::of(lp).unwrap().around(p));
                        assert!(!inside, "{k}: closed at {p:?}");
                    }
                }
                Err(e) => {
                    assert_eq!(e, Refusal::Region, "{k}");
                    assert!(k < 3.0, "{k} refused");
                }
            }
        }
    }

    /// A 3 × 1.6 key carried along a line of 2, a whole tangent loop of radius `r` and a line of
    /// `run`: in the loop it turns right round, so its region reaches past the strip
    /// `(2 + run + 3) × 1.6` it fills without the loop. That a turn too quick for even samples was
    /// missed gave the strip: the region has the turn in it, or is refused. What it has past the
    /// strip, by an independent count of cell centres (cells of 0.01 and 0.005, 4000 and 8000
    /// places round the loop): 4.0238 and 4.0290 for `r` 0.05 (4.0290 and 4.0283 with cells of
    /// 0.005 and 0.0025), 3.9160 and 3.9168 for 0.02, 3.8766 and 3.8812 for 0.01.
    #[test]
    fn a_key_turned_in_a_short_loop_is_never_the_plain_strip() {
        let (_, plane, _) = square_turned();
        let key = [[-3.5, -0.8], [-0.5, -0.8], [-0.5, 0.8], [-3.5, 0.8]];
        for (r, run, more) in [
            (0.05, 4000.0, 4.0287),
            (0.01, 1000.0, 3.8815),
            (0.02, 1000.0, 3.9170),
            (0.05, 6.0, 4.0287),
        ] {
            let (knots, points) = super::super::moves::tests::line_loop_line(r, run);
            let f = super::super::moves::Framed::new(2, &knots, &points, [0.0, 0.0, 1.0]).unwrap();
            match region_loops_of(&f, plane, &key, 1e-7 * run, &|| false) {
                Ok((loops, _)) => {
                    let over = loops_area(&loops) - (run + 5.0) * 1.6;
                    assert!((over - more).abs() <= 6e-3, "{r} {run}: {over}");
                }
                Err(e) => {
                    assert_eq!(e, Refusal::Region, "{r} {run}");
                    assert!(run > 6.0, "{r} {run} refused");
                }
            }
        }
    }

    /// The same key carried along a line of 8, a quarter arc of radius `r` tangent to it and a
    /// line of 8. The lines add 8 × 1.6 each to what the arc sweeps, `∫ ρ (π/2 + 2 asin(x(ρ)/ρ))
    /// dρ` from `r − 0.8` to `√(1.5² + (r + 0.8)²)`, `x(ρ) = min(1.5, √(ρ² − (r − 0.8)²))`, by
    /// Simpson's rule. The near edge's envelope starts and ends at the arc's knots, where the
    /// frame's turning does.
    #[test]
    fn a_key_carried_along_a_line_an_arc_and_a_line() {
        let (_, plane, _) = square_turned();
        let key = [[-1.5, -0.8], [1.5, -0.8], [1.5, 0.8], [-1.5, 0.8]];
        let w = det::sqrt(0.5);
        for (r, area) in [
            (10.0, 57.507_423_2),
            (3.0, 40.281_756_6),
            (1.0, 35.794_533_1),
        ] {
            let quarter = 0.5 * core::f64::consts::PI * r;
            let points = [
                [0.0, 0.0, 0.0, 1.0],
                [4.0, 0.0, 0.0, 1.0],
                [8.0, 0.0, 0.0, 1.0],
                [8.0 + r, 0.0, 0.0, w],
                [8.0 + r, r, 0.0, 1.0],
                [8.0 + r, r + 4.0, 0.0, 1.0],
                [8.0 + r, r + 8.0, 0.0, 1.0],
            ];
            let (a, b, c) = (8.0, 8.0 + quarter, 16.0 + quarter);
            let knots = [0.0, 0.0, 0.0, a, a, b, b, c, c, c];
            let f = super::super::moves::Framed::new(2, &knots, &points, [0.0, 0.0, 1.0]).unwrap();
            let (loops, _) = region_loops_of(&f, plane, &key, 1e-6, &|| false).unwrap();
            assert_eq!(loops.len(), 1, "{r}");
            let got = loops_area(&loops);
            assert!((got - area).abs() <= 1e-5, "{r}: {got}");
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
