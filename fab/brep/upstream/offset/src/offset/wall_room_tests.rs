
    use super::*;
    use crate::primitive::api_primitives::{create_box, create_sphere};
    use crate::query::api_queries::face_bounding_box;
    use crate::query::exact::{distance2, le, Exact, Samples};

    /// When `lower` equals the computed length, or is adjacent to its inflated value,
    /// `gap + lower >= |z-a|` exactly, including positive gaps lost by cancellation.
    #[test]
    fn the_gap_covers_the_exact_step_at_float_neighbours() {
        for (a, z) in Samples::steps() {
            let step = (z - a).length();
            let inflated = step * (1.0 + gamma(4));
            // Both sides of the critical product, plus the equal-length case and
            // the clamp-to-zero case: four lower bounds for each of 4096 steps.
            for lower in [step, inflated.next_down(), inflated, inflated.next_up()] {
                let gap = gap_of(step, lower);
                assert!(gap >= 0.0);
                le(
                    &distance2(a, z),
                    &Exact::of(gap).add(&Exact::of(lower)).square(),
                );
            }
        }
    }

    /// After the length product has rounded, the final charge must cover the exact
    /// subtraction `inflated - lower`; non-nearby operands exercise inexact subtraction.
    #[test]
    fn the_final_gap_subtraction_is_rounded_up_exactly() {
        let mut rng = Samples::new();
        // 4096 independent mantissas; 1/8 keeps subtraction away from Sterbenz's
        // exact-subtraction interval, unlike the near-equal lower bounds above.
        for _ in 0..4096 {
            let step = rng.mantissa();
            let lower = rng.mantissa() * 0.125;
            let inflated = step * (1.0 + gamma(4));
            le(
                &Exact::of(inflated).sub(&Exact::of(lower)),
                &Exact::of(gap_of(step, lower)),
            );
        }
    }

    /// Climbs worked out side by side on copies of the body are the climbs made one after
    /// another on the body itself, bit for bit, and in the samples' order.
    #[test]
    fn climbs_side_by_side_are_the_climbs_one_after_another() {
        let mut k = Kernel::default();
        let block = create_box(&mut k, Point3::ZERO, 20.0, 16.0, 12.0).unwrap();
        let pin = crate::primitive::api_primitives::create_cylinder(
            &mut k,
            Point3::new(5.0, 5.0, -5.0),
            2.0,
            30.0,
        )
        .unwrap();
        let mut b = crate::boolean::api_brep::boolean_difference(&mut k, block, pin).unwrap();
        let mut all = FaceSet::new();
        for f in brep_p1::faces(&b, None).unwrap() {
            assert!(all.add(&mut k, &b, f).unwrap());
        }
        let samples: Vec<_> = (0..50)
            .map(|i| {
                let t = f64::from(i);
                (
                    Point3::new(1.0 + 0.37 * t, 15.0 - 0.21 * t, 0.0),
                    Vec3::Z,
                    0,
                )
            })
            .collect();
        let query = BrepQuery::of_brep(&b);
        let identity = query.effective_identity();
        let live = LiveBrepObjects::new(&mut b, &identity, None).unwrap();
        all.ask_each(&k, &live).unwrap();
        let climbs = Climbs {
            all: &all,
            walls: &all,
            all_offset: true,
            planar: false,
            initial_seed: 1e-3,
            min_seed: 1e-3,
            found: 5.5,
            tol: 1e-6,
        };
        let one: Vec<_> = samples
            .iter()
            .map(|&(s, n, _)| format!("{:?}", climbs.first(&k, &live, s, n).unwrap()))
            .collect();
        assert!(one.iter().any(|c| c != "None"));
        let beside = live
            .with_brep(|b| Ok(climbs.beside(&k, b, &samples)))
            .unwrap();
        // (another test's call may hold the workers: then there is nothing to compare)
        if let Some(beside) = beside {
            let beside: Vec<_> = beside
                .into_iter()
                .map(|c| format!("{:?}", c.take(&k).unwrap()))
                .collect();
            assert_eq!(beside, one);
        }
    }

    /// The nearest face solved nearest box first is the one a solve of every face in the set's
    /// order gives, bit for bit, inside and outside a block with a hole, at its centre too,
    /// where several faces are as near as each other.
    #[test]
    fn the_nearest_face_is_the_one_every_face_solved_in_order_gives() {
        let mut k = Kernel::default();
        let block = create_box(&mut k, Point3::ZERO, 20.0, 20.0, 20.0).unwrap();
        let pin = crate::primitive::api_primitives::create_cylinder(
            &mut k,
            Point3::new(5.0, 5.0, -5.0),
            2.0,
            30.0,
        )
        .unwrap();
        let mut b = crate::boolean::api_brep::boolean_difference(&mut k, block, pin).unwrap();
        let mut set = FaceSet::new();
        for f in brep_p1::faces(&b, None).unwrap() {
            assert!(set.add(&mut k, &b, f).unwrap());
        }
        assert!(set.faces.len() >= 7);
        let query = BrepQuery::of_brep(&b);
        let identity = query.effective_identity();
        let live = LiveBrepObjects::new(&mut b, &identity, None).unwrap();
        let grid = [-3.0, 1.0, 5.0, 10.0, 14.5, 20.0, 26.0];
        for x in grid {
            for y in grid {
                for z in [2.0, 10.0, 19.0, 23.0] {
                    let p = Point3::new(x, y, z);
                    let (mut best, mut at) = (f64::INFINITY, None);
                    for (&f, shape) in set.faces.iter().zip(&set.shapes) {
                        let c = face_closest_point_in_shape(&k, shape, &live, (ONE, f), p).unwrap();
                        if c.distance < best {
                            (best, at) = (c.distance, Some(c.point));
                        }
                    }
                    assert_eq!(set.nearest(&k, &live, p).unwrap(), (best, at), "{p:?}");
                }
            }
        }
    }

    /// A face quadratic in U and linear in V with a knot at 0.5 there, its 3 x 3 net flat at
    /// `z = 0` but for the middle point at `z = 2`, reaches `z = 1` at (0.5, 0.5) (the quadratic
    /// weights 1/4, 1/2, 1/4 of 0, 2, 0) while its edges stay at `z = 0`. Beside a flat face at
    /// `z = 1.25` it is the nearest to a point 0.05 above that top: its edges' box is 1 away and
    /// the flat face 0.2, so a search stopped by that box took the flat face.
    #[test]
    fn a_face_that_bulges_between_its_edges_is_still_the_nearest() {
        use crate::geom::tol::USE_DEFAULT;
        use crate::nurbs::b_spline_surface::BSplineSurface;
        use crate::nurbs::math::CPoint;
        use crate::nurbs::srf_basic::Surface as NlSurface;
        use crate::topology::brep::p2::ArenaNotifyState;
        use crate::topology::brep::p3::new_brep;
        use crate::topology::brep::p8::{create_face_from_surface, FaceBuildEnv};
        use crate::topology::brep_cache::{arena_identity, CacheObject};
        use crate::topology::topology_traverser::Marks;

        let mut k = Kernel::default();
        let mut b = new_brep(&mut k, USE_DEFAULT, USE_DEFAULT).unwrap();
        let mut set = FaceSet::new();
        for (height, middle) in [(1.25, 1.25), (0.0, 2.0)] {
            let rows: Vec<Vec<CPoint>> = (0..3u32)
                .map(|i| {
                    (0..3u32)
                        .map(|j| {
                            let z = if i == 1 && j == 1 { middle } else { height };
                            CPoint::new(f64::from(i) / 2.0, f64::from(j) / 2.0, z, 1.0)
                        })
                        .collect()
                })
                .collect();
            let net = NlSurface::new(
                rows,
                2,
                1,
                vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
                vec![0.0, 0.0, 0.5, 1.0, 1.0],
            )
            .unwrap();
            let surface = Surface::from(BSplineSurface::from_nurb(net, false));
            let mut state = ArenaNotifyState::new(&b);
            let mut env = state.env(None);
            let mut marks = Marks::default();
            let keys = |f| arena_identity(CacheObject::Face(f));
            let mut face_env = FaceBuildEnv {
                env: &mut env,
                marks: &mut marks,
                this_face: &keys,
            };
            let domain = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
            let f = create_face_from_surface(&mut k, &mut b, Some(surface), &domain, &mut face_env)
                .unwrap();
            assert!(set.add(&mut k, &b, f).unwrap());
        }
        let loose = face_bounding_box(&k, &b, set.faces[1], false).unwrap();
        assert!(loose.max().z < 0.5, "its edges' box: {loose:?}");
        let query = BrepQuery::of_brep(&b);
        let identity = query.effective_identity();
        let live = LiveBrepObjects::new(&mut b, &identity, None).unwrap();
        let above = Point3::new(0.5, 0.5, 1.05);
        let (distance, _) = set.nearest(&k, &live, above).unwrap();
        // (0.05 straight down; the crease of the top slopes, so the nearest point can be nearer)
        assert!(distance <= 0.05 + 1e-9, "{distance}");
        assert!(!set.clear_of(&k, &live, above, 0.1, 0).unwrap());
    }

    /// The 20 mm block's top face (`z = 20`).
    fn top(k: &Kernel, b: &Brep) -> FaceId {
        brep_p1::faces(b, None)
            .unwrap()
            .into_iter()
            .find(|&f| {
                let bx = face_bounding_box(k, b, f, true).unwrap();
                (bx.min().z - 20.0).abs() < 1e-9 && (bx.max().z - 20.0).abs() < 1e-9
            })
            .unwrap()
    }

    #[test]
    fn a_tolerance_that_overflows_the_first_climbing_step_is_refused() {
        let mut k = Kernel::default();
        let mut b = create_box(&mut k, Point3::ZERO, 20.0, 20.0, 20.0).unwrap();
        let picked = top(&k, &b);
        b.set_tolerance(1e306);
        assert!(matches!(
            face_offset_room_of_proved(&mut k, &mut b, &[picked], 0.02),
            Err(SolidError::InvalidInput { .. })
        ));
    }

    fn room(r: WallRoom) -> (Point3, f64) {
        match r {
            WallRoom::Room {
                centre,
                clearance,
                gap,
            } => {
                // the path's unproved part is the first ball's rounding at its sample
                assert!((0.0..=1e-9).contains(&gap), "{gap}");
                (centre, clearance)
            }
            other => panic!("no room shown: {other:?}"),
        }
    }

    /// A 20 mm block open at the top: a wall leaves room while it and its margin are within
    /// the half width, 10; the witness is proved that far from the four sides and the bottom.
    #[test]
    fn an_open_block_has_room_up_to_its_half_width() {
        let mut k = Kernel::default();
        let mut b = create_box(&mut k, Point3::ZERO, 20.0, 20.0, 20.0).unwrap();
        let open = [top(&k, &b)];
        let wall = 9.9;
        let (c, clearance) = room(shell_wall_room(&mut k, &mut b, &open, wall).unwrap());
        assert!(clearance > wall, "{clearance}");
        // the clearance is a lower bound of the closed form: the nearest of the five walls
        let exact = [c.x, 20.0 - c.x, c.y, 20.0 - c.y, c.z]
            .into_iter()
            .fold(f64::INFINITY, f64::min);
        assert!(clearance <= exact + 1e-12, "{clearance} {exact}");
        let r = shell_wall_room(&mut k, &mut b, &open, 10.5).unwrap();
        assert!(matches!(r, WallRoom::NotShown { .. }), "{r:?}");
    }

    /// The deepest point of a body that has no room for the wall: `needs` is the wall and five
    /// times the tolerance, `deepest` the most the search reached, at most the closed form's;
    /// nothing deep enough was found and left unproved.
    fn short(r: WallRoom) -> (f64, f64) {
        match r {
            WallRoom::NotShown {
                needs,
                deepest: Some(deepest),
                unproved: false,
            } => (needs, deepest),
            other => panic!("room, no search or unproved: {other:?}"),
        }
    }

    /// The witness and its clearance, with its gap under a millionth of the wall (the bound's
    /// rounding at the sample, which grows with the part).
    fn room_of(r: WallRoom, wall: f64) -> (Point3, f64) {
        match r {
            WallRoom::Room {
                centre,
                clearance,
                gap,
            } => {
                assert!((0.0..1e-6 * wall).contains(&gap), "{wall}: {gap}");
                (centre, clearance)
            }
            other => panic!("{wall}: no room shown: {other:?}"),
        }
    }

    /// The limit itself, on a 60 x 40 x 25 block and the same block 1000 times larger: a wall
    /// 6 tolerances short of half the height, 12.5, leaves a cavity 12 tolerances thick and has
    /// room (a witness certified more than 5 tolerances beyond the wall, so within a tolerance
    /// of the middle); 4 short leaves 8 and is refused, `needs` the wall and 5 tolerances. On
    /// the large block the climb closes in on a middle 12500 in to within a tolerance (its
    /// stride is not used up by the halvings, and a step gains depth by a hundredth of the
    /// tolerance, not a billionth of 12500).
    #[test]
    fn a_cavity_is_kept_from_the_resolution_on() {
        let mut k = Kernel::default();
        for scale in [1.0, 1000.0] {
            let (a, b, c) = (60.0 * scale, 40.0 * scale, 25.0 * scale);
            let mut body = create_box(&mut k, Point3::ZERO, a, b, c).unwrap();
            let tol = body.tolerance();
            let half = 0.5 * c;
            let wall = half - 6.0 * tol;
            let (centre, clearance) =
                room_of(shell_wall_room(&mut k, &mut body, &[], wall).unwrap(), wall);
            assert!(clearance > wall + 5.0 * tol, "{scale}: {clearance}");
            let exact = [centre.z, c - centre.z]
                .into_iter()
                .fold(f64::INFINITY, f64::min);
            assert!(
                clearance <= exact + 1e-12 * c,
                "{scale}: {clearance} {exact}"
            );
            let wall = half - 4.0 * tol;
            let (needs, deepest) = short(shell_wall_room(&mut k, &mut body, &[], wall).unwrap());
            assert_eq!(needs, wall + 5.0 * tol, "{scale}");
            assert!(
                deepest <= half * (1.0 + 1e-15) && deepest > half - tol,
                "{scale}: {deepest}"
            );
        }
    }

    /// A slab 5.004 wide, 20 x 20 (a pad of a plate): with a wall of 2.5 it leaves a cavity
    /// 0.004 thick, which a shell keeps (`shell_wall_room`: 2.502 is past 2.5 and 5 tolerances).
    /// As a feature the wall fills (`feature_wall_room`) it has none: that test asks for a
    /// thousandth of the wall beyond it, 2.5025, as the room test did before solidcraft#27213,
    /// so a shell taking thin features off takes it off as it did. At 5.006 wide (2.503) the
    /// feature has room too.
    #[test]
    fn a_feature_the_wall_fills_keeps_its_margin_of_a_thousandth_of_the_wall() {
        let mut k = Kernel::default();
        let mut pad = create_box(&mut k, Point3::ZERO, 5.004, 20.0, 20.0).unwrap();
        let (_, clearance) = room_of(shell_wall_room(&mut k, &mut pad, &[], 2.5).unwrap(), 2.5);
        assert!(clearance > 2.5 + 5.0 * pad.tolerance() && clearance <= 2.502 + 1e-12);
        match feature_wall_room(&mut k, &mut pad, &[], 2.5).unwrap() {
            WallRoom::NotShown { needs, .. } => assert_eq!(needs, 2.5 + 2.5e-3),
            other => panic!("{other:?}"),
        }
        let mut wider = create_box(&mut k, Point3::ZERO, 5.006, 20.0, 20.0).unwrap();
        let (_, clearance) = room_of(
            feature_wall_room(&mut k, &mut wider, &[], 2.5).unwrap(),
            2.5,
        );
        assert!(clearance > 2.5 && clearance <= 2.503 + 1e-12, "{clearance}");
    }

    /// solidcraft#27213: a 60 x 40 x 25 block closed, its walls 0.01 short of half its height,
    /// 12.5, has room: a cavity 0.02 thick (the margin was a thousandth of the wall, 0.0125,
    /// and refused it). The block 100 times larger has room for a wall 1 short of 1250, and
    /// one 1000 times smaller for a wall 0.001 short of 0.125. The wall of half the height
    /// closes the cavity: refused, naming the wall and the margin it needs and a deepest point
    /// within a micrometre of the middle, never past it.
    #[test]
    fn a_block_has_room_down_to_its_tolerance_whatever_its_size() {
        let mut k = Kernel::default();
        for (scale, wall) in [(1.0, 12.49), (100.0, 1249.0), (0.01, 0.124)] {
            let mut b = create_box(
                &mut k,
                Point3::ZERO,
                60.0 * scale,
                40.0 * scale,
                25.0 * scale,
            )
            .unwrap();
            let WallRoom::Room {
                centre: c,
                clearance,
                gap,
            } = shell_wall_room(&mut k, &mut b, &[], wall).unwrap()
            else {
                panic!("{scale}: no room shown");
            };
            // the unproved part of the path is the bound's rounding at the sample, which grows
            // with the part
            assert!((0.0..1e-6 * wall).contains(&gap), "{scale}: {gap}");
            assert!(clearance > wall, "{scale}: {clearance}");
            let exact = [c.z, 25.0 * scale - c.z]
                .into_iter()
                .fold(f64::INFINITY, f64::min);
            assert!(clearance <= exact + 1e-12, "{scale}: {clearance} {exact}");
        }
        let mut b = create_box(&mut k, Point3::ZERO, 60.0, 40.0, 25.0).unwrap();
        let tol = b.tolerance();
        // the wall that closes the cavity, and one that leaves a cavity under the margin
        for wall in [12.5, 12.5 - 4.0 * tol] {
            let (needs, deepest) = short(shell_wall_room(&mut k, &mut b, &[], wall).unwrap());
            assert_eq!(needs, wall + 5.0 * tol, "{wall}");
            assert!(
                deepest <= 12.5 + 1e-12 && deepest > 12.5 - 1e-3,
                "{wall}: {deepest}"
            );
        }
    }

    #[test]
    fn a_ball_has_room_inside_its_radius() {
        let mut k = Kernel::default();
        let mut b = create_sphere(&mut k, Point3::ZERO, 10.0).unwrap();
        let (c, clearance) = room(shell_wall_room(&mut k, &mut b, &[], 9.0).unwrap());
        assert!(
            clearance > 9.0 && clearance <= 10.0 - c.length() + 1e-12,
            "{clearance}"
        );
        let r = shell_wall_room(&mut k, &mut b, &[], 10.5).unwrap();
        assert!(matches!(r, WallRoom::NotShown { .. }), "{r:?}");
    }

    /// solidcraft#27213: balls of radius 10, 1000 and 0.1 have room for walls that leave a
    /// ball of 0.03, 1 and 0.001 inside (refused at 0.03 and 1 before: a step of the wall and
    /// its margin from the face reaches the centre's distance only within rounding), and the
    /// ball of 10 for walls that leave one of radius 2e-4 and 6e-5 (12 tolerances across); a
    /// wall leaving one of 4e-5 (8 across, under the resolution) is refused.
    #[test]
    fn a_ball_has_room_down_to_its_tolerance_whatever_its_size() {
        let mut k = Kernel::default();
        let mut b = create_sphere(&mut k, Point3::ZERO, 10.0).unwrap();
        let (needs, deepest) = short(shell_wall_room(&mut k, &mut b, &[], 10.0 - 4e-5).unwrap());
        assert_eq!(needs, 10.0 - 4e-5 + 5.0 * b.tolerance());
        assert!(
            deepest <= 10.0 + 1e-12 && deepest > 10.0 - 1e-5,
            "{deepest}"
        );
        for (radius, wall) in [
            (10.0, 9.97),
            (1000.0, 999.0),
            (0.1, 0.099),
            (10.0, 10.0 - 2e-4),
            (10.0, 10.0 - 6e-5),
        ] {
            let mut b = create_sphere(&mut k, Point3::ZERO, radius).unwrap();
            let r = shell_wall_room(&mut k, &mut b, &[], wall).unwrap();
            let WallRoom::Room {
                centre: c,
                clearance,
                gap,
            } = r
            else {
                panic!("{radius}: no room shown: {r:?}");
            };
            assert!((0.0..1e-6 * wall).contains(&gap), "{radius}: {gap}");
            assert!(
                clearance > wall && clearance <= radius - c.length() + 1e-9 * radius,
                "{radius}: {clearance}"
            );
        }
    }

    #[test]
    fn every_face_open_has_no_walls() {
        let mut k = Kernel::default();
        let mut b = create_box(&mut k, Point3::ZERO, 20.0, 20.0, 20.0).unwrap();
        let all = brep_p1::faces(&b, None).unwrap();
        assert_eq!(
            shell_wall_room(&mut k, &mut b, &all, 50.0).unwrap(),
            WallRoom::NoWalls
        );
    }

    /// A wall that is not finite and positive, and a body that is no closed solid, are refused
    /// before any search: a wall of -1 in the 20 mm block found a "room" outside it before.
    #[test]
    fn a_wall_or_body_out_of_its_domain_is_refused() {
        let mut k = Kernel::default();
        let mut b = create_box(&mut k, Point3::ZERO, 20.0, 20.0, 20.0).unwrap();
        let open = [top(&k, &b)];
        for wall in [-1.0, 0.0, f64::NAN, f64::INFINITY] {
            assert!(
                matches!(
                    shell_wall_room(&mut k, &mut b, &open, wall),
                    Err(SolidError::InvalidInput { .. })
                ),
                "{wall}"
            );
        }
        let mut sheet =
            crate::primitive::api_primitives::create_plane(&mut k, Point3::ZERO, 10.0, 10.0)
                .unwrap();
        assert!(matches!(
            shell_wall_room(&mut k, &mut sheet, &[], 1.0),
            Err(SolidError::InvalidInput { .. })
        ));
    }

    /// A face on an offset surface (no NURBS form to bound): refused naming it, before the
    /// search.
    #[test]
    fn a_face_the_bound_cannot_measure_is_named() {
        let mut k = Kernel::default();
        let mut b = create_box(&mut k, Point3::ZERO, 20.0, 20.0, 20.0).unwrap();
        let f = top(&k, &b);
        let base = b.face(f).unwrap().surface.clone().unwrap();
        let off =
            crate::surface::offset_surface::OffsetSurface::new(&k, 0.0, base, true, 0).unwrap();
        b.face_mut(f).unwrap().surface = Some(Surface::from(off));
        assert_eq!(
            shell_wall_room(&mut k, &mut b, &[], 5.0).unwrap(),
            WallRoom::Unmeasurable { face: f }
        );
    }

    /// A margin claiming `wall`, searched for at `need`.
    fn asked(wall: f64, need: f64) -> Margin {
        Margin {
            step: need,
            found: need,
            claim: wall,
        }
    }

    /// A witness whose path leaves a ball (its step longer than the ball is proved free) does
    /// not certify; nor one whose last centre is within the wall. A shell's certificate claims
    /// the wall and 5 tolerances: the middle, 10 in, is no witness for a wall half a tolerance
    /// short of it, and is one for a wall 6 short.
    #[test]
    fn a_witness_that_does_not_certify_is_passed_over() {
        let mut k = Kernel::default();
        let b = create_box(&mut k, Point3::ZERO, 20.0, 20.0, 20.0).unwrap();
        let all = brep_p1::faces(&b, None).unwrap();
        let s = Point3::new(10.0, 10.0, 0.0);
        let c0 = Point3::new(10.0, 10.0, 1.0);
        // a step of 15 from a ball 1 from the bottom
        let far = Point3::new(10.0, 10.0, 16.0);
        assert_eq!(
            certified(
                &k,
                &b,
                &mut Patches::default(),
                &all,
                &all,
                s,
                &[c0, far],
                asked(2.0, 2.1)
            )
            .unwrap(),
            None
        );
        // in the middle, 10 from every face, but asked for a wall of 10
        let mid = Point3::new(10.0, 10.0, 10.0);
        // a ball 7 from the bottom, the step of 3 to the middle inside it
        let up = Point3::new(10.0, 10.0, 7.0);
        assert_eq!(
            certified(
                &k,
                &b,
                &mut Patches::default(),
                &all,
                &all,
                s,
                &[up, mid],
                asked(10.0, 10.01)
            )
            .unwrap(),
            None
        );
        // and a good one
        assert!(certified(
            &k,
            &b,
            &mut Patches::default(),
            &all,
            &all,
            s,
            &[up, mid],
            asked(9.0, 9.01)
        )
        .unwrap()
        .is_some());
        let tol = b.tolerance();
        let shell = |wall| {
            certified(
                &k,
                &b,
                &mut Patches::default(),
                &all,
                &all,
                s,
                &[up, mid],
                Margin::resolution(wall, tol),
            )
        };
        assert_eq!(shell(10.0 - 0.5 * tol).unwrap(), None);
        let Some(WallRoom::Room { clearance, .. }) = shell(10.0 - 6.0 * tol).unwrap() else {
            panic!("the middle certifies for a wall 6 tolerances short of it");
        };
        assert!(clearance > 10.0 - tol && clearance <= 10.0, "{clearance}");
    }

    /// A face on a sphere of radius 10, from a point 5 off its centre (5 from it): asked for
    /// 4, the sphere's own distance answers, within rounding of 5; asked for 6, which no
    /// bound can reach, the larger of that and the NURBS patches' bound, still at most 5.
    #[test]
    fn a_sphere_face_is_bounded_by_its_sphere_or_its_patches() {
        let mut k = Kernel::default();
        let b = create_sphere(&mut k, Point3::ZERO, 10.0).unwrap();
        let f = brep_p1::faces(&b, None).unwrap()[0];
        let p = Point3::new(0.0, 0.0, 5.0);
        let exact = face_least(&k, &b, &mut Patches::default(), f, p, 4.0).unwrap();
        assert!(exact <= 5.0 && exact > 5.0 - 1e-13, "{exact}");
        let short = face_least(&k, &b, &mut Patches::default(), f, p, 6.0).unwrap();
        assert!(short >= exact && short <= 5.0, "{short} {exact}");
    }

    /// A 20 mm block with every face flipped is still manifold, but faces inward: refused (a
    /// wall of 15 found a "room" outside it before).
    #[test]
    fn an_inside_out_body_is_refused() {
        use crate::topology::face::p1::flip_face_orientation;
        let mut k = Kernel::default();
        let mut b = create_box(&mut k, Point3::ZERO, 20.0, 20.0, 20.0).unwrap();
        for f in brep_p1::faces(&b, None).unwrap() {
            flip_face_orientation(&mut b, f).unwrap();
        }
        let vol = crate::mass::integrator::properties::brep_volume_default(&k, &mut b, 1e-3);
        let r = shell_wall_room(&mut k, &mut b, &[], 15.0);
        assert!(
            matches!(r, Err(SolidError::InvalidInput { .. })),
            "{r:?} {vol:?}"
        );
    }

    /// A first ball exactly as far from the sample's face as its step: the computed gap is
    /// rounded up, never 0 though the bound meets the step (the step's own rounding).
    #[test]
    fn the_gap_is_rounded_up() {
        let mut k = Kernel::default();
        let b = create_box(&mut k, Point3::ZERO, 20.0, 20.0, 20.0).unwrap();
        let all = brep_p1::faces(&b, None).unwrap();
        let s = Point3::new(10.0, 10.0, 0.0);
        let c0 = Point3::new(10.0, 10.0, 8.0);
        let Some(WallRoom::Room { gap, .. }) = certified(
            &k,
            &b,
            &mut Patches::default(),
            &all,
            &all,
            s,
            &[c0],
            asked(7.0, 7.5),
        )
        .unwrap() else {
            panic!("the witness certifies");
        };
        // (above 0 though the plane is exact: the bound carries its form's rounding)
        assert!(gap > 0.0 && gap < 1e-9, "{gap}");
    }

    /// The gap's rounding up: a step whose computed length equals the bound at its end (the
    /// unrounded difference 0) leaves a positive gap, at least the step's own rounding.
    #[test]
    fn a_step_as_long_as_its_bound_has_a_gap() {
        let g = gap_of(1.0, 1.0);
        assert!(g > 0.0, "{g}");
        assert_eq!(gap_of(1.0, 2.0), 0.0);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
