
    use super::*;
    use crate::nurbs::math::NOW;
    use crate::nurbs::srf_deviation::certified_distance;

    /// A bicubic Bézier patch on `[0, 2] x [1, 4]`, bent both ways.
    fn bent() -> Surface {
        let net: Vec<Vec<CPoint>> = (0..4)
            .map(|i| {
                (0..4)
                    .map(|j| {
                        let (x, y) = (f64::from(i), f64::from(j));
                        CPoint::new(
                            x,
                            y,
                            (x - 1.5) * (y - 1.5) * 0.25 + if i == 1 && j == 2 { 0.5 } else { 0.0 },
                            NOW,
                        )
                    })
                    .collect()
            })
            .collect();
        Surface::new(
            net,
            3,
            3,
            vec![0.0, 0.0, 0.0, 0.0, 2.0, 2.0, 2.0, 2.0],
            vec![1.0, 1.0, 1.0, 1.0, 4.0, 4.0, 4.0, 4.0],
        )
        .unwrap()
    }

    #[test]
    fn counts_samples_and_knots_on_the_domain() {
        assert_eq!(refit_count(3, 4), Some(7));
        assert_eq!(
            refit_count(1, 1),
            Some(2),
            "a straight direction of one span is two points"
        );
        assert_eq!(refit_count(0, 4), None);
        assert_eq!(refit_count(MAX_DEGREE + 1, 1), None);
        assert_eq!(refit_count(3, 0), None);
        assert_eq!(refit_count(3, MAX_COUNT), None);
        assert_eq!(refit_samples(7), Some(29));
        assert_eq!(refit_samples(usize::MAX), None);
        let k = uniform_on(7, 3, [1.0, 5.0]).unwrap();
        assert_eq!(
            k,
            vec![1.0, 1.0, 1.0, 1.0, 2.0, 3.0, 4.0, 5.0, 5.0, 5.0, 5.0]
        );
        assert!(uniform_on(7, 3, [1.0, 1.0]).is_err());
        assert!(uniform_on(7, 3, [f64::NAN, 1.0]).is_err());
        // solidcraft#32569's review: a count is bounded before any knot is allocated; the most a
        // refit samples along one direction still places
        assert_eq!(refit_samples(MAX_COUNT), Some(MAX_PLACED));
        assert_eq!(
            uniform_on(MAX_PLACED, 1, [0.0, 1.0]).map(|k| k.len()).ok(),
            Some(MAX_PLACED + 2)
        );
        assert!(uniform_on(MAX_PLACED + 1, 1, [0.0, 1.0]).is_err());
        assert!(uniform_on(usize::MAX, 1, [0.0, 1.0]).is_err());
        // solidcraft#32569's review: a domain one step wide places the inner knots on the end,
        // which repeat where the unit vector's rise
        let narrow = [1.0, 1.0_f64.next_up()];
        assert!(uniform_on(3, 1, narrow).is_err());
        assert!(
            uniform_on(2, 1, narrow).is_ok(),
            "no inner knot to collapse"
        );
    }

    /// solidcraft#32569's review: the certificate's size is counted from the knots before any
    /// fit: the union of the surface's breakpoints and the refit's, at the higher degrees.
    #[test]
    fn a_refit_s_certificate_is_counted_before_the_fit() {
        let s = bent();
        // u on [0, 2]: the refit's 0.5, 1, 1.5, four patches; v on [1, 4]: 2.5, two patches;
        // degrees 3 and 4
        assert_eq!(
            refit_certificate(&s, [2, 4], [4, 2]).unwrap(),
            Some(4 * 4 * 2 * 5)
        );
        assert_eq!(refit_certificate(&s, [3, 3], [0, 1]).unwrap(), None);
    }

    /// solidcraft#32569's review: the refit polls its kernel's cancel token.
    #[test]
    fn a_refit_under_a_cancelled_kernel_is_cancelled() {
        let mut k = Kernel::default();
        let token = crate::kernel::CancelToken::new();
        token.cancel();
        k.set_cancel_token(token);
        assert!(matches!(
            refit(&k, &bent(), [3, 3], [1, 1], 1 << 20),
            Err(SolidError::Cancelled { .. })
        ));
    }

    /// A surface refitted into a space that holds it comes back itself, on its own domain: the
    /// certified bound is rounding.
    #[test]
    fn a_patch_refitted_into_its_own_space_is_itself_on_its_domain() {
        let s = bent();
        let r = refit(&Kernel::default(), &s, [3, 3], [1, 1], 1 << 20).unwrap();
        assert_eq!(
            (r.u_knots().first(), r.u_knots().last()),
            (Some(&0.0), Some(&2.0))
        );
        assert_eq!(
            (r.v_knots().first(), r.v_knots().last()),
            (Some(&1.0), Some(&4.0))
        );
        let bound = certified_distance(&s, &r).unwrap();
        assert!(bound < 1e-12, "{bound}");
        // a finer space holds it too
        let finer = refit(&Kernel::default(), &s, [3, 4], [3, 2], 1 << 20).unwrap();
        assert!(certified_distance(&s, &finer).unwrap() < 1e-12);
    }

    /// A bilinear refit of the bent patch keeps its corners (the fit interpolates them) and moves
    /// the rest; a sample budget it would pass is refused.
    #[test]
    fn a_coarser_refit_keeps_the_corners_and_minds_the_budget() {
        let s = bent();
        let r = refit(&Kernel::default(), &s, [1, 1], [1, 1], 1 << 20).unwrap();
        assert_eq!((r.n(), r.m()), (1, 1));
        for (i, j, ri, rj) in [(0, 0, 0, 0), (3, 0, 1, 0), (0, 3, 0, 1), (3, 3, 1, 1)] {
            let (p, q) = (s.cpt(i, j).unwrap(), r.cpt(ri, rj).unwrap());
            assert!(
                (p.x - q.x).abs() + (p.y - q.y).abs() + (p.z - q.z).abs() < 1e-12,
                "{p:?} {q:?}"
            );
        }
        assert!(
            certified_distance(&s, &r).unwrap() > 0.01,
            "the bend is not bilinear"
        );
        assert!(refit(&Kernel::default(), &s, [3, 3], [100, 100], 1000).is_err());
    }

    /// A pole (a side whose row is one point) stays one point, exactly, in a refit that moves the
    /// rest.
    #[test]
    fn a_pole_stays_one_point() {
        let mut s = bent();
        let apex = s.cpt(0, 0).unwrap();
        for j in 0..=s.m() {
            *s.cpt_mut(0, j).unwrap() = apex;
        }
        let r = refit(&Kernel::default(), &s, [2, 3], [3, 2], 1 << 20).unwrap();
        for j in 0..=r.m() {
            assert_eq!(r.cpt(0, j).unwrap(), apex, "point {j} of the pole row");
        }
        assert!(
            r.cpt(r.n(), 0).unwrap() != r.cpt(r.n(), r.m()).unwrap(),
            "the far side is no pole"
        );
    }

    /// solidcraft#32569's review: a side is a pole only where its row is the very same numbers.
    /// A row from the apex to a point 1e-170 off it (whose squared distance underflows to 0) is
    /// no pole: its far end is fitted, not overwritten with the apex.
    #[test]
    fn a_row_a_hair_apart_is_no_pole() {
        let mut s = bent();
        let apex = s.cpt(0, 0).unwrap();
        for j in 0..s.m() {
            *s.cpt_mut(0, j).unwrap() = apex;
        }
        let end = CPoint::new(apex.x, apex.y + 1e-170, apex.z, NOW);
        assert_ne!(end.y, apex.y);
        *s.cpt_mut(0, s.m()).unwrap() = end;
        assert_eq!(exact_poles(&s)[0], None);
        let r = refit(&Kernel::default(), &s, [2, 3], [3, 2], 1 << 20).unwrap();
        assert!(
            r.cpt(0, r.m()).unwrap().y > apex.y,
            "the far end of the row is its own: {:?}",
            r.cpt(0, r.m()).unwrap()
        );
    }

    /// solidcraft#32569's review: refit polls once more after the last fit, so a cancel that
    /// comes during it stops the call. Its polls: each sampled row, each column fitted along u,
    /// each row fitted along v, and that last one; a token cancelled from the last poll on is
    /// seen, one that never turns is not.
    #[test]
    fn a_refit_polls_after_its_last_fit() {
        let (degree, spans) = ([3, 3], [1, 1]);
        let count = refit_count(3, 1).unwrap();
        let samples = refit_samples(count).unwrap();
        let polls = (samples + samples + count) as u64 + 1;
        let mut k = Kernel::default();
        let counting = crate::kernel::CancelToken::after_polls(u64::MAX);
        k.set_cancel_token(counting.clone());
        let done = refit(&k, &bent(), degree, spans, 1 << 20).unwrap();
        assert_eq!(counting.polls(), Some(polls));
        k.set_cancel_token(crate::kernel::CancelToken::after_polls(polls));
        assert!(matches!(
            refit(&k, &bent(), degree, spans, 1 << 20),
            Err(SolidError::Cancelled { .. })
        ));
        k.set_cancel_token(crate::kernel::CancelToken::after_polls(polls + 1));
        assert_eq!(refit(&k, &bent(), degree, spans, 1 << 20).unwrap(), done);
    }

    /// A cubic boundary is held by a cubic space on knots that contain its own (none here, a
    /// Bézier), and by a quintic one after raising; not by a quadratic one.
    #[test]
    fn a_row_is_held_where_the_space_contains_it() {
        let s = bent();
        let knots = uniform_on(5, 3, [1.0, 4.0]).unwrap();
        let held = held_row(&s, Boundary::Left, 3, &knots)
            .unwrap()
            .expect("a Bézier row in a cubic spline space");
        let row = &held.points;
        assert_eq!(row.len(), 5);
        // the row is the boundary: its ends are the corners
        assert_eq!(row.first().copied(), Some(s.cpt(0, 0).unwrap()));
        assert_eq!(row.last().copied(), Some(s.cpt(0, 3).unwrap()));
        // a Bézier row has no knot of its own: its knots are the space's
        assert_eq!(held.knots, knots);
        let raised = uniform_on(7, 5, [1.0, 4.0]).unwrap();
        assert!(held_row(&s, Boundary::Left, 5, &raised).unwrap().is_some());
        let quadratic = uniform_on(4, 2, [1.0, 4.0]).unwrap();
        assert!(held_row(&s, Boundary::Left, 2, &quadratic)
            .unwrap()
            .is_none());
        // along u (bottom), on the u domain
        let along_u = uniform_on(4, 3, [0.0, 2.0]).unwrap();
        assert_eq!(
            held_row(&s, Boundary::Bottom, 3, &along_u)
                .unwrap()
                .map(|r| r.points.len()),
            Some(4)
        );
    }

    /// A row whose own knot is the space's within the rounding of placing it comes back on its
    /// own knot, not the space's: the row and the knots it is installed on are one curve.
    #[test]
    fn a_held_row_comes_with_the_knots_it_is_on() {
        let s = bent();
        // the space's middle knot 2.5, the surface's one unit in the last place above it
        let own = 2.5_f64.next_up();
        let with_knot = insert_knots(&s, &[own], Direction::V).unwrap();
        let four = uniform_on(7, 3, [1.0, 4.0]).unwrap();
        assert_eq!(four[5], 2.5);
        let held = held_row(&with_knot, Boundary::Left, 3, &four)
            .unwrap()
            .expect("a knot within rounding of the space's");
        let mut want = four.clone();
        want[5] = own;
        assert_eq!(held.knots, want);
        assert_eq!(held.points.len(), 7);
        // the row is the boundary refined on those knots, exactly
        let refined = insert_knots(&with_knot, &[1.75, 3.25], Direction::V).unwrap();
        assert_eq!(refined.v_knots(), held.knots.as_slice());
        assert_eq!(refined.row(0).unwrap(), held.points.as_slice());
    }

    /// Knots carried onto another domain keep their places, their ends exact: the same domain
    /// gives the knots themselves, a reversal reads them from the other end, and knots that are
    /// one up to the map match while a knot moved off its place does not.
    #[test]
    fn knots_carried_onto_a_domain_keep_their_places() {
        let own = [0.0, 0.0, 0.0, 0.25, 0.5, 1.0, 1.0, 1.0];
        assert_eq!(knots_onto(&own, &own, false).unwrap(), Some(own.to_vec()));
        let onto = [2.0, 2.0, 2.0, 2.5, 3.0, 6.0, 6.0, 6.0];
        let carried = knots_onto(&own, &onto, false).unwrap().unwrap();
        assert_eq!(carried.first(), Some(&2.0));
        assert_eq!(carried.last(), Some(&6.0));
        assert!((carried[3] - 3.0).abs() <= 1e-15 && (carried[4] - 4.0).abs() <= 1e-14);
        assert!(knots_match(&carried, &own, false).unwrap());
        let back = knots_onto(&own, &onto, true).unwrap().unwrap();
        assert_eq!(back.first(), Some(&2.0));
        assert_eq!(back.last(), Some(&6.0));
        assert!((back[3] - 4.0).abs() <= 1e-14 && (back[4] - 5.0).abs() <= 1e-14);
        assert!(back.windows(2).all(|w| w[0] <= w[1]));
        assert!(knots_match(&back, &own, true).unwrap());
        let mut moved = carried.clone();
        moved[3] += 1e-6;
        assert!(!knots_match(&moved, &own, false).unwrap());
        assert!(knots_onto(&own, &onto[1..], false).is_err());
    }

    /// solidcraft#32946's review: a domain too short to hold the knots' spans is refused, not
    /// rounded into other spans. A knot at a quarter of `[0, 1]` carried onto `[1, 1 + 2 ulp]`
    /// rounds onto the domain's start, losing its span, either way round; onto `[0, 1]` it stays.
    #[test]
    fn knots_a_domain_cannot_hold_are_not_carried() {
        let own = [0.0, 0.0, 0.25, 1.0, 1.0];
        let tiny = 1.0_f64.next_up().next_up();
        let onto = [1.0, 1.0, 1.0_f64.next_up(), tiny, tiny];
        assert_eq!(knots_onto(&own, &onto, false).unwrap(), None);
        assert_eq!(knots_onto(&own, &onto, true).unwrap(), None);
        assert!(!knots_match(&onto, &own, false).unwrap());
        let unit = [0.0, 0.0, 0.5, 1.0, 1.0];
        assert_eq!(knots_onto(&own, &unit, false).unwrap(), Some(own.to_vec()));
    }

    /// solidcraft#32946's review: a surface not clamped across a side does not give that side's
    /// boundary as its first row, so `held_row` refuses it, though the knots along the side are
    /// clamped. A degree-2 u direction on `[-2, 4]` whose rows stand at x = 0, 2, 4, 6 has its
    /// boundary at u = 0 at x = 1, not at the first row.
    #[test]
    fn a_surface_not_clamped_across_a_side_is_refused() {
        let net: Vec<Vec<CPoint>> = (0..4)
            .map(|i| {
                (0..2)
                    .map(|j| CPoint::new(2.0 * f64::from(i), f64::from(j), 0.0, NOW))
                    .collect()
            })
            .collect();
        let s = Surface::new(
            net,
            2,
            1,
            vec![-2.0, -1.0, 0.0, 1.0, 2.0, 3.0, 4.0],
            vec![0.0, 0.0, 1.0, 1.0],
        )
        .unwrap();
        assert!(held_row(&s, Boundary::Left, 1, &[0.0, 0.0, 1.0, 1.0]).is_err());
    }

    /// solidcraft#32946's review: a surface's own knots that are the target's exactly match
    /// those, even where two of them lie within the placement rounding of each other: on a
    /// degree-1 direction from 1 to 1 + 3 ulp with knots at 1 + 1 ulp and 1 + 2 ulp, the row
    /// on the same knots is held, as it is, on those knots.
    #[test]
    fn own_knots_equal_to_the_target_s_are_matched_exactly_first() {
        let up = |k: usize| (0..k).fold(1.0_f64, |x, _| x.next_up());
        let v = vec![1.0, 1.0, up(1), up(2), up(3), up(3)];
        let net: Vec<Vec<CPoint>> = (0..2)
            .map(|i| {
                (0..4)
                    .map(|j| CPoint::new(f64::from(i), f64::from(j), f64::from(i * j), NOW))
                    .collect()
            })
            .collect();
        let s = Surface::new(net, 1, 1, vec![0.0, 0.0, 1.0, 1.0], v.clone()).unwrap();
        let held = held_row(&s, Boundary::Left, 1, &v)
            .unwrap()
            .expect("the row on its own knots");
        assert_eq!(held.knots, v);
        assert_eq!(held.points.as_slice(), s.row(0).unwrap());
    }

    /// On every side, the held row is the very row raising and refining the whole surface gives,
    /// bit for bit, with the same knots: only the row is raised, and raising it alone changes
    /// no number.
    #[test]
    fn a_held_row_is_the_whole_surface_s_row_raised_and_refined() {
        let s = insert_knots(&bent(), &[2.5], Direction::V).unwrap();
        let s = insert_knots(&s, &[1.0], Direction::U).unwrap();
        for (side, dir, extra) in [
            (Boundary::Left, Direction::V, 3.25),
            (Boundary::Right, Direction::V, 3.25),
            (Boundary::Bottom, Direction::U, 0.5),
            (Boundary::Top, Direction::U, 0.5),
        ] {
            let raised = elevate_degree(&s, 2, dir).unwrap();
            let whole = insert_knots(&raised, &[extra], dir).unwrap();
            let (knots, row): (&[f64], Vec<CPoint>) = match side {
                Boundary::Left => (whole.v_knots(), whole.row(0).unwrap().to_vec()),
                Boundary::Right => (whole.v_knots(), whole.row(whole.n()).unwrap().to_vec()),
                Boundary::Bottom => (
                    whole.u_knots(),
                    (0..=whole.n()).map(|i| whole.cpt(i, 0).unwrap()).collect(),
                ),
                Boundary::Top => (
                    whole.u_knots(),
                    (0..=whole.n())
                        .map(|i| whole.cpt(i, whole.m()).unwrap())
                        .collect(),
                ),
            };
            let held = held_row(&s, side, 5, knots)
                .unwrap()
                .unwrap_or_else(|| panic!("{side:?}: the raised and refined space holds its row"));
            assert_eq!(held.knots, knots, "{side:?}");
            assert_eq!(held.points, row, "{side:?}");
        }
    }

    /// Whether the space holds a row is read from the knots before anything is raised: a space
    /// with no interior knot cannot hold a row with one, and is turned away even at a degree
    /// raising could not reach (raising first refused it as an error, after raising the net).
    #[test]
    fn a_row_the_space_cannot_hold_is_turned_away_before_raising() {
        let with_knot = insert_knots(&bent(), &[2.5], Direction::V).unwrap();
        let degree = MAX_DEGREE + 1;
        let bezier: Vec<f64> = std::iter::repeat_n(1.0, degree + 1)
            .chain(std::iter::repeat_n(4.0, degree + 1))
            .collect();
        for side in [Boundary::Left, Boundary::Right] {
            assert_eq!(
                held_row(&with_knot, side, degree, &bezier).unwrap(),
                None,
                "{side:?}"
            );
        }
    }

    /// solidcraft#32569's review: a rounded own knot takes the slot that holds it as often as it
    /// is there and keeps the knots rising, not merely the first within the slack. The space's
    /// knots 2.5 and 2.5 + 1 ulp: an own knot at 2.5 + 2 ulps is within the slack of both. Twice
    /// there, it takes the second (twice in the space), not the first (once); once there, it
    /// takes the second too, since in the first slot it would stand above the second's 2.5 + 1
    /// ulp. Either way the row is held on its own knot, the space's 2.5 inserted.
    #[test]
    fn a_rounded_knot_takes_the_slot_that_holds_it_in_order() {
        let y2 = 2.5_f64.next_up();
        let x = y2.next_up();
        for (own, space) in [(vec![x, x], vec![2.5, y2, y2]), (vec![x], vec![2.5, y2])] {
            let s = insert_knots(&bent(), &own, Direction::V).unwrap();
            let knots: Vec<f64> = [1.0; 4]
                .into_iter()
                .chain(space.iter().copied())
                .chain([4.0; 4])
                .collect();
            let held = held_row(&s, Boundary::Left, 3, &knots)
                .unwrap()
                .unwrap_or_else(|| panic!("{own:?} in {space:?}: held on its own knot"));
            let refined = insert_knots(&s, &[2.5], Direction::V).unwrap();
            assert_eq!(held.knots, refined.v_knots(), "{own:?} in {space:?}");
            assert_eq!(held.points, refined.row(0).unwrap(), "{own:?} in {space:?}");
        }
    }

    /// solidcraft#32569's review: rounded own knots take slots in order over all of them, not
    /// one at a time. The space's knots 2.5 and 2.5 + 1 ulp, own knots 2.5 + 2 ulps and 2.5 + 3
    /// ulps (all within the slack of both): the first takes 2.5's slot and the second the next.
    /// Taken one at a time, the first took the second slot (in the first, the space's 2.5 + 1 ulp
    /// after it stood below it) and left the second none. The row is held on its own knots,
    /// nothing inserted.
    #[test]
    fn rounded_knots_take_their_slots_in_order() {
        let y2 = 2.5_f64.next_up();
        let (x1, x2) = (y2.next_up(), y2.next_up().next_up());
        let s = insert_knots(&bent(), &[x1, x2], Direction::V).unwrap();
        let knots: Vec<f64> = [1.0; 4]
            .into_iter()
            .chain([2.5, y2])
            .chain([4.0; 4])
            .collect();
        let held = held_row(&s, Boundary::Left, 3, &knots)
            .unwrap()
            .expect("two own knots, two slots, in order");
        assert_eq!(held.knots, s.v_knots());
        assert_eq!(held.points, s.row(0).unwrap());
    }

    /// Rounded own knots with no slots to take in order are not held: two own knots within the
    /// slack of the space's one knot there (the space's other knot far off), and one own knot
    /// twice where each nearby slot of the space wants it once.
    #[test]
    fn rounded_knots_with_no_slots_in_order_are_not_held() {
        let y2 = 2.5_f64.next_up();
        let (x1, x2) = (y2, y2.next_up());
        for (own, space) in [
            (vec![x1, x2], vec![2.5, 3.25]),
            (vec![x2, x2], vec![2.5, y2]),
        ] {
            let s = insert_knots(&bent(), &own, Direction::V).unwrap();
            let knots: Vec<f64> = [1.0; 4]
                .into_iter()
                .chain(space.iter().copied())
                .chain([4.0; 4])
                .collect();
            assert_eq!(
                held_row(&s, Boundary::Left, 3, &knots).unwrap(),
                None,
                "{own:?} in {space:?}"
            );
        }
    }

    /// A row with an inner knot the space lacks is not held; one whose knot the space has is.
    #[test]
    fn a_row_with_a_knot_the_space_lacks_is_not_held() {
        let s = bent();
        let with_knot = insert_knots(&s, &[2.5], Direction::V).unwrap();
        // 4 spans on [1, 4] have knots 1.75, 2.5, 3.25: 2.5 is among them
        let four = uniform_on(7, 3, [1.0, 4.0]).unwrap();
        assert!(held_row(&with_knot, Boundary::Right, 3, &four)
            .unwrap()
            .is_some());
        // 3 spans (knots 2, 3) do not
        let three = uniform_on(6, 3, [1.0, 4.0]).unwrap();
        assert!(held_row(&with_knot, Boundary::Right, 3, &three)
            .unwrap()
            .is_none());
    }

    /// `bent()` made rational: every point of weight 1 but the interior ones (rows and columns
    /// 1 and 2), of weight 3 there; each homogeneous point its weight times the point, so the
    /// boundary rows are the polynomial's.
    fn bent_weighted() -> Surface {
        let mut s = bent();
        for i in 0..=s.n() {
            for j in 0..=s.m() {
                let w = if (1..=2).contains(&i) && (1..=2).contains(&j) {
                    3.0
                } else {
                    1.0
                };
                let c = s.cpt_mut(i, j).unwrap();
                *c = CPoint::new(c.x * w, c.y * w, c.z * w, w);
            }
        }
        s
    }

    /// solidcraft#34063: a rational surface is refitted to a non-rational net on its own domain,
    /// and the refit of a space that holds the polynomial with the same points (a bicubic
    /// Bézier) is not the rational surface: the rational bound says how far it is, at least
    /// every sampled gap.
    #[test]
    fn a_rational_surface_is_refitted_to_a_polynomial_net() {
        use crate::nurbs::srf_deviation::certified_rational_distance;
        let s = bent_weighted();
        let r = refit(&Kernel::default(), &s, [3, 3], [4, 4], 1 << 20).unwrap();
        assert!(!r.is_rational());
        assert!(r.rows().flatten().all(|c| c.w == NOW));
        assert_eq!(
            (r.u_knots().first(), r.u_knots().last()),
            (Some(&0.0), Some(&2.0))
        );
        let d = certified_rational_distance(&s, &r, 0.0).unwrap();
        for i in 0..=20 {
            for j in 0..=20 {
                let (u, v) = (0.1 * f64::from(i), 1.0 + 0.15 * f64::from(j));
                let p = s.eval(u, v, Side::Left, Side::Left).unwrap();
                let q = r.eval(u, v, Side::Left, Side::Left).unwrap();
                assert!((p - q).length() <= d, "at ({u}, {v}): {p:?} {q:?} past {d}");
            }
        }
    }

    /// solidcraft#34063: a rational side that closes projectively to one point (each homogeneous
    /// point its weight times the apex, weights 1, 2, 4, 1: every quotient exact) is that point
    /// in the refit, exactly.
    #[test]
    fn a_rational_pole_stays_its_point() {
        let mut s = bent_weighted();
        let apex = bent().cpt(0, 0).unwrap();
        for (j, w) in [1.0, 2.0, 4.0, 1.0].into_iter().enumerate() {
            *s.cpt_mut(0, j).unwrap() = CPoint::new(apex.x * w, apex.y * w, apex.z * w, w);
        }
        let r = refit(&Kernel::default(), &s, [2, 3], [3, 2], 1 << 20).unwrap();
        for j in 0..=r.m() {
            assert_eq!(r.cpt(0, j).unwrap(), apex, "point {j} of the pole row");
        }
    }

    /// solidcraft#34063: a rational surface's boundary row of weights all 1 is the polynomial
    /// curve on those very points, held as a non-rational row (the same numbers as the
    /// polynomial surface's row); a row with a weight other than 1 is a rational curve no
    /// polynomial row is, and is not held.
    #[test]
    fn a_rational_row_is_held_only_where_its_weights_are_one() {
        let s = bent_weighted();
        let plain = bent();
        let knots = uniform_on(5, 3, [1.0, 4.0]).unwrap();
        let held = held_row(&s, Boundary::Left, 3, &knots).unwrap().unwrap();
        let same = held_row(&plain, Boundary::Left, 3, &knots)
            .unwrap()
            .unwrap();
        assert_eq!(held, same);
        assert!(held.points.iter().all(|c| c.w == NOW));
        let along_u = uniform_on(4, 3, [0.0, 2.0]).unwrap();
        assert_eq!(
            held_row(&s, Boundary::Bottom, 3, &along_u).unwrap(),
            held_row(&plain, Boundary::Bottom, 3, &along_u).unwrap()
        );
        let mut heavy = s.clone();
        let c = heavy.cpt_mut(0, 1).unwrap();
        *c = CPoint::new(c.x * 2.0, c.y * 2.0, c.z * 2.0, 2.0);
        assert!(held_row(&heavy, Boundary::Left, 3, &knots)
            .unwrap()
            .is_none());
        assert!(held_row(&heavy, Boundary::Right, 3, &knots)
            .unwrap()
            .is_some());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
