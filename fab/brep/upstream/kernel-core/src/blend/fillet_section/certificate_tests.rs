
    use super::super::series::V3;
    use super::super::station::{as_b_spline, gn_solve_station_counted, nurbs_partials, vec3};
    use super::*;
    use crate::error::blend::SectionDegeneracy;
    use crate::geom::axis2_placement::Axis2Placement;
    use crate::geom::extent2d::Extent2d;
    use crate::math::det;
    use crate::math::{Vec2, Vec3};
    use crate::nurbs::b_spline_curve::NurbCircleParam;
    use crate::surface::cone::Cone;
    use crate::surface::plane::Plane;

    fn plane(origin: Vec3, x_axis: Vec3, y_axis: Vec3) -> Surface {
        Surface::from(Plane::new(
            origin,
            x_axis,
            y_axis,
            Vec2::new(1.0, 1.0),
            &Extent2d::from_bounds(-10.0, -10.0, 10.0, 10.0),
        ))
    }

    fn nurbs(k: &Kernel, s: &Surface) -> Nurbs {
        Nurbs::of(&as_b_spline(k, s).unwrap().unwrap()).unwrap()
    }

    /// #13383: `varying_rows_floor`. With the thumbweight's enclosure the first station's
    /// own w, every row's weight over it is `bar`'s, so the floor is `da_lo` itself (0.5,
    /// exact: `x * 0.5 / x`). Over a wider enclosure each row's high weight is at least
    /// its weight at every w in it (what the proof needs, checked at 11 points), so the
    /// floor is under `da_lo` and under the least term a level whose rows sat at any of
    /// those w could have. No enclosure (`[inf, -inf]`), a NaN end, a negative `da_lo`, no
    /// rows, or rows with no positive weight give 0.
    #[test]
    fn the_varying_rows_floor_is_under_every_row_s_least_term() {
        let n = 2;
        let wbar = -0.52;
        let bar = gn_form_normalized(n, Ivl::from(wbar));
        let rows_over = |lo: f64, hi: f64| GnRowTerms {
            w: [lo, hi],
            ..no_rows(bar.w.len())
        };
        // degree 3n + 1: 3n + 2 weights
        assert_eq!(bar.w.len(), 3 * n + 2);
        assert_eq!(
            varying_rows_floor(n, &bar, &rows_over(wbar, wbar), 0.5),
            0.5
        );
        let (lo, hi) = (-0.53, -0.52);
        let floor = varying_rows_floor(n, &bar, &rows_over(lo, hi), 0.5);
        assert!(floor > 0.45 && floor <= 0.5, "{floor}");
        let up = gn_form_normalized(n, Ivl::new(lo, hi));
        for i in 0..=10 {
            let ws = lo + (hi - lo) * f64::from(i) / 10.0;
            let pt = gn_form_normalized(n, Ivl::from(ws));
            let mut least = 0.0_f64;
            for ((u, p), b) in up.w.iter().zip(&pt.w).zip(&bar.w) {
                assert!(u.hi >= p.hi, "w {ws}: {u:?} under {p:?}");
                if p.lo > 0.0 && b.hi > 0.0 {
                    least = least.max(b.hi * 0.5 / p.lo);
                }
            }
            assert!(floor <= least, "w {ws}: floor {floor} over {least}");
        }
        assert_eq!(
            varying_rows_floor(n, &bar, &rows_over(f64::INFINITY, f64::NEG_INFINITY), 0.5),
            0.0
        );
        assert_eq!(
            varying_rows_floor(n, &bar, &rows_over(f64::NAN, hi), 0.5),
            0.0
        );
        assert_eq!(varying_rows_floor(n, &bar, &rows_over(lo, hi), -0.5), 0.0);
        let none = GnRowTerms {
            w: [lo, hi],
            ..no_rows(0)
        };
        assert_eq!(varying_rows_floor(n, &bar, &none, 0.5), 0.0);
        let negative = GnSectionFormT {
            w: vec![Ivl::from(-1.0); 3 * n + 2],
            g: [Vec::new(), Vec::new()],
        };
        assert_eq!(
            varying_rows_floor(n, &negative, &rows_over(lo, hi), 0.5),
            0.0
        );
    }

    fn station(
        k: &Kernel,
        faces: [&Surface; 2],
        leader: &BSplineCurve,
        s: f64,
        seed: [f64; 4],
        r: [f64; 2],
        side: [f64; 2],
    ) -> GnStation {
        let tr = Trunc::new(0, 0).unwrap();
        super::super::station::gn_solve_station(k, faces, leader, s, seed, r, side, tr, 1e-12)
            .unwrap()
    }

    fn contains(i: Ivl, x: f64) -> bool {
        i.lo <= x && x <= i.hi
    }

    /// A cubic in u with an interior knot of multiplicity `m` at u = 1 (knots 0 x4, 1 xm,
    /// 2 x4), linear in v, its control points' z not a polynomial across the knot.
    fn cubic_with_knot(m: usize) -> Nurbs {
        let mut u = vec![0.0; 4];
        u.extend(std::iter::repeat_n(1.0, m));
        u.extend([2.0; 4]);
        let nu = u.len() - 4;
        let mut pw = Vec::new();
        let zs = [0.0, 1.0, -0.5, 2.0, 0.3, -1.2];
        for (i, z) in (0..nu).zip(zs.iter().cycle()) {
            for y in [0.0, 1.0] {
                pw.extend([i as f64, y, z + 0.25 * y, 1.0]);
            }
        }
        Nurbs {
            p: 3,
            q: 1,
            nu,
            nv: 2,
            u,
            v: vec![0.0, 0.0, 1.0, 1.0],
            pw,
        }
    }

    /// A box across a knot line: the piecewise enclosure holds every partial of the face on
    /// both sides (the third u-partial jumps at the knot), which one piece continued over the
    /// box does not; a knot of too low a continuity, and a box past the knots, are refused.
    #[test]
    fn a_box_past_its_span_keeps_the_unclipped_weight() {
        // the control weights bound the weight only inside the span: a box across the knot at
        // u = 1 is enclosed as `nurbs_partials_over_piece` encloses it
        let mut n = cubic_with_knot(1);
        // weights from 1 to 4.5: the weight continued past the span leaves their range
        for (i, w) in n.pw.chunks_mut(4).enumerate() {
            let k = 1.0 + 0.5 * i as f64;
            for c in w.iter_mut() {
                *c *= k;
            }
        }
        let a = nurbs_partials_within_span(&n, 3, 1, 0.9, 1.1, 0.2, 0.3, 3).unwrap();
        let b = nurbs_partials_over_piece(&n, 3, 1, 0.9, 1.1, 0.2, 0.3, 3).unwrap();
        assert_eq!(a, b);
    }

    /// An order past the highest a `Partials` holds is refused with a typed error before
    /// any table is sized by it (`lk + 1` overflowed at `usize::MAX`); the highest order
    /// itself, and the line solve's orders 0 to 2, still enclose.
    #[test]
    fn an_order_past_max_k_is_refused_before_allocating() {
        use super::super::series::MAX_K;
        use crate::geom::nurbs_enclosure::nurbs_partials_over_box_about;
        let n = cubic_with_knot(1);
        let about = [0.5, 0.5, 0.0];
        for lk in [MAX_K + 1, usize::MAX] {
            let r = nurbs_partials_over_box_about(&n, 0.9, 1.1, 0.2, 0.3, lk, 0, about);
            assert!(
                matches!(r, Err(SolidError::Unsupported { .. })),
                "order {lk}: {r:?}"
            );
            let r = nurbs_partials_over_piece(&n, 3, 1, 0.9, 1.0, 0.2, 0.3, lk);
            assert!(matches!(r, Err(SolidError::Unsupported { .. })), "{r:?}");
        }
        for lk in [0, 1, 2, MAX_K] {
            assert!(nurbs_partials_over_box_about(&n, 0.9, 1.1, 0.2, 0.3, lk, 0, about).is_ok());
        }
    }

    /// A span index outside the net's spans is refused before an offset is taken from it
    /// (`ku + i − p` wrapped below the first span), with the geometry's invalid-input cause
    /// naming the direction, the span and the net's spans there (status
    /// `SM_ERR_INVALID_INPUT`); the end spans stay usable, also continued over a box past the
    /// knots' range.
    #[test]
    fn a_span_outside_the_net_is_refused() {
        use crate::error::geom::GeomFailure;
        use crate::error::{ErrorKind, SM_ERR_INVALID_INPUT};
        let n = cubic_with_knot(1);
        let (first_u, last_u) = (n.p, n.nu - 1);
        let (first_v, last_v) = (n.q, n.nv - 1);
        let in_u = |span| GeomFailure::SpanOutsideNet {
            in_v: false,
            span,
            first: first_u,
            last: last_u,
        };
        let in_v = |span| GeomFailure::SpanOutsideNet {
            in_v: true,
            span,
            first: first_v,
            last: last_v,
        };
        for (ku, kv, want) in [
            (0, first_v, in_u(0)),
            (first_u - 1, first_v, in_u(first_u - 1)),
            (last_u + 1, first_v, in_u(last_u + 1)),
            (first_u, last_v + 1, in_v(last_v + 1)),
            (usize::MAX, first_v, in_u(usize::MAX)),
            (first_u, first_v - 1, in_v(first_v - 1)),
        ] {
            let e = nurbs_partials_over_piece(&n, ku, kv, 0.2, 0.3, 0.2, 0.3, 0).unwrap_err();
            assert_eq!(e.geom_failure(), Some(&want), "({ku}, {kv})");
            assert_eq!(e.kind(), ErrorKind::InvalidInput, "({ku}, {kv})");
            assert_eq!(
                e.upstream_status(),
                Some(SM_ERR_INVALID_INPUT),
                "({ku}, {kv})"
            );
            assert!(
                e.to_string()
                    .contains("a span index outside the net's spans"),
                "{e}"
            );
        }
        for (ku, kv) in [(first_u, first_v), (last_u, last_v)] {
            assert!(nurbs_partials_over_piece(&n, ku, kv, 0.2, 0.3, 0.2, 0.3, 1).is_ok());
            // the end piece continued past the knots' range
            assert!(nurbs_partials_over_piece(&n, ku, kv, -0.5, 2.5, -0.5, 1.5, 1).is_ok());
        }
    }

    #[test]
    fn a_box_across_a_knot_line_is_enclosed_piece_by_piece() {
        let n = cubic_with_knot(1);
        let (ua, ub, va, vb) = (0.9, 1.1, 0.2, 0.3);
        let e = nurbs_partials_over_box(&n, ua, ub, va, vb, 3, FEET_BOX_CONTINUITY).unwrap();
        let left = nurbs_partials_over_piece(&n, 3, 1, ua, ub, va, vb, 3).unwrap();
        let mut continued_misses = false;
        for &u in &[0.9, 0.95, 1.0, 1.05, 1.1] {
            for &v in &[0.2, 0.25, 0.3] {
                // at the knot itself, either side's piece
                let spans = if u == 1.0 {
                    vec![3, 4]
                } else {
                    vec![span(&n.u, 3, n.nu, u)]
                };
                for ku in spans {
                    let x = nurbs_partials::<f64>(&n, ku, 1, u, v, 3);
                    for a in 0..=3 {
                        for b in 0..=(3 - a) {
                            let (p, q) = (x.at(a, b), e.at(a, b));
                            for (c, i) in [(p.x, q.x), (p.y, q.y), (p.z, q.z)] {
                                let slack = 1e-9 * (1.0 + c.abs());
                                assert!(
                                    i.lo - slack <= c && c <= i.hi + slack,
                                    "P[{a}][{b}] at ({u}, {v}): {c} not in {i:?}"
                                );
                            }
                        }
                    }
                    let c = x.at(3, 0).z;
                    continued_misses |= !contains(left.at(3, 0).z, c);
                }
            }
        }
        assert!(
            continued_misses,
            "the left piece continued is not the face past the knot"
        );
        // a point on the knot: both sides' partials (the third u-partial jumps there)
        let at = nurbs_partials_over_box(&n, 1.0, 1.0, 0.25, 0.25, 3, FEET_BOX_CONTINUITY).unwrap();
        let sides = [3, 4].map(|ku| nurbs_partials::<f64>(&n, ku, 1, 1.0, 0.25, 3).at(3, 0).z);
        assert!(sides[0] != sides[1], "{sides:?}");
        for c in sides {
            assert!(contains(at.at(3, 0).z, c), "{c} not in {:?}", at.at(3, 0).z);
        }
        // a double knot (C^1) crossed by a feet's box is refused; at C^1 asked, enclosed
        let d = cubic_with_knot(2);
        assert!(matches!(
            nurbs_partials_over_box(&d, ua, ub, va, vb, 3, FEET_BOX_CONTINUITY),
            Err(SolidError::Unsupported { .. })
        ));
        assert!(nurbs_partials_over_box(&d, ua, ub, va, vb, 3, 1).is_ok());
        // past the knots
        assert!(matches!(
            nurbs_partials_over_box(&n, 1.9, 2.1, va, vb, 2, FEET_BOX_CONTINUITY),
            Err(SolidError::Unsupported { .. })
        ));
    }

    /// Two planes at a square corner, the ball of radius r on the edge along y (the
    /// station test's closed form): the feet (tau r, L s, 0) and (0, L s, tau r) are linear
    /// in s and tau, so every fourth s-derivative is 0 and the span's bound is 0 to the
    /// enclosures' rounding. Checked against that closed form: the enclosed series hold
    /// the exact coefficients (`du1/deps = r`, `dv1/ds = L`, the box holds the feet over
    /// the span), every `m4`, `uv4` is below 1e-9, and the certified bound is in
    /// `[0, 1e-9]`.
    #[test]
    fn two_plane_span_bound_is_zero() {
        let k = Kernel::default();
        let f1 = plane(Vec3::ZERO, Vec3::X, Vec3::Y); // z = 0, (u, v) = (x, y)
        let f2 = plane(Vec3::ZERO, Vec3::Y, Vec3::Z); // x = 0, (u, v) = (y, z)
        let (r, len) = (2.0, 5.0);
        let leader =
            BSplineCurve::create_line_segment(3, Vec3::new(r, 0.0, r), Vec3::new(r, len, r))
                .unwrap();
        let ln = NurbsCurve::of(&leader).unwrap();
        assert_eq!((ln.p, ln.n, ln.u.len()), (1, 2, 4));
        let (n1, n2) = (nurbs(&k, &f1), nurbs(&k, &f2));
        let faces = [&f1, &f2];
        let (rr, side) = ([r, r], [1.0, 1.0]);
        let (sa, sb) = (0.2, 0.6);
        let a = station(&k, faces, &leader, sa, [r, len * sa, len * sa, r], rr, side);
        let b = station(&k, faces, &leader, sb, [r, len * sb, len * sb, r], rr, side);
        let n = 2;
        let e = gn_enclose(
            &k,
            [&n1, &n2],
            &ln,
            &a,
            &b,
            rr,
            side,
            n,
            4 + TAYLOR,
            None,
            None,
        )
        .unwrap()
        .expect("proved");
        assert!(contains(e.x[0].c[0][0], r) && contains(e.x[3].c[0][0], r));
        for q in [1, 2] {
            let x = e.x[q].c[0][0];
            assert!(x.lo <= len * sa && len * sb <= x.hi, "{q} {x:?}");
            assert!(contains(e.x[q].c[1][0], len), "{q}");
        }
        assert!(contains(e.x[0].c[0][1], r) && contains(e.x[3].c[0][1], r));
        // |S_u| and |S_v| of a unit plane are 1
        for dsf in e.ds {
            assert!(dsf.iter().all(|d| (d - 1.0).abs() < 1e-12), "{dsf:?}");
        }
        let (m4, uv4, ..) =
            gn_fourth_over(&k, [&n1, &n2], &ln, faces, &leader, &a, &b, rr, side, n).unwrap();
        for f in 0..2 {
            assert!(uv4[f] >= 0.0 && uv4[f] < 1e-9, "{uv4:?}");
            for kk in 0..=n {
                assert!(m4[f][kk] >= 0.0 && m4[f][kk] < 1e-9, "{m4:?}");
            }
        }
        let bound = gn_certify_span(
            &k,
            [&n1, &n2],
            &ln,
            faces,
            &leader,
            &a,
            &b,
            rr,
            side,
            n,
            1e-6,
            None,
            None,
            None,
        )
        .unwrap();
        assert!((0.0..1e-9).contains(&bound), "{bound}");
    }

    /// The (u, v) of the face's net nearest to `p`, on a grid (a seed for Newton).
    fn nearest_uv(n: &Nurbs, p: Vec3) -> (f64, f64) {
        let (u0, u1) = (n.u[0], n.u[n.u.len() - 1]);
        let (v0, v1) = (n.v[0], n.v[n.v.len() - 1]);
        let mut best = (f64::INFINITY, u0, v0);
        for i in 0..=400 {
            for j in 0..=40 {
                let u = u0 + (u1 - u0) * f64::from(i) / 400.0;
                let v = v0 + (v1 - v0) * f64::from(j) / 40.0;
                let ku = span(&n.u, n.p, n.nu, u);
                let kv = span(&n.v, n.q, n.nv, v);
                let d = (vec3(nurbs_partials(n, ku, kv, u, v, 0).at(0, 0)) - p).length();
                if d < best.0 {
                    best = (d, u, v);
                }
            }
        }
        (best.1, best.2)
    }

    /// A cylinder of radius R about z standing on the plane z = 0, the ball of radius r
    /// outside it: the centre line L(s) is the circle of radius R + r at height r (a
    /// rational quadratic arc), and the feet are `F1 = (L_xy (R + tau r) / (R + r), 0)` on
    /// the plane and `F2 = (L_xy R / (R + r), tau r)` on the cylinder. So the jets' fourth
    /// s-derivatives are, exactly, `|c10''''| = |L''''|`, `|c11''''| = r / (R + r) |L''''|`,
    /// `|c20''''| = R / (R + r) |L''''|` and 0 for the rest, and the plane's uv curve is
    /// `L_xy` (`uv4 >= |L_x''''| + |L_y''''|`, the plane's partials of length 1). Checked
    /// against that closed form, with
    /// L'''' from the leader's own evaluator: at the span's middle (one point, a tight
    /// enclosure) `4! c[4][k]` of every jet and of the plane's (u, v) holds the closed
    /// form's value; over the span every `m4`, `uv4` is finite and at least the closed
    /// form's maximum (sampled at 201 points); the certified bound is finite, below the
    /// target, at least `h^4 / 384` times the closed-form jets' sum, and level 0's (the
    /// pieces' maximum). The span's bounds are sound but loose (`m4[0][0]` about 36 times
    /// the closed form at h = 0.02: the series enclosed over an interval of s widen order
    /// by order, and the Taylor form's remainder carries that). A span five times as long
    /// fails Krawczyk's test in one enclosure and is proved by the pieces, its bound again
    /// finite, below the target and above the closed form's.
    /// A piece's enclosure holds every station sampled over the piece: the feet and their
    /// Taylor coefficients in s and eps, as solved in floating point at 201 points, to 1e-8 (the
    /// box tightened after Krawczyk's proof keeps the feet: every root in a box is in its
    /// K). A ball rolled between a plane and a cylinder (as made a NURBS), a piece of 0.02.
    #[test]
    fn an_enclosure_holds_every_sampled_station() {
        let k = Kernel::default();
        let (big_r, r) = (3.0, 1.0);
        let fp = plane(Vec3::ZERO, Vec3::X, Vec3::Y);
        let mut cyl = Cone::new_cylinder_bounded(
            Vec3::new(0.0, 0.0, -2.0),
            Vec3::X,
            Vec3::Y,
            big_r,
            0.0,
            360.0,
            10.0,
            false,
            false,
            false,
        );
        cyl.make_nurb(&k).unwrap();
        let fc = Surface::from(cyl);
        let frame = Axis2Placement::new(Vec3::new(0.0, 0.0, r), Vec3::X, Vec3::Y);
        let leader = BSplineCurve::create_circle_segment(
            3,
            &frame,
            big_r + r,
            10.0,
            80.0,
            NurbCircleParam::Quadratic,
        )
        .unwrap();
        let ln = NurbsCurve::of(&leader).unwrap();
        let (np, nc) = (nurbs(&k, &fp), nurbs(&k, &fc));
        let faces = [&fp, &fc];
        let lpt = |s: f64| leader.evaluate_point(s).unwrap();
        let foot_c = |s: f64| {
            let l = lpt(s);
            let q = big_r / (big_r + r);
            Vec3::new(l.x * q, l.y * q, r)
        };
        let (cu, cv) = nearest_uv(&nc, foot_c(0.41));
        let pc = nurbs_partials(
            &nc,
            span(&nc.u, nc.p, nc.nu, cu),
            span(&nc.v, nc.q, nc.nv, cv),
            cu,
            cv,
            1,
        );
        let nrm = vec3(pc.at(1, 0)).cross(vec3(pc.at(0, 1)));
        let out = foot_c(0.41) - Vec3::new(0.0, 0.0, r);
        let side_c = if nrm.dot(out) > 0.0 { 1.0 } else { -1.0 };
        let (rr, side) = ([r, r], [1.0, side_c]);
        let n = 2;
        let order = 4 + TAYLOR;
        let solve = |s: f64, tr: Trunc| {
            let l = lpt(s);
            let (u, v) = nearest_uv(&nc, foot_c(s));
            super::super::station::gn_solve_station(
                &k,
                faces,
                &leader,
                s,
                [l.x, l.y, u, v],
                rr,
                side,
                tr,
                1e-10,
            )
        };
        let point = Trunc::new(0, 0).unwrap();
        let (sa, sb) = (0.4, 0.42);
        let (a, b) = (solve(sa, point).unwrap(), solve(sb, point).unwrap());
        let e = gn_enclose(&k, [&np, &nc], &ln, &a, &b, rr, side, n, order, None, None)
            .unwrap()
            .expect("proved over the piece");
        // the floating solve's jets go as far as the leader's evaluation does (a rational
        // circle's derivatives are evaluated to a fixed order): every order it reaches
        let top = (0..=order)
            .rev()
            .find(|&o| solve(sa, Trunc::new(o, n - 1).unwrap()).is_ok())
            .unwrap();
        assert!(top >= 3, "{top}");
        let jets = Trunc::new(top, n - 1).unwrap();
        let mut judged = 0;
        for i in 0..=200 {
            let s = sa + (sb - sa) * f64::from(i) / 200.0;
            let st = solve(s, jets).unwrap();
            for (xs, xe) in st.x.iter().zip(&e.x) {
                for o in 0..=top {
                    for kk in 0..n {
                        let (x, iv) = (xs.c[o][kk], xe.c[o][kk]);
                        // the floating solve's own error (its residual within 1e-10)
                        let slack = 1e-8 * (1.0 + x.abs());
                        assert!(
                            iv.lo - slack <= x && x <= iv.hi + slack,
                            "s {s}: c[{o}][{kk}] {x:e} outside [{:e}, {:e}]",
                            iv.lo,
                            iv.hi
                        );
                        judged += 1;
                    }
                }
            }
        }
        assert_eq!(judged, 201 * 4 * (top + 1) * n);
    }

    #[test]
    fn cylinder_plane_span_bound_is_the_closed_form() {
        let k = Kernel::default();
        let (big_r, r) = (3.0, 1.0);
        let fp = plane(Vec3::ZERO, Vec3::X, Vec3::Y);
        let mut cyl = Cone::new_cylinder_bounded(
            Vec3::new(0.0, 0.0, -2.0),
            Vec3::X,
            Vec3::Y,
            big_r,
            0.0,
            360.0,
            10.0,
            false,
            false,
            false,
        );
        cyl.make_nurb(&k).unwrap();
        let fc = Surface::from(cyl);
        let frame = Axis2Placement::new(Vec3::new(0.0, 0.0, r), Vec3::X, Vec3::Y);
        let leader = BSplineCurve::create_circle_segment(
            3,
            &frame,
            big_r + r,
            10.0,
            80.0,
            NurbCircleParam::Quadratic,
        )
        .unwrap();
        let ln = NurbsCurve::of(&leader).unwrap();
        let (np, nc) = (nurbs(&k, &fp), nurbs(&k, &fc));
        let faces = [&fp, &fc];
        // the sides: the plane's normal is +z, towards the ball; the cylinder's by its net
        let lpt = |s: f64| leader.evaluate_point(s).unwrap();
        let foot_c = |s: f64| {
            let l = lpt(s);
            let q = big_r / (big_r + r);
            Vec3::new(l.x * q, l.y * q, r)
        };
        let (cu, cv) = nearest_uv(&nc, foot_c(0.45));
        let pc = nurbs_partials(
            &nc,
            span(&nc.u, nc.p, nc.nu, cu),
            span(&nc.v, nc.q, nc.nv, cv),
            cu,
            cv,
            1,
        );
        let nrm = vec3(pc.at(1, 0)).cross(vec3(pc.at(0, 1)));
        let out = foot_c(0.45) - Vec3::new(0.0, 0.0, r);
        let side_c = if nrm.dot(out) > 0.0 { 1.0 } else { -1.0 };
        let (rr, side) = ([r, r], [1.0, side_c]);
        let st = |s: f64| {
            let l = lpt(s);
            let (u, v) = nearest_uv(&nc, foot_c(s));
            station(&k, faces, &leader, s, [l.x, l.y, u, v], rr, side)
        };
        let (sa, sb) = (0.4, 0.42);
        let (a, b) = (st(sa), st(sb));
        // the stations are the closed form's
        let fa = vec3(V3 {
            x: a.f[1].a[0].c[0][0],
            y: a.f[1].a[1].c[0][0],
            z: a.f[1].a[2].c[0][0],
        });
        assert!((fa - foot_c(sa)).length() < 1e-9);
        assert!((a.x[0].c[0][0] - lpt(sa).x).abs() < 1e-9);

        // L'''' over the span, sampled
        let (mut l4, mut l4x, mut l4y) = (0.0_f64, 0.0_f64, 0.0_f64);
        for i in 0..=200 {
            let s = sa + (sb - sa) * f64::from(i) / 200.0;
            let d = leader.evaluate(s, 4, true, false).unwrap();
            let d4 = d[4];
            assert!(d4.z.abs() < 1e-9);
            l4 = l4.max(Vec3::new(d4.x, d4.y, 0.0).length());
            l4x = l4x.max(d4.x.abs());
            l4y = l4y.max(d4.y.abs());
        }
        assert!(l4 > 1.0, "{l4}");
        let n = 2;
        // at the span's middle the jets' fourth derivatives are enclosed on one point: they
        // hold the closed form's, `(4! c[4][k])`
        let sm = 0.5 * (sa + sb);
        let ms = st(sm);
        let em = gn_enclose(
            &k,
            [&np, &nc],
            &ln,
            &ms,
            &ms,
            rr,
            side,
            n,
            4 + TAYLOR - 1,
            None,
            None,
        )
        .unwrap()
        .expect("proved at a point");
        let dm = leader.evaluate(sm, 4, true, false).unwrap()[4];
        let holds = |i: Ivl, x: f64| {
            let j = Ivl::from(24.0) * i;
            j.lo - 1e-9 <= x && x <= j.hi + 1e-9 && j.hi - j.lo < 1e-2
        };
        let (qp, qc) = (r / (big_r + r), big_r / (big_r + r));
        for (c, l) in [(0, dm.x), (1, dm.y), (2, 0.0)] {
            assert!(holds(em.f[0].a[c].c[4][0], l), "c10 {c}");
            assert!(holds(em.f[0].a[c].c[4][1], qp * l), "c11 {c}");
            assert!(holds(em.f[1].a[c].c[4][0], qc * l), "c20 {c}");
            assert!(holds(em.f[1].a[c].c[4][1], 0.0), "c21 {c}");
            assert!(holds(em.f[0].a[c].c[4][2], 0.0) && holds(em.f[1].a[c].c[4][2], 0.0));
        }
        // the plane's (u, v) is the foot's (x, y)
        assert!(holds(em.x[0].c[4][0], dm.x) && holds(em.x[1].c[4][0], dm.y));
        let (m4, uv4, ..) =
            gn_fourth_over(&k, [&np, &nc], &ln, faces, &leader, &a, &b, rr, side, n).unwrap();
        let want = [
            [l4, r / (big_r + r) * l4, 0.0],
            [big_r / (big_r + r) * l4, 0.0, 0.0],
        ];
        for f in 0..2 {
            for kk in 0..=n {
                let (got, w) = (m4[f][kk], want[f][kk]);
                assert!(got.is_finite() && w <= got, "{f} {kk} {got} {w}");
            }
        }
        let wuv = l4x + l4y;
        assert!(wuv <= uv4[0] && uv4[0].is_finite(), "{} {wuv}", uv4[0]);
        assert!(uv4[1].is_finite());

        let h = sb - sa;
        let target = 1e-3;
        let bound = gn_certify_span(
            &k,
            [&np, &nc],
            &ln,
            faces,
            &leader,
            &a,
            &b,
            rr,
            side,
            n,
            target,
            None,
            None,
            None,
        )
        .unwrap();
        let jets = h * h * h * h / 384.0 * (want[0][0] + want[0][1]);
        assert!(bound.is_finite() && bound < target, "{bound}");
        assert!(
            bound >= jets && bound >= h * h * h * h / 384.0 * wuv,
            "{bound} {jets}"
        );
        // below the target at level 0: the bound is that level's, the pieces' maximum
        let lvl0 = h * h * h * h / 384.0
            * (m4[0][0] + m4[0][1] + m4[0][2])
                .max(m4[1][0] + m4[1][1] + m4[1][2])
                .max(uv4[0])
                .max(uv4[1]);
        assert!((bound - lvl0).abs() <= 1e-9 * lvl0, "{bound} {lvl0}");

        // a span five times as long: one enclosure over it fails Krawczyk's test, the
        // pieces prove it, and the bound still holds the closed form's
        let (lb, hl) = (st(0.5), 0.1);
        let mut l4l = 0.0_f64;
        for i in 0..=500 {
            let d = leader
                .evaluate(sa + hl * f64::from(i) / 500.0, 4, true, false)
                .unwrap();
            l4l = l4l.max(Vec3::new(d[4].x, d[4].y, 0.0).length());
        }
        let one = gn_enclose(
            &k,
            [&np, &nc],
            &ln,
            &a,
            &lb,
            rr,
            side,
            n,
            4 + TAYLOR,
            None,
            None,
        )
        .unwrap();
        assert!(one.is_none());
        let long = gn_certify_span(
            &k,
            [&np, &nc],
            &ln,
            faces,
            &leader,
            &a,
            &lb,
            rr,
            side,
            n,
            target,
            None,
            None,
            None,
        )
        .unwrap();
        let jl = hl * hl * hl * hl / 384.0 * (1.0 + r / (big_r + r)) * l4l;
        assert!(
            long.is_finite() && long < target && long >= jl,
            "{long} {jl}"
        );

        // the pieces worked out beside each other ([`PiecesAhead`]) give the bound, bit for
        // bit, and the work a kernel that works every piece itself counts (one whose cancel
        // token counts its polls declines the workers, [`crate::beside::declines`])
        let certify = |k: &Kernel| {
            let _ = k.work_counters.take_counted();
            let bound = gn_certify_span(
                k,
                [&np, &nc],
                &ln,
                faces,
                &leader,
                &a,
                &lb,
                rr,
                side,
                n,
                target,
                None,
                None,
                None,
            )
            .unwrap();
            (
                bound.to_bits(),
                format!("{:?}", k.work_counters.take_counted()),
            )
        };
        let mut alone = Kernel::default();
        alone.set_cancel_token(crate::kernel::CancelToken::after_polls(u64::MAX));
        assert!(crate::beside::declines(&alone));
        let one_by_one = certify(&alone);
        assert_eq!(one_by_one.0, long.to_bits());
        assert_eq!(certify(&k), one_by_one);
    }

    use crate::nurbs::b_spline_curve::{BSplineCurveForm, CanonicalData, KnotType};

    /// A fixed-seed generator in `[0, 1)`.
    fn rng(seed: u64) -> impl FnMut() -> f64 {
        let mut s = seed;
        move || {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            (s >> 11) as f64 / (1_u64 << 53) as f64
        }
    }

    /// The quadratic Bezier curve on `[0, 1]` with control points `c`.
    fn bezier2(c: [Vec3; 3]) -> BSplineCurve {
        BSplineCurve::create_canonical(&CanonicalData {
            dim: 3,
            degree: 2,
            control_points: &c,
            form: BSplineCurveForm::Unspecified,
            knot_multiplicities: &[3, 3],
            knots: &[0.0, 1.0],
            knot_type: KnotType::Unspecified,
            weights: None,
            trim: None,
        })
        .unwrap()
    }

    /// The faces, their nets, the leader and the radius law a piece's arc terms are taken
    /// on, and the feet's seed at s.
    struct ArcCase {
        faces: [Surface; 2],
        nets: [Nurbs; 2],
        leader: BSplineCurve,
        law: Option<BSplineCurve>,
        r: [f64; 2],
        side: [f64; 2],
        seed: Box<dyn Fn(f64) -> [f64; 4]>,
    }

    impl ArcCase {
        /// The wedge of the plane z = 0 and the plane through the x axis at `phi` from it
        /// (towards (0, cos phi, sin phi)), the ball between them of radius r(s), the
        /// quadratic Bezier law `r` over x = 10 s, s in `[0, 1]`: its centre
        /// `r(s) / sin(phi / 2)` along the bisector, the quadratic Bezier with the same
        /// control radii, is the leader. A constant `r` is no law.
        fn wedge(k: &Kernel, phi: f64, r: [f64; 3]) -> Self {
            let len = 10.0;
            let (cp, sp) = (det::cos(phi), det::sin(phi));
            let f1 = plane(Vec3::ZERO, Vec3::X, Vec3::Y);
            let f2 = plane(Vec3::ZERO, Vec3::X, Vec3::new(0.0, cp, sp));
            let (bc, bs) = (det::cos(0.5 * phi), det::sin(0.5 * phi));
            let ctrl = |i: usize| {
                let rho = r[i] / bs;
                Vec3::new(len * i as f64 / 2.0, rho * bc, rho * bs)
            };
            let leader = bezier2([ctrl(0), ctrl(1), ctrl(2)]);
            let constant = r[0] == r[1] && r[1] == r[2];
            let law = (!constant).then(|| bezier2([0, 1, 2].map(|i| Vec3::new(r[i], 0.0, 0.0))));
            let lc = leader.clone();
            // the feet: the centre's projections, (x, rho cos(phi / 2)) on both planes
            let seed = Box::new(move |s: f64| {
                let p = lc.evaluate_point(s).unwrap();
                let v = p.y * cp + p.z * sp;
                [p.x, p.y, p.x, v]
            });
            Self {
                nets: [nurbs(k, &f1), nurbs(k, &f2)],
                faces: [f1, f2],
                leader,
                law,
                r: [r[0], r[0]],
                // the second plane's normal (0, -sin phi, cos phi) points away from the ball
                side: [1.0, -1.0],
                seed,
            }
        }

        /// The cylinder of radius 3 about z standing on the plane z = 0, the ball of radius
        /// 1 outside it, its centre line the circle of radius 4 at height 1 from 10 to 80
        /// degrees (a rational quadratic arc): the feet's motion is curved.
        fn cylinder(k: &Kernel) -> Self {
            let (big_r, r) = (3.0, 1.0);
            let fp = plane(Vec3::ZERO, Vec3::X, Vec3::Y);
            let mut cyl = Cone::new_cylinder_bounded(
                Vec3::new(0.0, 0.0, -2.0),
                Vec3::X,
                Vec3::Y,
                big_r,
                0.0,
                360.0,
                10.0,
                false,
                false,
                false,
            );
            cyl.make_nurb(k).unwrap();
            let fc = Surface::from(cyl);
            let frame = Axis2Placement::new(Vec3::new(0.0, 0.0, r), Vec3::X, Vec3::Y);
            let leader = BSplineCurve::create_circle_segment(
                3,
                &frame,
                big_r + r,
                10.0,
                80.0,
                NurbCircleParam::Quadratic,
            )
            .unwrap();
            let nc = nurbs(k, &fc);
            let lc = leader.clone();
            let foot_c = move |s: f64| {
                let l = lc.evaluate_point(s).unwrap();
                let q = big_r / (big_r + r);
                Vec3::new(l.x * q, l.y * q, r)
            };
            let (cu, cv) = nearest_uv(&nc, foot_c(0.45));
            let pc = nurbs_partials(
                &nc,
                span(&nc.u, nc.p, nc.nu, cu),
                span(&nc.v, nc.q, nc.nv, cv),
                cu,
                cv,
                1,
            );
            let nrm = vec3(pc.at(1, 0)).cross(vec3(pc.at(0, 1)));
            let out = foot_c(0.45) - Vec3::new(0.0, 0.0, r);
            let side_c = if nrm.dot(out) > 0.0 { 1.0 } else { -1.0 };
            let lc = leader.clone();
            let ncs = nc.clone();
            let seed = Box::new(move |s: f64| {
                let l = lc.evaluate_point(s).unwrap();
                let (u, v) = nearest_uv(&ncs, foot_c(s));
                [l.x, l.y, u, v]
            });
            Self {
                nets: [nurbs(k, &fp), nc],
                faces: [fp, fc],
                leader,
                law: None,
                r: [r, r],
                side: [1.0, side_c],
                seed,
            }
        }

        /// The station at s, its series to `order` in s.
        fn station(&self, k: &Kernel, s: f64, order: usize) -> GnStation {
            let law = self.law.as_ref().map(|c| GnLaw::of(c).unwrap());
            let lr = law_series(law.as_ref(), s, order, false).unwrap();
            let [f0, f1] = &self.faces;
            gn_solve_station_counted(
                k,
                [f0, f1],
                &self.leader,
                s,
                (self.seed)(s),
                self.r,
                self.side,
                Trunc::new(order, 0).unwrap(),
                1e-12,
                lr.as_ref(),
            )
            .0
            .unwrap()
        }

        /// A piece's arc terms both ways and the point O they are taken about (the first
        /// station's centre); `None` where the feet over the piece are not enclosed.
        fn terms(&self, k: &Kernel, sa: f64, sb: f64) -> Option<(ArcTermsBoth, [f64; 3])> {
            let law = self.law.as_ref().map(|c| GnLaw::of(c).unwrap());
            let touch = law.is_some();
            let (a, b) = (self.station(k, sa, 0), self.station(k, sb, 0));
            let [f0, f1] = &self.faces;
            let [n0, n1] = &self.nets;
            let ln = NurbsCurve::of(&self.leader).unwrap();
            let (_, series) = gn_fourth_over_series(
                k,
                [n0, n1],
                &ln,
                [f0, f1],
                &self.leader,
                &a,
                &b,
                self.r,
                self.side,
                0,
                law.as_ref(),
                usize::from(touch),
                None,
            )
            .unwrap();
            let ps = series?;
            let o = [0, 1, 2].map(|q| a.v.a[q].c[0][0]);
            let d = Ivl::new(sa, sb) - Ivl::from(ps.mid);
            Some((arc_terms_over(&ps.f, &ps.v, &ps.fm, &ps.vm, d, o, touch), o))
        }

        /// The arc terms at one station, solved in floating point: its jets in point
        /// intervals, so the terms are the rows' values at s to their rounding.
        fn terms_at(&self, k: &Kernel, s: f64, o: [f64; 3]) -> ArcTerms {
            let touch = self.law.is_some();
            let st = self.station(k, s, 4 + usize::from(touch));
            let series = |v: &VSer<f64>, q: usize, up: usize| {
                let mut t = Tay::<Ivl>::zero();
                for i in 0..=TAY {
                    t.set(
                        i,
                        Ivl::from(
                            v.a[q].c[i + up][0] * (if up == 1 { (i + 1) as f64 } else { 1.0 }),
                        ),
                    );
                }
                t
            };
            let rho = [0, 1].map(|f| [0, 1, 2].map(|q| series(&st.f[f], q, 0)));
            let mc = [0, 1, 2].map(|q| series(&st.v, q, 0));
            let dm = touch.then(|| [0, 1, 2].map(|q| series(&st.v, q, 1)));
            arc_terms_of(&rho, mc, dm.as_ref(), o)
        }
    }

    /// The arc's row terms over a piece hold the rows sampled over it, on wide pieces
    /// (fixed seed): at 101 stations solved in floating point, `24 |H_j''''|` and
    /// `24 |W_j''''|` are at most the piece's terms, `W_j` at least its least weight and
    /// `|S - O|` within its `R`. Cases: wedges of two planes at random angles with random
    /// constant, linear and quadratic radius laws (a varying ball: the touch circle), and a
    /// ball rolled between a plane and a cylinder (curved rails); pieces up to 0.6 of the
    /// leader's parameter on the wedges (6 along the edge), up to 0.02 (1.4 degrees) on the
    /// cylinder, where the feet are enclosed no wider. The tighter terms are never looser
    /// than the fork's interval ones, term by term; on the wedges, where the rails and the
    /// centre move together, the interval terms do not prove the rows on most of these
    /// pieces (41 of 42), the Taylor models' do on every one.
    #[test]
    fn arc_terms_hold_their_sampled_rows_on_wide_pieces() {
        let k = Kernel::default();
        let mut next = rng(0x9e37_79b9_7f4a_7c15);
        let (mut judged, mut unenclosed) = (0, 0);
        let (mut old_unproved, mut wedges) = (0, 0);
        for case in 0..48 {
            let (c, wedge) = if case % 8 == 7 {
                (ArcCase::cylinder(&k), false)
            } else {
                let phi = (60.0 + 90.0 * next()).to_radians();
                let r0 = 1.0 + 2.0 * next();
                let r = match case % 3 {
                    0 => [r0; 3],
                    1 => {
                        let r1 = 1.0 + 2.0 * next();
                        [r0, 0.5 * (r0 + r1), r1]
                    }
                    _ => [r0, 1.0 + 2.0 * next(), 1.0 + 2.0 * next()],
                };
                (ArcCase::wedge(&k, phi, r), true)
            };
            // a cylinder's pieces as wide as its feet are enclosed over (their enclosure,
            // not the arc's terms, limits that face: 0.05 of the leader is not enclosed)
            let width = if wedge {
                0.05 + 0.55 * next()
            } else {
                0.005 + 0.015 * next()
            };
            let sa = next() * (1.0 - width);
            let sb = sa + width;
            let Some((both, o)) = c.terms(&k, sa, sb) else {
                // the feet over the piece not enclosed: no row terms to compare
                eprintln!("case {case} (wedge {wedge}): [{sa}, {sb}] not enclosed");
                unenclosed += 1;
                continue;
            };
            let (t, old) = (both.tight, both.old);
            // never looser (a NaN term of the interval series is no bound)
            let upper = |a: f64, b: f64| a <= b || b.is_nan();
            for j in 0..3 {
                assert!(
                    upper(t.x[j], old.x[j]) && upper(t.y[j], old.y[j]),
                    "{case}: {t:?} {old:?}"
                );
                assert!(
                    upper(old.w_lo[j], t.w_lo[j]) || old.w_lo[j].is_nan(),
                    "{case}: {t:?} {old:?}"
                );
            }
            assert!(upper(t.r, old.r), "{case}");
            let proved = t.fold(&mut GnRowTerms {
                x: vec![0.0; 3],
                y: vec![0.0; 3],
                w_lo: vec![f64::INFINITY; 3],
                r: 0.0,
                w: [f64::INFINITY, f64::NEG_INFINITY],
            });
            if wedge {
                wedges += 1;
                assert!(proved, "{case}: [{sa}, {sb}] {t:?}");
                let old_proved = old.x.iter().chain(&old.y).all(|v| v.is_finite())
                    && old.w_lo.iter().all(|&w| w > 0.0);
                if !old_proved {
                    old_unproved += 1;
                }
            }
            if !proved {
                continue;
            }
            for i in 0..=100 {
                let s = sa + (sb - sa) * f64::from(i) / 100.0;
                let at = c.terms_at(&k, s, o);
                // the floating solve's own error (its residual within 1e-12)
                let slack = |v: f64| 1e-8 * (1.0 + v.abs());
                for j in 0..3 {
                    assert!(
                        at.x[j] <= t.x[j] + slack(at.x[j]),
                        "{case} s {s}: x {at:?} {t:?}"
                    );
                    assert!(
                        at.y[j] <= t.y[j] + slack(at.y[j]),
                        "{case} s {s}: y {at:?} {t:?}"
                    );
                    assert!(
                        at.w_lo[j] >= t.w_lo[j] - slack(at.w_lo[j]),
                        "{case} s {s}: w {at:?} {t:?}"
                    );
                }
                assert!(at.r <= t.r + slack(at.r), "{case} s {s}: r {at:?} {t:?}");
                judged += 1;
            }
        }
        eprintln!(
            "{judged} samples, {unenclosed} pieces not enclosed, {old_unproved} of {wedges} wedges unproved by the interval terms"
        );
        assert_eq!(unenclosed, 0);
        assert_eq!(judged, 48 * 101);
        assert!(2 * old_unproved > wedges, "{old_unproved} of {wedges}");
    }

    /// Whether every coordinate of `p` lies in `e`'s, to a rounding slack.
    fn holds(e: V3<Ivl>, p: Vec3) -> bool {
        [(e.x, p.x), (e.y, p.y), (e.z, p.z)].iter().all(|&(i, c)| {
            let slack = 1e-12 * (1.0 + c.abs());
            i.lo - slack <= c && c <= i.hi + slack
        })
    }

    /// #14284: a plane continues past its net's ends in both directions, and its feet's box
    /// there holds the plane's own point `O + u X + v Y` and partials `X`, `Y`, 0; on the
    /// domain the box is `nurbs_partials_over_box`'s.
    #[test]
    fn a_plane_s_box_past_its_ends_is_the_plane() {
        let k = Kernel::default();
        let o = Vec3::new(1.0, 2.0, 3.0);
        let fp = plane(o, Vec3::X, Vec3::Y);
        let ends = EndContinuation::of(&fp);
        assert_eq!(
            ends,
            EndContinuation {
                u: true,
                v: true,
                apex: None
            }
        );
        let n = nurbs(&k, &fp);
        // on the domain: the same enclosure
        let inside =
            nurbs_partials_over_box_ending(&n, ends, 1.0, 2.0, -3.0, -1.0, 2, FEET_BOX_CONTINUITY)
                .unwrap();
        let plain =
            nurbs_partials_over_box(&n, 1.0, 2.0, -3.0, -1.0, 2, FEET_BOX_CONTINUITY).unwrap();
        assert_eq!(inside, plain);
        // past the u end and below the v start (the domain is [-10, 10] in both)
        let (ua, ub, va, vb) = (9.5, 12.0, -11.0, -9.8);
        let e = nurbs_partials_over_box_ending(&n, ends, ua, ub, va, vb, 2, FEET_BOX_CONTINUITY)
            .unwrap();
        for u in [ua, 10.0, 11.0, ub] {
            for v in [va, -10.0, vb] {
                let p = o + Vec3::X * u + Vec3::Y * v;
                assert!(
                    holds(e.at(0, 0), p),
                    "({u}, {v}): {p:?} not in {:?}",
                    e.at(0, 0)
                );
            }
        }
        assert!(holds(e.at(1, 0), Vec3::X) && holds(e.at(0, 1), Vec3::Y));
        for (a, b) in [(2, 0), (1, 1), (0, 2)] {
            assert!(
                holds(e.at(a, b), Vec3::ZERO),
                "P[{a}][{b}]: {:?}",
                e.at(a, b)
            );
        }
    }

    /// #14284: a cylinder continues past its net's ends only along its axis, where its feet's
    /// box holds the cylinder's own line `P(u, v_e) + (v - v_e) h Z` (its height `h` per unit
    /// of v); past a u end it is refused by name, and so is any end of a support whose kind
    /// is not a line (no continuation asked).
    #[test]
    fn a_cylinder_s_box_continues_along_its_axis_only() {
        let k = Kernel::default();
        let height = 10.0;
        let mut cyl = Cone::new_cylinder_bounded(
            Vec3::new(0.0, 0.0, -2.0),
            Vec3::X,
            Vec3::Y,
            3.0,
            0.0,
            360.0,
            height,
            false,
            false,
            false,
        );
        cyl.make_nurb(&k).unwrap();
        let fc = Surface::from(cyl);
        let ends = EndContinuation::of(&fc);
        assert_eq!(
            ends,
            EndContinuation {
                u: false,
                v: true,
                apex: None
            }
        );
        let n = nurbs(&k, &fc);
        assert_eq!(n.q, 1, "the cylinder's net is of degree 1 along its axis");
        let (u0, u1) = (knot(&n.u, n.p as isize), knot(&n.u, n.nu as isize));
        let (v0, v1) = (knot(&n.v, n.q as isize), knot(&n.v, n.nv as isize));
        let rate = height / (v1 - v0);
        for u in [u0 + 0.3 * (u1 - u0), u0 + 0.7 * (u1 - u0)] {
            let (va, vb) = (v1 - 0.5 * (v1 - v0), v1 + 0.2 * (v1 - v0));
            let e = nurbs_partials_over_box_ending(&n, ends, u, u, va, vb, 1, FEET_BOX_CONTINUITY)
                .unwrap();
            let edge = fc.evaluate_point(&k, Vec2::new(u, v1)).unwrap();
            for v in [va, v1, 0.5 * (v1 + vb), vb] {
                // on the domain the face itself, past it the cylinder's line through its edge
                let p = if v <= v1 {
                    fc.evaluate_point(&k, Vec2::new(u, v)).unwrap()
                } else {
                    edge + Vec3::Z * ((v - v1) * rate)
                };
                assert!(
                    holds(e.at(0, 0), p),
                    "({u}, {v}): {p:?} not in {:?}",
                    e.at(0, 0)
                );
            }
            assert!(holds(e.at(0, 1), Vec3::Z * rate), "{:?}", e.at(0, 1));
        }
        // past a u end: no continuation there
        let past_u = nurbs_partials_over_box_ending(
            &n,
            ends,
            u1 - 0.1,
            u1 + 0.1,
            v0,
            v1,
            1,
            FEET_BOX_CONTINUITY,
        );
        assert!(
            matches!(past_u, Err(SolidError::Unsupported { reason, .. }) if reason == FOOT_PAST_END),
            "{past_u:?}"
        );
        // a support whose kind continues nothing
        let none = nurbs_partials_over_box_ending(
            &n,
            EndContinuation::default(),
            u0,
            u0,
            v1,
            v1 + 0.1,
            1,
            FEET_BOX_CONTINUITY,
        );
        assert!(
            matches!(none, Err(SolidError::Unsupported { reason, .. }) if reason == FOOT_PAST_END),
            "{none:?}"
        );
    }

    /// #14284: of the failed evaluations inside the certificate, only a foot past its face's
    /// domain end (named, with its piece and box) is passed on by `gn_try!`; any other still
    /// proves nothing.
    #[test]
    fn only_a_foot_past_its_end_passes_gn_try() {
        fn through(e: SolidError) -> Result<Option<()>> {
            let () = gn_try!(Err::<(), SolidError>(e), None);
            Ok(Some(()))
        }
        let k = Kernel::default();
        let n = nurbs(&k, &plane(Vec3::ZERO, Vec3::X, Vec3::Y));
        let raw = SolidError::Unsupported {
            operation: OP,
            reason: FOOT_PAST_END,
        };
        let named = name_foot_past_end(raw, 1, Ivl::new(2.0, 3.0), [[11.0, 12.0], [0.0, 1.0]], &n);
        assert!(is_foot_past_domain_end(&named), "{named:?}");
        let text = named.to_string();
        assert!(
            text.contains("a foot past its face's domain end") && text.contains("support 1"),
            "{text}"
        );
        assert!(matches!(through(named), Err(e) if is_foot_past_domain_end(&e)));
        let other = SolidError::Unsupported {
            operation: OP,
            reason: "a box crosses a knot line where the face or curve is not continuous enough",
        };
        assert!(matches!(through(other), Ok(None)));
        assert!(matches!(through(SolidError::sm_err(OP)), Ok(None)));
    }

    /// #14284, the two planes of `two_plane_span_bound_is_zero` at a square corner, the ball
    /// of radius r on their edge along y, enclosed over a span whose feet run past the planes'
    /// domain end (y = 10, here L s for s in [0.8, 0.9] with L = 12): with both supports
    /// planes, the feet are proved on the planes continued and hold their closed form
    /// (`(r, L s)` and `(L s, r)`); with the second support a plain B-spline (the same net,
    /// not a definition's form, which continues nothing) the span is refused by
    /// `FootPastDomainEnd`, naming that support and the piece, and nothing is certified.
    #[test]
    fn a_foot_past_a_free_form_end_is_refused_and_a_plane_s_is_proved() {
        let k = Kernel::default();
        let f1 = plane(Vec3::ZERO, Vec3::X, Vec3::Y);
        let f2 = plane(Vec3::ZERO, Vec3::Y, Vec3::Z);
        let free = Surface::from(as_b_spline(&k, &f2).unwrap().unwrap().into_owned());
        assert_eq!(EndContinuation::of(&free), EndContinuation::default());
        let (r, len) = (2.0, 12.0);
        let leader =
            BSplineCurve::create_line_segment(3, Vec3::new(r, 0.0, r), Vec3::new(r, len, r))
                .unwrap();
        let ln = NurbsCurve::of(&leader).unwrap();
        let (n1, n2) = (nurbs(&k, &f1), nurbs(&k, &f2));
        let (rr, side) = ([r, r], [1.0, 1.0]);
        let (sa, sb) = (0.8, 0.9);
        let a = station(
            &k,
            [&f1, &f2],
            &leader,
            sa,
            [r, len * sa, len * sa, r],
            rr,
            side,
        );
        let b = station(
            &k,
            [&f1, &f2],
            &leader,
            sb,
            [r, len * sb, len * sb, r],
            rr,
            side,
        );
        let at = SpanAt {
            s: Ivl::new(sa, sb),
            xa: core::array::from_fn(|c| a.x[c].at(0, 0)),
            xb: core::array::from_fn(|c| b.x[c].at(0, 0)),
            ku: [0; 2],
            kv: [0; 2],
            leader: None,
            piecewise: true,
        };
        let enclose =
            |ends| gn_enclose_over(&k, [&n1, &n2], &ln, &at, rr, side, 0, 2, None, None, ends);
        // two planes: proved past the end, the closed form held
        let e = enclose([EndContinuation::of(&f1), EndContinuation::of(&f2)])
            .unwrap()
            .expect("proved");
        for (q, exact) in [(0, r), (3, r)] {
            assert!(contains(e.x[q].c[0][0], exact), "{q}: {:?}", e.x[q].c[0][0]);
        }
        for q in [1, 2] {
            let x = e.x[q].c[0][0];
            assert!(
                x.lo <= len * sa && len * sb <= x.hi && x.hi > 10.0,
                "{q} {x:?}"
            );
            assert!(contains(e.x[q].c[1][0], len), "{q}");
        }
        // the second support free-form: refused by name, nothing proved
        let refused = enclose([EndContinuation::of(&f1), EndContinuation::of(&free)]);
        let Err(SolidError::Failed(f)) = &refused else {
            panic!("{refused:?}")
        };
        let crate::error::Reason::FootPastDomainEnd {
            support, s, domain, ..
        } = &f.reason
        else {
            panic!("{f:?}")
        };
        assert_eq!((*support, *s), (1, [sa, sb]));
        assert_eq!(domain[0], [-10.0, 10.0]);
        // and without the ends asked, as every caller but a definition's supports
        let plain = enclose([EndContinuation::default(); 2]);
        assert!(
            matches!(&plain, Err(e) if is_foot_past_domain_end(e)),
            "{plain:?}"
        );
    }

    /// A ball rolled outside a curved face standing on the plane through `o` (normal z):
    /// a cylinder of radius `big_r` about the vertical through `o`, or a sphere of radius
    /// `big_r` resting on the plane there. The ball's centre line is a circle about that
    /// vertical at height r (a rational quadratic arc from `deg[0]` to `deg[1]`), and the
    /// feet are in closed form: on the plane below the centre, on the curved face along
    /// the line from the axis (cylinder) or the sphere's centre to it. Returns the faces,
    /// their nets, the leader, the sides and the closed-form feet's points.
    #[allow(clippy::type_complexity)]
    fn rolled_ball(
        k: &Kernel,
        sphere: bool,
        o: Vec3,
        big_r: f64,
        r: f64,
        deg: [f64; 2],
    ) -> (
        [Surface; 2],
        [Nurbs; 2],
        BSplineCurve,
        [f64; 2],
        Box<dyn Fn(f64) -> [Vec3; 2]>,
    ) {
        use crate::surface::sphere::{Sphere, SphereOptions};
        let fp = plane(o, Vec3::X, Vec3::Y);
        let (fc, rho, centre) = if sphere {
            let c = o + Vec3::new(0.0, 0.0, big_r);
            let mut sp = Sphere::new(
                k,
                c,
                Vec3::X,
                Vec3::Y,
                Extent2d::from_bounds(deg[0] - 10.0, -85.0, deg[1] + 10.0, 20.0),
                big_r,
                SphereOptions::default(),
            )
            .unwrap();
            sp.make_nurb(k).unwrap();
            (Surface::from(sp), 2.0 * (big_r * r).sqrt(), c)
        } else {
            let mut cyl = Cone::new_cylinder_bounded(
                o + Vec3::new(0.0, 0.0, -2.0),
                Vec3::X,
                Vec3::Y,
                big_r,
                0.0,
                360.0,
                10.0,
                false,
                false,
                false,
            );
            cyl.make_nurb(k).unwrap();
            (Surface::from(cyl), big_r + r, o)
        };
        let frame = Axis2Placement::new(o + Vec3::new(0.0, 0.0, r), Vec3::X, Vec3::Y);
        let leader = BSplineCurve::create_circle_segment(
            3,
            &frame,
            rho,
            deg[0],
            deg[1],
            NurbCircleParam::Quadratic,
        )
        .unwrap();
        let lc = leader.clone();
        let feet = move |s: f64| {
            let l = lc.evaluate_point(s).unwrap();
            let on_plane = Vec3::new(l.x, l.y, o.z);
            let on_face = if sphere {
                let d = l - centre;
                centre + d * (big_r / d.length())
            } else {
                let d = Vec3::new(l.x - o.x, l.y - o.y, 0.0);
                Vec3::new(o.x, o.y, l.z) + d * (big_r / d.length())
            };
            [on_plane, on_face]
        };
        let nc = nurbs(k, &fc);
        let [_, fm] = feet(0.5);
        let (cu, cv) = nearest_uv(&nc, fm);
        let pc = nurbs_partials(
            &nc,
            span(&nc.u, nc.p, nc.nu, cu),
            span(&nc.v, nc.q, nc.nv, cv),
            cu,
            cv,
            1,
        );
        let nrm = vec3(pc.at(1, 0)).cross(vec3(pc.at(0, 1)));
        let out = leader.evaluate_point(0.5).unwrap() - fm;
        let side_c = if nrm.dot(out) > 0.0 { 1.0 } else { -1.0 };
        (
            [fp.clone(), fc.clone()],
            [nurbs(k, &fp), nc],
            leader,
            [1.0, side_c],
            Box::new(feet),
        )
    }

    /// The feet's Taylor models over a piece (`super::feet_tm::gn_enclose_tm`) hold every
    /// station sampled over it, on curved faces far from the origin (fixed seed): balls
    /// rolled between a plane and a rational cylinder or sphere (doubly curved), each
    /// moved up to 60 from the origin, on pieces of 0.0003 to 0.25 of the leader (an arc of
    /// up to 80 degrees), the arc's order (n = 0) and a G2 section's (n = 2). At 101 stations
    /// solved in floating point along each piece, the feet's parameters and their Taylor
    /// coefficients in s and eps (and for n = 0 the feet's points and the ball's centre)
    /// lie in the models' ranges. The models are proved on every piece; the interval
    /// enclosure fails on many of them, and where it holds, its top coefficients (order 6,
    /// the Hermite remainder's) are orders of magnitude wider.
    #[test]
    fn feet_taylor_models_hold_every_sampled_station_on_curved_faces() {
        // The certificate used over half a megabyte in a single frame, before its
        // station solver and incremental workspace. Exercise the same path with
        // synthetic curved supports on the stack available to a Windows main thread.
        std::thread::Builder::new()
            .stack_size(1 << 20)
            .spawn(check_feet_taylor_models_on_curved_faces)
            .unwrap()
            .join()
            .unwrap();
    }

    fn check_feet_taylor_models_on_curved_faces() {
        let k = Kernel::default();
        let mut next = rng(0x5bd1_e995_a3c6_4f2b);
        let order = 4 + TAYLOR;
        let (mut judged, mut old_failed, mut cases) = (0, 0, 0);
        let mut ratios = Vec::new();
        for case in 0..24 {
            let sphere = case % 2 == 1;
            let n = if case % 4 < 2 { 0 } else { 2 };
            let o = Vec3::new(
                120.0 * next() - 60.0,
                120.0 * next() - 60.0,
                40.0 * next() - 20.0,
            );
            let big_r = 2.0 + 3.0 * next();
            let r = 0.4 + 1.1 * next();
            let d0 = 10.0 + 10.0 * next();
            let deg = [d0, d0 + 50.0 + 30.0 * next()];
            let (faces, nets, leader, side, feet) = rolled_ball(&k, sphere, o, big_r, r, deg);
            let [f0, f1] = &faces;
            let [n0, n1] = &nets;
            let ln = NurbsCurve::of(&leader).unwrap();
            assert_eq!(ln.u.len(), 6, "one quadratic arc: {:?}", ln.u);
            let rr = [r, r];
            // every third piece narrow, where the interval enclosure holds too
            let width = if case % 3 == 0 {
                0.0003 + 0.0012 * next()
            } else {
                0.02 + 0.23 * next()
            };
            let sa = next() * (1.0 - width);
            let sb = sa + width;
            let seed_at = |s: f64| {
                let [fp, fc] = feet(s);
                let (pu, pv) = nearest_uv(n0, fp);
                let (u, v) = nearest_uv(n1, fc);
                [pu, pv, u, v]
            };
            let solve = |s: f64, seed: [f64; 4], tr: Trunc| {
                super::super::station::gn_solve_station(
                    &k,
                    [f0, f1],
                    &leader,
                    s,
                    seed,
                    rr,
                    side,
                    tr,
                    1e-12,
                )
            };
            let point = Trunc::new(0, 0).unwrap();
            let x_of = |st: &GnStation| [0, 1, 2, 3].map(|c| st.x[c].c[0][0]);
            let a = solve(sa, seed_at(sa), point).unwrap();
            let b = solve(sb, seed_at(sb), point).unwrap();
            let m = 0.5 * (sa + sb);
            let smid = solve(m, seed_at(m), point).unwrap();
            let e4 = gn_enclose(
                &k,
                [n0, n1],
                &ln,
                &smid,
                &smid,
                rr,
                side,
                n,
                order - 1,
                None,
                None,
            )
            .unwrap()
            .expect("the middle's point enclosure");
            let at = span_at([n0, n1], &a, &b);
            let tm = super::super::feet_tm::gn_enclose_tm(
                &k,
                [n0, n1],
                &ln,
                &at,
                rr,
                side,
                n,
                order,
                None,
                m,
                &e4.x,
                [None, None],
            )
            .unwrap()
            .unwrap_or_else(|| panic!("{case}: the models over [{sa}, {sb}] not proved"));
            cases += 1;
            // the fourth terms the piece takes: finite from the models, and where the
            // interval enclosure holds too, met with its terms, never above them
            let (ft, _) = fourth_of(&tm, &e4, sb - sa, n, m);
            let (tm4, tuv4, _, _, tuvf, _) = ft;
            let finite = |v: f64| v.is_finite() && v >= 0.0;
            assert!(
                tuv4.iter().chain(&tuvf).all(|&v| finite(v)),
                "{case}: {ft:?}"
            );
            assert!(tm4.iter().all(|f| f.iter().take(n + 1).all(|&v| finite(v))));
            match gn_enclose(&k, [n0, n1], &ln, &a, &b, rr, side, n, order, None, None).unwrap() {
                Some(old) => {
                    for c in 0..4 {
                        let (wo, wt) = (old.x[c].c[order][0].mag(), tm.x[c].c[order][0].mag());
                        if wt > 0.0 {
                            ratios.push(wo / wt);
                        }
                    }
                    let (fo, _) = fourth_of(&old, &e4, sb - sa, n, m);
                    let met = meet_fourth(&fo, &ft);
                    let (om4, ouv4, om4_lo, ouv4_lo, ouvf, ouvf_lo) = fo;
                    let (mm4, muv4, mm4_lo, muv4_lo, muvf, muvf_lo) = met;
                    let upper = om4.iter().flatten().zip(mm4.iter().flatten());
                    let upper = upper
                        .chain(ouv4.iter().zip(&muv4))
                        .chain(ouvf.iter().zip(&muvf));
                    for (&o, &t) in upper {
                        assert!(
                            t <= o || o.is_nan(),
                            "{case}: met {t:e} over the interval {o:e}"
                        );
                    }
                    // the least values are the middle's, both ways
                    assert_eq!((om4_lo, ouv4_lo, ouvf_lo), (mm4_lo, muv4_lo, muvf_lo));
                }
                None => old_failed += 1,
            }
            // the floating solve's jets go as far as the leader's evaluation does
            let kk_max = n.saturating_sub(1);
            let top = (0..=order)
                .rev()
                .find(|&o| solve(sa, x_of(&a), Trunc::new(o, kk_max).unwrap()).is_ok())
                .unwrap();
            assert!(top >= 3, "{top}");
            let jets = Trunc::new(top, kk_max).unwrap();
            let mut seed = x_of(&a);
            for i in 0..=100 {
                let s = sa + (sb - sa) * f64::from(i) / 100.0;
                let st = solve(s, seed, jets).unwrap();
                seed = x_of(&st);
                // the floating solve's own error (its residual within 1e-12)
                let slack = |x: f64| 1e-8 * (1.0 + x.abs());
                let holds = |iv: Ivl, x: f64| iv.lo - slack(x) <= x && x <= iv.hi + slack(x);
                for (q, (xs, xe)) in st.x.iter().zip(&tm.x).enumerate() {
                    for o in 0..=top {
                        for kk in 0..=kk_max {
                            let (x, iv) = (xs.c[o][kk], xe.c[o][kk]);
                            assert!(
                                holds(iv, x),
                                "{case} s {s}: x{q} c[{o}][{kk}] {x:e} outside {iv:?}"
                            );
                            judged += 1;
                        }
                    }
                }
                if n == 0 {
                    let pts = st.f.iter().chain([&st.v]).zip(tm.f.iter().chain([&tm.v]));
                    for (vs, ve) in pts {
                        for (cs, ce) in vs.a.iter().zip(&ve.a) {
                            for o in 0..=top {
                                let (x, iv) = (cs.c[o][0], ce.c[o][0]);
                                assert!(holds(iv, x), "{case} s {s}: point c[{o}] {x:e} {iv:?}");
                                judged += 1;
                            }
                        }
                    }
                }
            }
        }
        ratios.sort_by(f64::total_cmp);
        let median = ratios.get(ratios.len() / 2).copied().unwrap_or(f64::NAN);
        eprintln!(
            "{cases} pieces, {judged} coefficients judged; the interval enclosure failed on \
             {old_failed}, elsewhere its top coefficients {median:e} times the models' (median)"
        );
        assert_eq!(cases, 24);
        assert!(old_failed >= 8, "{old_failed}");
        assert!(ratios.len() >= 4 * 4, "{}", ratios.len());
        assert!(median > 100.0, "{median}");
    }

    /// A ball on a torus's flat rim (#13692): the half torus of radii 1500 and 400 above the
    /// plane z = 0, a ball of radius 56 in the corner between the plane and the inner
    /// wall. Its centre line is the circle of radius `1500 - sqrt(344^2 - 56^2)` at height
    /// 56, the plane's foot its point at z = 0 and the torus's foot `T + 400 (m - T) /
    /// 344` (T the tube's centre beside m). The torus's parameters run a whole turn per
    /// unit, the plane's in millimetres: the feet's Jacobian has columns of about 7000 and
    /// 1 side by side, so `I - Y J`'s plain row sums add millimetres per turn to turns per
    /// turn and are over 1 on every piece, however short (the certificate refused every
    /// piece and the levels ran to 2^6 pieces, each taking the feet's Taylor models). In
    /// the norm that weighs each unknown by its own scale the contraction is far below 1:
    /// the piece is proved, and its feet's enclosure holds the feet solved in floating
    /// point along it.
    #[test]
    fn a_ball_on_a_torus_rim_is_enclosed_in_its_unknowns_own_scales() {
        use crate::surface::torus::{Torus, TorusOptions};
        let k = Kernel::default();
        let (major, minor, r) = (1500.0, 400.0, 56.0);
        let rho = major - crate::geom::vector3d::sqrt((minor - r) * (minor - r) - r * r);
        let fp = Surface::from(Plane::new(
            Vec3::ZERO,
            Vec3::X,
            Vec3::Y,
            Vec2::new(1.0, 1.0),
            &Extent2d::from_bounds(-3000.0, -3000.0, 3000.0, 3000.0),
        ));
        let mut torus = Torus::new(
            &k,
            Vec3::ZERO,
            Vec3::X,
            Vec3::Y,
            Extent2d::from_bounds(0.0, 0.0, 360.0, 360.0),
            major,
            minor,
            TorusOptions::default(),
        )
        .unwrap();
        torus.make_nurb(&k).unwrap();
        let ft = Surface::from(torus);
        let frame = Axis2Placement::new(Vec3::new(0.0, 0.0, r), Vec3::X, Vec3::Y);
        let leader = BSplineCurve::create_circle_segment(
            3,
            &frame,
            rho,
            10.0,
            80.0,
            NurbCircleParam::Quadratic,
        )
        .unwrap();
        let feet = |s: f64| {
            let m = leader.evaluate_point(s).unwrap();
            let radial = Vec3::new(m.x, m.y, 0.0) * (1.0 / det::hypot(m.x, m.y));
            let tube = radial * major;
            [
                Vec3::new(m.x, m.y, 0.0),
                tube + (m - tube) * (minor / (minor - r)),
            ]
        };
        let (n0, n1) = (nurbs(&k, &fp), nurbs(&k, &ft));
        // the torus's parameters run a whole turn per unit, the plane's in millimetres
        let turn = |n: &Nurbs| (n.u[n.u.len() - 1] - n.u[0], n.v[n.v.len() - 1] - n.v[0]);
        assert!(turn(&n1).0 <= 1.0 + 1e-12, "{:?}", turn(&n1));
        assert!(turn(&n0).0 >= 6000.0 - 1e-9, "{:?}", turn(&n0));
        // the sides: the centre off the plane along +z, and off the torus as its normal
        // there says
        let [_, fm] = feet(0.5);
        let (cu, cv) = nearest_uv(&n1, fm);
        let pc = nurbs_partials(
            &n1,
            span(&n1.u, n1.p, n1.nu, cu),
            span(&n1.v, n1.q, n1.nv, cv),
            cu,
            cv,
            1,
        );
        let nrm = vec3(pc.at(1, 0)).cross(vec3(pc.at(0, 1)));
        let out = leader.evaluate_point(0.5).unwrap() - fm;
        let side = [1.0, if nrm.dot(out) > 0.0 { 1.0 } else { -1.0 }];
        let rr = [r, r];
        let faces = [&fp, &ft];
        let station_at = |s: f64| {
            let [a, b] = feet(s);
            let (pu, pv) = nearest_uv(&n0, a);
            let (u, v) = nearest_uv(&n1, b);
            station(&k, faces, &leader, s, [pu, pv, u, v], rr, side)
        };
        let ln = NurbsCurve::of(&leader).unwrap();
        // pieces of the centre line from about 18 mm down to under a millimetre
        for len in [1.0e-2, 1.0e-3, 2.0e-4] {
            let (sa, sb) = (0.5, 0.5 + len);
            let (a, b) = (station_at(sa), station_at(sb));
            let order = 4 + TAYLOR;
            let e = gn_enclose(&k, [&n0, &n1], &ln, &a, &b, rr, side, 1, order, None, None)
                .unwrap()
                .unwrap_or_else(|| panic!("the feet over [{sa}, {sb}] are not proved"));
            // the enclosure holds the feet solved along the piece
            for i in 0..=20 {
                let s = sa + (sb - sa) * f64::from(i) / 20.0;
                let st = station_at(s);
                for (q, (xs, xe)) in st.x.iter().zip(&e.x).enumerate() {
                    let (x, iv) = (xs.at(0, 0), xe.at(0, 0));
                    let slack = 1e-9 * (1.0 + x.abs());
                    assert!(
                        iv.lo - slack <= x && x <= iv.hi + slack,
                        "s {s}: x{q} {x} outside {iv:?}"
                    );
                }
            }
        }
    }

    /// A span whose least values are over the target (not the fork's). A ball of radius 1
    /// rolled round a cylinder of radius 3 standing on a plane, over the middle half of a 70
    /// degree arc of its centre line: the plane's foot is the centre's `(x, y)`, so the
    /// span's bound is at least `h^4 / 384` times the centre line's fourth derivative at
    /// the span's middle, far over a target of `1e-9`, and no level certifies the span.
    /// Asked as [`gn_certify_span`] asks, the levels go on to the first one the interval
    /// enclosures prove, whose bound says so. Asked by a caller that only halves such a
    /// span ([`SpanReuse::over_is_halved`]), they stop at the first piece: no level is
    /// proved, none is kept for the halves, and the verdict is the same.
    #[test]
    fn a_span_over_its_least_values_stops_at_its_first_piece() {
        let k = Kernel::default();
        let (big_r, r) = (3.0, 1.0);
        let (faces, nets, leader, side, feet) =
            rolled_ball(&k, false, Vec3::ZERO, big_r, r, [10.0, 80.0]);
        let [f0, f1] = &faces;
        let [n0, n1] = &nets;
        let ln = NurbsCurve::of(&leader).unwrap();
        let rr = [r, r];
        let station_at = |s: f64| {
            let [fp, fc] = feet(s);
            let (pu, pv) = nearest_uv(n0, fp);
            let (u, v) = nearest_uv(n1, fc);
            station(&k, [f0, f1], &leader, s, [pu, pv, u, v], rr, side)
        };
        let (sa, sb) = (0.25, 0.75);
        let (a, b) = (station_at(sa), station_at(sb));
        let h = sb - sa;
        let d4 = leader.evaluate(0.5 * (sa + sb), 4, true, false).unwrap()[4];
        let least = h * h * h * h / 384.0 * d4.x.abs().max(d4.y.abs());
        let target = 1e-9;
        assert!(least > 100.0 * target, "{least}");
        let certify = |reuse: &mut SpanReuse<'_>| {
            gn_certify_span_reusing(
                &k,
                [n0, n1],
                &ln,
                [f0, f1],
                &leader,
                &a,
                &b,
                rr,
                side,
                1,
                target,
                None,
                None,
                None,
                reuse,
            )
            .unwrap()
        };
        // as the fork asks: the levels up to the first one proved, 2^level pieces enclosed
        // there, for a bound over the target
        let mut whole = SpanReuse::default();
        let bound = certify(&mut whole);
        assert!(bound.is_finite() && bound >= least, "{bound} {least}");
        let kept = whole.kept.expect("a level proved");
        assert!(kept.level >= 1, "{}", kept.level);
        assert_eq!(kept.pieces.len(), 1 << kept.level);
        // halved by its caller: stopped at the first piece's middle, nothing proved
        let mut halved = SpanReuse {
            over_is_halved: true,
            ..SpanReuse::default()
        };
        let over = certify(&mut halved);
        assert!(over > target, "{over}");
        assert_eq!(over, f64::INFINITY);
        assert!(halved.kept.is_none() && halved.first.is_none());
    }

    /// solidcraft#38239: a span that ran out of levels goes on from the next one, and ends where
    /// a run of all the levels from 0 ends, bit for bit, without the first ones again. The ball
    /// of [`a_span_over_its_least_values_stops_at_its_first_piece`], to a target between the
    /// span's least values and the bound its first levels reach. Every level's bound is over the
    /// largest fourth derivative on the span and the least values are at its pieces' middles, so
    /// there is such a target; halving finds one.
    #[test]
    fn a_span_out_of_levels_goes_on_from_the_next_one() {
        let k = Kernel::default();
        let (big_r, r) = (3.0, 1.0);
        let (faces, nets, leader, side, feet) =
            rolled_ball(&k, false, Vec3::ZERO, big_r, r, [10.0, 80.0]);
        let [f0, f1] = &faces;
        let [n0, n1] = &nets;
        let ln = NurbsCurve::of(&leader).unwrap();
        let rr = [r, r];
        let station_at = |s: f64| {
            let [fp, fc] = feet(s);
            let (pu, pv) = nearest_uv(n0, fp);
            let (u, v) = nearest_uv(n1, fc);
            station(&k, [f0, f1], &leader, s, [pu, pv, u, v], rr, side)
        };
        let (a, b) = (station_at(0.25), station_at(0.75));
        let certify = |target: f64, deeper: u32, resume: Option<SpanRanOut>| {
            let mut reuse = SpanReuse {
                to_target: true,
                deeper,
                resume,
                ..SpanReuse::default()
            };
            let bound = gn_certify_span_reusing(
                &k,
                [n0, n1],
                &ln,
                [f0, f1],
                &leader,
                &a,
                &b,
                rr,
                side,
                1,
                target,
                None,
                None,
                None,
                &mut reuse,
            )
            .unwrap();
            (bound, reuse.ran_out, reuse.first)
        };
        let (mut under, mut over) = (0.0, certify(f64::MAX, 0, None).0);
        assert!(over.is_finite());
        let mut found = None;
        for _ in 0..40 {
            let target = 0.5 * (under + over);
            let (bound, ran_out, _) = certify(target, 0, None);
            if let Some(at) = ran_out {
                assert!(bound > target && at.bound.to_bits() == bound.to_bits());
                assert!(at.least <= target);
                found = Some((target, at));
                break;
            }
            if bound <= target {
                over = target;
            } else {
                under = target;
            }
        }
        let (target, at) = found.expect("a target the first levels do not settle");
        let (whole, whole_out, _) = certify(target, 2, None);
        let (rest, rest_out, first) = certify(target, 2, Some(at));
        assert_eq!(rest.to_bits(), whole.to_bits(), "{rest} {whole}");
        assert_eq!(rest_out.is_some(), whole_out.is_some());
        assert!(first.is_none_or(|l| l > SPAN_MAX_LEVEL), "{first:?}");
    }

    /// solidcraft#38239: a level that does not certify a span is ruled out by two of its pieces,
    /// where the level before it failed.
    ///
    /// The ball of [`a_span_over_its_least_values_stops_at_its_first_piece`], its feet alone
    /// (n = 0). The plane's foot is the centre line's `(x, y)`, so its parameters' term is at
    /// least `k4 (|x| + |y|)`, `k4 = h^4 / 384`. The arc is even about s = 0.5 (45
    /// degrees) and the sum is largest there: call it `m`. (The cylinder's foot turns with the
    /// centre line, both a quarter's or less of a circle whose middle is at 45 degrees, so its
    /// parameter is linear in s and has no term.) A piece takes each parameter in its Taylor
    /// form at the piece's middle, at least the fourth derivatives there and the fifth ones times
    /// half its length, and x and y change opposite ways along the arc, so the two fifth ones do
    /// not cancel. With `L_xy = 4 e^(i 45) (2 / (1 - i a (2 s - 1)) - 1)`, `a = tan 17.5`, that
    /// is worked out in closed form.
    ///
    /// Over `[0.5, 0.75]` the first piece of a level is its worst: 1.0243 m, 1.0122 m and
    /// 1.0061 m at the levels 4, 5 and 6. To a target of 1.002 m no level up to
    /// [`SPAN_MAX_LEVEL`] certifies the span, and that piece says so each time: the three are
    /// ruled out without their other 14, 30 and 62 pieces, and the finest level taken whole is
    /// one of the first four. The least values are at most m, so the span is left to deeper
    /// levels, which go on as a run of all of them does.
    ///
    /// Over `[0.25, 0.75]` the first pieces of a level are under a target of 1.005 m (0.81 m and
    /// 0.94 m at the level 3) and the ones that keep it over lie further on (1.040 m and 1.092 m,
    /// the third and the fourth). The level 4 is looked at there, not at its start, where it
    /// would be taken whole: the halves of those pieces have 1.011 m and 1.048 m.
    #[test]
    fn a_level_over_the_target_is_ruled_out_by_two_of_its_pieces() {
        let k = Kernel::default();
        let (big_r, r) = (3.0, 1.0);
        let (faces, nets, leader, side, feet) =
            rolled_ball(&k, false, Vec3::ZERO, big_r, r, [10.0, 80.0]);
        let [f0, f1] = &faces;
        let [n0, n1] = &nets;
        let ln = NurbsCurve::of(&leader).unwrap();
        let rr = [r, r];
        let station_at = |s: f64| {
            let [fp, fc] = feet(s);
            let (pu, pv) = nearest_uv(n0, fp);
            let (u, v) = nearest_uv(n1, fc);
            station(&k, [f0, f1], &leader, s, [pu, pv, u, v], rr, side)
        };
        let d4 = leader.evaluate(0.5, 4, true, false).unwrap()[4];
        let certify = |[sa, sb]: [f64; 2], over: f64, deeper: u32, resume: Option<SpanRanOut>| {
            let (a, b) = (station_at(sa), station_at(sb));
            let h = sb - sa;
            let target = over * h * h * h * h / 384.0 * (d4.x.abs() + d4.y.abs());
            let mut reuse = SpanReuse {
                to_target: true,
                deeper,
                resume,
                ..SpanReuse::default()
            };
            let bound = gn_certify_span_reusing(
                &k,
                [n0, n1],
                &ln,
                [f0, f1],
                &leader,
                &a,
                &b,
                rr,
                side,
                0,
                target,
                None,
                None,
                None,
                &mut reuse,
            )
            .unwrap();
            if deeper == 0 {
                assert!(bound > target, "{bound} {target}");
            }
            let taken = reuse.kept.map(|l| l.level);
            (bound, reuse.ran_out, reuse.ruled_out, taken)
        };
        let (span, over) = ([0.5, 0.75], 1.002);
        let (_, ran_out, ruled_out, taken) = certify(span, over, 0, None);
        assert_eq!(ruled_out, 3);
        assert!(taken.is_none_or(|l| l < 4), "{taken:?}");
        let at = ran_out.expect("the span is left to deeper levels");
        assert!(at.worst.is_some_and(|s| (s - 0.5).abs() < 0.25 / 64.0));
        let (whole, whole_out, whole_ruled_out, _) = certify(span, over, 2, None);
        let (rest, rest_out, rest_ruled_out, _) = certify(span, over, 2, Some(at));
        assert_eq!(rest.to_bits(), whole.to_bits(), "{rest} {whole}");
        assert_eq!(rest_out.is_some(), whole_out.is_some());
        assert_eq!(whole_ruled_out, 3 + rest_ruled_out);
        // the worst pieces past the level's first ones
        let (_, _, ruled_out, _) = certify([0.25, 0.75], 1.005, 0, None);
        assert!(ruled_out >= 1, "the level 4 is taken whole");
    }

    /// A cone of `bot` radius at z = 0 to `top` at z = `height` about the z axis, a whole
    /// turn, its NURB made.
    fn upright_cone(k: &Kernel, bot: f64, top: f64, height: f64) -> Surface {
        let mut c = Cone::new_bounded(
            Vec3::ZERO,
            Vec3::X,
            Vec3::Y,
            bot,
            top,
            0.0,
            360.0,
            height,
            false,
            false,
            false,
        );
        c.make_nurb(k).unwrap();
        Surface::from(c)
    }

    /// #14284's cone: a cone continues past its net's ends along its generator only, where
    /// its feet's box holds the cone's own point `r(h) (cos t X + sin t Y) + h Z` past the
    /// top (`r(h)` its radius at height `h`, `t` the edge point's angle), and `S_v` holds the
    /// generator; past a u end it is refused, and so is a continued part that reaches the
    /// apex (the cone's one point on its axis), and so is a box wholly past the apex, on the
    /// other nappe.
    #[test]
    fn a_cone_s_box_continues_along_its_generator() {
        let k = Kernel::default();
        let (bot, top, height) = (5.0, 3.0, 4.0);
        let fc = upright_cone(&k, bot, top, height);
        let ends = EndContinuation::of(&fc);
        assert!(!ends.u && ends.v && ends.apex.is_some(), "{ends:?}");
        let n = nurbs(&k, &fc);
        assert_eq!(n.q, 1, "the cone's net is of degree 1 along its generator");
        let (u0, u1) = (knot(&n.u, n.p as isize), knot(&n.u, n.nu as isize));
        let (v0, v1) = (knot(&n.v, n.q as isize), knot(&n.v, n.nv as isize));
        // the cone's own point: height along v (an affine map of the net's v, read at its ends)
        let at = |u: f64, v: f64| fc.evaluate_point(&k, Vec2::new(u, v)).unwrap();
        for u in [u0 + 0.3 * (u1 - u0), u0 + 0.7 * (u1 - u0)] {
            let (h0, h1) = (at(u, v0).z, at(u, v1).z);
            let rate = (h1 - h0) / (v1 - v0);
            let edge = at(u, v1);
            let t = det::atan2(edge.y, edge.x);
            let radius = |h: f64| bot + (top - bot) * h / height;
            let cone = |h: f64| Vec3::new(radius(h) * det::cos(t), radius(h) * det::sin(t), h);
            let (va, vb) = (v1 - 0.5 * (v1 - v0), v1 + 0.2 * (v1 - v0));
            let e = nurbs_partials_over_box_ending(&n, ends, u, u, va, vb, 1, FEET_BOX_CONTINUITY)
                .unwrap();
            for v in [va, v1, 0.5 * (v1 + vb), vb] {
                let p = cone(h1 + (v - v1) * rate);
                assert!(
                    holds(e.at(0, 0), p),
                    "({u}, {v}): {p:?} not in {:?}",
                    e.at(0, 0)
                );
            }
            let generator = cone(h1 + rate) - cone(h1);
            assert!(
                holds(e.at(0, 1), generator),
                "{:?} against {generator:?}",
                e.at(0, 1)
            );
        }
        // past a u end: no continuation there
        let past_u = nurbs_partials_over_box_ending(
            &n,
            ends,
            u1 - 0.1,
            u1 + 0.1,
            v0,
            v1,
            1,
            FEET_BOX_CONTINUITY,
        );
        assert!(
            matches!(past_u, Err(SolidError::Unsupported { reason, .. }) if reason == FOOT_PAST_END),
            "{past_u:?}"
        );
        // a box wholly past the top: short of the apex it is the cone continued; wholly past
        // the apex (heights 11 to 12, the apex at 10: on the other nappe, off the axis) it is
        // refused, since the way back to the top crosses the axis
        let mid_u = u0 + 0.3 * (u1 - u0);
        let (h0, h1) = (at(mid_u, v0).z, at(mid_u, v1).z);
        let v_at = |h: f64| v0 + (h - h0) * (v1 - v0) / (h1 - h0);
        let apex = height * bot / (bot - top);
        assert!((apex - 10.0).abs() < 1e-12);
        let short_of = nurbs_partials_over_box_ending(
            &n,
            ends,
            mid_u,
            mid_u,
            v_at(5.0),
            v_at(6.0),
            1,
            FEET_BOX_CONTINUITY,
        );
        assert!(
            short_of.is_ok(),
            "past the top, short of the apex: {short_of:?}"
        );
        let beyond = nurbs_partials_over_box_ending(
            &n,
            ends,
            mid_u,
            mid_u,
            v_at(11.0),
            v_at(12.0),
            1,
            FEET_BOX_CONTINUITY,
        );
        assert!(
            matches!(beyond, Err(SolidError::Unsupported { reason, .. }) if reason == FOOT_PAST_END),
            "wholly past the apex: {beyond:?}"
        );
        // a cone whose apex lies just past its top: a continuation reaching it is refused
        let pointed = upright_cone(&k, 5.0, 0.05, 4.0);
        let pn = nurbs(&k, &pointed);
        let pe = EndContinuation::of(&pointed);
        let (w0, w1) = (knot(&pn.v, pn.q as isize), knot(&pn.v, pn.nv as isize));
        let pu = knot(&pn.u, pn.p as isize)
            + 0.3 * (knot(&pn.u, pn.nu as isize) - knot(&pn.u, pn.p as isize));
        let short = nurbs_partials_over_box_ending(
            &pn,
            pe,
            pu,
            pu,
            w1 - 0.1 * (w1 - w0),
            w1 + 0.001 * (w1 - w0),
            1,
            FEET_BOX_CONTINUITY,
        );
        assert!(short.is_ok(), "short of the apex: {short:?}");
        let through = nurbs_partials_over_box_ending(
            &pn,
            pe,
            pu,
            pu,
            w1 - 0.1 * (w1 - w0),
            w1 + 0.1 * (w1 - w0),
            1,
            FEET_BOX_CONTINUITY,
        );
        assert!(
            matches!(through, Err(SolidError::Unsupported { reason, .. }) if reason == FOOT_PAST_END),
            "{through:?}"
        );
    }

    /// #14284's cone, a closed form: a ball of radius r between the plane z = 0 and an
    /// upright cone of semi-angle a (radius `bot` at z = 0) about the z axis, rolled round
    /// it. Its centre is the circle of radius `rho = bot + r (1 - sin a) / cos a` at height
    /// r; its feet are `(rho, theta, 0)` on the plane and `(rho - r cos a, theta, r (1 -
    /// sin a))` on the cone, at the height where the cone ends (its top), so the feet's box
    /// crosses the cone net's v end. With the cone continued (its generator), the feet are
    /// proved and hold the closed form; with the cone given as a plain B-spline (the same
    /// net, continuing nothing), the span is refused `FootPastDomainEnd`, nothing certified.
    /// (No procedural round of a cone ends where its cone ends: a cone standing on a plate
    /// rounds its root round a closed circle, so this is the end's case at the certificate.)
    #[test]
    fn a_ball_between_a_plane_and_a_cone_is_proved_at_the_cone_s_end() {
        let k = Kernel::default();
        let (bot, r) = (5.0, 2.0);
        let a = 30.0_f64.to_radians();
        let foot_h = r * (1.0 - det::sin(a));
        let top = bot - foot_h * det::tan(a);
        let fp = plane(Vec3::ZERO, Vec3::X, Vec3::Y);
        let fc = upright_cone(&k, bot, top, foot_h);
        let rho = bot + r * (1.0 - det::sin(a)) / det::cos(a);
        let frame = Axis2Placement::new(Vec3::new(0.0, 0.0, r), Vec3::X, Vec3::Y);
        let leader = BSplineCurve::create_circle_segment(
            3,
            &frame,
            rho,
            10.0,
            80.0,
            NurbCircleParam::Quadratic,
        )
        .unwrap();
        let ln = NurbsCurve::of(&leader).unwrap();
        let (np, nc) = (nurbs(&k, &fp), nurbs(&k, &fc));
        let faces = [&fp, &fc];
        let lpt = |s: f64| leader.evaluate_point(s).unwrap();
        let foot_c = |s: f64| {
            let l = lpt(s);
            let q = (rho - r * det::cos(a)) / rho;
            Vec3::new(l.x * q, l.y * q, foot_h)
        };
        // the sides: the plane's normal is +z, towards the ball; the cone's by its net
        let (cu, cv) = nearest_uv(&nc, foot_c(0.45));
        let pc = nurbs_partials(
            &nc,
            span(&nc.u, nc.p, nc.nu, cu),
            span(&nc.v, nc.q, nc.nv, cv),
            cu,
            cv,
            1,
        );
        let nrm = vec3(pc.at(1, 0)).cross(vec3(pc.at(0, 1)));
        let out = Vec3::new(foot_c(0.45).x, foot_c(0.45).y, 0.0);
        let side_c = if nrm.dot(out) > 0.0 { 1.0 } else { -1.0 };
        let (rr, side) = ([r, r], [1.0, side_c]);
        let st = |s: f64| {
            let l = lpt(s);
            let (u, v) = nearest_uv(&nc, foot_c(s));
            station(&k, faces, &leader, s, [l.x, l.y, u, v], rr, side)
        };
        // the span cut as `gn_certify_span` cuts it, `2^level` equal pieces, the level
        // raised to `SPAN_MAX_LEVEL` until every piece is proved. At level 0 (0.02 long) the
        // plain row sums of `I - Y J` are over 1 (the cone's parameters a turn per unit
        // beside the plane's lengths), and the span is proved in the unknowns' own scales
        // (#13692; before it, only from level 1, with the foot inside the cone as at its
        // end: the norm, not the end). Past the end
        // the box is enclosed on the cone's own generator (`nurbs_partials_over_box_ending`,
        // which `partials_on` takes for a definition's box too), the end span continued.
        let (s0, s1) = (0.4, 0.42);
        let piece = |lo: f64, hi: f64| {
            let (sta, stb) = (st(lo), st(hi));
            SpanAt {
                s: Ivl::new(lo, hi),
                xa: core::array::from_fn(|c| sta.x[c].at(0, 0)),
                xb: core::array::from_fn(|c| stb.x[c].at(0, 0)),
                ku: [0; 2],
                kv: [0; 2],
                leader: None,
                piecewise: true,
            }
        };
        let enclose = |at: &SpanAt, ends| {
            gn_enclose_over(&k, [&np, &nc], &ln, at, rr, side, 0, 2, None, None, ends)
        };
        let continued = [EndContinuation::of(&fp), EndContinuation::of(&fc)];
        let free = Surface::from(as_b_spline(&k, &fc).unwrap().unwrap().into_owned());
        let plain = [EndContinuation::of(&fp), EndContinuation::of(&free)];
        let mut proved = None;
        for level in 0..=SPAN_MAX_LEVEL {
            let pieces = 1_u32 << level;
            let ends: Vec<f64> = (0..=pieces)
                .map(|i| s0 + f64::from(i) / f64::from(pieces) * (s1 - s0))
                .collect();
            let es: Option<Vec<_>> = ends
                .windows(2)
                .map(|w| {
                    let at = piece(w[0], w[1]);
                    enclose(&at, continued).unwrap().map(|e| (at, e))
                })
                .collect();
            if let Some(es) = es {
                proved = Some((level, es));
                break;
            }
        }
        let (level, es) = proved.expect("proved by SPAN_MAX_LEVEL");
        assert_eq!(level, 0, "the 0.02 span is proved at level {level}");
        for (at, e) in &es {
            for s in [at.s.lo, at.s.hi] {
                let (l, c) = (lpt(s), foot_c(s));
                let fp_s = Vec3::new(l.x, l.y, 0.0);
                for (f, want) in [(0, fp_s), (1, c)] {
                    let x = &e.f[f];
                    let got = V3 {
                        x: x.a[0].c[0][0],
                        y: x.a[1].c[0][0],
                        z: x.a[2].c[0][0],
                    };
                    assert!(
                        holds(got, want),
                        "level {level}: foot {f} at s {s}: {want:?} not in {got:?}"
                    );
                }
            }
            // the same net continuing nothing: refused by name on every piece
            let refused = enclose(at, plain);
            let Err(SolidError::Failed(f)) = &refused else {
                panic!("{refused:?}")
            };
            let crate::error::Reason::FootPastDomainEnd { support, .. } = &f.reason else {
                panic!("{f:?}")
            };
            assert_eq!(*support, 1);
        }
    }

    /// The C1 quarter knot (#14611's pipe, tangency-labs/solidcraft#14284 follow-up), a
    /// closed form: the ball of #14284's cone test between z = 0 and an upright cone of
    /// semi-angle a, rolled from 60 to 120 degrees, its cone foot `(rho - r cos a, theta,
    /// r (1 - sin a))` crossing the cone net's quarter knot `u = 0.25` (multiplicity 2,
    /// degree 2: C0 by count, C1 only to rounding) at theta = 90 degrees. The cone is twice
    /// as tall as the foot's height, so no end is reached. For a pointwise use (order 1 in
    /// s) the feet are proved across the knot and hold the closed form; for a mean-value use
    /// of the definition (order 2) the box is refused, nothing proved.
    #[test]
    fn a_foot_across_a_circle_s_quarter_knot_is_proved_for_a_pointwise_use() {
        let k = Kernel::default();
        let (bot, r) = (5.0, 2.0);
        let a = 30.0_f64.to_radians();
        let foot_h = r * (1.0 - det::sin(a));
        let height = 2.0 * foot_h;
        let top = bot - height * det::tan(a);
        let fp = plane(Vec3::ZERO, Vec3::X, Vec3::Y);
        let fc = upright_cone(&k, bot, top, height);
        let rho = bot + r * (1.0 - det::sin(a)) / det::cos(a);
        let frame = Axis2Placement::new(Vec3::new(0.0, 0.0, r), Vec3::X, Vec3::Y);
        let leader = BSplineCurve::create_circle_segment(
            3,
            &frame,
            rho,
            60.0,
            120.0,
            NurbCircleParam::Quadratic,
        )
        .unwrap();
        let ln = NurbsCurve::of(&leader).unwrap();
        let (np, nc) = (nurbs(&k, &fp), nurbs(&k, &fc));
        let faces = [&fp, &fc];
        let lpt = |s: f64| leader.evaluate_point(s).unwrap();
        let foot_c = |s: f64| {
            let l = lpt(s);
            let q = (rho - r * det::cos(a)) / rho;
            Vec3::new(l.x * q, l.y * q, foot_h)
        };
        // the quarter knot, doubled, in the cone net's u
        let quarter = 0.25;
        assert_eq!(nc.u.iter().filter(|&&x| x == quarter).count(), 2);
        let (cu, cv) = nearest_uv(&nc, foot_c(0.3));
        let pc = nurbs_partials(
            &nc,
            span(&nc.u, nc.p, nc.nu, cu),
            span(&nc.v, nc.q, nc.nv, cv),
            cu,
            cv,
            1,
        );
        let nrm = vec3(pc.at(1, 0)).cross(vec3(pc.at(0, 1)));
        let out = Vec3::new(foot_c(0.3).x, foot_c(0.3).y, 0.0);
        let side_c = if nrm.dot(out) > 0.0 { 1.0 } else { -1.0 };
        let (rr, side) = ([r, r], [1.0, side_c]);
        let st = |s: f64| {
            let l = lpt(s);
            let (u, v) = nearest_uv(&nc, foot_c(s));
            station(&k, faces, &leader, s, [l.x, l.y, u, v], rr, side)
        };
        let piece = |lo: f64, hi: f64| {
            let (sta, stb) = (st(lo), st(hi));
            SpanAt {
                s: Ivl::new(lo, hi),
                xa: core::array::from_fn(|c| sta.x[c].at(0, 0)),
                xb: core::array::from_fn(|c| stb.x[c].at(0, 0)),
                ku: [0; 2],
                kv: [0; 2],
                leader: None,
                piecewise: true,
            }
        };
        let ends = [EndContinuation::of(&fp), EndContinuation::of(&fc)];
        let enclose = |at: &SpanAt, order: usize| {
            gn_enclose_over(
                &k,
                [&np, &nc],
                &ln,
                at,
                rr,
                side,
                0,
                order,
                None,
                None,
                ends,
            )
        };
        // a span whose middle piece's feet cross the knot, cut as `gn_certify_span` cuts it
        let (s0, s1) = (0.493, 0.513);
        let mut proved = None;
        for level in 0..=SPAN_MAX_LEVEL {
            let pieces = 1_u32 << level;
            let cuts: Vec<f64> = (0..=pieces)
                .map(|i| s0 + f64::from(i) / f64::from(pieces) * (s1 - s0))
                .collect();
            let es: Option<Vec<_>> = cuts
                .windows(2)
                .map(|w| {
                    let at = piece(w[0], w[1]);
                    enclose(&at, 1).unwrap().map(|e| (at, e))
                })
                .collect();
            if let Some(es) = es {
                proved = Some((level, es));
                break;
            }
        }
        let (level, es) = proved.expect("proved by SPAN_MAX_LEVEL");
        let mut crossing = 0;
        for (at, e) in &es {
            let u = e.x[2].at(0, 0);
            if u.lo < quarter && quarter < u.hi {
                crossing += 1;
                // the mean-value use: refused across the knot
                assert!(
                    enclose(at, 2).unwrap().is_none(),
                    "level {level}: order 2 proved"
                );
            }
            for s in [at.s.lo, at.s.hi] {
                let (l, c) = (lpt(s), foot_c(s));
                let fp_s = Vec3::new(l.x, l.y, 0.0);
                for (f, want) in [(0, fp_s), (1, c)] {
                    let x = &e.f[f];
                    let got = V3 {
                        x: x.a[0].c[0][0],
                        y: x.a[1].c[0][0],
                        z: x.a[2].c[0][0],
                    };
                    assert!(
                        holds(got, want),
                        "level {level}: foot {f} at s {s}: {want:?} not in {got:?}"
                    );
                }
            }
        }
        assert!(crossing >= 1, "level {level}: no piece across the knot");
        // its reason at order 2: the knot line is below C^2 by count
        let refused = nurbs_partials_over_box(&nc, 0.24, 0.26, 0.4, 0.6, 2, FEET_BOX_CONTINUITY);
        assert!(
            matches!(
                refused,
                Err(SolidError::Unsupported {
                    reason:
                        "a box crosses a knot line where the face or curve is not continuous enough",
                    ..
                })
            ),
            "{refused:?}"
        );
    }

    /// Krawczyk's `K` against its box: strictly inside, apart in one coordinate, straddling,
    /// and touching an end exactly (not inside: the strictness is pinned).
    #[test]
    fn k_against_its_box_is_inside_off_or_straddling() {
        let x = [Ivl::new(0.0, 1.0); 4];
        let k = |c: Ivl| {
            [
                Ivl::new(0.25, 0.75),
                Ivl::new(0.25, 0.75),
                c,
                Ivl::new(0.25, 0.75),
            ]
        };
        assert_eq!(classify_k(&k(Ivl::new(0.25, 0.75)), &x), KVerdict::Inside);
        assert_eq!(classify_k(&k(Ivl::new(1.5, 2.0)), &x), KVerdict::Off);
        assert_eq!(classify_k(&k(Ivl::new(-2.0, -0.5)), &x), KVerdict::Off);
        assert_eq!(classify_k(&k(Ivl::new(0.5, 1.5)), &x), KVerdict::Straddles);
        assert_eq!(classify_k(&k(Ivl::new(0.25, 1.0)), &x), KVerdict::Straddles);
        assert_eq!(classify_k(&k(Ivl::new(0.0, 0.75)), &x), KVerdict::Straddles);
        // touching from outside meets the box: not off
        assert_eq!(classify_k(&k(Ivl::new(1.0, 2.0)), &x), KVerdict::Straddles);
        assert_eq!(
            classify_k(&k(Ivl::new(f64::NAN, 0.5)), &x),
            KVerdict::Straddles
        );
    }

    /// The cell-by-cell decision (`enclose_by_cells`) on synthetic cells: a face folded at a
    /// simple knot (`C^0` by count) whose two pieces each give the decision a crafted
    /// outcome. Two roots on their own cells and apart are refused as two feet; a cell not
    /// decided over `H` is refused; roots that meet at the line are hulled; a root off its own
    /// cell, or an excluded cell, is dropped; nothing proved in the first pass is `None`.
    #[test]
    fn cells_across_a_knot_line_are_decided_or_refused_by_name() {
        let net = |u: Vec<f64>, rows: &[[f64; 3]]| {
            let mut pw = Vec::new();
            for row in rows {
                pw.extend([row[0], row[1], row[2], 1.0]);
            }
            Nurbs {
                p: 1,
                q: 1,
                nu: rows.len() / 2,
                nv: 2,
                u,
                v: vec![-3.0, -3.0, 3.0, 3.0],
                pw,
            }
        };
        let wall = net(
            vec![-3.0, -3.0, 3.0, 3.0],
            &[
                [-1.0, -3.0, -3.0],
                [-1.0, -3.0, 3.0],
                [-1.0, 3.0, -3.0],
                [-1.0, 3.0, 3.0],
            ],
        );
        let fold = net(
            vec![-1.0, -1.0, 0.0, 1.0, 1.0],
            &[
                [-1.0, -3.0, 0.0],
                [-1.0, 3.0, 0.0],
                [0.0, -3.0, 0.0],
                [0.0, 3.0, 0.0],
                [1.0, -3.0, -0.5],
                [1.0, 3.0, -0.5],
            ],
        );
        let left = FaceCell::Piece(1, 1);
        let bx = |u: [f64; 2]| {
            [
                Ivl::new(-0.01, 0.01),
                Ivl::new(0.99, 1.01),
                Ivl::new(u[0], u[1]),
                Ivl::new(-0.01, 0.01),
            ]
        };
        let x0 = bx([-0.01, 0.01]);
        let proved = |u: [f64; 2]| {
            let b = bx(u);
            let c = |i: usize| Ser::constant(b[i]);
            let p = V3 {
                x: Ivl::from(u[0]),
                y: IZ,
                z: IZ,
            };
            let e = Enclosure {
                f: [VSer::constant(p), VSer::constant(p)],
                x: [c(0), c(1), c(2), c(3)],
                ds: [[1.0; 2]; 2],
                ds_lo: [[1.0; 2]; 2],
                v: VSer::constant(p),
            };
            Inner::Proved(Box::new((e, b)))
        };
        // the first pass proves the left cell near the line; the second pass's outcome per
        // cell is the case's
        let run = |second: &dyn Fn(FaceCell) -> Inner| {
            enclose_by_cells(
                [&wall, &fold],
                [EndContinuation::default(); 2],
                Ivl::new(0.0, 1.0),
                &x0,
                [false, true],
                |cells, over| {
                    assert_eq!(cells[0], FaceCell::Hull);
                    Ok(match over {
                        None if cells[1] == left => proved([-0.005, -0.004]),
                        None => Inner::Unproved,
                        Some(h) => {
                            assert!(boxes_meet(&h, &x0));
                            second(cells[1])
                        }
                    })
                },
            )
        };
        let reason = |r: Result<Option<Enclosure>>| match r {
            Err(SolidError::Unsupported { reason, .. }) => reason,
            other => panic!("{:?}", other.map(|e| e.map(|e| e.x[2].at(0, 0)))),
        };
        // two feet apart, each on its own cell
        let two = run(&|c| {
            if c == left {
                proved([-0.005, -0.004])
            } else {
                proved([0.004, 0.005])
            }
        });
        assert!(reason(two).contains("two feet"));
        // a cell not decided
        let open = run(&|c| {
            if c == left {
                proved([-0.005, -0.004])
            } else {
                Inner::Unproved
            }
        });
        assert!(reason(open).contains("not decided"));
        // a cell whose K straddles H once: H is widened and every cell decided again
        let rounds = std::cell::Cell::new(0);
        let once = enclose_by_cells(
            [&wall, &fold],
            [EndContinuation::default(); 2],
            Ivl::new(0.0, 1.0),
            &x0,
            [false, true],
            |cells, over| {
                Ok(match over {
                    _ if cells[1] == left => proved([-0.005, -0.004]),
                    None => Inner::Unproved,
                    Some(h) => {
                        rounds.set(rounds.get() + 1);
                        if rounds.get() == 1 {
                            Inner::Straddles(h)
                        } else {
                            Inner::Excluded
                        }
                    }
                })
            },
        )
        .unwrap()
        .expect("the left foot after one widening");
        assert_eq!(rounds.get(), 2);
        assert_eq!(once.x[2].at(0, 0), Ivl::new(-0.005, -0.004));
        // straddling every round: refused once the rounds are spent
        let rounds = std::cell::Cell::new(0);
        let always = enclose_by_cells(
            [&wall, &fold],
            [EndContinuation::default(); 2],
            Ivl::new(0.0, 1.0),
            &x0,
            [false, true],
            |cells, over| {
                Ok(match over {
                    _ if cells[1] == left => proved([-0.005, -0.004]),
                    None => Inner::Unproved,
                    Some(h) => {
                        rounds.set(rounds.get() + 1);
                        Inner::Straddles(h)
                    }
                })
            },
        );
        assert!(reason(always).contains("not decided"));
        assert_eq!(rounds.get(), SECOND_PASS_ROUNDS);
        // one foot seen from both sides at the line: hulled
        let met = run(&|c| {
            if c == left {
                proved([-0.001, 0.0])
            } else {
                proved([0.0, 0.001])
            }
        })
        .unwrap()
        .expect("hulled");
        let u = met.x[2].at(0, 0);
        assert!(u.lo <= -0.001 && u.hi >= 0.001, "{u:?}");
        // the right cell's root off its own cell, or excluded: the left foot alone
        let off = |c: FaceCell| {
            if c == left {
                proved([-0.005, -0.004])
            } else {
                proved([-0.3, -0.2])
            }
        };
        let excluded = |c: FaceCell| {
            if c == left {
                proved([-0.005, -0.004])
            } else {
                Inner::Excluded
            }
        };
        for second in [&off as &dyn Fn(FaceCell) -> Inner, &excluded] {
            let one = run(second).unwrap().expect("the left foot");
            let u = one.x[2].at(0, 0);
            assert!(u.lo == -0.005 && u.hi == -0.004, "{u:?}");
        }
        // nothing proved in the first pass: not proved
        let none = enclose_by_cells(
            [&wall, &fold],
            [EndContinuation::default(); 2],
            Ivl::new(0.0, 1.0),
            &x0,
            [false, true],
            |_, _| Ok(Inner::Unproved),
        );
        assert!(none.unwrap().is_none());
        // a first-pass box past the fold's knots: H runs past them, refused
        let past = enclose_by_cells(
            [&wall, &fold],
            [EndContinuation::default(); 2],
            Ivl::new(0.0, 1.0),
            &x0,
            [false, true],
            |cells, over| {
                Ok(match over {
                    None if cells[1] == left => proved([-1.5, -0.004]),
                    _ => Inner::Unproved,
                })
            },
        );
        assert!(
            matches!(&past, Err(SolidError::Failed(f)) if matches!(f.reason, crate::error::Reason::FootPastDomainEnd { support: 1, .. })),
            "{:?}",
            past.map(|e| e.map(|e| e.x[2].at(0, 0)))
        );
        // a box across two lines of a face (three pieces in u): refused, cut the span
        let fold3 = net(
            vec![-1.0, -1.0, 0.0, 0.5, 1.0, 1.0],
            &[
                [-1.0, -3.0, 0.0],
                [-1.0, 3.0, 0.0],
                [0.0, -3.0, 0.0],
                [0.0, 3.0, 0.0],
                [0.5, -3.0, -0.25],
                [0.5, 3.0, -0.25],
                [1.0, -3.0, -1.0],
                [1.0, 3.0, -1.0],
            ],
        );
        let wide = enclose_by_cells(
            [&wall, &fold3],
            [EndContinuation::default(); 2],
            Ivl::new(0.0, 1.0),
            &x0,
            [false, true],
            |cells, over| {
                Ok(match over {
                    None if cells[1] == left => proved([-0.1, 0.6]),
                    _ => Inner::Unproved,
                })
            },
        );
        assert!(reason(wide).contains("spans a whole piece"));
        // the trigger is knot_cuts' refusal: they agree box by box
        for (lo, hi) in [
            (-0.1, 0.1),
            (-0.5, -0.1),
            (0.0, 0.5),
            (-1.0, 1.0),
            (0.0, 0.0),
        ] {
            assert_eq!(
                crosses_low_line(&fold.u, fold.p, lo, hi, FEET_BOX_CONTINUITY),
                knot_cuts(&fold.u, fold.p, fold.nu, lo, hi, FEET_BOX_CONTINUITY).is_err(),
                "[{lo}, {hi}]"
            );
        }
    }

    #[test]
    fn knot_cuts_keeps_the_span_just_below_a_knot() {
        let knot = 0.5_f64;
        let lo = knot.next_down();
        let knots = [0.0, 0.0, 0.0, knot, 1.0, 1.0, 1.0];
        assert_eq!(
            knot_cuts(&knots, 2, 4, lo, knot, 1).unwrap(),
            [(lo, knot, 2)],
        );
    }

    /// A span whose feet's box crosses two knot lines of a face (three pieces in u) is not
    /// enclosed whole: it is refused by name ("cut the span"), and one level down, as
    /// `gn_certify_span` cuts it, each half crosses one line and is proved cell by cell. The
    /// face is the plane z = 0 as a degree-1 net with simple knots at x = 0 and x = 0.01
    /// (`C^0` by count, flat), the other the wall y = -r; the ball's centre runs along
    /// `(x, 0, r)`, x from -0.004 to 0.014, its feet `(x, -r, r)` and `(x, 0, 0)`.
    #[test]
    fn a_box_across_two_knot_lines_is_proved_one_level_down() {
        let k = Kernel::default();
        let r = 1.0;
        let net = |u: Vec<f64>, rows: &[[f64; 3]]| {
            let mut pw = Vec::new();
            for row in rows {
                pw.extend([row[0], row[1], row[2], 1.0]);
            }
            Nurbs {
                p: 1,
                q: 1,
                nu: rows.len() / 2,
                nv: 2,
                u,
                v: vec![-3.0, -3.0, 3.0, 3.0],
                pw,
            }
        };
        // the wall y = -r: u its x, v its z; its normal P_u x P_v is -y, away from the ball
        let wall = net(
            vec![-3.0, -3.0, 3.0, 3.0],
            &[
                [-3.0, -r, -3.0],
                [-3.0, -r, 3.0],
                [3.0, -r, -3.0],
                [3.0, -r, 3.0],
            ],
        );
        // the floor: u its x, knots at 0 and 0.01; v its y; its normal +z, at the ball
        let floor = net(
            vec![-1.0, -1.0, 0.0, 0.01, 1.0, 1.0],
            &[
                [-1.0, -3.0, 0.0],
                [-1.0, 3.0, 0.0],
                [0.0, -3.0, 0.0],
                [0.0, 3.0, 0.0],
                [0.01, -3.0, 0.0],
                [0.01, 3.0, 0.0],
                [1.0, -3.0, 0.0],
                [1.0, 3.0, 0.0],
            ],
        );
        let (x0, x1) = (-0.004, 0.014);
        let ln = NurbsCurve {
            p: 1,
            n: 2,
            u: vec![0.0, 0.0, 1.0, 1.0],
            pw: vec![x0, 0.0, r, 1.0, x1, 0.0, r, 1.0],
        };
        let x = |s: f64| x0 + (x1 - x0) * s;
        let (rr, side) = ([r, r], [-1.0, 1.0]);
        let ends = [EndContinuation::default(); 2];
        let piece = |lo: f64, hi: f64| SpanAt {
            s: Ivl::new(lo, hi),
            xa: [x(lo), r, x(lo), 0.0],
            xb: [x(hi), r, x(hi), 0.0],
            ku: [0; 2],
            kv: [0; 2],
            leader: None,
            piecewise: true,
        };
        let enclose = |at: &SpanAt| {
            gn_enclose_over(
                &k,
                [&wall, &floor],
                &ln,
                at,
                rr,
                side,
                0,
                1,
                None,
                None,
                ends,
            )
        };
        // the whole span: its first box crosses both lines
        let whole = enclose(&piece(0.0, 1.0));
        assert!(
            matches!(
                whole,
                Err(SolidError::Unsupported { reason, .. }) if reason.contains("spans a whole piece")
            ),
            "{:?}",
            whole.map(|e| e.map(|e| e.x[2].at(0, 0)))
        );
        // one level down: each half across one line, proved, the feet on the closed form
        for (lo, hi) in [(0.0, 0.5), (0.5, 1.0)] {
            let e = enclose(&piece(lo, hi))
                .unwrap()
                .expect("proved one level down");
            for s in [lo, hi] {
                let want = [Vec3::new(x(s), -r, r), Vec3::new(x(s), 0.0, 0.0)];
                for (f, w) in want.into_iter().enumerate() {
                    let xs = &e.f[f];
                    let got = V3 {
                        x: xs.a[0].c[0][0],
                        y: xs.a[1].c[0][0],
                        z: xs.a[2].c[0][0],
                    };
                    assert!(
                        holds(got, w),
                        "[{lo}, {hi}]: foot {f} at s {s}: {w:?} not in {got:?}"
                    );
                }
            }
        }
    }

    /// T-4812: a span whose feet end on a face's knot line below `C^2` (a station there, as a
    /// definition's net has one where a foot crosses a line), enclosed to order 2 in s, which
    /// the cell path does not take. The face is a floor folded at x = 0 (degree 1, a simple
    /// knot: `C^0` by count), flat for x <= 0 and falling for x >= 0; the other the wall
    /// y = -r. The ball's centre runs along `(x, 0, r)`, x from -0.004 to 0, its feet
    /// `(x, -r, r)` and `(x, 0, 0)`, all on the flat piece. The one solve is not proved (its
    /// box crosses the fold); on the piece the feet at the span's middle are in, continued,
    /// it is proved and holds the feet. Held on the falling piece the continued root is off
    /// that piece and nothing is proved; a span whose box crosses no such line is not this
    /// case.
    #[test]
    fn feet_ending_on_a_low_knot_line_are_proved_on_the_held_piece() {
        let k = Kernel::default();
        let r = 1.0;
        let net = |u: Vec<f64>, rows: &[[f64; 3]]| {
            let mut pw = Vec::new();
            for row in rows {
                pw.extend([row[0], row[1], row[2], 1.0]);
            }
            Nurbs {
                p: 1,
                q: 1,
                nu: rows.len() / 2,
                nv: 2,
                u,
                v: vec![-3.0, -3.0, 3.0, 3.0],
                pw,
            }
        };
        let wall = net(
            vec![-3.0, -3.0, 3.0, 3.0],
            &[
                [-3.0, -r, -3.0],
                [-3.0, -r, 3.0],
                [3.0, -r, -3.0],
                [3.0, -r, 3.0],
            ],
        );
        let floor = net(
            vec![-1.0, -1.0, 0.0, 1.0, 1.0],
            &[
                [-1.0, -3.0, 0.0],
                [-1.0, 3.0, 0.0],
                [0.0, -3.0, 0.0],
                [0.0, 3.0, 0.0],
                [1.0, -3.0, -0.5],
                [1.0, 3.0, -0.5],
            ],
        );
        let (x0, x1) = (-0.004, 0.0);
        let ln = NurbsCurve {
            p: 1,
            n: 2,
            u: vec![0.0, 0.0, 1.0, 1.0],
            pw: vec![x0, 0.0, r, 1.0, x1, 0.0, r, 1.0],
        };
        let x = |s: f64| x0 + (x1 - x0) * s;
        let (rr, side) = ([r, r], [-1.0, 1.0]);
        let ends = [EndContinuation::default(); 2];
        let piece = |lo: f64, hi: f64| SpanAt {
            s: Ivl::new(lo, hi),
            xa: [x(lo), r, x(lo), 0.0],
            xb: [x(hi), r, x(hi), 0.0],
            ku: [0; 2],
            kv: [0; 2],
            leader: None,
            piecewise: true,
        };
        let at = piece(0.0, 1.0);
        let (_, b) = guess_box(&at);
        assert_eq!(low_lines_in([&wall, &floor], &b), [false, true]);
        // the one solve at order 2: its box crosses the fold, not proved
        let one = gn_enclose_over_using(
            &k,
            [&wall, &floor],
            &ln,
            &at,
            rr,
            side,
            0,
            2,
            None,
            None,
            ends,
            2,
        );
        assert!(
            matches!(one, Ok(None)),
            "{:?}",
            one.map(|e| e.map(|e| e.x[2].at(0, 0)))
        );
        let held = |u: f64| {
            gn_enclose_on_held_pieces(
                &k,
                [&wall, &floor],
                &ln,
                &at,
                rr,
                side,
                0,
                2,
                None,
                ends,
                [[x(0.5), r], [u, 0.0]],
            )
        };
        // on the flat piece, the feet at the span's middle there
        let (e, on_piece) = held(x(0.5)).unwrap().expect("proved on the held piece");
        // the floor (across its fold) on its held piece, the wall hulled; only the floor's
        // feet cross a line, so the part is smooth over the box
        assert_eq!(on_piece, [false, true]);
        assert_eq!(feet_cross_a_knot([&wall, &floor], &e), [false, true]);
        assert!(every_crossing_face_held([&wall, &floor], &e, on_piece));
        for s in [0.0, 1.0] {
            let want = [Vec3::new(x(s), -r, r), Vec3::new(x(s), 0.0, 0.0)];
            for (f, w) in want.into_iter().enumerate() {
                let xs = &e.f[f];
                let got = V3 {
                    x: xs.a[0].c[0][0],
                    y: xs.a[1].c[0][0],
                    z: xs.a[2].c[0][0],
                };
                assert!(holds(got, w), "foot {f} at s {s}: {w:?} not in {got:?}");
            }
        }
        let u = e.x[2].at(0, 0);
        assert!(u.lo <= x0 && 0.0 <= u.hi && u.hi < 1.0e-6, "floor u {u:?}");
        // held on the falling piece: its continued root is off that piece
        assert!(matches!(held(0.5), Ok(None)));
        // a span whose box stays on the flat piece: not this case
        let away = gn_enclose_on_held_pieces(
            &k,
            [&wall, &floor],
            &ln,
            &piece(0.0, 0.25),
            rr,
            side,
            0,
            2,
            None,
            ends,
            [[x(0.1), r], [x(0.1), 0.0]],
        );
        assert!(matches!(away, Ok(None)));
    }

    /// T-4812 kernel review of #28338: a box held on one face's piece across a low line while
    /// the other face, hulled, crosses a `C^2` seam is not smooth over the box. The floor
    /// folded at x = 0 (`C^0`) and the ball's run of
    /// [`feet_ending_on_a_low_knot_line_are_proved_on_the_held_piece`], with the wall y = -r
    /// now cubic in x with a simple knot at x = -0.002 (`C^2` by count, so not held: the
    /// enclosure hulls it), its control points at the Greville abscissae so u = x exactly.
    /// The feet are still proved on the held pieces, and the floor is on its piece; but the
    /// wall's feet cross its knot, past which its third partials may jump, so the part is
    /// refused as smooth (`partials_on` reports it not held and
    /// `definition_partials_tm` keeps the interval enclosure).
    #[test]
    fn a_held_box_whose_hulled_face_crosses_a_c2_seam_is_not_smooth() {
        let k = Kernel::default();
        let r = 1.0;
        let kn = -0.002;
        let wall_u = vec![-3.0, -3.0, -3.0, -3.0, kn, 3.0, 3.0, 3.0, 3.0];
        let mut pw = Vec::new();
        // the Greville abscissae: the means of each control point's three inner knots
        for w in wall_u.windows(3).skip(1).take(5) {
            let g = w.iter().sum::<f64>() / 3.0;
            for z in [-3.0, 3.0] {
                pw.extend([g, -r, z, 1.0]);
            }
        }
        let wall = Nurbs {
            p: 3,
            q: 1,
            nu: 5,
            nv: 2,
            u: wall_u,
            v: vec![-3.0, -3.0, 3.0, 3.0],
            pw,
        };
        let mut fpw = Vec::new();
        for row in [
            [-1.0, -3.0, 0.0],
            [-1.0, 3.0, 0.0],
            [0.0, -3.0, 0.0],
            [0.0, 3.0, 0.0],
            [1.0, -3.0, -0.5],
            [1.0, 3.0, -0.5],
        ] {
            fpw.extend([row[0], row[1], row[2], 1.0]);
        }
        let floor = Nurbs {
            p: 1,
            q: 1,
            nu: 3,
            nv: 2,
            u: vec![-1.0, -1.0, 0.0, 1.0, 1.0],
            v: vec![-3.0, -3.0, 3.0, 3.0],
            pw: fpw,
        };
        let (x0, x1) = (-0.004, 0.0);
        let ln = NurbsCurve {
            p: 1,
            n: 2,
            u: vec![0.0, 0.0, 1.0, 1.0],
            pw: vec![x0, 0.0, r, 1.0, x1, 0.0, r, 1.0],
        };
        let x = |s: f64| x0 + (x1 - x0) * s;
        let at = SpanAt {
            s: Ivl::new(0.0, 1.0),
            xa: [x(0.0), r, x(0.0), 0.0],
            xb: [x(1.0), r, x(1.0), 0.0],
            ku: [0; 2],
            kv: [0; 2],
            leader: None,
            piecewise: true,
        };
        let (_, b) = guess_box(&at);
        // only the floor's fold is a low line: the wall's C^2 knot is hulled
        assert_eq!(low_lines_in([&wall, &floor], &b), [false, true]);
        let (e, on_piece) = gn_enclose_on_held_pieces(
            &k,
            [&wall, &floor],
            &ln,
            &at,
            [r, r],
            [-1.0, 1.0],
            0,
            2,
            None,
            [EndContinuation::default(); 2],
            [[x(0.5), r], [x(0.5), 0.0]],
        )
        .unwrap()
        .expect("proved on the held pieces");
        assert_eq!(on_piece, [false, true]);
        let wu = e.x[0].at(0, 0);
        assert!(wu.lo < kn && kn < wu.hi, "wall u {wu:?} crosses its knot");
        assert_eq!(feet_cross_a_knot([&wall, &floor], &e), [true, true]);
        assert!(!every_crossing_face_held([&wall, &floor], &e, on_piece));
    }

    /// #15183: a root on the circle's quarter knot just outside the guesses' box. The ball and
    /// cone of the quarter-knot test over pieces [0.5, 0.5 + h] (h = 0.004 halved as the
    /// certificate's levels halve it), whose start puts the cone foot exactly on `u = 0.25`
    /// (the leader's middle, theta = 90 degrees); the guesses' cone u is moved so their box
    /// starts a few ulps past the knot (wr698's edge 46 missed it by 2e-10). The one solve's
    /// contraction forms a box across the line, which it could never prove; that box goes
    /// cell by cell, and the feet are proved, on the closed form.
    #[test]
    fn a_root_on_a_knot_line_past_the_guesses_is_proved_cell_by_cell() {
        let k = Kernel::default();
        let (bot, r) = (5.0, 2.0);
        let a = 30.0_f64.to_radians();
        let foot_h = r * (1.0 - det::sin(a));
        let height = 2.0 * foot_h;
        let top = bot - height * det::tan(a);
        let fp = plane(Vec3::ZERO, Vec3::X, Vec3::Y);
        let fc = upright_cone(&k, bot, top, height);
        let rho = bot + r * (1.0 - det::sin(a)) / det::cos(a);
        let frame = Axis2Placement::new(Vec3::new(0.0, 0.0, r), Vec3::X, Vec3::Y);
        let leader = BSplineCurve::create_circle_segment(
            3,
            &frame,
            rho,
            60.0,
            120.0,
            NurbCircleParam::Quadratic,
        )
        .unwrap();
        let ln = NurbsCurve::of(&leader).unwrap();
        let (np, nc) = (nurbs(&k, &fp), nurbs(&k, &fc));
        let faces = [&fp, &fc];
        let lpt = |s: f64| leader.evaluate_point(s).unwrap();
        let foot_c = |s: f64| {
            let l = lpt(s);
            let q = (rho - r * det::cos(a)) / rho;
            Vec3::new(l.x * q, l.y * q, foot_h)
        };
        let (cu, cv) = nearest_uv(&nc, foot_c(0.3));
        let pc = nurbs_partials(
            &nc,
            span(&nc.u, nc.p, nc.nu, cu),
            span(&nc.v, nc.q, nc.nv, cv),
            cu,
            cv,
            1,
        );
        let nrm = vec3(pc.at(1, 0)).cross(vec3(pc.at(0, 1)));
        let out = Vec3::new(foot_c(0.3).x, foot_c(0.3).y, 0.0);
        let side_c = if nrm.dot(out) > 0.0 { 1.0 } else { -1.0 };
        let (rr, side) = ([r, r], [1.0, side_c]);
        let st = |s: f64| {
            let l = lpt(s);
            let (u, v) = nearest_uv(&nc, foot_c(s));
            station(&k, faces, &leader, s, [l.x, l.y, u, v], rr, side)
        };
        let ends = [EndContinuation::of(&fp), EndContinuation::of(&fc)];
        // the piece [0.5, 0.5 + h], its guesses' cone u lifted so their box starts a few ulps
        // past the knot (the real case's scale, wr698's edge 46: 2e-10)
        let piece = |h: f64| {
            let (sa, sb) = (0.5, 0.5 + h);
            let (sta, stb) = (st(sa), st(sb));
            let mut at = SpanAt {
                s: Ivl::new(sa, sb),
                xa: core::array::from_fn(|c| sta.x[c].at(0, 0)),
                xb: core::array::from_fn(|c| stb.x[c].at(0, 0)),
                ku: [0; 2],
                kv: [0; 2],
                leader: None,
                piecewise: true,
            };
            // the box's half width grows with |u| (its 1e-9 (1 + |m|)), so the lift is taken
            // twice, the second against the lifted box
            for _ in 0..2 {
                let (_, x0) = guess_box(&at);
                let lift = 0.25 - x0[2].lo + 8.0 * f64::EPSILON * 0.25;
                at.xa[2] += lift;
                at.xb[2] += lift;
            }
            at
        };
        let enclose = |at: &SpanAt| {
            gn_enclose_over(&k, [&np, &nc], &ln, at, rr, side, 0, 1, None, None, ends)
        };
        // cut as the certificate's levels cut a span: measured (15183-1p, the guesses lifted
        // by 1e-6 then), over the whole 0.004 the one solve's first box has q = 1.16, so it
        // never contracts and forms no box: the span's length, not the knot, which the levels
        // answer by halving
        let mut proved = None;
        for level in 0..=SPAN_MAX_LEVEL {
            let h = 0.004 / f64::from(1_u32 << level);
            let at = piece(h);
            let (_, x0) = guess_box(&at);
            assert!(
                x0[2].lo > 0.25 && x0[2].lo - 0.25 < 1.0e-14,
                "level {level}: the guesses' box {:?} is not just past the knot",
                x0[2]
            );
            assert_eq!(low_lines_in([&np, &nc], &x0), [false, false]);
            if let Some(e) = enclose(&at).unwrap() {
                proved = Some((level, at, e));
                break;
            }
        }
        let (level, at, e) = proved.expect("proved by SPAN_MAX_LEVEL");
        let u = e.x[2].at(0, 0);
        assert!(
            u.lo <= 0.25 && 0.25 <= u.hi,
            "the cone foot's u {u:?} misses the knot"
        );
        for s in [at.s.lo, at.s.hi] {
            let (l, c) = (lpt(s), foot_c(s));
            let fp_s = Vec3::new(l.x, l.y, 0.0);
            for (f, want) in [(0, fp_s), (1, c)] {
                let x = &e.f[f];
                let got = V3 {
                    x: x.a[0].c[0][0],
                    y: x.a[1].c[0][0],
                    z: x.a[2].c[0][0],
                };
                assert!(
                    holds(got, want),
                    "level {level}: foot {f} at s {s}: {want:?} not in {got:?}"
                );
            }
        }
    }

    /// #15183: the cell path's first box from a crossing is the hull of the one solve's first
    /// box and the crossing one, and each face's cells are read from the hull: here face 0
    /// crosses its line in the first box only (the crossing box is narrower there) and face 1
    /// in the crossing box only, so both are taken cell by cell.
    #[test]
    fn cells_after_a_crossing_are_read_from_the_hull() {
        let net = |u: Vec<f64>, rows: &[[f64; 3]]| {
            let mut pw = Vec::new();
            for row in rows {
                pw.extend([row[0], row[1], row[2], 1.0]);
            }
            Nurbs {
                p: 1,
                q: 1,
                nu: rows.len() / 2,
                nv: 2,
                u,
                v: vec![-3.0, -3.0, 3.0, 3.0],
                pw,
            }
        };
        let fold = || {
            net(
                vec![-1.0, -1.0, 0.0, 1.0, 1.0],
                &[
                    [-1.0, -3.0, 0.0],
                    [-1.0, 3.0, 0.0],
                    [0.0, -3.0, 0.0],
                    [0.0, 3.0, 0.0],
                    [1.0, -3.0, -0.5],
                    [1.0, 3.0, -0.5],
                ],
            )
        };
        let (f0, f1) = (fold(), fold());
        let flat = Ivl::new(-0.5, 0.5);
        let first = [Ivl::new(-0.01, 0.01), flat, Ivl::new(0.002, 0.004), flat];
        let crossing = [Ivl::new(0.001, 0.002), flat, Ivl::new(-0.01, 0.01), flat];
        assert_eq!(low_lines_in([&f0, &f1], &first), [true, false]);
        assert_eq!(low_lines_in([&f0, &f1], &crossing), [false, true]);
        let (x1, low) = from_the_crossing([&f0, &f1], &first, &crossing);
        assert_eq!(low, [true, true]);
        assert_eq!(x1[0], Ivl::new(-0.01, 0.01));
        assert_eq!(x1[2], Ivl::new(-0.01, 0.01));
    }

    /// The cell path's trigger is `knot_cuts`' refusal, box by box, across multiplicities: a
    /// cubic's simple knot (`C^2`, not low), double (`C^1`) and triple (`C^0`), and a rational
    /// circle's doubled quarter knot (`C^0` by count); boxes across, touching, beside and on
    /// the knot.
    #[test]
    fn the_trigger_is_knot_cuts_refusal() {
        let k = Kernel::default();
        let cone = nurbs(&k, &upright_cone(&k, 5.0, 3.0, 4.0));
        let mut nets: Vec<(Nurbs, f64)> = (1..=3).map(|m| (cubic_with_knot(m), 1.0)).collect();
        nets.push((cone, 0.25));
        for (n, at) in &nets {
            for (lo, hi) in [
                (at - 0.1, at + 0.1),
                (at - 0.1, *at),
                (*at, at + 0.1),
                (*at, *at),
                (at - 0.2, at - 0.1),
                (at + 0.1, at + 0.2),
            ] {
                assert_eq!(
                    crosses_low_line(&n.u, n.p, lo, hi, FEET_BOX_CONTINUITY),
                    knot_cuts(&n.u, n.p, n.nu, lo, hi, FEET_BOX_CONTINUITY).is_err(),
                    "degree {} knot {at} box [{lo}, {hi}]",
                    n.p
                );
            }
        }
    }

    /// A real `C^0` corner, not a circle: a ball of radius r rolled along y between the wall
    /// x = -r and a net folded at x = 0 (z = 0 for x <= 0, z = -m x past it: degree 1, a
    /// simple knot), its centre `(0, y, r)` above the fold. Its feet are `(-r, y, r)` and
    /// `(0, y, 0)`, on the fold, the box across it. For a pointwise use the feet are proved:
    /// the flat cell's root is the foot, the sloped cell's continued root `(-r m / sqrt(1 +
    /// m^2), ..)` lies off its own cell, so it is not a foot. For a use of order 2 the box is
    /// refused (`C^0` by count), nothing proved.
    #[test]
    fn a_foot_on_a_c0_fold_is_proved_for_a_pointwise_use_only() {
        let k = Kernel::default();
        let (r, m) = (1.0, 0.5);
        let net = |u: Vec<f64>, rows: &[[f64; 3]], v: [f64; 2]| {
            let mut pw = Vec::new();
            for row in rows {
                pw.extend([row[0], row[1], row[2], 1.0]);
            }
            Nurbs {
                p: 1,
                q: 1,
                nu: rows.len() / 2,
                nv: 2,
                u,
                v: vec![v[0], v[0], v[1], v[1]],
                pw,
            }
        };
        // the wall x = -r: u its y, v its z
        let wall = net(
            vec![-3.0, -3.0, 3.0, 3.0],
            &[
                [-r, -3.0, -3.0],
                [-r, -3.0, 3.0],
                [-r, 3.0, -3.0],
                [-r, 3.0, 3.0],
            ],
            [-3.0, 3.0],
        );
        // the fold: u its x (a knot at 0, simple), v its y
        let fold = net(
            vec![-1.0, -1.0, 0.0, 1.0, 1.0],
            &[
                [-1.0, -3.0, 0.0],
                [-1.0, 3.0, 0.0],
                [0.0, -3.0, 0.0],
                [0.0, 3.0, 0.0],
                [1.0, -3.0, -m],
                [1.0, 3.0, -m],
            ],
            [-3.0, 3.0],
        );
        // the leader: the centres' line, y = -2 + 4 s
        let ln = NurbsCurve {
            p: 1,
            n: 2,
            u: vec![0.0, 0.0, 1.0, 1.0],
            pw: vec![0.0, -2.0, r, 1.0, 0.0, 2.0, r, 1.0],
        };
        let y = |s: f64| -2.0 + 4.0 * s;
        // both nets' normals P_u x P_v point at the ball: (1, 0, 0) and (0, 0, 1)
        let (rr, side) = ([r, r], [1.0, 1.0]);
        let (sa, sb) = (0.4, 0.6);
        let at = SpanAt {
            s: Ivl::new(sa, sb),
            xa: [y(sa), r, 0.0, y(sa)],
            xb: [y(sb), r, 0.0, y(sb)],
            ku: [0; 2],
            kv: [0; 2],
            leader: None,
            piecewise: true,
        };
        let ends = [EndContinuation::default(); 2];
        let enclose = |order: usize| {
            gn_enclose_over(
                &k,
                [&wall, &fold],
                &ln,
                &at,
                rr,
                side,
                0,
                order,
                None,
                None,
                ends,
            )
        };
        let e = enclose(1).unwrap().expect("proved at order 1");
        let u = e.x[2].at(0, 0);
        assert!(
            u.lo <= 0.0 && 0.0 <= u.hi,
            "the fold's u box {u:?} misses the knot"
        );
        for s in [sa, sb] {
            let want = [Vec3::new(-r, y(s), r), Vec3::new(0.0, y(s), 0.0)];
            for (f, w) in want.into_iter().enumerate() {
                let x = &e.f[f];
                let got = V3 {
                    x: x.a[0].c[0][0],
                    y: x.a[1].c[0][0],
                    z: x.a[2].c[0][0],
                };
                assert!(holds(got, w), "foot {f} at s {s}: {w:?} not in {got:?}");
            }
        }
        assert!(
            enclose(2).unwrap().is_none(),
            "order 2 proved across a C^0 line"
        );
        let refused = nurbs_partials_over_box(&fold, -0.1, 0.1, -1.0, 1.0, 2, FEET_BOX_CONTINUITY);
        assert!(
            matches!(refused, Err(SolidError::Unsupported { .. })),
            "{refused:?}"
        );
    }

    #[test]
    fn a_curve_without_a_span_is_a_typed_failure() {
        let cn = NurbsCurve {
            p: 1,
            n: 2,
            u: vec![0.0; 4],
            pw: vec![0.0, 0.0, 0.0, 1.0, 1.0, 0.0, 0.0, 1.0],
        };
        let error = curve_derivs_over(&cn, Ivl::new(0.0, 0.0), 1, None).unwrap_err();
        assert_eq!(
            error,
            SolidError::blend(
                OP,
                BlendFailure::SectionDegenerate(SectionDegeneracy::NoSpanCoversInterval)
            )
        );
        assert_eq!(error.upstream_status(), Some(crate::error::SM_ERR));
    }

    /// A quarter circle r 0.2 about (−300, 0, 1), the rational quadratic: over a piece of
    /// width 2.4e-4, its derivatives enclosed about the point at the piece's middle are of
    /// the circle's size, where enclosed about the origin they are of 300's (the quotient's
    /// `w' C` terms); both meet the derivatives enclosed at points of the piece, and so
    /// does the moved point plus `about` the point.
    #[test]
    fn a_rational_curve_far_from_the_origin_is_enclosed_about_a_near_point() {
        let (r, w) = (0.2, core::f64::consts::FRAC_1_SQRT_2);
        let points = [(-300.0 + r, 0.0, 1.0), (-300.0 + r, r, w), (-300.0, r, 1.0)];
        let mut pw = Vec::new();
        for (x, y, weight) in points {
            pw.extend_from_slice(&[x * weight, y * weight, weight, weight]);
        }
        let cn = NurbsCurve {
            p: 2,
            n: 3,
            u: vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            pw,
        };
        let s = Ivl::new(0.5, 0.5 + 2.44e-4);
        let middle = curve_derivs_over(&cn, Ivl::from(s.mid()), 0, None).unwrap();
        let about = [middle[0].x.mid(), middle[0].y.mid(), middle[0].z.mid()];
        let plain = curve_derivs_over(&cn, s, 2, None).unwrap();
        let near = curve_derivs_over_about(&cn, s, 2, None, about).unwrap();
        let width = |i: Ivl| i.hi - i.lo;
        assert!(
            width(plain[1].x) > 100.0 * width(near[1].x),
            "{:?} against {:?}",
            plain[1].x,
            near[1].x
        );
        for d in 1..=2 {
            for i in [near[d].x, near[d].y, near[d].z] {
                assert!(width(i) < 1e-3, "order {d}: {i:?}");
            }
        }
        // at its start the quarter's middle: (−300 + r/√2, r/√2, 1), along (−1, 1)
        let half = r * core::f64::consts::FRAC_1_SQRT_2;
        let near_value = |i: Ivl, v: f64| i.lo <= v + 1e-12 && v - 1e-12 <= i.hi;
        assert!(near_value(near[0].x + Ivl::from(about[0]), -300.0 + half));
        assert!(near_value(near[0].y + Ivl::from(about[1]), half));
        assert!(near_value(near[0].z + Ivl::from(about[2]), 1.0));
        let along = near[1].x + near[1].y;
        assert!(along.lo <= 0.0 && 0.0 <= along.hi, "{along:?}");
        for t in [s.lo, s.mid(), s.hi] {
            let at = curve_derivs_over(&cn, Ivl::from(t), 2, None).unwrap();
            // both hold the derivative at t
            let holds = |a: Ivl, b: Ivl| a.lo <= b.hi && b.lo <= a.hi;
            for d in 1..=2 {
                for (a, b) in [
                    (near[d].x, at[d].x),
                    (near[d].y, at[d].y),
                    (near[d].z, at[d].z),
                ] {
                    assert!(holds(a, b), "order {d} at {t}: {b:?} apart from {a:?}");
                }
            }
            let point = [
                near[0].x + Ivl::from(about[0]),
                near[0].y + Ivl::from(about[1]),
                near[0].z + Ivl::from(about[2]),
            ];
            for (a, b) in point.into_iter().zip([at[0].x, at[0].y, at[0].z]) {
                assert!(holds(a, b), "point at {t}: {b:?} apart from {a:?}");
            }
        }
    }

    /// Soundness check of incremental `gn_enclose_over` and `gn_certify_span` on curved
    /// cylinder-plane fillet sections (both order-1 exact circle and G^2, away from and near
    /// the cylinder's focal distance): every enclosed foot and derivative holds the station's
    /// point solve across the span, and `gn_certify_span` certifies within target.
    #[test]
    fn incremental_enclosure_and_certificate_hold_on_curved_fillet_span() {
        let k = Kernel::default();
        let fp = plane(Vec3::ZERO, Vec3::X, Vec3::Y);
        for (big_r, r, outward) in [(3.0_f64, 1.0_f64, true), (10.0, 4.0, false)] {
            let mut cyl = Cone::new_cylinder_bounded(
                Vec3::new(0.0, 0.0, -2.0),
                Vec3::X,
                Vec3::Y,
                big_r,
                0.0,
                360.0,
                10.0,
                false,
                false,
                false,
            );
            cyl.make_nurb(&k).unwrap();
            let fc = Surface::from(cyl);
            let ball_r = if outward { big_r + r } else { big_r - r };
            let frame = Axis2Placement::new(Vec3::new(0.0, 0.0, r), Vec3::X, Vec3::Y);
            let leader = BSplineCurve::create_circle_segment(
                3,
                &frame,
                ball_r,
                10.0,
                80.0,
                NurbCircleParam::Quadratic,
            )
            .unwrap();
            let ln = NurbsCurve::of(&leader).unwrap();
            let (np, nc) = (nurbs(&k, &fp), nurbs(&k, &fc));
            let faces = [&fp, &fc];
            let lpt = |s: f64| leader.evaluate_point(s).unwrap();
            let foot_c = |s: f64| {
                let l = lpt(s);
                let q = big_r / ball_r;
                Vec3::new(l.x * q, l.y * q, r)
            };
            let (cu, cv) = nearest_uv(&nc, foot_c(0.45));
            let pc = nurbs_partials(
                &nc,
                span(&nc.u, nc.p, nc.nu, cu),
                span(&nc.v, nc.q, nc.nv, cv),
                cu,
                cv,
                1,
            );
            let nrm = vec3(pc.at(1, 0)).cross(vec3(pc.at(0, 1)));
            let to_center = lpt(0.45) - foot_c(0.45);
            let side_c = if nrm.dot(to_center) > 0.0 { 1.0 } else { -1.0 };
            let (rr, side) = ([r, r], [1.0, side_c]);
            let seed_at = |s: f64| {
                let l = lpt(s);
                let (u, v) = nearest_uv(&nc, foot_c(s));
                [l.x, l.y, u, v]
            };
            let (sa, sb) = (0.4, 0.42);
            let a = station(&k, faces, &leader, sa, seed_at(sa), rr, side);
            let b = station(&k, faces, &leader, sb, seed_at(sb), rr, side);
            for n in [0_usize, 2] {
                let enc = gn_enclose(
                    &k,
                    [&np, &nc],
                    &ln,
                    &a,
                    &b,
                    rr,
                    side,
                    n,
                    4 + TAYLOR,
                    None,
                    None,
                )
                .unwrap()
                .expect("enclosure must succeed on curved span");
                let tr = Trunc::new(2, n).unwrap();
                for &s in &[sa, 0.5 * (sa + sb), sb] {
                    let st = super::super::station::gn_solve_station(
                        &k,
                        faces,
                        &leader,
                        s,
                        seed_at(s),
                        rr,
                        side,
                        tr,
                        1e-12,
                    )
                    .unwrap();
                    for q in 0..4 {
                        for i in 0..=2 {
                            for e in 0..=n {
                                if n >= 1 && e >= n {
                                    continue;
                                }
                                let iv = enc.x[q].at(i, e);
                                let pt = st.x[q].at(i, e);
                                let slack = 1e-10 * (1.0 + pt.abs());
                                assert!(
                                    iv.lo - slack <= pt && pt <= iv.hi + slack,
                                    "outward={outward} n={n} s={s} x[{q}][{i}][{e}]: \
                                     {pt} not in {iv:?}"
                                );
                            }
                        }
                    }
                }
                let bound = gn_certify_span(
                    &k,
                    [&np, &nc],
                    &ln,
                    faces,
                    &leader,
                    &a,
                    &b,
                    rr,
                    side,
                    if n == 0 { 1 } else { n },
                    1e-3,
                    None,
                    None,
                    None,
                )
                .unwrap();
                assert!(
                    bound.is_finite() && bound <= 1e-3,
                    "outward={outward} n={n} bound={bound:e}"
                );
            }
        }
    }

    /// A centred Taylor model whose order passes the coefficient scratch keeps its top
    /// term: order 9, the middle's coefficients zero, the top 1 and delta 1, so
    /// coefficient 0 is `t^9`, which is 1 at `t = 1`.
    #[test]
    fn a_centred_model_past_its_scratch_keeps_its_top_term() {
        let mid = [Ivl::from(0.0); 9];
        let r = centred_tm_n::<10, 3>(&mid, Ivl::from(1.0), 9, 1.0);
        for t in [-1.0, 1.0] {
            let e = r.at(0).at(t);
            let want = if t > 0.0 { 1.0 } else { -1.0 };
            assert!(
                e.lo <= want && want <= e.hi,
                "coefficient 0 at t {t}: {e:?} misses {want}"
            );
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
