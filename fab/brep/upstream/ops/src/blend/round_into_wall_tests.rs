
    use super::*;
    use crate::sweep::{extrude, DraftCorner};
    use crate::{make_cylinder, session, CheckLevel};
    use solidcore::kernel::UpstreamFixes;

    /// The disc's radius (5 thick, z 0 to 5) and the boss's (3 tall, under the disc, its axis
    /// 5 along x so its foot touches the disc's rim at (10, 0, 0)), as in ops'
    /// `tests/blend.rs` `round_into_wall`.
    const DISC: f64 = 10.0;
    const BOSS: f64 = 5.0;

    /// The disc and boss, and under the disc a block x -8..-5, y -1.5..1.5 hanging 3 with a
    /// 10 degree draft: its four walls lean, so they are an open run's column (half-spaces) in
    /// the plan, beside the boss's closed loop. Its foot is 2 or more from the rim, past a round
    /// of 1, and its walls lean away below the disc: it takes nothing from the rim round.
    fn boss_and_drafted_block() -> Body {
        let disc = make_cylinder([0.0, 0.0, 0.0], DISC, 5.0).unwrap();
        let boss = make_cylinder([BOSS, 0.0, -3.0], BOSS, 3.0).unwrap();
        let corners = [[-8.0, -1.5], [-5.0, -1.5], [-5.0, 1.5], [-8.0, 1.5]];
        let square: Vec<Curve> = (0..4)
            .map(|i| Curve::Line {
                start: [corners[i][0], corners[i][1], 0.0],
                end: [corners[(i + 1) % 4][0], corners[(i + 1) % 4][1], 0.0],
            })
            .collect();
        let block = extrude(
            &square,
            [0.0, 0.0, -1.0],
            3.0,
            10.0_f64.to_radians(),
            DraftCorner::default(),
            true,
        )
        .unwrap();
        let part = crate::boolean::boolean(disc, boss, BooleanOp::Union)
            .unwrap()
            .unwrap();
        crate::boolean::boolean(part, block, BooleanOp::Union)
            .unwrap()
            .unwrap()
    }

    /// The volume a round `r` of the disc's bottom rim takes off, less what lies within the
    /// boss's cylinder carried on up (`tests/blend.rs` `round_into_wall::taken` with its
    /// `round_section`): about the disc's axis the round's section is `r (1 - cos theta)` tall
    /// at `rho = DISC - r (1 - sin theta)`, outside the boss over the angle where
    /// `rho^2 - 2 BOSS rho cos(phi) + BOSS^2 > BOSS^2`. Midpoint rule on 400000 points.
    fn taken(r: f64) -> f64 {
        let angle = |rho: f64| {
            let c = (rho * rho) / (2.0 * BOSS * rho);
            if c >= 1.0 {
                std::f64::consts::TAU
            } else {
                std::f64::consts::TAU - 2.0 * det_acos(c)
            }
        };
        let n = 400_000_u32;
        let mut sum = 0.0;
        for i in 0..n {
            let theta = (f64::from(i) + 0.5) / f64::from(n) * std::f64::consts::FRAC_PI_2;
            let (sin, cos) = (
                solidcore::math::det::sin(theta),
                solidcore::math::det::cos(theta),
            );
            let rho = DISC - r * (1.0 - sin);
            let drho = r * cos * std::f64::consts::FRAC_PI_2;
            sum += rho * angle(rho) * r * (1.0 - cos) * drho;
        }
        sum / f64::from(n)
    }

    fn det_acos(c: f64) -> f64 {
        solidcore::math::det::acos(c)
    }

    /// The index of the disc's bottom rim (through (-10, 0, 0)) in `b`'s edge list.
    fn rim(b: &Body) -> usize {
        with_body("rim", b, |k, brep| {
            let q = Vec3::new(-DISC, 0.0, 0.0);
            for (i, &e) in brep.edge_list().to_vec().iter().enumerate() {
                let d = solidcore::query::api_queries::edge_closest_point(k, brep, e, q)?
                    .closest
                    .distance;
                if d < 1e-9 {
                    return Ok(Ok::<_, Error>(Some(i)));
                }
            }
            Ok(Ok(None))
        })
        .unwrap()
        .unwrap()
        .unwrap()
    }

    /// rev-49 and krev on #34792: the rim round into a boss touching the rim, which main builds
    /// through the boss's closed loop, still builds where the open run's column (the drafted
    /// block's leaning walls, new with T-7242) fails: the build is forced to fail whenever an
    /// open run's column is planned, and the closed loop's columns alone are built, as main
    /// does. The same round with the open run's column built takes the same: the block lies
    /// clear of the round.
    #[test]
    fn a_boss_round_main_builds_still_builds_when_the_open_runs_column_fails() {
        session::set_thread_fixes(UpstreamFixes::NAMES.iter().copied()).unwrap();
        let expect = taken(1.0);
        for fail in [false, true] {
            let b = boss_and_drafted_block();
            let before = b.volume(1e-10).unwrap();
            let e = rim(&b);
            FAIL_OPEN_RUNS.with(|f| f.set(fail));
            FAILED_OPEN_RUNS.with(|n| n.set(0));
            let made = crate::blend::blend(&b, Blend::Round, &[e], &[1.0], &[], Corners::Filled);
            FAIL_OPEN_RUNS.with(|f| f.set(false));
            // the open run's column was planned, and (forced) failed
            if fail {
                assert!(
                    FAILED_OPEN_RUNS.with(std::cell::Cell::get) > 0,
                    "no open run planned"
                );
            }
            made.unwrap_or_else(|err| panic!("fail {fail}: {err:?}"));
            assert!(b.check(CheckLevel::All).unwrap().is_valid(), "fail {fail}");
            assert_eq!(b.solid_count().unwrap(), 1, "fail {fail}");
            let got = before - b.volume(1e-10).unwrap();
            assert!(
                ((got - expect) / expect).abs() < 1e-7,
                "fail {fail}: took {got}, expected {expect}"
            );
        }
    }

    /// The post's radius, and how far along x its axis stands, of [`boss_and_post`].
    const POST: f64 = 6.0;
    const POST_AT: f64 = 7.0;

    /// The disc and boss, and on the disc a post 3 tall whose wall crosses the disc's top rim
    /// 43 degrees off tangent, reaching out past it: the wall stands on the disc's top along
    /// an arc that ends on the top rim at both ends, a foot left open
    /// (tangency-labs/solidcraft#18424) of a wall standing within its circle.
    fn boss_and_post() -> Body {
        let disc = make_cylinder([0.0, 0.0, 0.0], DISC, 5.0).unwrap();
        let boss = make_cylinder([BOSS, 0.0, -3.0], BOSS, 3.0).unwrap();
        let post = make_cylinder([POST_AT, 0.0, 5.0], POST, 3.0).unwrap();
        let part = crate::boolean::boolean(disc, boss, BooleanOp::Union)
            .unwrap()
            .unwrap();
        crate::boolean::boolean(part, post, BooleanOp::Union)
            .unwrap()
            .unwrap()
    }

    /// The volume a round `r` of a rim of the disc takes off outside the cylinder of radius
    /// `radius` about an axis `at` from the disc's ([`taken`]'s section and rule): outside it
    /// over the angle where `rho^2 - 2 at rho cos(phi) + at^2 > radius^2`.
    fn taken_outside(r: f64, at: f64, radius: f64) -> f64 {
        let angle = |rho: f64| {
            let c = (rho * rho + at * at - radius * radius) / (2.0 * at * rho);
            if c >= 1.0 {
                std::f64::consts::TAU
            } else {
                std::f64::consts::TAU - 2.0 * det_acos(c)
            }
        };
        let n = 400_000_u32;
        let mut sum = 0.0;
        for i in 0..n {
            let theta = (f64::from(i) + 0.5) / f64::from(n) * std::f64::consts::FRAC_PI_2;
            let (sin, cos) = (
                solidcore::math::det::sin(theta),
                solidcore::math::det::cos(theta),
            );
            let rho = DISC - r * (1.0 - sin);
            let drho = r * cos * std::f64::consts::FRAC_PI_2;
            sum += rho * angle(rho) * r * (1.0 - cos) * drho;
        }
        sum / f64::from(n)
    }

    /// The index of the edge of `b` through `q` in its edge list.
    fn edge_through(b: &Body, q: [f64; 3]) -> usize {
        with_body("edge_through", b, |k, brep| {
            let q = Vec3::new(q[0], q[1], q[2]);
            for (i, &e) in brep.edge_list().to_vec().iter().enumerate() {
                let d = solidcore::query::api_queries::edge_closest_point(k, brep, e, q)?
                    .closest
                    .distance;
                if d < 1e-9 {
                    return Ok(Ok::<_, Error>(Some(i)));
                }
            }
            Ok(Ok(None))
        })
        .unwrap()
        .unwrap()
        .unwrap()
    }

    /// A post standing across the rim is no wall carried on as its cylinder
    /// (tangency-labs/solidcraft#18424): its foot is left open with both ends on the top rim,
    /// but the rim runs on outside the post's circle, so the box round the circle would cross
    /// it, and the round built on the part without the post stopped at the box's side, 8
    /// degrees of the rim short of the post (it took 22.57135 here where 22.82621 is right).
    /// The plan leaves the post alone: the bottom rim's round into the boss is built through
    /// the boss's closed loop, and the kernel ends the top rim's round on the post's wall. No
    /// column of a foot that closes no loop is planned (forcing those to fail changes
    /// nothing), and the bottom round is cut off by the boss's cylinder, the top round by the
    /// post's.
    #[test]
    fn a_post_standing_across_the_rim_is_not_carried_on_as_its_cylinder() {
        session::set_thread_fixes(UpstreamFixes::NAMES.iter().copied()).unwrap();
        let expect = taken(1.0) + taken_outside(1.0, POST_AT, POST);
        for fail in [false, true] {
            let b = boss_and_post();
            let before = b.volume(1e-10).unwrap();
            let picks = [rim(&b), edge_through(&b, [-DISC, 0.0, 5.0])];
            FAIL_OPEN_RUNS.with(|f| f.set(fail));
            FAILED_OPEN_RUNS.with(|n| n.set(0));
            let made =
                crate::blend::blend(&b, Blend::Round, &picks, &[1.0, 1.0], &[], Corners::Filled);
            FAIL_OPEN_RUNS.with(|f| f.set(false));
            assert_eq!(
                FAILED_OPEN_RUNS.with(std::cell::Cell::get),
                0,
                "fail {fail}: the post's foot was planned"
            );
            made.unwrap_or_else(|err| panic!("fail {fail}: {err:?}"));
            assert!(b.check(CheckLevel::All).unwrap().is_valid(), "fail {fail}");
            assert_eq!(b.solid_count().unwrap(), 1, "fail {fail}");
            let got = before - b.volume(1e-10).unwrap();
            assert!(
                ((got - expect) / expect).abs() < 1e-7,
                "fail {fail}: took {got}, expected {expect}"
            );
        }
    }

    /// `tests/blend.rs` `round_into_wall::lune_ledge` at `off` = 1
    /// (tangency-labs/solidcraft#18424): a plate of radius 20 from z = 0 to 8 bored from
    /// below, a countersink from radius 13 at z = 0 to 10 at z = 3, a bore of radius 10 on up
    /// to z = 5, and beside it a pocket of radius 10 from z = 3 to 5, its axis 1 along -x. The
    /// pocket's wall stands on its floor, the ledge, along an arc that ends at both ends on
    /// the countersink's rim, where the ledge closes to a point.
    fn lune_ledge() -> Body {
        let mut b = make_cylinder([0.0, 0.0, 0.0], 20.0, 8.0).unwrap();
        for tool in [
            crate::make_cone([0.0, 0.0, 0.0], 13.0, 10.0, 3.0).unwrap(),
            make_cylinder([0.0, 0.0, 1.0], 10.0, 4.0).unwrap(),
            make_cylinder([-1.0, 0.0, 3.0], 10.0, 2.0).unwrap(),
        ] {
            b = crate::boolean::boolean(b, tool, BooleanOp::Subtract)
                .unwrap()
                .unwrap();
        }
        b
    }

    /// A step whose body fails its check is no refusal of the size
    /// (tangency-labs/solidcraft#18424): the rim round of [`lune_ledge`] at 0.3, which
    /// builds as the step, with the check of the body built made to fail. The blend's error is
    /// the check's, naming its test, and the body is untouched. It was a refusal as too large
    /// with no size, which a search for the largest size that fits reads as a size to go
    /// under, and the failed check and its test were lost.
    #[test]
    fn a_step_whose_body_fails_its_check_gives_the_check_s_error() {
        session::set_thread_fixes(UpstreamFixes::NAMES.iter().copied()).unwrap();
        let rim = |b: &Body| {
            // the ledge's edge, and the bore's either side of the bore's seam
            let c = 10.0 * std::f64::consts::FRAC_1_SQRT_2;
            [
                edge_through(b, [-10.0, 0.0, 3.0]),
                edge_through(b, [c, c, 3.0]),
                edge_through(b, [c, -c, 3.0]),
            ]
        };
        let b = lune_ledge();
        let before = b.volume(1e-10).unwrap();
        let picks = rim(&b);
        FAIL_CHECK.with(|f| f.set(Some(crate::SolidTest::Invalid)));
        let made = crate::blend::blend(&b, Blend::Round, &picks, &[0.3; 3], &[], Corners::Filled);
        FAIL_CHECK.with(|f| f.set(None));
        assert_eq!(
            made.err(),
            Some(Error::NotSolidBecause(crate::SolidTest::Invalid))
        );
        assert_eq!(b.volume(1e-10).unwrap(), before);
        // the check as it is passes the step, which takes what `tests/blend.rs`
        // `round_into_wall::step_takes` gives for it in closed form
        crate::blend::blend(&b, Blend::Round, &picks, &[0.3; 3], &[], Corners::Filled).unwrap();
        assert!(b.check(CheckLevel::All).unwrap().is_valid());
        let (got, expect) = (before - b.volume(1e-10).unwrap(), 2.803_182_462);
        assert!(
            ((got - expect) / expect).abs() < 1e-7,
            "took {got}, expected {expect}"
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
