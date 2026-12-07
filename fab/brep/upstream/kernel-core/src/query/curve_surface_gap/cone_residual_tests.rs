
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
                let whole = arc(r, h, a0 + 10.0, a0 + 100.0);
                assert_eq!(
                    super::cone_curve_gap_bound(c, &whole, [0.0, 1.0]),
                    None,
                    "{name}"
                );
                continue;
            }
            // the arc over the whole domain where it is under half a turn, else a part of it
            let (b0, b1) = if a1 - a0 < 179.0 {
                (a0, a1)
            } else {
                (a0 + 5.0, a0 + 150.0)
            };
            let on = super::cone_curve_gap_bound(c, &arc(r, h, b0, b1), [0.0, 1.0])
                .unwrap_or_else(|| panic!("{name}: no bound on the cone"));
            assert!(on <= 1e-12 * (1.0 + r), "{name}: {on:e}");
            for d in [1e-9, 1e-6, 1e-3, 0.1] {
                let off = super::cone_curve_gap_bound(c, &arc(r + d, h, b0, b1), [0.0, 1.0])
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
            let ruling = super::cone_curve_gap_bound(c, &segment(at(0.0), at(3.0)), [0.0, 1.0])
                .unwrap_or_else(|| panic!("{name}: no bound on the ruling"));
            assert!(ruling <= 1e-12 * (1.0 + r), "{name}: ruling {ruling:e}");
            // half a turn or more spans no sector
            if a1 - a0 > 200.0 {
                let wide = arc(r, h, a0 + 1.0, a0 + 181.0);
                assert_eq!(
                    super::cone_curve_gap_bound(c, &wide, [0.0, 1.0]),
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
            super::cone_curve_gap_bound(c, &clamped, [0.0, 1.0]).is_some(),
            "{name}"
        );
        let mut open = clamped.clone();
        open.u = vec![0.0, 0.1, 0.2, 0.8, 0.9, 1.0];
        assert_eq!(
            super::cone_curve_gap_bound(c, &open, [0.2, 0.8]),
            None,
            "{name}"
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
