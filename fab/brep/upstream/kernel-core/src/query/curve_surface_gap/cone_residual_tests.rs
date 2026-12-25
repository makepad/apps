
    use super::super::{net_to_surface_bound, NetSurface};
    use crate::kernel::Kernel;
    use crate::math::det;
    use crate::math::Point2;
    use crate::math::{Point3, Vec3};
    use crate::surface::cone::Cone;
    use crate::surface::surface::Surface;

    /// Bounded cones and cylinders about the z axis through the origin, of every
    /// parameterisation the conversion branches on: `(name, cone, least radius, greatest radius)`.
    fn cones(k: &Kernel) -> Vec<(String, Surface, f64, f64)> {
        let mut out = Vec::new();
        for (bot, top) in [(2.0, 2.0), (2.0, 1.0), (0.5, 3.0), (12.5, 12.5)] {
            for (a0, a1) in [(0.0, 360.0), (0.0, 270.0), (30.0, 100.0), (-90.0, 180.0)] {
                for swap in [false, true] {
                    for inside_out in [false, true] {
                        let mut c = Cone::new_bounded(
                            Point3::ZERO,
                            Vec3::X,
                            Vec3::Y,
                            bot,
                            top,
                            a0,
                            a1,
                            3.0,
                            swap,
                            inside_out,
                            true,
                        );
                        c.make_nurb(k).unwrap();
                        let name =
                            format!("r {bot}..{top} angles {a0}..{a1} swap {swap} io {inside_out}");
                        out.push((
                            name,
                            Surface::from(c),
                            f64::min(bot, top),
                            f64::max(bot, top),
                        ));
                    }
                }
            }
        }
        out
    }

    /// The cone's net, and its net with every control point's `x, y` scaled by `1 + eps`
    /// (about the axis: the lifted net's point is the net's point so scaled, at the same
    /// parameters, its weights unchanged).
    fn nets(k: &Kernel, s: &Surface, eps: f64) -> (super::Nurbs, super::Nurbs) {
        let net = NetSurface::of(k, s, &[]).unwrap().unwrap().net;
        let mut lifted = net.clone();
        for c in lifted.pw.chunks_exact_mut(4) {
            c[0] *= 1.0 + eps;
            c[1] *= 1.0 + eps;
        }
        (net, lifted)
    }

    #[test]
    fn a_cone_net_lifted_off_its_cone_is_counted_in_the_bound() {
        // The lifted net's point is M N (M scales x, y by 1 + eps), N within `b0` (the
        // unlifted bound) of the cone's point S: |S − M N| ≥ |M N − N| − |N − S| ≥
        // eps r − b0, r the least radius over the net (the cone's least, its radius affine
        // in the height and the net's radius within b0 of the cone's).
        let k = Kernel::default();
        for eps in [1.0e-9, 1.0e-6, 1.0e-3] {
            for (name, s, r, _) in cones(&k) {
                let (net, lifted) = nets(&k, &s, eps);
                let b0 = net_to_surface_bound(&k, &s, &net).unwrap().unwrap();
                let b = net_to_surface_bound(&k, &s, &lifted)
                    .unwrap()
                    .unwrap_or_else(|| panic!("{name} eps {eps:e}: no bound"));
                let lift = eps * (r - b0) - b0;
                assert!(
                    b >= lift,
                    "{name} eps {eps:e}: bound {b:e} below the lift {lift:e}"
                );
                // and it is no looser than needed: the lift at the farthest radius, plus
                // the unlifted bound and the rounding (closed form: |M N − S| ≤ eps |N_xy|
                // + |N − S|)
                let reach = eps * (3.0 * 6.0 + 2.0 * r) + b0;
                assert!(b <= 1.0e3 * reach, "{name} eps {eps:e}: bound {b:e} loose");
            }
        }
    }

    #[test]
    fn the_bound_holds_inside_the_end_snap_windows() {
        // Not a proof (the bound is one): the distance measured at parameters inside the
        // windows where the conversion snaps to its domain's ends is under the bound.
        let k = Kernel::default();
        let eps = 1.0e-7;
        for (name, s, _, _) in cones(&k) {
            let (net, lifted) = nets(&k, &s, eps);
            let b = net_to_surface_bound(&k, &s, &lifted).unwrap().unwrap();
            let crate::surface::surface::SurfaceKind::Cone(c) = s.kind() else {
                unreachable!()
            };
            let (u, v) = (net.u.clone(), net.v.clone());
            let (u0, u1) = (u[net.p], u[net.nu]);
            let (v0, v1) = (v[net.q], v[net.nv]);
            for (su, sv) in [(true, false), (false, true)] {
                for t in [0.0, 1.0e-13, 5.0e-13, 9.0e-13, 2.0e-12] {
                    for end in [false, true] {
                        let along = |a: f64, b: f64| if end { b - t } else { a + t };
                        let uv = Point2::new(
                            if su { along(u0, u1) } else { 0.5 * (u0 + u1) },
                            if sv { along(v0, v1) } else { 0.5 * (v0 + v1) },
                        );
                        let p = s.evaluate_point(&k, uv).unwrap();
                        let n = c.rev.base.evaluate_point(uv).unwrap();
                        let m = Vec3::new(n.x * (1.0 + eps), n.y * (1.0 + eps), n.z);
                        let d = (p - m).length();
                        assert!(d <= b, "{name} at {uv:?}: {d:e} over {b:e}");
                    }
                }
            }
        }
    }

    /// The derived allowance a full turn adds: the seam snap of `Ellipse::step_inversion`
    /// moves a point whose rounded polar point is within `τ = 1e-7` (the default zone
    /// tolerance over 100) of the domain's end onto the seam, an angle of at most
    /// `asin(D / rx) ≤ (π/3) D / rx` off its own (`D ≤ rx / 2`), `D = L τ` plus the
    /// roundings (`L = 1`, the map's operator norm for an orthonormal frame and a round
    /// circle; the roundings under `1e-12 (1 + r)`), seen at the radius `r`
    /// (`|S − N| ≤ r Δα`), with 1% over for the `√(1 + g)` frame factor and the bound's own
    /// margins.
    fn seam_allowance(r: f64, rx: f64) -> f64 {
        std::f64::consts::FRAC_PI_3 * (1.0e-7 + 1.0e-12 * (1.0 + r)) * r / rx * 1.01
    }

    #[test]
    fn an_exact_cone_nets_distance_to_its_cone_is_enclosed_tightly() {
        let k = Kernel::default();
        for (name, s, _, r_max) in cones(&k) {
            let (net, _) = nets(&k, &s, 0.0);
            let b = net_to_surface_bound(&k, &s, &net)
                .unwrap()
                .unwrap_or_else(|| panic!("{name}: no bound"));
            let crate::surface::surface::SurfaceKind::Cone(c) = s.kind() else {
                unreachable!()
            };
            let circle = c.rev.polar_curve().unwrap();
            // the stored net is the cone up to its control points' rounding: a few ulps of
            // the size (3 + radius) of its points; the end snaps output the domain's end for
            // `σ` within `w ≈ 1e-12` of the circle's end, a real tear of up to `r ŝ w` (`ŝ`
            // the angle's speed in radians per `σ`: on a rational quadratic arc under 180° at
            // most 1.25 times its arc's mean, the end's `2 sin(φ/2) / φ` under 1; taken as
            // twice the circle's mean), counted over the window's piece (`2 w` wide, cut at
            // twice the window) and the bisection's floor (`4 EFF_ZERO (1 + |σ|)`): `r ŝ 8 w`,
            // `w` taken as `1.01e-12 (1 + |σ|)`; a full turn adds the seam snap's reach
            let nat = circle.base.natural_interval();
            let speed = 2.0 * (circle.anal_domain.length() / nat.length()).to_radians();
            let ends = nat.min().abs().max(nat.max().abs());
            let snap = r_max * speed * 8.0 * 1.01e-12 * (1.0 + ends);
            let seam = if circle.anal_domain.length() >= 360.0 - 1.0e-4 {
                seam_allowance(r_max, circle.radius_x)
            } else {
                0.0
            };
            assert!(
                b <= 1.0e-12 * (3.0 + r_max * 6.0) + snap + seam,
                "{name}: bound {b:e}"
            );
        }
    }

    /// The seam snap is real: on a full-turn cylinder of radius 12.5 the surface evaluated
    /// `5e-8` before its `u` domain's end is snapped onto the seam (its rounded polar point
    /// within `τ = 1e-7` of the end), more than `1e-8` from the exact net's point there
    /// (measured about `4.5e-8`), so no bound of a full-turn net under `1e-8` can hold (the
    /// `1e-9` the trims' tests asked before); the bound covers it.
    #[test]
    fn a_full_turn_cones_seam_snap_is_inside_the_bound() {
        let k = Kernel::default();
        let mut c = Cone::new_bounded(
            Point3::ZERO,
            Vec3::X,
            Vec3::Y,
            12.5,
            12.5,
            0.0,
            360.0,
            3.0,
            false,
            false,
            true,
        );
        c.make_nurb(&k).unwrap();
        let s = Surface::from(c.clone());
        let net = NetSurface::of(&k, &s, &[]).unwrap().unwrap().net;
        let b = net_to_surface_bound(&k, &s, &net).unwrap().unwrap();
        let d = c.rev.base.natural_uv_domain();
        let v = 0.5 * (d.v_interval().min() + d.v_interval().max());
        let uv = Point2::new(d.u_interval().max() - 5.0e-8, v);
        let p = s.evaluate_point(&k, uv).unwrap();
        let n = c.rev.base.evaluate_point(uv).unwrap();
        let gap = (p - n).length();
        assert!(gap > 1.0e-8, "the snap tears {gap:e}");
        assert!(gap <= b, "{gap:e} over the bound {b:e}");
    }

    #[test]
    fn a_window_edge_at_a_knot_takes_no_more_than_the_whole_net() {
        // #20643: a window is taken as the whole net's pieces that meet it, so a window edge
        // just off a knot or a polar end (inside a snap window) is no piece of its own: the
        // windowed bound is a maximum over a subset of the whole net's pieces, at most the
        // whole net's (a window cut inside a snap window took the snap's constant: 6 for a
        // whole-net bound of 1.5e-11 in heal.stitch file_extrusion2).
        let k = Kernel::default();
        let mut checked = 0;
        for (name, s, _, _) in cones(&k) {
            let crate::surface::surface::SurfaceKind::Cone(c) = s.kind() else {
                unreachable!()
            };
            let net = NetSurface::of(&k, &s, &[]).unwrap().unwrap().net;
            let whole = super::cone_net_residual(&k, c, &net).unwrap().unwrap();
            let (u0, u1) = (net.u[net.p], net.u[net.nu]);
            let (v0, v1) = (net.v[net.q], net.v[net.nv]);
            let mut edges: Vec<f64> = net.u.iter().chain(net.v.iter()).copied().collect();
            edges.sort_by(f64::total_cmp);
            edges.dedup();
            for &e in &edges {
                for t in [0.0, 5.0e-13, 3.6e-12] {
                    for at in [e - t, e + t] {
                        for w in [
                            [[at, u1], [v0, v1]],
                            [[u0, at], [v0, v1]],
                            [[u0, u1], [at, v1]],
                            [[u0, u1], [v0, at]],
                        ] {
                            let b = super::cone_net_residual_within(&k, c, &net, Some(w))
                                .unwrap()
                                .unwrap_or_else(|| panic!("{name} {w:?}: no bound"));
                            assert!(b <= whole, "{name} {w:?}: {b:e} over the whole {whole:e}");
                            checked += 1;
                        }
                    }
                }
            }
        }
        assert!(checked > 1000, "{checked}");
    }

    /// A net with a NaN control point gives no bound (`f64::max` would drop it from the
    /// loose bound's reach).
    #[test]
    fn a_net_cut_past_the_piece_budget_takes_the_loose_bound() {
        // (#20643 review) a cylinder's net as a polyline of 5000 sides along its circle: its
        // knots cut the sweep into more pieces than `MAX_PIECES`, which are not evaluated one
        // by one; the loose bound (past the radius) is taken instead of the chord's sag
        // (about 2.5e-6 here) the pieces would prove
        let k = Kernel::default();
        let mut c = Cone::new_bounded(
            Point3::ZERO,
            Vec3::X,
            Vec3::Y,
            12.5,
            12.5,
            0.0,
            360.0,
            3.0,
            false,
            false,
            true,
        );
        c.make_nurb(&k).unwrap();
        let s = Surface::from(c.clone());
        let d = c.rev.base.natural_uv_domain();
        let (u0, u1) = (d.u_interval().min(), d.u_interval().max());
        let (v0, v1) = (d.v_interval().min(), d.v_interval().max());
        let n = 5000;
        let us: Vec<f64> = (0..n)
            .map(|i| u0 + (u1 - u0) * i as f64 / (n - 1) as f64)
            .collect();
        let mut knots = vec![u0];
        knots.extend(&us);
        knots.push(u1);
        let mut pw = Vec::new();
        for &u in &us {
            for v in [v0, v1] {
                let p = c.rev.base.evaluate_point(Point2::new(u, v)).unwrap();
                pw.extend_from_slice(&[p.x, p.y, p.z, 1.0]);
            }
        }
        let net = super::Nurbs {
            p: 1,
            q: 1,
            nu: n,
            nv: 2,
            u: knots,
            v: vec![v0, v0, v1, v1],
            pw,
        };
        assert!(n > super::MAX_PIECES);
        let b = net_to_surface_bound(&k, &s, &net).unwrap().unwrap();
        assert!(b > 12.5, "{b:e}");
    }

    #[test]
    fn a_nan_net_gives_no_bound() {
        let k = Kernel::default();
        for (name, s, _, _) in cones(&k) {
            let (mut net, _) = nets(&k, &s, 0.0);
            if let Some(c) = net.pw.get_mut(0) {
                *c = f64::NAN;
            }
            let b = net_to_surface_bound(&k, &s, &net).unwrap();
            assert!(b.is_none(), "{name}: {b:?}");
        }
    }

    /// The kept-trim cover's bound (`trim_distance_bound`) on a full-turn cylinder counts the
    /// cone's distance off its net (#20643 review): the trim `W` is an iso line `e` before the
    /// `u` end, the curve `C` the net's image of it (a straight line along the axis), and
    /// the surface's image of `W` is the formula point, off the net by up to the residual.
    /// The bound holds the formula point's distance from `C` and the residual. (Within the
    /// seam snap, about 1e-7 before the end, no bound is given.)
    #[test]
    fn a_cylinders_kept_trim_bound_counts_its_net_residual() {
        use super::super::polynomial_pieces::trim_distance_bound;
        use crate::nurbs::b_spline_curve::BSplineCurve;
        use crate::nurbs::crv_basic::Curve as NurbCurve;
        use crate::nurbs::math::{CPoint, NOW};
        let k = Kernel::default();
        let mut c = Cone::new_bounded(
            Point3::ZERO,
            Vec3::X,
            Vec3::Y,
            12.5,
            12.5,
            0.0,
            360.0,
            3.0,
            false,
            false,
            true,
        );
        c.make_nurb(&k).unwrap();
        let s = Surface::from(c.clone());
        let residual =
            net_to_surface_bound(&k, &s, &NetSurface::of(&k, &s, &[]).unwrap().unwrap().net)
                .unwrap()
                .unwrap();
        let d = c.rev.base.natural_uv_domain();
        let (v0, v1) = (d.v_interval().min(), d.v_interval().max());
        let line = |a: Point3, b: Point3| {
            let n = NurbCurve::new(
                vec![
                    CPoint::new(a.x, a.y, a.z, NOW),
                    CPoint::new(b.x, b.y, b.z, NOW),
                ],
                1,
                vec![0.0, 0.0, 1.0, 1.0],
            )
            .unwrap();
            BSplineCurve::from_nurb(n, 3, false)
        };
        for e in [1e-2, 1e-3, 3e-4, 1e-4, 1e-5, 1e-6, 3e-7, 1.5e-7] {
            let u = d.u_interval().max() - e;
            let n0 = c.rev.base.evaluate_point(Point2::new(u, v0)).unwrap();
            let n1 = c.rev.base.evaluate_point(Point2::new(u, v1)).unwrap();
            let curve = line(n0, n1);
            let uv = line(Point3::new(u, v0, 0.0), Point3::new(u, v1, 0.0));
            let p = s
                .evaluate_point(&k, Point2::new(u, 0.5 * (v0 + v1)))
                .unwrap();
            let axis = (n1 - n0) * (1.0 / (n1 - n0).length());
            let off = p - n0;
            let across = (off - axis * off.dot(axis)).length();
            let g = trim_distance_bound(&k, &curve, [0.0, 1.0], &uv, [0.0, 1.0], &s, 1.0e-14, 0.0)
                .unwrap()
                .unwrap();
            assert!(g >= across, "{e:e}: {g:e} under {across:e}");
            // (the trim's box's residual: the seam's tear counted only near the seam)
            let net = NetSurface::of(&k, &s, &[]).unwrap().unwrap();
            let local = super::super::cone_net_offset(&k, &s, &net, Some(&uv))
                .unwrap()
                .unwrap();
            assert!(g >= local, "{e:e}: {g:e} under the residual {local:e}");
            assert!(local <= residual, "{e:e}: {local:e} over {residual:e}");
            if e >= 1e-4 {
                assert!(
                    local * 100.0 < residual,
                    "{e:e}: {local:e} not local against {residual:e}"
                );
            }
        }
    }

    /// An offset of a cone evaluates the cone's formula point plus the distance along its
    /// net's normal (#20643 review): at a nonzero distance it is off the net's offset by the
    /// base's tear, which the bisections' residual counts (it was `0`).
    #[test]
    fn an_offset_cones_seam_snap_is_inside_its_residual() {
        use super::super::bisection_residual;
        use crate::surface::offset_surface::OffsetSurface;
        let k = Kernel::default();
        let mut c = Cone::new_bounded(
            Point3::ZERO,
            Vec3::X,
            Vec3::Y,
            12.5,
            12.5,
            0.0,
            360.0,
            3.0,
            false,
            false,
            true,
        );
        c.make_nurb(&k).unwrap();
        let base = Surface::from(c.clone());
        let d = c.rev.base.natural_uv_domain();
        let v = 0.5 * (d.v_interval().min() + d.v_interval().max());
        let uv = Point2::new(d.u_interval().max() - 5.0e-8, v);
        let tear = (base.evaluate_point(&k, uv).unwrap() - c.rev.base.evaluate_point(uv).unwrap())
            .length();
        assert!(tear > 1.0e-8, "the snap tears {tear:e}");
        let s = Surface::from(OffsetSurface::new(&k, 1.5, base.clone(), true, 0).unwrap());
        // (the offset's point is the base's plus the distance along the net's normal)
        let step =
            (s.evaluate_point(&k, uv).unwrap() - base.evaluate_point(&k, uv).unwrap()).length();
        assert!((step - 1.5).abs() < 1.0e-12, "the offset steps {step}");
        let net = NetSurface::of_exact(&k, &s, &[]).unwrap().unwrap();
        assert!(net.offset.is_some());
        let r = bisection_residual(&k, &s, &net, None).unwrap().unwrap();
        assert!(tear <= r, "{tear:e} over the residual {r:e}");
    }

    /// The rational quadratic of the circle of radius `r` about the z axis at height `h` from
    /// `a` to `b` degrees (`b - a` under half a turn): the middle point on the bisector at
    /// `r / cos(θ / 2)`, of weight `cos(θ / 2)`.
    fn arc(
        r: f64,
        h: f64,
        a: f64,
        b: f64,
    ) -> crate::blend::fillet_section::certificate::NurbsCurve {
        let (a, b) = (a.to_radians(), b.to_radians());
        let half = 0.5 * (b - a);
        let m = 0.5 * (a + b);
        let w = det::cos(half);
        let rm = r / w;
        crate::blend::fillet_section::certificate::NurbsCurve {
            p: 2,
            n: 3,
            u: vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            pw: vec![
                r * det::cos(a),
                r * det::sin(a),
                h,
                1.0,
                rm * det::cos(m) * w,
                rm * det::sin(m) * w,
                h * w,
                w,
                r * det::cos(b),
                r * det::sin(b),
                h,
                1.0,
            ],
        }
    }

    /// The segment from `p` to `q`, of degree 1.
    fn segment(p: Point3, q: Point3) -> crate::blend::fillet_section::certificate::NurbsCurve {
        crate::blend::fillet_section::certificate::NurbsCurve {
            p: 1,
            n: 2,
            u: vec![0.0, 0.0, 1.0, 1.0],
            pw: vec![p.x, p.y, p.z, 1.0, q.x, q.y, q.z, 1.0],
        }
    }

    /// tangency-labs/solidcraft#23213: a circle on its coaxial cone or cylinder, and a segment
    /// along a ruling, are bounded in closed form at the rounding; the same circle lifted off
    /// the surface by `d` across the axis is bounded at least by its distance `d cos α` (`α`
    /// the semi-angle) and at most a rounding past `d`; a whole turn, and a sector of half a
    /// turn or more, are left to the bisection.
    #[test]
    fn a_circle_on_its_cone_and_a_ruling_are_bounded_in_closed_form() {
        use crate::surface::surface::SurfaceKind;
        let k = Kernel::default();
        let mut checked = 0;
        for (name, s, _, _) in cones(&k) {
            let SurfaceKind::Cone(c) = s.kind() else {
                panic!("{name}: not a cone");
            };
            let angles = c.rev.anal_uv_domain.u_interval();
            let (a0, a1) = (angles.min(), angles.max());
            let (r0, t) = (c.base_radius, c.tan_semi_angle());
            let h = 1.5;
            let r = r0 + t * h;
            let cos_alpha = 1.0 / (1.0 + t * t).sqrt();
            if a1 - a0 >= 360.0 {
                // Whole-turn cone (#31025): bounded in closed form including the seam-snap tear.
                let whole = arc(r, h, a0 + 10.0, a0 + 100.0);
                let on = super::cone_curve_gap_bound(&k, c, &whole, [0.0, 1.0])
                    .unwrap()
                    .unwrap_or_else(|| panic!("{name}: no bound on whole-turn cone"));
                assert!(on <= 2e-6 * (1.0 + r / r0.max(1e-3)), "{name}: {on:e}");
                for d in [1e-6, 1e-3, 0.1] {
                    let off = super::cone_curve_gap_bound(
                        &k,
                        c,
                        &arc(r + d, h, a0 + 10.0, a0 + 100.0),
                        [0.0, 1.0],
                    )
                    .unwrap()
                    .unwrap_or_else(|| panic!("{name}: no bound {d:e} off whole-turn cone"));
                    assert!(
                        off >= d * cos_alpha * (1.0 - 1e-9),
                        "{name}: {off:e} under {d:e}"
                    );
                    assert!(
                        off <= d * (1.0 + 1e-9) + on + 1e-12 * (1.0 + r),
                        "{name}: {off:e} over {d:e}"
                    );
                }
                // Full 360-degree multi-piece NURBS circle on the whole-turn cone.
                let full_circle =
                    crate::nurbs::b_spline_curve::BSplineCurve::create_circle_segment(
                        3,
                        &crate::geom::axis2_placement::Axis2Placement::new(
                            Point3::new(0.0, 0.0, h),
                            Vec3::X,
                            Vec3::Y,
                        ),
                        r,
                        0.0,
                        360.0,
                        crate::nurbs::b_spline_curve::p1::NurbCircleParam::Quadratic,
                    )
                    .unwrap();
                let full_cn =
                    crate::blend::fillet_section::certificate::NurbsCurve::of(&full_circle)
                        .unwrap();
                let ivl = full_circle.natural_interval();
                let full_bound =
                    super::cone_curve_gap_bound(&k, c, &full_cn, [ivl.min(), ivl.max()])
                        .unwrap()
                        .unwrap_or_else(|| panic!("{name}: no bound on full circle"));
                assert!(
                    full_bound <= 2e-6 * (1.0 + r / r0.max(1e-3)),
                    "{name}: full circle bound {full_bound:e}"
                );
                // Cancellation fires mid-traversal on a multi-span Bézier chain.
                let mut kc = Kernel::default();
                kc.set_cancel_token(crate::kernel::CancelToken::after_polls(1));
                let stopped = super::cone_curve_gap_bound(&kc, c, &full_cn, [ivl.min(), ivl.max()]);
                assert!(
                    matches!(&stopped, Err(e) if e.is_cancelled()),
                    "{name}: expected Cancelled mid-chain, got {stopped:?}"
                );
                let mut kc2 = Kernel::default();
                kc2.set_cancel_token(crate::kernel::CancelToken::after_polls(2));
                let dom = s.natural_uv_domain_with_nurb(&k).unwrap();
                let stopped_pub = super::super::curve_surface_gap_bound_within(
                    &kc2,
                    &s,
                    &dom,
                    &full_circle,
                    [ivl.min(), ivl.max()],
                    1e-8,
                    [1e-5, f64::INFINITY],
                    false,
                );
                assert!(
                    matches!(&stopped_pub, Err(e) if e.is_cancelled()),
                    "{name}: expected Cancelled through public query, got {stopped_pub:?}"
                );
                continue;
            }
            // the arc over the whole domain where it is under half a turn, else a part of it
            let (b0, b1) = if a1 - a0 < 179.0 {
                (a0, a1)
            } else {
                (a0 + 5.0, a0 + 150.0)
            };
            let on = super::cone_curve_gap_bound(&k, c, &arc(r, h, b0, b1), [0.0, 1.0])
                .unwrap()
                .unwrap_or_else(|| panic!("{name}: no bound on the cone"));
            assert!(on <= 1e-12 * (1.0 + r), "{name}: {on:e}");
            for d in [1e-9, 1e-6, 1e-3, 0.1] {
                let off = super::cone_curve_gap_bound(&k, c, &arc(r + d, h, b0, b1), [0.0, 1.0])
                    .unwrap()
                    .unwrap_or_else(|| panic!("{name}: no bound {d:e} off"));
                assert!(
                    off >= d * cos_alpha * (1.0 - 1e-9),
                    "{name}: {off:e} under {d:e}"
                );
                assert!(
                    off <= d * (1.0 + 1e-9) + 1e-12 * (1.0 + r),
                    "{name}: {off:e} over {d:e}"
                );
            }
            // a ruling at the middle angle, from the bottom to the top
            let m = (0.5 * (b0 + b1)).to_radians();
            let at = |v: f64| {
                let rv = r0 + t * v;
                Point3::new(rv * det::cos(m), rv * det::sin(m), v)
            };
            let ruling = super::cone_curve_gap_bound(&k, c, &segment(at(0.0), at(3.0)), [0.0, 1.0])
                .unwrap()
                .unwrap_or_else(|| panic!("{name}: no bound on the ruling"));
            assert!(ruling <= 1e-12 * (1.0 + r), "{name}: ruling {ruling:e}");
            // half a turn or more spans no sector
            if a1 - a0 > 200.0 {
                let wide = arc(r, h, a0 + 1.0, a0 + 181.0);
                assert_eq!(
                    super::cone_curve_gap_bound(&k, c, &wide, [0.0, 1.0]).unwrap(),
                    None,
                    "{name}"
                );
            }
            checked += 1;
        }
        assert!(checked >= 24, "{checked} partial cones checked");
    }

    /// tangency-labs/solidcraft#23213: a piece of `p + 1` points whose knots are not clamped is not the
    /// Bézier piece its control points would make, so it gets no closed-form bound.
    #[test]
    fn an_unclamped_piece_gets_no_closed_form_bound() {
        use crate::surface::surface::SurfaceKind;
        let k = Kernel::default();
        let (name, s, _, _) = cones(&k)
            .into_iter()
            .find(|(_, s, _, _)| {
                matches!(s.kind(), SurfaceKind::Cone(c)
                    if c.rev.anal_uv_domain.u_interval().length() < 360.0)
            })
            .unwrap();
        let SurfaceKind::Cone(c) = s.kind() else {
            panic!("{name}: not a cone");
        };
        let a0 = c.rev.anal_uv_domain.u_interval().min();
        let r = c.base_radius + c.tan_semi_angle() * 1.5;
        let clamped = arc(r, 1.5, a0 + 5.0, a0 + 60.0);
        assert!(
            super::cone_curve_gap_bound(&k, c, &clamped, [0.0, 1.0])
                .unwrap()
                .is_some(),
            "{name}"
        );
        let mut open = clamped.clone();
        open.u = vec![0.0, 0.1, 0.2, 0.8, 0.9, 1.0];
        assert_eq!(
            super::cone_curve_gap_bound(&k, c, &open, [0.2, 0.8]).unwrap(),
            None,
            "{name}"
        );
    }

    /// (#21609) A residual is kept under everything its sweep reads: asked again with the same
    /// cone, out-of-bounds flag, net and window, it is given back, bit for bit what a kernel
    /// that keeps nothing sweeps, with no second sweep; the cone's flag flipped, the net lifted
    /// or another window is swept on its own. The flag is flipped both ways a kernel flips it:
    /// on the cone and its generator, and on the cone's own surface only, in place, as the
    /// mass integration's unclamped scope does, which leaves the cone's content as it was. A
    /// `None` is never kept. A cancelled kernel gets its error, not the kept bound.
    #[test]
    fn a_kept_residual_is_the_swept_one_for_its_cone_flag_net_and_window() {
        use crate::surface::surface::SurfaceKind;
        let mut k = Kernel::default();
        let keeps_none = Kernel {
            memoize_curve_caches: false,
            ..Kernel::default()
        };
        let bits = |b: Option<f64>| b.map(f64::to_bits);
        let all = cones(&k);
        let mut checked = 0;
        for (name, s, _, _) in &all {
            let SurfaceKind::Cone(c) = s.kind() else {
                unreachable!()
            };
            let (net, lifted) = nets(&k, s, 1.0e-3);
            let (u0, u1) = (net.u[net.p], net.u[net.nu]);
            let (v0, v1) = (net.v[net.q], net.v[net.nv]);
            let mid = 0.5 * (u0 + u1);
            let windows = [
                None,
                Some([[u0, mid], [v0, v1]]),
                Some([[mid, u1], [v0, v1]]),
            ];
            let mut flipped = c.clone();
            flipped.set_out_of_bounds_enabled(!c.rev.is_out_of_bounds_enabled());
            let scoped = c.clone();
            scoped
                .rev
                .base
                .set_out_of_bounds_enabled_in_place(!c.rev.is_out_of_bounds_enabled());
            assert_ne!(
                scoped.rev.is_out_of_bounds_enabled(),
                c.rev.is_out_of_bounds_enabled(),
                "{name}"
            );
            let mut asked = Vec::new();
            for (ci, cone) in [c, &flipped, &scoped].into_iter().enumerate() {
                for (ni, n) in [&net, &lifted].into_iter().enumerate() {
                    for w in windows {
                        let swept = super::cone_net_residual_within(&keeps_none, cone, n, w);
                        let swept = swept.unwrap();
                        let before = k.work_counters.cone_net_residuals();
                        let first = super::cone_net_residual_within(&k, cone, n, w).unwrap();
                        let again = super::cone_net_residual_within(&k, cone, n, w).unwrap();
                        let sweeps = k.work_counters.cone_net_residuals() - before;
                        assert_eq!(bits(first), bits(swept), "{name} {w:?}");
                        assert_eq!(bits(again), bits(swept), "{name} {w:?}");
                        // (a window is keyed by its sweep range: one whose sweep range an
                        // earlier window of this cone and net had reads that one's bound)
                        let sweep = w.map(|[u, v]| {
                            let [lo, hi] = if cone.rev.swap_uv { v } else { u };
                            [lo.to_bits(), hi.to_bits()]
                        });
                        let seen = asked.contains(&(ci, ni, sweep));
                        asked.push((ci, ni, sweep));
                        let expected = match swept {
                            Some(_) if seen => 0,
                            Some(_) => 1,
                            None => 2,
                        };
                        assert_eq!(sweeps, expected, "{name} {w:?}: {swept:?}");
                        checked += 1;
                    }
                }
            }
        }
        assert_eq!(checked, all.len() * 18);

        let (name, s, _, _) = &all[0];
        let SurfaceKind::Cone(c) = s.kind() else {
            unreachable!()
        };
        let (net, _) = nets(&k, s, 0.0);
        let kept = super::cone_net_residual_within(&k, c, &net, None).unwrap();
        assert!(kept.is_some(), "{name}");
        let token = crate::kernel::CancelToken::default();
        k.set_cancel_token(token.clone());
        token.cancel();
        let stopped = super::cone_net_residual_within(&k, c, &net, None);
        assert!(
            matches!(&stopped, Err(e) if e.is_cancelled()),
            "{name}: {stopped:?}"
        );
    }

    /// check-once: windows that differ only along the net's linear direction (the trims of a
    /// thread's turns on its cylinder, one turn above the other) read one kept residual. The
    /// sweep reads only the window's sweep range ([`super::enclose`]), so the second window's
    /// answer is bit for bit what a kernel that keeps nothing sweeps for it, with no second
    /// sweep; a window with another sweep range is swept on its own.
    #[test]
    fn windows_along_the_linear_direction_share_one_residual() {
        use crate::surface::surface::SurfaceKind;
        let k = Kernel::default();
        let keeps_none = Kernel {
            memoize_curve_caches: false,
            ..Kernel::default()
        };
        let bits = |b: Option<f64>| b.map(f64::to_bits);
        let mut checked = 0;
        for (name, s, _, _) in &cones(&k) {
            let SurfaceKind::Cone(c) = s.kind() else {
                unreachable!()
            };
            let (net, _) = nets(&k, s, 1.0e-3);
            let (u0, u1) = (net.u[net.p], net.u[net.nu]);
            let (v0, v1) = (net.v[net.q], net.v[net.nv]);
            let (um, vm) = (0.5 * (u0 + u1), 0.5 * (v0 + v1));
            // the same sweep range, two ranges along the linear direction
            let (low, high) = if c.rev.swap_uv {
                ([[u0, um], [v0, vm]], [[um, u1], [v0, vm]])
            } else {
                ([[u0, um], [v0, vm]], [[u0, um], [vm, v1]])
            };
            let first = super::cone_net_residual_within(&k, c, &net, Some(low)).unwrap();
            if first.is_none() {
                continue;
            }
            let before = k.work_counters.cone_net_residuals();
            let read = super::cone_net_residual_within(&k, c, &net, Some(high)).unwrap();
            assert_eq!(
                k.work_counters.cone_net_residuals(),
                before,
                "{name}: no second sweep"
            );
            let swept = super::cone_net_residual_within(&keeps_none, c, &net, Some(high)).unwrap();
            assert_eq!(bits(read), bits(swept), "{name}");
            assert_eq!(bits(first), bits(swept), "{name}");
            // another sweep range is swept on its own
            let other = if c.rev.swap_uv {
                [[u0, u1], [vm, v1]]
            } else {
                [[um, u1], [v0, v1]]
            };
            super::cone_net_residual_within(&k, c, &net, Some(other)).unwrap();
            assert_eq!(k.work_counters.cone_net_residuals(), before + 1, "{name}");
            checked += 1;
        }
        assert!(checked > 0, "some cone's residual was found");
    }

    /// check-once: a piece of the whole net's sweep partition inside a window is bounded once
    /// and read back by every later window holding it. After the whole net (every piece kept),
    /// a window bisects only the pieces reaching past its sweep range, at most its two ends,
    /// and its bound is bit for bit the one a kernel keeping nothing sweeps.
    #[test]
    fn a_partition_piece_is_bounded_once_for_every_window_holding_it() {
        use crate::surface::surface::SurfaceKind;
        let k = Kernel::default();
        let keeps_none = Kernel {
            memoize_curve_caches: false,
            ..Kernel::default()
        };
        let bits = |b: Option<f64>| b.map(f64::to_bits);
        let mut checked = 0;
        for (name, s, _, _) in &cones(&k) {
            let SurfaceKind::Cone(c) = s.kind() else {
                unreachable!()
            };
            let (net, _) = nets(&k, s, 1.0e-3);
            if super::cone_net_residual(&k, c, &net).unwrap().is_none() {
                continue;
            }
            let (u0, u1) = (net.u[net.p], net.u[net.nu]);
            let (v0, v1) = (net.v[net.q], net.v[net.nv]);
            for f in [0.1, 0.37, 0.5, 0.83] {
                let window = if c.rev.swap_uv {
                    let vm = v0 + f * (v1 - v0);
                    [[u0, u1], [v0 + 0.5 * f * (v1 - v0), vm + 0.1 * (v1 - vm)]]
                } else {
                    let um = u0 + f * (u1 - u0);
                    [[u0 + 0.5 * f * (u1 - u0), um + 0.1 * (u1 - um)], [v0, v1]]
                };
                let before = k.work_counters.cone_residual_pieces();
                let read = super::cone_net_residual_within(&k, c, &net, Some(window)).unwrap();
                let bisected = k.work_counters.cone_residual_pieces() - before;
                assert!(
                    bisected <= 2,
                    "{name} {window:?}: {bisected} pieces bisected"
                );
                let swept =
                    super::cone_net_residual_within(&keeps_none, c, &net, Some(window)).unwrap();
                assert_eq!(bits(read), bits(swept), "{name} {window:?}");
                checked += 1;
            }
        }
        assert!(checked > 0, "some cone's residual was found");
    }

    #[test]
    fn cone_ruling_affine_fast_path_certifies_seams_and_rejects_adversarial_trims() {
        use super::super::{analytic_affine_trim_gap_bound, trim_same_parameter_gap_bound_within};
        use crate::curve::curve::Curve;
        use crate::curve::line::Line;
        use crate::nurbs::b_spline_curve::BSplineCurve;
        use crate::nurbs::crv_basic::Curve as NurbCurve;
        use crate::nurbs::math::{CPoint, NOW, NOZ};

        let k = Kernel::default();
        let make_uv_bspline = |a: Point2, b: Point2, t0: f64, t1: f64| -> Curve {
            let n = NurbCurve::new(
                vec![
                    CPoint::new(a.x, a.y, NOZ, NOW),
                    CPoint::new(b.x, b.y, NOZ, NOW),
                ],
                1,
                vec![t0, t0, t1, t1],
            )
            .unwrap();
            Curve::from(BSplineCurve::from_nurb(n, 2, false))
        };
        let make_3d_line = |p0: Point3, p1: Point3| -> Curve {
            let mut l = Line::from_points(p0, p1, 3);
            l.make_nurb().unwrap();
            Curve::from(l)
        };

        for origin in [Point3::ZERO, Point3::new(1.0e5, -2.0e5, 3.0e4)] {
            for (bot, top) in [(2.0, 2.0), (2.0, 0.5)] {
                for (a0, a1) in [(0.0, 360.0), (30.0, 190.0)] {
                    for swap in [false, true] {
                        for inside_out in [false, true] {
                            let mut c = Cone::new_bounded(
                                origin,
                                Vec3::X,
                                Vec3::Y,
                                bot,
                                top,
                                a0,
                                a1,
                                12.0,
                                swap,
                                inside_out,
                                true,
                            );
                            c.make_nurb(&k).unwrap();
                            let dom = c.rev.base.natural_uv_domain();
                            let s = Surface::from(c.clone());
                            let (sig0, sig1, lam0, lam1) = if swap {
                                (dom.min().y, dom.max().y, dom.min().x, dom.max().x)
                            } else {
                                (dom.min().x, dom.max().x, dom.min().y, dom.max().y)
                            };
                            let mk_uv = |sig: f64, lam: f64| {
                                if swap {
                                    Point2::new(lam, sig)
                                } else {
                                    Point2::new(sig, lam)
                                }
                            };
                            for sig_end in [sig0, sig1] {
                                // 1. Exact seam ruling (both full domain & sub-interval)
                                let uv0 = mk_uv(sig_end, lam0);
                                let uv1 = mk_uv(sig_end, lam1);
                                let p0 = s.evaluate_point(&k, uv0).unwrap();
                                let p1 = s.evaluate_point(&k, uv1).unwrap();
                                let c3 = make_3d_line(p0, p1);
                                let uv = make_uv_bspline(uv0, uv1, 0.0, 1.0);

                                let bound =
                                    analytic_affine_trim_gap_bound(&s, &c3, &uv, [0.0, 1.0], 1e-5)
                                        .expect("exact seam ruling should certify");
                                assert!(bound <= 1.0e-9, "seam bound too loose: {bound:e}");
                                for m in 0..=8 {
                                    let t = f64::from(m) / 8.0;
                                    let cp = c3.evaluate_point(&k, t).unwrap();
                                    let wp = uv.evaluate_point(&k, t).unwrap();
                                    let sp = s.evaluate_point(&k, Point2::new(wp.x, wp.y)).unwrap();
                                    let gap = (cp - sp).length();
                                    assert!(gap <= bound, "sampled gap {gap:e} > bound {bound:e}");
                                }

                                // 2. `trim_same_parameter_gap_bound_within` certifies with 0 cone_net_residual sweeps
                                let before = k.work_counters.cone_net_residuals();
                                let res = trim_same_parameter_gap_bound_within(
                                    &k,
                                    &s,
                                    &c3,
                                    &uv,
                                    [0.0, 1.0],
                                    1.0e-7,
                                    [1.0e-5, 1.0e-5],
                                    Some(64),
                                )
                                .unwrap();
                                assert!(res.is_some_and(|g| g <= 1.0e-5));
                                assert_eq!(
                                    k.work_counters.cone_net_residuals(),
                                    before,
                                    "cone ruling fast path should avoid cone_net_residual sweep"
                                );

                                // 3. Off-surface ruling shifted by 1e-3 must report >= 1e-3
                                let shifted = make_3d_line(
                                    p0 + Vec3::new(1.0e-3, 0.0, 0.0),
                                    p1 + Vec3::new(1.0e-3, 0.0, 0.0),
                                );
                                let off_bound = analytic_affine_trim_gap_bound(
                                    &s,
                                    &shifted,
                                    &uv,
                                    [0.0, 1.0],
                                    1e-5,
                                )
                                .expect("shifted seam ruling still gives valid upper bound");
                                assert!(
                                    off_bound >= 0.99e-3,
                                    "shifted bound {off_bound:e} failed soundness"
                                );
                            }

                            // 4. Non-seam interior ruling returns None (clean fallback)
                            let sig_mid = 0.5 * (sig0 + sig1);
                            let uv0 = mk_uv(sig_mid, lam0);
                            let uv1 = mk_uv(sig_mid, lam1);
                            let c3 = make_3d_line(
                                s.evaluate_point(&k, uv0).unwrap(),
                                s.evaluate_point(&k, uv1).unwrap(),
                            );
                            let uv_mid = make_uv_bspline(uv0, uv1, 0.0, 1.0);
                            assert!(analytic_affine_trim_gap_bound(
                                &s,
                                &c3,
                                &uv_mid,
                                [0.0, 1.0],
                                1e-5
                            )
                            .is_none());

                            // 5. Diagonal trim across sweep returns None (clean fallback)
                            let uv_diag =
                                make_uv_bspline(mk_uv(sig0, lam0), mk_uv(sig1, lam1), 0.0, 1.0);
                            assert!(analytic_affine_trim_gap_bound(
                                &s,
                                &c3,
                                &uv_diag,
                                [0.0, 1.0],
                                1e-5
                            )
                            .is_none());

                            // 6. Height genuinely outside clamping domain returns None
                            let uv_oob = make_uv_bspline(
                                mk_uv(sig0, lam0 - 1.0),
                                mk_uv(sig0, lam1 + 1.0),
                                0.0,
                                1.0,
                            );
                            assert!(analytic_affine_trim_gap_bound(
                                &s,
                                &c3,
                                &uv_oob,
                                [0.0, 1.0],
                                1e-5
                            )
                            .is_none());
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn cone_fitted_within_and_bound_stay_consistent_on_scale_1000_tiny_radius_cylinder() {
        use super::super::{
            trim_image_gap_bound_within_any, trim_image_gap_within,
            trim_same_parameter_gap_bound_within,
        };
        use crate::curve::curve::Curve;
        use crate::curve::line::Line;
        use crate::nurbs::b_spline_curve::BSplineCurve;
        use crate::nurbs::crv_basic::Curve as NurbCurve;
        use crate::nurbs::math::{CPoint, NOW, NOZ};

        let k = Kernel::default();
        // Scale-1000 r=1e-4 quarter cylinder (as on crown at scale 1000, d=1e-4):
        // `cone_net_residual_within` (~1.57e-4) exceeds tol=4e-5 and the cylinder's width
        // (~1.41e-4), so `keep_trim_covered`'s fitted before/after checks must evaluate both
        // the exact ruling and a slightly nudged trim under the same `TrimPair` prover while
        // `trim_same_parameter_gap_bound_within` still certifies the ruling with zero residual
        // sweeps.
        let mut c = Cone::new_bounded(
            Point3::new(57_000.0, 37_000.0, 22_000.0),
            Vec3::X,
            Vec3::Z,
            1.0e-4,
            1.0e-4,
            0.0,
            90.0,
            44_000.0,
            false,
            false,
            true,
        );
        c.make_nurb(&k).unwrap();
        let s = Surface::from(c.clone());
        let dom = c.rev.base.natural_uv_domain();
        let uv0 = Point2::new(dom.min().x, dom.min().y);
        let uv1 = Point2::new(dom.min().x, dom.max().y);
        let p0 = s.evaluate_point(&k, uv0).unwrap();
        let p1 = s.evaluate_point(&k, uv1).unwrap();
        let mut l = Line::from_points(p0, p1, 3);
        l.make_nurb().unwrap();
        let c3 = Curve::from(l);
        let uv = Curve::from(BSplineCurve::from_nurb(
            NurbCurve::new(
                vec![
                    CPoint::new(uv0.x, uv0.y, NOZ, NOW),
                    CPoint::new(uv1.x, uv1.y, NOZ, NOW),
                ],
                1,
                vec![0.0, 0.0, 1.0, 1.0],
            )
            .unwrap(),
            2,
            false,
        ));
        let uv_nudged = Curve::from(BSplineCurve::from_nurb(
            NurbCurve::new(
                vec![
                    CPoint::new(uv0.x + 1.0e-6, uv0.y, NOZ, NOW),
                    CPoint::new(uv1.x, uv1.y, NOZ, NOW),
                ],
                1,
                vec![0.0, 0.0, 1.0, 1.0],
            )
            .unwrap(),
            2,
            false,
        ));
        let tol = 4.0e-5;
        let floor = 4.0e-8;

        // 1. Same-parameter path keeps the zero-sweep cone-ruling fast path.
        let before_sweeps = k.work_counters.cone_net_residuals();
        let same_param = trim_same_parameter_gap_bound_within(
            &k,
            &s,
            &c3,
            &uv,
            [0.0, 1.0],
            floor,
            [tol, tol],
            Some(64),
        )
        .unwrap();
        assert!(
            same_param.is_some_and(|g| g <= tol),
            "same_param={same_param:?}"
        );
        assert_eq!(k.work_counters.cone_net_residuals(), before_sweeps);

        // 2. Fitted `within` and `bound_within_any` agree on the exact ruling and stay
        // consistent with the nudged trim (no false `keep_trim_covered` tolerance inflation).
        let within = trim_image_gap_within(&k, &s, &c3, &uv, [0.0, 1.0], floor, tol).unwrap();
        let bound_exact = trim_image_gap_bound_within_any(
            &k,
            &s,
            &c3,
            &uv,
            [0.0, 1.0],
            floor,
            [tol, f64::INFINITY],
            Some(64),
            false,
        )
        .unwrap();
        let bound_nudged = trim_image_gap_bound_within_any(
            &k,
            &s,
            &c3,
            &uv_nudged,
            [0.0, 1.0],
            floor,
            [tol, f64::INFINITY],
            Some(64),
            false,
        )
        .unwrap();
        assert_eq!(
            within,
            bound_exact.is_some_and(|b| b <= tol),
            "within={within} bound_exact={bound_exact:?}"
        );
        assert!(
            within,
            "the exact ruling lies on the r=1e-4 cylinder, bound={bound_exact:?}"
        );
        assert!(
            bound_nudged.is_some_and(|b| b <= tol),
            "nudged trim bound={bound_nudged:?}"
        );
    }

    /// #34632: a tiny partial cylinder (`r = 1e-4`, `[0°, 90°]`) far from the origin or at
    /// large coordinates must not have its polar conversion wrap an angle just below `a0` to
    /// `a0 + 360°` and clamp to `a1` (jumping across the entire 90° arc, `r * pi/2 = 1.57e-4`).
    #[test]
    fn tiny_partial_cylinder_far_from_origin_keeps_tight_residual() {
        use crate::surface::surface::{Surface, SurfaceKind};
        let k = Kernel::default();
        for (label, origin) in [
            ("60 m", Vec3::new(57_000.0, 37_000.0, 12_500.0)),
            ("far origin", Vec3::new(100_003.0, -199_997.0, 50_000.0)),
        ] {
            for (s0, s1) in [(0.0, 90.0), (270.0, 360.0), (-45.0, 45.0)] {
                let mut cyl = Cone::new_cylinder_bounded(
                    origin,
                    Vec3::X,
                    Vec3::Y,
                    1.0e-4,
                    s0,
                    s1,
                    22.0,
                    false,
                    false,
                    true,
                );
                cyl.make_nurb(&k).unwrap();
                let s = Surface::from(cyl);
                let SurfaceKind::Cone(c) = s.kind() else {
                    unreachable!()
                };
                let (net, _) = nets(&k, &s, 1.0e-5);
                let bound = super::cone_net_residual(&k, c, &net)
                    .unwrap()
                    .expect("bound must exist");
                assert!(
                    bound < 1.0e-6,
                    "{label} [{s0}, {s1}]: residual {bound:e} jumped across the arc"
                );
            }
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
