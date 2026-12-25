
    use super::*;

    fn pt(x: f64, y: f64) -> Vec2 {
        Vec2::new(x, y)
    }

    /// The lines through `points`, end to end.
    fn lines(points: &[(f64, f64)]) -> Vec<Seg2> {
        points
            .windows(2)
            .map(|w| match *w {
                [(ax, ay), (bx, by)] => Seg2::Line {
                    a: pt(ax, ay),
                    b: pt(bx, by),
                },
                _ => unreachable!("windows of two"),
            })
            .collect()
    }

    fn rectangle(x0: f64, y0: f64, x1: f64, y1: f64) -> Loop2 {
        Loop2::polygon(&[pt(x0, y0), pt(x1, y0), pt(x1, y1), pt(x0, y1)])
    }

    /// A 10 x 10 sheet, with a hole from (4, 4) to (6, 6) when `holed`.
    fn sheet(holed: bool) -> Vec<Region2> {
        let holes = if holed {
            vec![rectangle(4.0, 4.0, 6.0, 6.0)]
        } else {
            Vec::new()
        };
        vec![Region2 {
            outer: rectangle(0.0, 0.0, 10.0, 10.0),
            holes,
        }]
    }

    fn chain(points: &[(f64, f64)], probe: (f64, f64)) -> OpenChain {
        OpenChain {
            segs: lines(points),
            probe: pt(probe.0, probe.1),
        }
    }

    /// A notch 2 wide and 3 deep from the bottom edge, the chain running round it with the notch
    /// on its left: the boundary from its end at (4, 0) on to its start at (6, 0) closes it.
    fn notch() -> OpenChain {
        chain(
            &[(6.0, 0.0), (6.0, 3.0), (4.0, 3.0), (4.0, 0.0)],
            (5.0, 1.5),
        )
    }

    fn area(l: &Loop2) -> f64 {
        l.signed_area()
    }

    /// The chains' ends as given, to rounding.
    fn assert_ends(got: &[[Vec2; 2]], want: &[[(f64, f64); 2]]) {
        assert_eq!(got.len(), want.len());
        for (g, w) in got.iter().zip(want) {
            for (p, (x, y)) in g.iter().zip(w) {
                assert!(p.dist(pt(*x, *y)) < 1e-9, "{p:?} is not ({x}, {y})");
            }
        }
    }

    /// One chain on the outer loop: the loop it closes is the notch, anticlockwise, 2 x 3, and its
    /// ends are the chain's own where they already lie on the boundary.
    #[test]
    fn a_chain_on_the_outer_loop_closes_along_it() {
        let closed = close_chains(&[notch()], &sheet(false), 1e-3).unwrap();
        assert_eq!(closed.loops.len(), 1);
        let notch_loop = &closed.loops[0];
        assert!(notch_loop.is_ccw());
        assert!(
            (area(notch_loop) - 6.0).abs() < 1e-9,
            "{}",
            area(notch_loop)
        );
        assert_eq!(notch_loop.segs.len(), 4);
        assert_ends(&closed.ends, &[[(6.0, 0.0), (4.0, 0.0)]]);
    }

    /// Ends 0.001 and 0.002 off the edge, within the largest snap, are moved onto it, and the
    /// loop is the same; a snap smaller than that refuses.
    #[test]
    fn ends_near_the_boundary_snap_onto_it_no_further_than_the_snap() {
        let near = chain(
            &[(6.0, 0.001), (6.0, 3.0), (4.0, 3.0), (4.0, 0.002)],
            (5.0, 1.5),
        );
        let closed = close_chains(std::slice::from_ref(&near), &sheet(false), 0.01).unwrap();
        assert_ends(&closed.ends, &[[(6.0, 0.0), (4.0, 0.0)]]);
        assert!((area(&closed.loops[0]) - 6.0).abs() < 1e-9);
        assert_eq!(
            close_chains(&[near], &sheet(false), 0.0015),
            Err(ChainsRefused::EndTooFar)
        );
    }

    /// A strip 4 wide cut across the whole sheet is two chains on the one loop: from the end of
    /// each the boundary runs to the start of the other, so they make one loop, 4 x 10. A probe
    /// of the second chain on the wrong side of it refuses the loop too.
    #[test]
    fn two_chains_on_one_loop_close_into_one_loop() {
        let left = chain(&[(3.0, 10.0), (3.0, 0.0)], (3.5, 5.0));
        let right = chain(&[(7.0, 0.0), (7.0, 10.0)], (6.5, 5.0));
        let closed = close_chains(&[left.clone(), right.clone()], &sheet(false), 1e-3).unwrap();
        assert_eq!(closed.loops.len(), 1);
        let strip = &closed.loops[0];
        assert!(strip.is_ccw());
        assert!((area(strip) - 40.0).abs() < 1e-9, "{}", area(strip));
        assert_eq!(strip.segs.len(), 4);
        let outside = OpenChain {
            probe: pt(8.5, 5.0),
            ..right
        };
        assert_eq!(
            close_chains(&[left, outside], &sheet(false), 1e-3),
            Err(ChainsRefused::ProbeOutside)
        );
    }

    /// Two notches from the same edge, each followed along the boundary by its own start, are two
    /// loops.
    #[test]
    fn two_notches_on_one_edge_close_separately() {
        let far = chain(
            &[(9.0, 0.0), (9.0, 1.0), (8.0, 1.0), (8.0, 0.0)],
            (8.5, 0.5),
        );
        let closed = close_chains(&[notch(), far], &sheet(false), 1e-3).unwrap();
        assert_eq!(closed.loops.len(), 2);
        let areas: Vec<f64> = closed.loops.iter().map(area).collect();
        assert!(
            (areas[0] - 6.0).abs() < 1e-9 && (areas[1] - 1.0).abs() < 1e-9,
            "{areas:?}"
        );
    }

    /// A slot from a hole of the region closes along the hole, which runs clockwise.
    #[test]
    fn a_chain_on_a_hole_closes_along_the_hole() {
        let slot = chain(
            &[(4.0, 5.5), (3.0, 5.5), (3.0, 4.5), (4.0, 4.5)],
            (3.5, 5.0),
        );
        let closed = close_chains(&[slot], &sheet(true), 1e-3).unwrap();
        assert_eq!(closed.loops.len(), 1);
        assert!(
            (area(&closed.loops[0]) - 1.0).abs() < 1e-9,
            "{}",
            area(&closed.loops[0])
        );
        assert_ends(&closed.ends, &[[(4.0, 5.5), (4.0, 4.5)]]);
    }

    /// A chain from the outer loop to the hole has one end on each: refused, an odd number on
    /// each.
    #[test]
    fn ends_on_two_different_loops_are_refused() {
        let across = chain(&[(2.0, 0.0), (2.0, 2.0), (4.0, 5.0)], (2.5, 1.0));
        assert_eq!(
            close_chains(&[across], &sheet(true), 1e-3),
            Err(ChainsRefused::EndsUnpaired)
        );
    }

    /// A probe outside the loop it closes refuses it: a point in the sheet away from the notch,
    /// and the same notch run the other way, which closes the boundary round the material.
    #[test]
    fn a_probe_outside_the_closed_loop_is_refused() {
        let away = OpenChain {
            probe: pt(5.0, 5.0),
            ..notch()
        };
        assert_eq!(
            close_chains(&[away], &sheet(false), 1e-3),
            Err(ChainsRefused::ProbeOutside)
        );
        let round_the_material = OpenChain {
            segs: lines(&[(4.0, 0.0), (4.0, 3.0), (6.0, 3.0), (6.0, 0.0)]),
            probe: pt(5.0, 1.5),
        };
        assert_eq!(
            close_chains(&[round_the_material], &sheet(false), 1e-3),
            Err(ChainsRefused::ProbeOutside)
        );
    }

    /// A chain with no segment, or a region with no boundary, has nothing to close along; two ends
    /// that follow each other along the boundary are refused.
    #[test]
    fn nothing_to_close_and_an_end_after_an_end_are_refused() {
        let empty = OpenChain {
            segs: Vec::new(),
            probe: pt(0.0, 0.0),
        };
        assert_eq!(
            close_chains(&[empty], &sheet(false), 1e-3),
            Err(ChainsRefused::NothingToClose)
        );
        assert_eq!(
            close_chains(&[notch()], &[], 1e-3),
            Err(ChainsRefused::NothingToClose)
        );
        // Two chains starting at one point and ending either side of it: along the boundary the
        // end of the second is followed by the end of the first.
        let a = chain(
            &[(2.0, 0.0), (2.0, 1.0), (1.0, 1.0), (1.0, 0.0)],
            (1.5, 0.5),
        );
        let b = chain(
            &[(2.0, 0.0), (2.0, 1.0), (3.0, 1.0), (3.0, 0.0)],
            (2.5, 0.5),
        );
        assert_eq!(
            close_chains(&[a, b], &sheet(false), 1e-3),
            Err(ChainsRefused::EndFollowsEnd)
        );
    }

    /// A step of a chain's wall: the point, and where a step along the wall's normal puts it.
    fn step_into(from: (f64, f64), to: (f64, f64)) -> [Vec2; 2] {
        [pt(from.0, from.1), pt(to.0, to.1)]
    }

    /// A chain with the hole on its left is kept as it is, and gives the probe; the same chain
    /// with the hole on its right is turned round, segments reversed in order and each.
    #[test]
    fn a_chain_is_turned_to_have_the_hole_on_its_left() {
        let along = lines(&[(0.0, 0.0), (10.0, 0.0)]);
        // The hole above the line, on the left of a chain running to +x.
        let above = [step_into((5.0, 0.0), (5.0, 0.05))];
        let mut kept = along.clone();
        let probe = orient_open_chain(&mut kept, &above, 0.05).unwrap();
        assert_eq!(kept, along);
        assert!(probe.dist(pt(5.0, 0.05)) < 1e-12, "{probe:?}");
        // The hole below it: on the right.
        let below = [step_into((5.0, 0.0), (5.0, -0.05))];
        let mut turned = along.clone();
        let probe = orient_open_chain(&mut turned, &below, 0.05).unwrap();
        assert!(probe.dist(pt(5.0, -0.05)) < 1e-12, "{probe:?}");
        assert_eq!(turned, lines(&[(10.0, 0.0), (0.0, 0.0)]));
        // Two segments: reversed in order too.
        let mut bent = lines(&[(0.0, 0.0), (5.0, 0.0), (5.0, 5.0)]);
        orient_open_chain(&mut bent, &[step_into((5.0, 2.0), (5.05, 2.0))], 0.05).unwrap();
        assert_eq!(bent, lines(&[(5.0, 5.0), (5.0, 0.0), (0.0, 0.0)]));
    }

    /// Of several steps the probe is the one farthest clear of the chain and of its ends; steps
    /// that moved their point by next to nothing are left out.
    #[test]
    fn the_probe_is_the_point_farthest_clear_of_the_chain_and_its_ends() {
        let mut chain = lines(&[(0.0, 0.0), (10.0, 0.0)]);
        let steps = [
            step_into((5.0, 0.0), (5.0, 0.05)),
            step_into((5.0, 0.0), (5.0, 0.2)),
            // Clear of the line but close to the end at (10, 0).
            step_into((9.9, 0.0), (9.9, 0.1)),
            // Did not move.
            step_into((3.0, 0.0), (3.0, 0.0)),
        ];
        let probe = orient_open_chain(&mut chain, &steps, 0.05).unwrap();
        assert!(probe.dist(pt(5.0, 0.2)) < 1e-12, "{probe:?}");
    }

    /// No chain, no step, a step that did not move, or a probe on the chain: no probe, no side.
    #[test]
    fn a_chain_with_no_clear_probe_is_refused() {
        let mut none: Vec<Seg2> = Vec::new();
        assert_eq!(
            orient_open_chain(&mut none, &[step_into((1.0, 0.0), (1.0, 1.0))], 0.05),
            Err(OrientRefused::NoChain)
        );
        let mut line = lines(&[(0.0, 0.0), (10.0, 0.0)]);
        assert_eq!(
            orient_open_chain(&mut line, &[], 0.05),
            Err(OrientRefused::NoProbe)
        );
        let unmoved = [step_into((5.0, 0.0), (5.0, 0.0))];
        assert_eq!(
            orient_open_chain(&mut line, &unmoved, 0.05),
            Err(OrientRefused::NoProbe)
        );
        // The step runs along the chain: the probe is on it.
        let along = [step_into((5.0, 0.0), (6.0, 0.0))];
        assert_eq!(
            orient_open_chain(&mut line, &along, 0.05),
            Err(OrientRefused::NoProbe)
        );
        assert_eq!(line, lines(&[(0.0, 0.0), (10.0, 0.0)]));
    }

    /// An end of a curved chain off the boundary gets a line onto it, the curve kept: a quarter
    /// disc of radius 1 centred 0.002 above the edge.
    #[test]
    fn an_arc_end_off_the_boundary_gets_a_line_to_it() {
        let mut segs = vec![Seg2::Arc {
            center: pt(5.0, 0.002),
            radius: 1.0,
            start: 0.0,
            sweep: std::f64::consts::FRAC_PI_2,
        }];
        segs.extend(lines(&[(5.0, 1.002), (4.0, 1.002), (4.0, 0.0)]));
        let arc_notch = OpenChain {
            segs,
            probe: pt(4.5, 0.5),
        };
        let closed = close_chains(std::slice::from_ref(&arc_notch), &sheet(false), 0.01).unwrap();
        assert_ends(&closed.ends, &[[(6.0, 0.0), (4.0, 0.0)]]);
        let l = &closed.loops[0];
        // The line onto the edge, the arc, two lines, then the edge back.
        assert_eq!(l.segs.len(), 5);
        assert!(
            (area(l) - (1.0 + std::f64::consts::FRAC_PI_4)).abs() < 1e-2,
            "{}",
            area(l)
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
