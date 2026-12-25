
    #![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]
    use super::{knife_chamfer_distance_through, root_between, root_of_halvings};

    /// The most points the replay of the halvings evaluates in these cases, inside a bracket
    /// of `4 EPSILON b`: one per halving that still splits its doubles, about `log2` of them.
    const REPLAY_MOST: usize = 8;

    /// The fork's search: 60 halvings of `[a, b]` (`h(a) > 0 >= h(b)`).
    fn bisected(h: impl Fn(f64) -> f64, (mut a, mut b): (f64, f64)) -> f64 {
        for _ in 0..60 {
            let mid = 0.5 * (a + b);
            if h(mid) > 0.0 {
                a = mid;
            } else {
                b = mid;
            }
        }
        0.5 * (a + b)
    }

    /// T-5606: the root of 40 halvings (`bands_meet_at`'s bisection) is that bisection's own,
    /// bit for bit, and takes fewer evaluations than its 40 where `h` is smooth: the bands of
    /// two rims of a 1 mm wall meet at 0.5, the least gap between them `1 - 2 rho`.
    #[test]
    fn forty_halvings_are_replayed_bit_for_bit_in_fewer_evaluations() {
        type Case = (&'static str, fn(f64) -> f64, (f64, f64));
        let cases: [Case; 5] = [
            ("thin wall", |x| 1.0 - 2.0 * x, (0.25, 0.5)),
            ("thin wall, asked 0.501", |x| 1.0 - 2.0 * x, (0.25, 0.501)),
            ("curved", |x| crate::math::det::cos(x) - x, (0.0, 1.0)),
            (
                "kinked",
                |x| if x < 0.3 { 0.3 - x } else { 1e-6 * (0.3 - x) },
                (0.0, 0.5),
            ),
            (
                "root at the top",
                |x| if x < 5.0 { 5.0 - x } else { 0.0 },
                (4.6875, 5.0),
            ),
        ];
        for (what, h, (a, b)) in cases {
            let calls = std::cell::Cell::new(0);
            let mut counted = |x: f64| {
                calls.set(calls.get() + 1);
                Ok(Some(h(x)))
            };
            let found = root_of_halvings(&mut counted, (a, h(a)), (b, h(b)), 40)
                .unwrap()
                .unwrap();
            let (mut lo, mut hi) = (a, b);
            for _ in 0..40 {
                let mid = 0.5 * (lo + hi);
                if h(mid) > 0.0 {
                    lo = mid;
                } else {
                    hi = mid;
                }
            }
            let halved = 0.5 * (lo + hi);
            assert_eq!(
                found.to_bits(),
                halved.to_bits(),
                "{what}: {found} vs {halved}"
            );
            assert!(
                calls.get() <= 40 + 1 + REPLAY_MOST,
                "{what}: {} evaluations",
                calls.get()
            );
            if what.starts_with("thin wall") {
                assert!(
                    calls.get() <= 1 + REPLAY_MOST,
                    "{what}: {} evaluations",
                    calls.get()
                );
            }
        }
    }

    /// The root search finds the root the 60 halvings find, bit for bit, in a few evaluations
    /// where `h` is smooth (straight, as between two planes, or curved), and never in more
    /// than the halvings to `4 EPSILON b` take, plus one, plus the few the replay of the
    /// halvings evaluates inside that bracket: steep at one end of the bracket, kinked at the
    /// root, or with its root at the top. Where `h` has no value at a point it asks, none.
    #[test]
    fn the_root_search_finds_the_halvings_root_in_a_few_steps() {
        type Case = (&'static str, fn(f64) -> f64, (f64, f64), Option<usize>);
        let cases: [Case; 6] = [
            ("straight", |x| 7.5 - x, (7.265625, 7.5), Some(3)),
            ("straight, inside", |x| 0.09 - x, (0.0, 0.3125), Some(3)),
            (
                "curved",
                |x| crate::math::det::cos(x) - x,
                (0.0, 1.0),
                Some(10),
            ),
            (
                "steep at one end",
                |x| crate::math::det::cbrt(1e-3 - x),
                (0.0, 0.03125),
                None,
            ),
            (
                "kinked",
                |x| if x < 0.3 { 0.3 - x } else { 1e-6 * (0.3 - x) },
                (0.0, 0.5),
                None,
            ),
            (
                "root at the top",
                |x| if x < 5.0 { 5.0 - x } else { 0.0 },
                (4.6875, 5.0),
                None,
            ),
        ];
        for (what, h, (a, b), smooth) in cases {
            let calls = std::cell::Cell::new(0);
            let mut counted = |x: f64| {
                calls.set(calls.get() + 1);
                Ok(Some(h(x)))
            };
            let found = root_between(&mut counted, (a, h(a)), (b, h(b)))
                .unwrap()
                .unwrap();
            let halved = bisected(h, (a, b));
            eprintln!(
                "{what}: {} evaluations, {found:e} vs {halved:e}",
                calls.get()
            );
            assert_eq!(
                found.to_bits(),
                halved.to_bits(),
                "{what}: {found} vs {halved}"
            );
            // the halvings from b - a to 4 EPSILON b, plus one, plus the replay's few
            let (mut halvings, mut w) = (0, b - a);
            while w > 4.0 * f64::EPSILON * b {
                w *= 0.5;
                halvings += 1;
            }
            assert!(
                calls.get() <= halvings + 1 + REPLAY_MOST,
                "{what}: {} evaluations, halving takes {halvings}",
                calls.get()
            );
            // (the narrowing's few where `h` is smooth, plus the replay's)
            if let Some(most) = smooth {
                assert!(
                    calls.get() <= most + REPLAY_MOST,
                    "{what}: {} evaluations",
                    calls.get()
                );
            }
        }
        let mut none = |_: f64| Ok(None);
        assert!(root_between(&mut none, (0.0, 1.0), (1.0, -1.0))
            .unwrap()
            .is_none());
    }

    /// The contacts of the ball of radius `d` touching the plane `y = 0` from below and the
    /// circle of radius `r` about `(0, -r)` from outside: its centre `(-b, -d)` with
    /// `b² + (r - d)² = (r + d)²`, the plane contact above it, the circle contact on the
    /// line between the two centres. Built from the ball, not from the chord's closed form.
    fn contacts(r: f64, d: f64) -> ([f64; 2], [f64; 2]) {
        let b = ((r + d) * (r + d) - (r - d) * (r - d)).sqrt();
        let centre = [-b, -d];
        let to = [centre[0], centre[1] + r];
        let n = (to[0] * to[0] + to[1] * to[1]).sqrt();
        ([-b, 0.0], [r * to[0] / n, -r + r * to[1] / n])
    }

    /// Every chord passes through `A = (0, -2r)`, the circle's point opposite the tip, and
    /// the distance through any point of it, `r (x / (2r + y))²`, is the chord's own.
    #[test]
    fn the_chord_pivots_about_the_point_opposite_the_tip() {
        for r in [0.5, 21.0, 1000.0] {
            for d in [1e-3 * r, 0.3 * r, r, 4.0 * r, 9.0 * r] {
                let (flat, wall) = contacts(r, d);
                let a = [0.0, -2.0 * r];
                let u = [flat[0] - a[0], flat[1] - a[1]];
                let v = [wall[0] - a[0], wall[1] - a[1]];
                let cross = u[0] * v[1] - u[1] * v[0];
                let scale = (u[0] * u[0] + u[1] * u[1]).sqrt() * (v[0] * v[0] + v[1] * v[1]).sqrt();
                assert!(cross.abs() <= 1e-12 * scale, "r {r} d {d}: {cross}");
                // the closed form of the contacts, s = sqrt(r d)
                let s = (r * d).sqrt();
                assert!((flat[0] + 2.0 * s).abs() <= 1e-12 * s);
                let q = r * r + s * s;
                assert!((wall[0] + 2.0 * r * r * s / q).abs() <= 1e-12 * r);
                assert!((wall[1] + 2.0 * r * s * s / q).abs() <= 1e-12 * r);
                for t in [0.0, 0.25, 0.5, 1.0] {
                    let p = [
                        flat[0] + t * (wall[0] - flat[0]),
                        flat[1] + t * (wall[1] - flat[1]),
                    ];
                    let got = knife_chamfer_distance_through(r, p[0], p[1]);
                    assert!((got - d).abs() <= 1e-12 * d, "r {r} d {d} t {t}: {got}");
                }
            }
        }
    }

    /// The issue's part (#15250): R 21, tip 62 1/6 from the far side. Its far bottom corner
    /// is reached at TIP² / R, its far top corner at TIP² / 4R, the arc's foot at R.
    #[test]
    fn the_issue_parts_corners_are_reached_in_closed_form() {
        const R: f64 = 21.0;
        const TIP: f64 = 62.0 + 1.0 / 6.0;
        let at = |x: f64, y: f64| knife_chamfer_distance_through(R, x, y);
        assert!((at(-TIP, -R) - TIP * TIP / R).abs() <= 1e-12 * TIP * TIP / R);
        assert!((at(-TIP, 0.0) - TIP * TIP / (4.0 * R)).abs() <= 1e-12 * TIP * TIP);
        assert!((at(-R, -R) - R).abs() <= 1e-12 * R);
        assert!((at(-TIP, -R) - 184.033_068_783_068_8).abs() < 1e-9);
    }

    /// A face index past the solver's two is the caller's input, refused before it is read:
    /// `1 - lk` would underflow (a debug panic, a release wrap to a missing surface's
    /// `SM_ERR_NULL_POINTER`). Review of #20927.
    #[test]
    fn a_face_index_past_the_solvers_two_is_invalid_input() {
        use crate::blend::fillet_executive::session::SolverObject;
        use crate::blend::fillet_solver::p1::FilletSolver;
        use crate::blend::fillet_standard_solver::p1::ConstantDistanceFs;
        let k = crate::Kernel::default();
        let target = crate::Brep::new();
        let mut solver = SolverObject::ConstantDistance(Box::new(ConstantDistanceFs {
            solver: FilletSolver::new(1e-6, 0.5, 0.03),
            distance: 1.0,
        }));
        for lk in [2, 7, usize::MAX] {
            let e = super::ball_through(
                &k,
                &target,
                &mut solver,
                lk,
                crate::math::Point3::new(0.0, 0.0, 0.0),
                1.0,
                None,
            )
            .unwrap_err();
            assert_eq!(
                e.blend_failure(),
                Some(&crate::error::blend::BlendFailure::SolverFaceIndexInvalid { index: lk }),
                "{e:?}"
            );
            assert_eq!(
                e.kind(),
                crate::error::ErrorKind::InvalidInput,
                "lk {lk}: {e:?}"
            );
            assert_eq!(
                e.upstream_status(),
                Some(crate::error::SM_ERR_INVALID_INPUT),
                "lk {lk}: {e:?}"
            );
        }
    }

    /// The closed-form spine extracted from a circular edge support (`OffsetSurface(-r, Torus)`)
    /// gives the exact Euclidean distance inside the normal fan, the exact signed distance to
    /// each bounding face's tangent plane outside it, and negative distance on the back side.
    #[test]
    fn edge_spine_circle_signed_distance_matches_wedge_geometry() {
        use crate::blend::edge_support::{edge_support, FanParameter, FanReach};
        use crate::curve::curve::Curve;
        use crate::curve::ellipse::Ellipse;
        use crate::geom::axis2_placement::Axis2Placement;
        use crate::geom::extent1d::Extent1d;
        use crate::math::{Point3, Vec3};

        let k = crate::Kernel::default();
        let frame = Axis2Placement::new(Point3::new(0.0, 0.0, 60.0), Vec3::X, Vec3::Y);
        let circle: Curve = Ellipse::create_canonical_circle(&k, &frame, 10.0, None, None)
            .unwrap()
            .into();
        let ivl = Extent1d::from_min_max(0.0, 360.0);
        // Fan from +radial (cylinder wall) to +Z (top cap): [0 deg, 90 deg].
        let sup = edge_support(
            &k,
            &circle,
            ivl,
            [Vec3::X, Vec3::Z],
            0.0,
            50.0,
            1e-9,
            FanReach::Normals,
        )
        .unwrap()
        .unwrap();
        assert_eq!(sup.fan, FanParameter::V);
        let nat = sup.surface.natural_uv_domain_with_nurb(&k).unwrap();
        let spine = super::EdgeSpine::from_surface(&sup.surface, sup.fan, &nat, &nat)
            .expect("circular edge support spine");

        // Inside the fan (dr = 3, dz = 4): exact Euclidean distance = 5.
        let p_in = Point3::new(13.0, 0.0, 64.0);
        let foot = spine.foot(p_in).unwrap();
        let (_, d) = spine.distance_and_signed(p_in);
        assert!(foot.distance(Point3::new(10.0, 0.0, 60.0)) < 1e-12);
        assert!((d - 5.0).abs() < 1e-12, "inside fan: {d}");

        // Below the rim (wall side, z = 20, r = 33): clamped to +radial -> r - 10 = 23.
        let (_, d_wall) = spine.distance_and_signed(Point3::new(33.0, 0.0, 20.0));
        assert!((d_wall - 23.0).abs() < 1e-12, "wall side: {d_wall}");

        // Above the cap (r = 4, z = 72): clamped to +Z -> z - 60 = 12.
        let (_, d_cap) = spine.distance_and_signed(Point3::new(4.0, 0.0, 72.0));
        assert!((d_cap - 12.0).abs() < 1e-12, "cap side: {d_cap}");

        // On the circle's axis (r = 0, z = 72): foot is non-unique, signed distance stays 12
        // so an axis-crossing scan sample does not abort the search.
        let p_axis = Point3::new(0.0, 0.0, 72.0);
        assert!(spine.foot(p_axis).is_none());
        let (dist_axis, d_axis) = spine.distance_and_signed(p_axis);
        assert!((dist_axis - crate::math::det::hypot(10.0, 12.0)).abs() < 1e-12);
        assert!((d_axis - 12.0).abs() < 1e-12, "on axis: {d_axis}");

        // Ray crossing the axis at rho = 1 (`q = (1, 0, 72)`, `n = -X`): exact touching radius
        // satisfies `(r_c - 10)^2 + 12^2 = rho^2` with `r_c = rho - 1`, giving `rho = 265 / 22`,
        // regardless of whether a coarse sample (`max = 32`, `hi = 1`) lands on the axis.
        let q = Point3::new(1.0, 0.0, 72.0);
        let n = Vec3::new(-1.0, 0.0, 0.0);
        let want = 265.0 / 22.0;
        for max in [32.0_f64, 64.0] {
            let mut h_edge = |rho: f64| -> crate::error::Result<Option<f64>> {
                let (_, signed) = spine.distance_and_signed(q + n * rho);
                Ok(Some(signed - rho))
            };
            let (_, mut h_lo) = spine.distance_and_signed(q);
            let mut lo = 0.0;
            let mut found = None;
            for i in 1..=super::STEPS {
                let hi = max * i as f64 / super::STEPS as f64;
                let h_hi = h_edge(hi).unwrap().unwrap();
                if h_hi > 0.0 {
                    lo = hi;
                    h_lo = h_hi;
                    continue;
                }
                let rho = root_between(&mut h_edge, (lo, h_lo), (hi, h_hi))
                    .unwrap()
                    .unwrap();
                assert!(spine.foot(q + n * rho).is_some());
                found = Some(rho);
                break;
            }
            let got = found.expect("axis-crossing ray finds off-axis root");
            assert!((got - want).abs() < 1e-12, "max {max}: {got} vs {want}");
        }

        // Inside the solid (r = 5, z = 50): negative signed distance.
        let (_, d_in) = spine.distance_and_signed(Point3::new(5.0, 0.0, 50.0));
        assert!(d_in < 0.0, "inside solid must be negative: {d_in}");
    }

    /// The closed-form spine extracted from a straight edge support (`OffsetSurface(-r, Cone)`)
    /// gives the exact Euclidean distance inside the normal fan and exact signed plane distances
    /// outside it.
    #[test]
    fn edge_spine_line_signed_distance_matches_wedge_geometry() {
        use crate::blend::edge_support::{edge_support, FanParameter, FanReach};
        use crate::curve::curve::Curve;
        use crate::curve::line::Line;
        use crate::math::{Point3, Vec3};

        let k = crate::Kernel::default();
        let line: Curve =
            Line::from_points(Point3::new(0.0, 0.0, 0.0), Point3::new(0.0, 0.0, 20.0), 3).into();
        let ivl = line.natural_interval();
        let sup = edge_support(
            &k,
            &line,
            ivl,
            [Vec3::X, Vec3::Y],
            ivl.min(),
            10.0,
            1e-9,
            FanReach::Normals,
        )
        .unwrap()
        .unwrap();
        assert_eq!(sup.fan, FanParameter::U);
        let nat = sup.surface.natural_uv_domain_with_nurb(&k).unwrap();
        let spine = super::EdgeSpine::from_surface(&sup.surface, sup.fan, &nat, &nat)
            .expect("straight edge support spine");

        // Inside the [0, 90] deg fan: (3, 4, 10) -> distance 5 to (0, 0, 10).
        let p_in = Point3::new(3.0, 4.0, 10.0);
        let foot = spine.foot(p_in).unwrap();
        let (_, d) = spine.distance_and_signed(p_in);
        assert!(foot.distance(Point3::new(0.0, 0.0, 10.0)) < 1e-12);
        assert!((d - 5.0).abs() < 1e-12, "inside fan: {d}");

        // Past the +X face (x = 7, y = -5, z = 10): clamped to +X -> signed distance 7.
        let (_, d_x) = spine.distance_and_signed(Point3::new(7.0, -5.0, 10.0));
        assert!((d_x - 7.0).abs() < 1e-12, "+X side: {d_x}");

        // Inside the solid (x = -4, y = -3, z = 10): negative signed distance.
        let (_, d_in) = spine.distance_and_signed(Point3::new(-4.0, -3.0, 10.0));
        assert!(d_in < 0.0, "inside solid must be negative: {d_in}");
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
