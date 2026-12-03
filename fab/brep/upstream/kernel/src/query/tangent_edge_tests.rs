
    use super::*;

    /// A box's edge, as a test's plain body.
    #[allow(clippy::unwrap_used, clippy::expect_used)]
    fn box_edge(k: &mut Kernel) -> (Brep, EdgeId) {
        use crate::math::Point3;
        use crate::primitive::api_primitives::create_box;
        use crate::query::api_queries::get_edges;
        let b = create_box(k, Point3::new(0.0, 0.0, 0.0), 2.0, 3.0, 4.0).unwrap();
        let e = *get_edges(&b).unwrap().first().expect("an edge");
        (b, e)
    }

    /// The decision polls the kernel's cancel token: cancelled, it returns `Cancelled`
    /// (a box's square edge, `NotTangent` otherwise). Between planes no inner call polls (the
    /// margin is 0 at once), so this is the decision loop's own poll.
    #[test]
    #[allow(clippy::unwrap_used)]
    fn a_cancelled_decision_returns_cancelled() {
        let mut k = Kernel::default();
        let (mut b, e) = box_edge(&mut k);
        assert_eq!(
            tangent_all_along(&k, &mut b, e, 0.01).unwrap(),
            Some(Tangency::NotTangent)
        );
        let token = crate::kernel::CancelToken::new();
        token.cancel();
        k.set_cancel_token(token);
        let r = tangent_all_along(&k, &mut b, e, 0.01);
        assert!(matches!(r, Err(SolidError::Cancelled { .. })), "{r:?}");
    }

    /// The procedural round's root edges, at kernel level, with the token already cancelled:
    /// `Cancelled` on each.
    #[test]
    #[allow(clippy::unwrap_used)]
    fn a_cancelled_procedural_round_decision_returns_cancelled() {
        let mut k = Kernel::default();
        let (mut b, edges) = circle_root_round(&mut k);
        let token = crate::kernel::CancelToken::new();
        token.cancel();
        k.set_cancel_token(token);
        assert!(!edges.is_empty());
        for e in edges {
            let r = tangent_all_along(&k, &mut b, e, 0.5_f64.to_radians());
            assert!(
                matches!(r, Err(SolidError::Cancelled { .. })),
                "{e:?}: {r:?}"
            );
        }
    }

    /// A face in power-basis form (its net holds coefficients, not control points) is
    /// refused by name, not read as a control net.
    #[test]
    #[allow(clippy::unwrap_used, clippy::expect_used)]
    fn a_face_in_power_basis_form_is_refused() {
        let mut k = Kernel::default();
        let (mut b, e) = box_edge(&mut k);
        let eu = *edge::edgeuses(&b, e, None, None)
            .unwrap()
            .first()
            .expect("a use");
        let f = eu1::face(&b, eu).unwrap().expect("its face");
        let surface = b.face(f).unwrap().surface.as_ref().expect("a surface");
        let mut bs = as_b_spline(&k, surface)
            .unwrap()
            .expect("a NURBS form")
            .into_owned();
        bs.form = BSplineSurfaceForm::Polynomial;
        b.face_mut(f).unwrap().surface = Some(Surface::from(bs));
        let err = tangent_all_along(&k, &mut b, e, 0.01).unwrap_err();
        assert!(format!("{err:?}").contains("power-basis"), "{err:?}");
    }

    /// `wr698`'s `circle_root`: a plate with a pipe lying along it 4 degrees off x, sunk into it,
    /// the root rounded r 2 by the ball's exact circle (an enclosed definition); the round's
    /// edges along the root (not its ends, cross-sections at the plate's sides).
    #[allow(clippy::unwrap_used, clippy::expect_used)]
    fn circle_root_round(k: &mut Kernel) -> (Brep, Vec<EdgeId>) {
        use crate::blend::fillet_executive::api::fillet_edges;
        use crate::boolean::api_brep::boolean_union;
        use crate::geom::axis2_placement::Axis2Placement;
        use crate::math::Point3;
        use crate::primitive::api_primitives::{create_box, create_cylinder};
        use crate::query::api_queries::{edge_closest_point, get_edges};
        use crate::topology::face;
        let plate = create_box(k, Point3::new(0.0, 0.0, 0.0), 60.0, 40.0, 10.0).unwrap();
        let mut pipe = create_cylinder(k, Point3::new(0.0, 0.0, 0.0), 10.0, 60.0).unwrap();
        let phi = 4.0_f64.to_radians();
        let place = Axis2Placement::new(
            Point3::new(0.0, 20.0, 16.0),
            Vec3::new(-det::sin(phi), 0.0, -det::cos(phi)),
            Vec3::new(0.0, 1.0, 0.0),
        );
        crate::topology::brep::p5::transform(k, &mut pipe, &place, None, false).unwrap();
        let mut b = boolean_union(k, plate, pipe).unwrap();
        let q = Point3::new(30.0, 29.2, 10.0);
        let root = get_edges(&b)
            .unwrap()
            .into_iter()
            .filter_map(|e| {
                edge_closest_point(k, &b, e, q)
                    .ok()
                    .map(|c| (e, c.closest.distance))
            })
            .filter(|&(_, d)| d <= 1.0)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .expect("the root edge")
            .0;
        fillet_edges(k, &mut b, &[root], 2.0, 1, 1, 1.0).unwrap();
        let rounds: Vec<_> = b
            .faces()
            .ids()
            .filter(|&f| {
                face::p2::surface(&b, f)
                    .unwrap()
                    .is_some_and(|s| s.procedural_blend().is_some())
            })
            .collect();
        assert!(!rounds.is_empty(), "the round is a definition");
        // the round's edges along the root, which runs along x (not its ends, cross-sections
        // at the plate's sides, which meet those square)
        let mut edges = Vec::new();
        for &f in &rounds {
            for e in face::p4::edges(&b, f, None, false, None).unwrap() {
                let t = edge::interval(&b, e).unwrap();
                let curve = edge::curve(&b, e).unwrap().expect("an edge curve");
                let x = |t: f64| curve.evaluate_point(k, t).unwrap().x;
                if (x(t.max()) - x(t.min())).abs() > 1.0 && !edges.contains(&e) {
                    edges.push(e);
                }
            }
        }
        (b, edges)
    }

    /// `wr698`'s `circle_root` (a pipe's root on a plate rounded r 2 by the ball's exact
    /// circle, a procedural blend whose definition is enclosed): on its edges along the root,
    /// each piece's margin is bounded, halved where it is too loose, and both edges are
    /// Tangent. Where the pipe's foot crosses its net's C1 quarter knot (u = 15.708,
    /// multiplicity 2, near `s` = 87.22) the definition's feet box is taken cell by cell (the
    /// C1-knot follow-up to tangency-labs/solidcraft#14284, a use of order 1), also where the
    /// foot sits on the knot just outside the guesses' box and the one solve's contraction
    /// reaches the line (tangency-labs/solidcraft#15183, edge 46 at `s` = 87.2234). Before
    /// them, both edges were Undecided (pi, pi) at 87.04 with 3 parts not enclosed (#15005).
    #[test]
    #[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    fn a_procedural_round_s_edges_carry_its_margin() {
        let mut k = Kernel::default();
        let (mut b, edges) = circle_root_round(&mut k);
        let half = 0.5_f64.to_radians();
        // every edge measured before anything is asserted, so a failure names them all
        let mut seen = Vec::new();
        for e in edges {
            let Some(pair) = Pair::of(&k, &mut b, e).unwrap() else {
                continue;
            };
            if pair.a.definition.is_none() && pair.c.definition.is_none() {
                continue;
            }
            let mut left = Vec::new();
            // a piece's margin, halved where it is too loose; the definition is enclosed on
            // every piece, the pipe's quarter knot included
            let mut stack: Vec<(f64, f64, u32)> = pieces(&pair.breaks)
                .into_iter()
                .map(|(a, b)| (a, b, 0))
                .collect();
            while let Some((s0, s1, depth)) = stack.pop() {
                let kind = pair.margin(&k, s0, s1).unwrap();
                // the diagnosis, built only where a piece fails (it costs as much as a margin)
                let why = || [&pair.a, &pair.c].map(|u| margin_why(&k, u, s0, s1));
                match kind {
                    Margin::Bounded(m) if m < half => assert!(m > 0.0, "{e:?} [{s0}, {s1}]: {m}"),
                    Margin::NotEnclosed if depth >= MAX_UNENCLOSED_SPLITS => {
                        left.push((s0, s1, why()));
                    }
                    // halved as the decision halves a piece (to MAX_CELL_DEPTH on the box path;
                    // the margin falls with the part's width)
                    _ if depth < MAX_CELL_DEPTH => {
                        let mid = 0.5 * (s0 + s1);
                        stack.push((s0, mid, depth + 1));
                        stack.push((mid, s1, depth + 1));
                    }
                    other => panic!("{e:?} [{s0}, {s1}]: {other:?}: {:?}", why()),
                }
            }
            let mut counts = Counts::default();
            let verdict = decide(&k, &mut b, e, half, &mut counts).unwrap();
            seen.push((e, verdict, counts.not_enclosed, left));
        }
        eprintln!("circle_root edges: {seen:?}");
        let all = seen.iter().all(|(_, verdict, not_enclosed, left)| {
            *verdict == Some(Tangency::Tangent) && *not_enclosed == 0 && left.is_empty()
        });
        assert!(seen.len() == 2 && all, "{seen:?}");
    }

    /// Which step of [`Use::margin`] leaves a piece's margin unbounded (a test's diagnosis).
    fn margin_why(k: &Kernel, u: &Use, s0: f64, s1: f64) -> String {
        let Some(def) = &u.definition else {
            return "no definition".to_owned();
        };
        let bx = match u.uv_box(Ivl::new(s0, s1)) {
            Ok(Some(bx)) => bx,
            other => return format!("uv_box {:?}", other.map(|o| o.is_some())),
        };
        let n = &u.net;
        let at = format!(
            "box u [{}, {}] v [{}, {}] straddles {} dom {:?} {:?}",
            bx.u.lo,
            bx.u.hi,
            bx.v.lo,
            bx.v.hi,
            bx.straddles,
            domain(&n.u, n.p),
            domain(&n.v, n.q)
        );
        let ku = span(&n.u, n.p, n.nu, bx.u.mid());
        let kv = span(&n.v, n.q, n.nv, bx.v.mid());
        let mut d = match gn_def_face_of(k, def) {
            Ok(d) => d,
            Err(e) => return format!("{at}: gn_def_face_of {e:?}"),
        };
        let parts = match definition_partials_over_box(
            k, &mut d, n, ku, kv, bx.u.lo, bx.u.hi, bx.v.lo, bx.v.hi, 1,
        ) {
            Ok(p) => p,
            Err(e) => return format!("{at}: partials {e:?}"),
        };
        let (su, sv) = (parts.at(1, 0), parts.at(0, 1));
        let def_n = cross([su.x, su.y, su.z], [sv.x, sv.y, sv.z]);
        match u.n_w(bx.u, bx.v) {
            Ok(net_n) => {
                let cos = dot(def_n, net_n) / (norm(def_n) * norm(net_n));
                format!(
                    "{at}: cos [{}, {}], |def_n| [{}, {}], |net_n| [{}, {}]",
                    cos.lo,
                    cos.hi,
                    norm(def_n).lo,
                    norm(def_n).hi,
                    norm(net_n).lo,
                    norm(net_n).hi
                )
            }
            Err(e) => format!("{at}: n_w {e:?}"),
        }
    }

    /// A pcurve along `u = s` (linear, and the same line as a cubic): its box over
    /// `[s0, s1]` holds `[s0, s1]` and lies within it widened by exactly the bounds the code
    /// takes: the spans' rounding (`gamma_(12 n + 1)` of the largest control point's each
    /// coordinate, as
    /// `Use::new` widens them) and the interval arithmetic's own. Each interval operation
    /// widens its result by `2.3e-16 |x|` (`interval::round_up`). A split's level per
    /// coordinate, `p + l (q - p)`, is a difference, a product and a sum: at most 4
    /// widenings of `M` (the difference up to `2 M`). The parameter's own width, from its
    /// differences of values up to `M` over the span's length `b - a`, costs at most
    /// `|q - p| <= b - a` times that: 5 widenings of `M` for `l1`, 11 for `l0 / l1`. So at
    /// most 15 per level, 30 over the two splits' `2 n` levels, as much again for `W`, and
    /// the quotient `X / W` once: under the `108 n` widenings of `M` taken. At the span's
    /// start, middle and end, and on
    /// a span far from 0 (`[89.88234, 89.88559]`, `circle_root`'s round), where the
    /// evaluation's box is the whole span (the partition of unity lost).
    #[test]
    #[allow(clippy::unwrap_used)]
    fn a_line_pcurve_s_box_is_its_piece() {
        let line = |a: f64, b: f64, n: usize| {
            let size = a.abs().max(b.abs());
            BezSpan {
                a,
                b,
                points: (0..=n)
                    .map(|i| {
                        let f = i as f64 / n as f64;
                        [a + (b - a) * f, 0.0, 1.0]
                    })
                    .collect(),
                rounding: [gamma(12 * n + 1) * size, 0.0, gamma(12 * n + 1)],
            }
        };
        for (span, n) in [
            (line(0.0, 1.0, 1), 1),
            (line(0.0, 1.0, 3), 3),
            (line(89.88234, 89.88559, 1), 1),
        ] {
            let (a, b) = (span.a, span.b);
            let size = a.abs().max(b.abs()).max(1.0);
            #[allow(clippy::cast_precision_loss)]
            let slack =
                span.rounding[0] + size * span.rounding[2] + 108.0 * f64::from(n) * 2.3e-16 * size;
            let w = b - a;
            for (f0, f1) in [(0.0, 0.1), (0.45, 0.55), (0.9, 1.0)] {
                let (s0, s1) = (a + w * f0, a + w * f1);
                let (u, v) = sub_span_hull(&span, s0, s1).unwrap();
                assert!(u.lo <= s0 && s1 <= u.hi, "[{s0}, {s1}] not in {u:?}");
                let within = s0 - slack <= u.lo && u.hi <= s1 + slack;
                assert!(within, "{u:?} past [{s0}, {s1}] +- {slack}");
                assert!(
                    v.lo <= 0.0 && 0.0 <= v.hi && v.hi - v.lo <= 2.0 * slack,
                    "{v:?}"
                );
            }
        }
    }

    /// Two unit vectors `eps` apart, each enclosed to `delta`: the cosine form bounds the
    /// angle by about `sqrt(eps^2 + 4 delta)`, the sine form by about `eps + 2 delta`; both hold
    /// the true angle, and the sine's is far the smaller when `delta` is small.
    #[test]
    fn the_sine_form_bounds_a_small_angle_linearly() {
        let (eps, delta) = (1e-3_f64, 1e-9_f64);
        let w = |x: f64| Ivl::new(x - delta, x + delta);
        let d = [w(1.0), w(0.0), w(0.0)];
        let b = [w(det::cos(eps)), w(det::sin(eps)), w(0.0)];
        let got = angle_between(d, b).expect("acute");
        assert!(got >= eps, "{got} below the true angle {eps}");
        assert!(got <= eps + 4.0 * delta + 1e-12, "{got}");
        let cos = dot(d, b) / (norm(d) * norm(b));
        let by_cos = det::acos(cos.lo);
        assert!(by_cos > got, "the cosine form {by_cos} is the looser");
        assert!(angle_between([w(1.0), w(0.0), w(0.0)], [w(-1.0), w(0.0), w(0.0)]).is_none());
    }

    #[test]
    fn second_derivatives_of_a_bernstein_basis() {
        // each end's step per interval operation (derived below)
        const RHO: f64 = 2.3e-16 + f64::EPSILON / 2.0;
        // N = (1 - x)^2, 2 x (1 - x), x^2: N'' = 2, -4, 2 everywhere
        let knots = [0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
        let [n, d, d2] = basis2(&knots, 2, 2, Ivl::from(0.25)).unwrap();
        // The width, derived. Each interval operation rounds its float result (within `u |x|`,
        // u = 2^-53) and then moves each end out by `2.3e-16 |end|` (interval.rs's `round_up`;
        // its 1e-300 is far below), so each end lies within `RHO |x|` of the exact value,
        // `RHO = 2.3e-16 + u`. Over an expression, the counts add through a product (both
        // factors' errors) and through a sum take the larger branch plus one, so each end is
        // within `g(k) A`, `g(k) = k RHO / (1 - k RHO)`, with `A` the expression evaluated on
        // magnitudes (every difference a sum). `basis`'s level is at most 6 operations (the knot
        // difference, the quotient, `u - x` or `x - u`, the product, the sum): a value of degree
        // `p`, `6 p`; a derivative takes the degree `p - 1` values and 5 more (the knot
        // difference, the quotient, the sum to 0, the difference, the factor `p`):
        // `6 (p - 1) + 5`; the second derivative takes the degree `p - 1` derivatives and 5
        // more: `6 (p - 2) + 10`. Here (p = 2, x = 1/4, Bernstein) `A` is the value itself for
        // `N` (every term non-negative), `p (N_{j-1,1} + N_{j,1})` for `N'` (1.5, 2, 0.5) and
        // `p (|N'_{j-1,1}| + |N'_{j,1}|)` for `N''` (2, 4, 2).
        let g = |k: f64| k * RHO / (1.0 - k * RHO);
        let held = |x: Ivl, want: f64, k: f64, a: f64| {
            x.lo <= want && want <= x.hi && x.hi - x.lo <= 2.0 * g(k) * a
        };
        let (kv, kd, kdd) = (12.0, 11.0, 10.0);
        let ok_n = held(n[0], 0.5625, kv, 0.5625)
            && held(n[1], 0.375, kv, 0.375)
            && held(n[2], 0.0625, kv, 0.0625);
        assert!(ok_n, "{n:?}");
        let ok_d =
            held(d[0], -1.5, kd, 1.5) && held(d[1], 1.0, kd, 2.0) && held(d[2], 0.5, kd, 0.5);
        assert!(ok_d, "{d:?}");
        let ok_dd =
            held(d2[0], 2.0, kdd, 2.0) && held(d2[1], -4.0, kdd, 4.0) && held(d2[2], 2.0, kdd, 2.0);
        assert!(ok_dd, "{d2:?}");
    }

    fn i3(v: [f64; 3]) -> I3 {
        v.map(Ivl::from)
    }

    #[test]
    fn bernstein_roots_are_isolated_and_exact() {
        // (s - 0.25)(s - 0.75) = s^2 - s + 3/16, in Bernstein form on [0, 1]:
        // 3/16, 3/16 - 1/2, 3/16
        let c = [0.1875, 0.1875 - 0.5, 0.1875];
        let mut roots = Vec::new();
        let mut work = MAX_SUBDIVISIONS;
        assert!(bernstein_roots(
            &c, 0.0, 1.0, MAX_DEPTH, &mut work, &mut roots
        ));
        roots.sort_by(f64::total_cmp);
        let want = [0.25, 0.75];
        assert_eq!(roots.len(), want.len(), "{roots:?}");
        assert!(
            roots.iter().zip(want).all(|(r, w)| (r - w).abs() < 1e-15),
            "{roots:?}"
        );
        let mut none = Vec::new();
        assert!(bernstein_roots(
            &[1.0, 0.5, 2.0],
            0.0,
            1.0,
            MAX_DEPTH,
            &mut work,
            &mut none
        ));
        assert!(none.is_empty());
        // (s - 1/2)^2 = s^2 - s + 1/4: a double root, never isolated by a sign change; its
        // coefficients halve to exact zeros at 1/2, both halves' ends there
        let mut touch = Vec::new();
        bernstein_roots(
            &[0.25, -0.25, 0.25],
            0.0,
            1.0,
            MAX_DEPTH,
            &mut work,
            &mut touch,
        );
        assert!(touch.iter().all(|&x| x == 0.5), "{touch:?}");
    }

    /// `P(t) = -1 + (8/3) t^2` along one direction, `Q = 1`: at the 3 Chebyshev points of
    /// `[-1, 1]` (0 and +-sqrt(3)/2) `|P|` is 1, an angle of 45 degrees, but at `t = 1` it is
    /// 5/3, 59.04 degrees. Decided at 50 degrees from the points alone this was "tangent"; the
    /// bound `atan(L)`, `L` = 1.70, is 59.5 degrees, over 50, so it is not.
    #[test]
    fn a_piece_s_bound_covers_the_angle_between_its_points() {
        let n = 3;
        let nodes: Vec<Node> = chebyshev(-1.0, 1.0, n)
            .map(|t| {
                let p = -1.0 + 8.0 / 3.0 * t * t;
                Node {
                    p: i3([p, 0.0, 0.0]),
                    q: Ivl::from(1.0),
                    angle_lo: Some(det::atan2(p.abs(), 1.0)),
                }
            })
            .collect();
        let at_points = nodes.iter().filter_map(|n| n.angle_lo).fold(0.0, f64::max);
        assert!(
            (at_points - std::f64::consts::FRAC_PI_4).abs() < 1e-12,
            "{at_points}"
        );
        let between = det::atan(5.0_f64 / 3.0);
        let bound = piece_bound(&nodes, lebesgue(n), 0.0).unwrap();
        assert!(bound >= between, "{bound} under {between}");
        assert!(bound > 50.0_f64.to_radians(), "{bound}");
        // and no more than atan(L): M = 1, Q = 1 (the constant cannot grow unseen)
        // atan(L) with the bound's own factors: L's 16 u (atan grows by at most its argument's
        // relative change), the atan's 8 u and the interval quotient's outward rounding, under
        // 32 u; 64 u takes it
        let most = det::atan(lebesgue(n)) * (1.0 + 64.0 * UNIT);
        assert!(bound <= most, "{bound} over {most}");
    }

    /// The points' rounding: `P = 1` and `Q = 1` at 3 points with `eta > 0` give
    /// `||P|| <= L / (1 - L eta)`, `||Q|| <= L / (1 - L eta)`, `Q >= 1 - L eta ||Q||`, so the
    /// bound `atan(||P|| / Q_floor)`; none where `L eta >= 1`.
    #[test]
    fn the_points_rounding_widens_the_bound() {
        let n = 3;
        let lam = lebesgue(n);
        let nodes: Vec<Node> = (0..n)
            .map(|_| Node {
                p: i3([1.0, 0.0, 0.0]),
                q: Ivl::from(1.0),
                angle_lo: Some(std::f64::consts::FRAC_PI_4),
            })
            .collect();
        let eta = 0.05;
        let room = 1.0 - lam * eta;
        let (p_norm, q_norm) = (lam / room, lam / room);
        let want = det::atan(p_norm / (1.0 - lam * eta * q_norm));
        let got = piece_bound(&nodes, lam, eta).unwrap();
        assert!(
            got >= want && got <= want * (1.0 + 1e-12),
            "{got} vs {want}"
        );
        assert!(got > piece_bound(&nodes, lam, 0.0).unwrap());
        assert_eq!(piece_bound(&nodes, lam, 1.0 / lam), None);
    }

    /// `Q` varying: `Q(t) = 1 + t^2 / 2` at the 3 Chebyshev points (1, 1.375, 1.375), `P = 0.1`:
    /// the floor is `c - L r` with `c = 1.1875`, `r = 0.1875`.
    #[test]
    fn the_floor_of_q_is_its_middle_less_l_half_ranges() {
        let n = 3;
        let lam = lebesgue(n);
        let nodes: Vec<Node> = chebyshev(-1.0, 1.0, n)
            .map(|t| Node {
                p: i3([0.1, 0.0, 0.0]),
                q: Ivl::from(1.0 + 0.5 * t * t),
                angle_lo: Some(0.1),
            })
            .collect();
        let floor = 1.1875 - lam * 0.1875;
        let want = det::atan(lam * 0.1 / floor);
        let got = piece_bound(&nodes, lam, 0.0).unwrap();
        assert!((got - want).abs() <= 1e-12 * want, "{got} vs {want}");
    }

    /// `n` nodes of one value each, `P = (p, 0, 0)` and `Q = q`.
    fn constant_nodes(n: usize, p: f64, q: f64) -> Vec<Node> {
        (0..n)
            .map(|_| Node {
                p: i3([p, 0.0, 0.0]),
                q: Ivl::from(q),
                angle_lo: None,
            })
            .collect()
    }

    /// The obtuse bound against closed forms: `(1, -1)` is 3 pi / 4 and `(sqrt 3, -1)` is
    /// 2 pi / 3, each reached from above and within 16 u of it. It is never under a right
    /// angle: at `Q = 0` it is over the `f64` under pi / 2 (which is less than pi / 2), so no
    /// angle asked under a right angle is ever met by it. None where `|P|` is not bounded away
    /// from 0 (`atan2(0, 0)` is 0, and a fold's angle is pi) or an end is not finite.
    #[test]
    #[allow(clippy::unwrap_used)]
    fn the_obtuse_bound_is_the_angle_s_upper_end() {
        use std::f64::consts::{FRAC_PI_2, PI};
        for (p, q, want) in [
            (1.0, -1.0, 0.75 * PI),
            (3.0_f64.sqrt(), -1.0, 2.0 * PI / 3.0),
            (1.0, 0.0, FRAC_PI_2),
        ] {
            let got = obtuse_bound(p, q).unwrap();
            assert!(got > want, "{got} not over {want}");
            assert!(got <= want * (1.0 + 16.0 * UNIT), "{got} against {want}");
        }
        for (p, q) in [(1.0, 0.0), (1.0, -0.0), (1e300, -1e-300), (1.0, -1e-17)] {
            assert!(obtuse_bound(p, q).unwrap() > FRAC_PI_2, "{p} {q}");
        }
        for (p, q) in [
            (0.0, 0.0),
            (0.0, -0.0),
            (0.0, -1.0),
            (-1.0, -1.0),
            (f64::INFINITY, -1.0),
            (1.0, f64::NEG_INFINITY),
            (f64::NAN, -1.0),
            (1.0, f64::NAN),
            // a positive Q is the acute bound's, from |P|'s upper end
            (1.0, 1e-300),
        ] {
            assert_eq!(obtuse_bound(p, q), None, "{p} {q}");
        }
    }

    /// Over a box, the obtuse bound is from `|P|`'s and `Q`'s lower ends: `|P|` in [1, 2] and
    /// `Q` in [-1, 1/2] reach atan2(1, -1) = 3 pi / 4 (not atan2(2, -1), nor atan2(1, 1/2)).
    /// None where the box of `P` holds 0.
    #[test]
    #[allow(clippy::unwrap_used)]
    fn a_box_s_obtuse_bound_is_at_its_lower_ends() {
        let zero = Ivl::from(0.0);
        let q = Ivl::new(-1.0, 0.5);
        let got = box_bound([Ivl::new(1.0, 2.0), zero, zero], q).unwrap();
        let want = 0.75 * std::f64::consts::PI;
        // |P|'s square, sum and root each rounded outward: under 64 u with the bound's own
        assert!(
            got > want && got <= want * (1.0 + 64.0 * UNIT),
            "{got} against {want}"
        );
        assert_eq!(box_bound([Ivl::new(-1.0, 2.0), zero, zero], q), None);
    }

    /// `P` and `Q` constant and in proportion: `G` is 0, so the bound is their angle, 3 pi / 4,
    /// whatever their size (`e`'s length is divided out) and the points' rounding `eta`, as long
    /// as `E` is bounded away from 0 (`1 - L^2 eta / (1 - L eta) > 0`).
    #[test]
    #[allow(clippy::unwrap_used)]
    fn p_and_q_in_proportion_are_bounded_by_their_angle() {
        let n = 3;
        let lam = lebesgue(n);
        let want = 0.75 * std::f64::consts::PI;
        for eta in [0.0, 0.05] {
            for size in [1.0, 4.0, 1e-3] {
                let got = piece_bound(&constant_nodes(n, size, -size), lam, eta).unwrap();
                assert!(
                    got >= want && got <= want * (1.0 + 1e-12),
                    "{size} {eta}: {got} vs {want}"
                );
            }
        }
        // L^2 eta >= 1 - L eta, then L eta >= 1
        for eta in [1.0 / (lam * lam), 1.0 / lam] {
            let got = piece_bound(&constant_nodes(n, 1.0, -1.0), lam, eta);
            assert_eq!(got, None, "{eta}");
        }
    }

    /// `P = 1` and `Q` -1, -1 and -1/2 at 3 points: `s` is 1 and `G` 0, 0 and 1/2, so
    /// `G >= 1/4 - L (1/4 + eta L (1/2) / (1 - L eta))` and `E >= 1 - L^2 eta / (1 - L eta)`:
    /// the points' rounding widens both.
    #[test]
    #[allow(clippy::unwrap_used)]
    fn the_points_rounding_widens_the_obtuse_bound() {
        let n = 3;
        let lam = lebesgue(n);
        let bound = |eta: f64| {
            let mut nodes = constant_nodes(n, 1.0, -1.0);
            nodes.last_mut().unwrap().q = Ivl::from(-0.5);
            piece_bound(&nodes, lam, eta).unwrap()
        };
        for eta in [0.0, 0.05] {
            let room = 1.0 - lam * eta;
            let under = lam * (0.25 + eta * lam * 0.5 / room) - 0.25;
            let e_lo = 1.0 - lam * (eta * lam / room);
            let want = det::atan2(1.0_f64, -(1.0 + under / e_lo));
            let got = bound(eta);
            assert!(
                got >= want && got <= want * (1.0 + 1e-12),
                "{eta}: {got} vs {want}"
            );
        }
        assert!(bound(0.05) > bound(0.0));
    }

    /// `P(t) = 3 - (8/3) t^2` along one direction, `Q = -1`: at the 3 Chebyshev points of
    /// `[-1, 1]` `|P|` is 3, 1 and 1, angles of at most 135 degrees, but at `t = 1` it is 1/3,
    /// 161.57 degrees. The floor is `2 - L` (`L` = 1.70), 163.3 degrees: never under the angle
    /// between the points, and no more than that floor's.
    #[test]
    #[allow(clippy::unwrap_used)]
    fn a_piece_s_obtuse_bound_covers_the_angle_between_its_points() {
        let n = 3;
        let lam = lebesgue(n);
        let nodes: Vec<Node> = chebyshev(-1.0, 1.0, n)
            .map(|t| Node {
                p: i3([0.0, 3.0 - 8.0 / 3.0 * t * t, 0.0]),
                q: Ivl::from(-1.0),
                angle_lo: None,
            })
            .collect();
        let between = det::atan2(1.0_f64 / 3.0, -1.0);
        assert!(between > 0.75 * std::f64::consts::PI + 0.4);
        let bound = piece_bound(&nodes, lam, 0.0).unwrap();
        assert!(bound >= between, "{bound} under {between}");
        let floor = det::atan2(2.0 - lam, -1.0);
        assert!((bound - floor).abs() <= 1e-12, "{bound} against {floor}");
    }

    /// `P = (1 - t^2, 2 t, 0)` turns nearly all the way round over `[-8, 8]`, `|P| = 1 + t^2`
    /// and `Q = -(1 + t^2)`: no one direction bounds `|P|` away from 0 there, so nothing is
    /// proved (the piece is halved); over a short piece of it the bound is the angle, 3 pi / 4.
    #[test]
    #[allow(clippy::unwrap_used)]
    fn a_p_that_turns_round_is_bounded_on_short_pieces_only() {
        let n = 3;
        let lam = lebesgue(n);
        let nodes = |s0: f64, s1: f64| -> Vec<Node> {
            chebyshev(s0, s1, n)
                .map(|t| Node {
                    p: i3([1.0 - t * t, 2.0 * t, 0.0]),
                    q: Ivl::from(-1.0 - t * t),
                    angle_lo: None,
                })
                .collect()
        };
        assert_eq!(piece_bound(&nodes(-8.0, 8.0), lam, 0.0), None);
        let want = 0.75 * std::f64::consts::PI;
        for (s0, s1) in [(-0.001, 0.001), (3.0, 3.001), (-1.001, -1.0)] {
            let got = piece_bound(&nodes(s0, s1), lam, 0.0).unwrap();
            assert!(got >= want && got <= want + 0.01, "[{s0}, {s1}]: {got}");
        }
    }

    /// Random `P` and `Q` of degree up to 6 on random pieces, their values enclosed at the
    /// rounded points and `eta` as the decision takes it: wherever a bound is given, no point
    /// of 129 across the piece, its ends among them, has an angle proved over it (each value
    /// enclosed, the angle's lower end taken). Many bounds are obtuse, and at many of those
    /// the angle between the points is over every one at them.
    #[test]
    #[allow(clippy::unwrap_used, clippy::indexing_slicing)]
    fn no_point_of_a_piece_is_over_its_bound() {
        let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
        let mut unit = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            // in [-1, 1)
            (seed >> 11) as f64 / (1_u64 << 52) as f64 - 1.0
        };
        let value = |c: &[f64], t: f64| {
            c.iter()
                .rev()
                .fold(Ivl::from(0.0), |v, &x| v * Ivl::from(t) + Ivl::from(x))
        };
        let angle_lo = |p: I3, q: Ivl| {
            let a = det::atan2(norm(p).lo, q.hi);
            a - 8.0 * UNIT * a.abs()
        };
        let (mut obtuse, mut between, mut acute, mut tighter) = (0, 0, 0, 0);
        for case in 0..20_000_usize {
            let degree = case % 7;
            // the constant terms of size about 1, the rest smaller or not
            let size = [0.05, 0.3, 1.0][case % 3];
            let mut coeffs = || -> Vec<f64> {
                (0..=degree)
                    .map(|i| if i == 0 { unit() } else { size * unit() })
                    .collect()
            };
            let (p, q) = ([coeffs(), coeffs(), coeffs()], coeffs());
            let (x, y) = (unit(), unit());
            let (s0, s1) = (x.min(y), x.max(y));
            if s1 - s0 < 1e-3 {
                continue;
            }
            let at = |t: f64| ([0, 1, 2].map(|i| value(&p[i], t)), value(&q, t));
            let n = degree + 1;
            let nodes: Vec<Node> = chebyshev(s0, s1, n)
                .map(|t| {
                    let (p, q) = at(t);
                    Node {
                        p,
                        q,
                        angle_lo: Some(angle_lo(p, q)),
                    }
                })
                .collect();
            let d = degree as f64;
            let eta = node_error(s0, s1) * d * d * (1.0 + gamma(2));
            let Some(bound) = piece_bound(&nodes, lebesgue(n), eta) else {
                continue;
            };
            let worst = (0..=128)
                .map(|i| s0 + (s1 - s0) * f64::from(i) / 128.0)
                .map(|t| {
                    let (p, q) = at(t.min(s1));
                    angle_lo(p, q)
                })
                .fold(0.0, f64::max);
            let part = part_bound(&nodes, lebesgue(n), eta).unwrap();
            assert!(
                worst <= part && part <= bound,
                "case {case}: {worst} over {part} or {bound} on [{s0}, {s1}]"
            );
            tighter += usize::from(part < bound);
            let at_nodes = nodes.iter().filter_map(|n| n.angle_lo).fold(0.0, f64::max);
            if bound > std::f64::consts::FRAC_PI_2 {
                obtuse += 1;
                between += usize::from(worst > at_nodes);
            } else {
                acute += 1;
            }
        }
        eprintln!("{obtuse} obtuse, {between} of them between the points, {acute} acute, {tighter} of them tighter");
        // not vacuous
        assert!(
            obtuse > 1000 && between > 500 && acute > 1000 && tighter > 1000,
            "{obtuse} obtuse, {between} between the points, {acute} acute, {tighter} tighter"
        );
    }

    /// The points a decision over a right angle takes, against the budget of `MAX_POINTS` a
    /// piece: a cylinder's side and caps, square all along their circles, and a frustum's side
    /// and base, acos(-3/5) (126.87 degrees) apart all along theirs. Each is decided `Tangent` a
    /// hair over its angle in a small share of one piece's budget; without the obtuse bound no
    /// part was ever bounded, and every part was halved until the budget of each piece was spent.
    #[test]
    #[allow(clippy::unwrap_used)]
    fn an_edge_past_square_is_decided_in_few_points() {
        use crate::math::Point3;
        use crate::primitive::api_primitives::{create_cone, create_cylinder};
        use crate::query::api_queries::get_edges;
        use std::f64::consts::FRAC_PI_2;
        let mut k = Kernel::default();
        let o = Point3::new(0.0, 0.0, 0.0);
        let cylinder = create_cylinder(&mut k, o, 3.0, 7.0).unwrap();
        let frustum = create_cone(&mut k, o, 5.0, 2.0, 4.0).unwrap();
        let mut seen = 0;
        for (mut b, want, overs) in [
            (cylinder, FRAC_PI_2, [1e-9, 1e-6, 1e-3]),
            (frustum, det::acos(-0.6_f64), [1e-6, 1e-4, 1e-2]),
        ] {
            for e in get_edges(&b).unwrap() {
                let below = tangent_all_along(&k, &mut b, e, want - 1e-9).unwrap();
                // the seam (smooth) and the frustum's top (53.13 degrees) are within it
                if below != Some(Tangency::NotTangent) {
                    continue;
                }
                seen += 1;
                for over in overs {
                    let mut counts = Counts::default();
                    let got = decide(&k, &mut b, e, want + over, &mut counts).unwrap();
                    eprintln!("{want} + {over:e}: {got:?}, {} points", counts.points);
                    assert_eq!(got, Some(Tangency::Tangent), "{e:?} {want} {over:e}");
                    let most = if over < 1e-5 { 10 } else { 100 };
                    assert!(
                        counts.points * most <= MAX_POINTS,
                        "{e:?} {want} {over:e}: {} points",
                        counts.points
                    );
                }
            }
        }
        // the cylinder's two circles and the frustum's base
        assert_eq!(seen, 3);
    }

    /// `P` and `Q` constant and in proportion (`P = Q / 2`): `G` and `R` are 0, so the bound is
    /// their angle, atan(1/2), whatever the points' number and rounding `eta`, where the bound
    /// of `|P|` on its own is atan(L / 2) at the least. Never over it.
    #[test]
    #[allow(clippy::unwrap_used)]
    fn p_and_q_in_proportion_are_bounded_by_their_acute_angle() {
        let want = det::atan(0.5_f64);
        for n in [2, 3, 11] {
            let lam = lebesgue(n);
            for eta in [0.0, 0.01] {
                let nodes = constant_nodes(n, 0.5, 1.0);
                let got = part_bound(&nodes, lam, eta).unwrap();
                assert!(
                    got >= want && got <= want * (1.0 + 1e-12),
                    "{n} {eta}: {got} vs {want}"
                );
                let alone = piece_bound(&nodes, lam, eta).unwrap();
                assert!(alone >= det::atan(0.5 * lam), "{n} {eta}: {alone}");
            }
        }
    }

    /// `P = (1, a t, 0)`, `a = 1/10`, and `Q = 1` at the 3 Chebyshev points of `[-1, 1]` (0 and
    /// +-sqrt(3)/2): along `u = (1, 0, 0)` `E` is 1 and `R = (0, a t, 0)`, at most
    /// `L a sqrt(3)/2 / (1 - L eta)` long with the points' rounding `eta`, and
    /// `Q >= 1 - L^2 eta / (1 - L eta)`, so the bound is atan(sqrt(1 + (that over this)^2)), over
    /// the angle at `t = 1`, atan(sqrt(1 + a^2)).
    #[test]
    #[allow(clippy::unwrap_used)]
    fn a_part_s_bound_counts_the_turning_of_p() {
        let (n, a) = (3, 0.1);
        let lam = lebesgue(n);
        let nodes: Vec<Node> = chebyshev(-1.0, 1.0, n)
            .map(|t| Node {
                p: i3([1.0, a * t, 0.0]),
                q: Ivl::from(1.0),
                angle_lo: None,
            })
            .collect();
        for eta in [0.0, 0.01] {
            let room = 1.0 - lam * eta;
            let r = lam * a * 0.75_f64.sqrt() / room / (1.0 - lam * eta * lam / room);
            let want = det::atan((1.0 + r * r).sqrt());
            let got = part_bound(&nodes, lam, eta).unwrap();
            assert!((got - want).abs() <= 1e-12, "{eta}: {got} vs {want}");
            assert!(got >= det::atan((1.0 + a * a).sqrt()));
        }
    }

    /// `P(t) = 1/10 - t^2` along one direction and `Q = 1`: at the middle point `P` is 1/10, at
    /// the other two -0.65, so `E` is mostly against its direction: its size is bounded from its
    /// lower end, `L` half ranges and the points' rounding, `L eta L 0.65 / (1 - L eta)`, under
    /// its middle, over the 9/10 at `t = 1` (42 degrees; the points' own largest is 33).
    #[test]
    #[allow(clippy::unwrap_used)]
    fn a_part_s_bound_counts_p_against_its_direction() {
        let n = 3;
        let lam = lebesgue(n);
        let nodes: Vec<Node> = chebyshev(-1.0, 1.0, n)
            .map(|t| Node {
                p: i3([0.1 - t * t, 0.0, 0.0]),
                q: Ivl::from(1.0),
                angle_lo: None,
            })
            .collect();
        for eta in [0.0, 0.01] {
            let room = 1.0 - lam * eta;
            let against = 0.275 + lam * (0.375 + eta * lam * 0.65 / room);
            let want = det::atan(against / (1.0 - lam * eta * lam / room));
            let got = part_bound(&nodes, lam, eta).unwrap();
            assert!((got - want).abs() <= 1e-12, "{eta}: {got} vs {want}");
            assert!(got >= det::atan(0.9_f64), "{eta}: {got}");
        }
    }

    /// `P = 1/2` and `Q` 1, 1 and 2 at 3 points: `s` is 1/2 and `G = Q/2 - 1/2` 0, 0 and 1/2, so
    /// `G >= 1/4 - L (1/4 + eta L (1/2) / (1 - L eta))`, and
    /// `Q >= 3/2 - L (1/2 + eta L 2 / (1 - L eta))`: the points' rounding widens both.
    #[test]
    #[allow(clippy::unwrap_used)]
    fn the_points_rounding_widens_a_part_s_bound() {
        let n = 3;
        let lam = lebesgue(n);
        let bound = |eta: f64| {
            let mut nodes = constant_nodes(n, 0.5, 1.0);
            nodes.last_mut().unwrap().q = Ivl::from(2.0);
            part_bound(&nodes, lam, eta).unwrap()
        };
        for eta in [0.0, 0.01] {
            let room = 1.0 - lam * eta;
            let under = lam * (0.25 + eta * lam * 0.5 / room) - 0.25;
            let q_lo = 1.5 - lam * (0.5 + eta * lam * 2.0 / room);
            let want = det::atan(0.5 + under / q_lo);
            let got = bound(eta);
            assert!(
                got >= want && got <= want * (1.0 + 1e-12),
                "{eta}: {got} vs {want}"
            );
        }
        assert!(bound(0.01) > bound(0.0));
    }

    /// The bound a part takes is `piece_bound`'s or a tighter one, and gives none where that
    /// does: an obtuse piece, and one `P` is exactly 0 on.
    #[test]
    fn a_part_s_bound_is_the_piece_s_where_there_is_no_tighter() {
        let lam = lebesgue(3);
        for (p, q) in [(1.0, -1.0), (0.0, 1.0), (0.0, -1.0), (1.0, 0.0)] {
            let nodes = constant_nodes(3, p, q);
            assert_eq!(
                part_bound(&nodes, lam, 0.0),
                piece_bound(&nodes, lam, 0.0),
                "{p} {q}"
            );
        }
    }

    /// The points an acute decision takes on a frustum's top circle, its side and top the same
    /// angle apart all along it, against the budget of `MAX_POINTS` a piece: nearly flat ones
    /// at 0.25 to 0.499 degrees asked half a degree, and a steep one at acos(3/5) (53.13
    /// degrees) asked a little over it. With `|P|` bounded on its own no part's bound ever went
    /// under atan(L tan) of the angle, `L` = 2.53 for its 11 points, however short: each was
    /// halved `MAX_SPLITS` times over and left undecided.
    #[test]
    #[allow(clippy::unwrap_used)]
    fn an_edge_under_the_angle_asked_is_decided_in_few_points() {
        use crate::math::Point3;
        use crate::primitive::api_primitives::create_cone;
        use crate::query::api_queries::{edge_closest_point, get_edges};
        let half = 0.5_f64.to_radians();
        let steep = det::acos(0.6_f64);
        let mut k = Kernel::default();
        // (the true angle, the angle asked)
        let mut rows: Vec<(f64, f64)> = [0.25_f64, 0.3, 0.4, 0.49, 0.499]
            .map(|deg| (deg.to_radians(), half))
            .to_vec();
        rows.extend([1e-1, 1e-2, 1e-4].map(|over| (steep, steep + over)));
        for (angle, asked) in rows {
            let h = 3.0 * det::tan(angle);
            let o = Point3::new(0.0, 0.0, 0.0);
            let mut b = create_cone(&mut k, o, 5.0, 2.0, h).unwrap();
            let top = Point3::new(0.0, 2.0, h);
            let mut found = 0;
            for e in get_edges(&b).unwrap() {
                let near = edge_closest_point(&k, &b, e, top).unwrap();
                if near.closest.distance > 1e-9 {
                    continue;
                }
                found += 1;
                let mut counts = Counts::default();
                let got = decide(&k, &mut b, e, asked, &mut counts).unwrap();
                eprintln!("{angle} asked {asked}: {got:?}, {} points", counts.points);
                assert_eq!(got, Some(Tangency::Tangent), "{angle} asked {asked}");
                assert!(
                    counts.points * 10 <= MAX_POINTS,
                    "{angle} asked {asked}: {} points",
                    counts.points
                );
                // and the angle itself is never under it
                let under = angle * (1.0 - 1e-9);
                assert_eq!(
                    tangent_all_along(&k, &mut b, e, under).unwrap(),
                    Some(Tangency::NotTangent),
                    "{angle}"
                );
            }
            assert_eq!(found, 1, "{angle}");
        }
    }

    /// A pcurve running `1e-15` off the knot line `0.5` of a degree-1 net: its box, however
    /// small, either meets the line (the piece is halved, then bounded over the box) or lies
    /// wholly on one side of it, where `F` is one polynomial; never a cell taken as one that
    /// is two. Past the domain `[0, 2 pi]` a box is clamped as the face's evaluator clamps it:
    /// a box wholly past goes to the end, one straddling the end is clamped and marked (the
    /// clamp bends `F` there), one inside is kept.
    #[test]
    fn a_box_beside_a_knot_line_or_past_the_domain() {
        let lines = knot_lines(&[0.0, 0.0, 0.5, 1.0, 1.0], 1);
        assert_eq!(lines, vec![0.5]);
        let off = 0.5 + 1e-15;
        let point = Ivl::from(off);
        assert!(
            !meets(&lines, point),
            "a point beside the line is in one cell"
        );
        let across = Ivl::from(0.5 - 1e-15).hull(point);
        assert!(meets(&lines, across), "a box across the line is two cells");
        assert!(meets(&lines, Ivl::from(0.5)), "a box at the line meets it");
        let tau = std::f64::consts::TAU;
        let d = Some((0.0, tau));
        let (c, s) = clamp(Ivl::from(tau + 0.1).hull(Ivl::from(tau + 0.2)), d);
        assert_eq!((c.lo, c.hi, s), (tau, tau, false));
        let (c, s) = clamp(Ivl::from(-0.2).hull(Ivl::from(-0.1)), d);
        assert_eq!((c.lo, c.hi, s), (0.0, 0.0, false));
        let (c, s) = clamp(Ivl::from(tau - 0.1).hull(Ivl::from(tau + 0.1)), d);
        assert_eq!((c.lo, c.hi, s), (tau - 0.1, tau, true));
        let (c, s) = clamp(Ivl::from(1.0).hull(Ivl::from(2.0)), d);
        assert_eq!((c.lo, c.hi, s), (1.0, 2.0, false));
        let (c, s) = clamp(Ivl::from(-5.0), None);
        assert_eq!((c.lo, s), (-5.0, false));
    }

    #[test]
    fn knot_lines_are_the_domain_s_interior_knots() {
        assert_eq!(
            knot_lines(&[0.0, 0.0, 0.0, 0.5, 1.0, 1.0, 1.0], 2),
            vec![0.5]
        );
        assert!(knot_lines(&[0.0, 0.0, 1.0, 1.0], 1).is_empty());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
