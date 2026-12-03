
    use super::*;
    use crate::math::Point3;
    use crate::nurbs::crv_basic::Curve as NurbCurve;
    use crate::nurbs::math::{CPoint, NOW};

    /// A line `lift` above a box's top face, inside it: its gap to the top face's plane is
    /// `lift` everywhere, so the bound is at least `lift` and, the line and the plane being
    /// polynomial, no more than rounding above it; the faces it is far from bound it far.
    #[test]
    fn a_line_above_a_face_is_bounded_by_its_height() {
        let mut k = Kernel::default();
        let b = crate::primitive::api_primitives::create_box(&mut k, Point3::ZERO, 1.0, 2.0, 3.0)
            .unwrap();
        let lift = 6.8e-5;
        let z = 3.0 + lift;
        let line = NurbCurve::new(
            vec![CPoint::new(0.2, 0.3, z, NOW), CPoint::new(0.7, 1.6, z, NOW)],
            1,
            vec![0.0, 0.0, 1.0, 1.0],
        )
        .unwrap();
        let line = BSplineCurve::from_nurb(line, 3, false);
        let mut bounds = Vec::new();
        for f in crate::query::api_queries::get_faces(&b).unwrap() {
            if let Some(g) = curve_face_gap_bound(&k, &b, f, &line, [0.0, 1.0], 1e-7).unwrap() {
                bounds.push(g);
            }
        }
        let nearest = bounds.iter().copied().fold(f64::INFINITY, f64::min);
        assert!(
            nearest >= lift && nearest <= lift * (1.0 + 1e-6),
            "{nearest:e} against {lift:e}: {bounds:?}"
        );
        // an empty or reversed range encloses nothing
        let top = crate::query::api_queries::get_faces(&b).unwrap();
        assert!(top.iter().all(|f| {
            curve_face_gap_bound(&k, &b, *f, &line, [0.5, 0.5], 1e-7)
                .unwrap()
                .is_none()
        }));
    }

    /// A cylinder face's bound counts the cone's distance off its net (#20643 review): each
    /// curve is the face net's image of an axial line at `e` before the `u` end, so its gap
    /// to the net is rounding, and the face's point there is the formula's, off it by up to
    /// the residual ([`net_to_surface_bound`]). The bound holds the formula point's distance
    /// from the line and the residual. (Within the seam snap, about 1e-7 before the end, the
    /// curve's nearest points jump across the seam and no bound is given.)
    #[test]
    fn a_cylinder_faces_gap_bound_counts_its_net_residual() {
        use crate::surface::surface::SurfaceKind;
        let mut k = Kernel::default();
        let b = crate::primitive::api_primitives::create_cylinder(&mut k, Point3::ZERO, 12.5, 3.0)
            .unwrap();
        let mut checked = 0;
        for f in crate::query::api_queries::get_faces(&b).unwrap() {
            let rec = b.face(f).unwrap();
            let Some(s) = rec.surface.as_ref() else {
                continue;
            };
            let s = s.clone_for_evaluation().unwrap();
            let SurfaceKind::Cone(c) = s.kind() else {
                continue;
            };
            let d = &rec.uv_domain;
            let (v0, v1) = (d.v_interval().min(), d.v_interval().max());
            for e in [1e-2, 1e-3, 3e-4, 1e-4, 1e-5, 1e-6, 3e-7, 1.5e-7] {
                let u = d.u_interval().max() - e;
                let n0 = c.rev.base.evaluate_point(Point2::new(u, v0)).unwrap();
                let n1 = c.rev.base.evaluate_point(Point2::new(u, v1)).unwrap();
                let line = NurbCurve::new(
                    vec![
                        CPoint::new(n0.x, n0.y, n0.z, NOW),
                        CPoint::new(n1.x, n1.y, n1.z, NOW),
                    ],
                    1,
                    vec![0.0, 0.0, 1.0, 1.0],
                )
                .unwrap();
                let line = BSplineCurve::from_nurb(line, 3, false);
                let axis = (n1 - n0) * (1.0 / (n1 - n0).length());
                let p = s
                    .evaluate_point(&k, Point2::new(u, 0.5 * (v0 + v1)))
                    .unwrap();
                let off = p - n0;
                let across = (off - axis * off.dot(axis)).length();
                let g = curve_face_gap_bound(&k, &b, f, &line, [0.0, 1.0], 1e-14)
                    .unwrap()
                    .unwrap();
                assert!(g >= across, "{e:e}: {g:e} under {across:e}");
                let (net, w) = correspondence(&k, &s, d, &line, [0.0, 1.0])
                    .unwrap()
                    .unwrap();
                let residual = cone_net_offset(&k, &s, &net, &w).unwrap().unwrap();
                assert!(
                    g >= residual,
                    "{e:e}: {g:e} under the residual {residual:e}"
                );
                // (the residual is the line's box's: the seam's tear only near the seam)
                let whole = net_to_surface_bound(&k, &s, &net.net).unwrap().unwrap();
                assert!(residual <= whole, "{e:e}: {residual:e} over {whole:e}");
                if e >= 1e-4 {
                    assert!(
                        residual * 100.0 < whole,
                        "{e:e}: {residual:e} not local against {whole:e}"
                    );
                }
            }
            checked += 1;
        }
        assert_eq!(checked, 1);
    }

    /// A trim's bound counts its cone's distance off the net over the trim's UV box only
    /// (#20643): on a full-turn cylinder of radius 12.5 the net is torn from the formula by
    /// up to 1.05e-7 at the seam (`Ellipse::step_inversion`'s snap), which a trim along an
    /// axial line halfway round never reaches. Its edge is the net's image of that line, so
    /// the trim's bound is rounding and the residual over its box; with the whole net's
    /// residual counted it carried the seam's tear (above 1e-8) and the stitch and kept-trim
    /// covers raised edges far from any seam by it.
    #[test]
    fn a_trim_away_from_the_seam_carries_no_seam_tear() {
        use crate::surface::surface::SurfaceKind;
        let mut k = Kernel::default();
        let b = crate::primitive::api_primitives::create_cylinder(&mut k, Point3::ZERO, 12.5, 3.0)
            .unwrap();
        let mut checked = 0;
        for f in crate::query::api_queries::get_faces(&b).unwrap() {
            let rec = b.face(f).unwrap();
            let Some(s) = rec.surface.as_ref() else {
                continue;
            };
            let mut s = s.clone_for_evaluation().unwrap();
            let _ = s.set_owner(None);
            let SurfaceKind::Cone(c) = s.kind() else {
                continue;
            };
            let d = &rec.uv_domain;
            let (u0, u1) = (d.u_interval().min(), d.u_interval().max());
            let (v0, v1) = (d.v_interval().min(), d.v_interval().max());
            let net = NetSurface::of(&k, &s, &[]).unwrap().unwrap();
            let whole = bisection_residual(&k, &s, &net, None).unwrap().unwrap();
            assert!(whole > 1e-8, "the seam tear {whole:e}");
            for at in [0.25, 0.5, 0.75] {
                let u = u0 + (u1 - u0) * at;
                let n0 = c.rev.base.evaluate_point(Point2::new(u, v0)).unwrap();
                let n1 = c.rev.base.evaluate_point(Point2::new(u, v1)).unwrap();
                let line = NurbCurve::new(
                    vec![
                        CPoint::new(n0.x, n0.y, n0.z, NOW),
                        CPoint::new(n1.x, n1.y, n1.z, NOW),
                    ],
                    1,
                    vec![0.0, 0.0, 1.0, 1.0],
                )
                .unwrap();
                let line = Curve::from(BSplineCurve::from_nurb(line, 3, false));
                let trim = NurbCurve::new(
                    vec![CPoint::new(u, v0, 0.0, 1.0), CPoint::new(u, v1, 0.0, 1.0)],
                    1,
                    vec![0.0, 0.0, 1.0, 1.0],
                )
                .unwrap();
                let trim = Curve::from(BSplineCurve::from_nurb(trim, 2, false));
                let (wn, _) = exact_curve_data(&trim, true).unwrap().unwrap();
                let local = bisection_residual(&k, &s, &net, nurbs_uv_box(&wn))
                    .unwrap()
                    .unwrap();
                assert!(local * 100.0 < whole, "{at}: {local:e} against {whole:e}");
                let g = trim_image_gap_bound(&k, &s, &line, &trim, [0.0, 1.0], 1e-14)
                    .unwrap()
                    .unwrap();
                assert!(g >= local, "{at}: {g:e} under the residual {local:e}");
                assert!(g < 1e-9, "{at}: {g:e} carries the seam tear {whole:e}");
                let at_once =
                    structured_trim_image_gap_bound(&k, &s, &line, &trim, [0.0, 1.0]).unwrap();
                if let Some(x) = at_once {
                    assert!(x >= local && x < 1e-9, "{at}: structured {x:e}");
                }
            }
            checked += 1;
        }
        assert_eq!(checked, 1);
    }

    /// A curve bowing within a plane parallel to a box's face is bounded against the face
    /// by its height to within a thousandth, whatever the bow, by the bound that drops every
    /// piece's ends afresh (#18166); one asked whether it is within a hundredth past the
    /// height is shown within it, and a bound past `over` is infinite.
    #[test]
    fn a_curve_bowing_over_a_face_is_bounded_by_its_height_as_the_pieces_shrink() {
        let mut k = Kernel::default();
        let b = crate::primitive::api_primitives::create_box(&mut k, Point3::ZERO, 1.0, 2.0, 3.0)
            .unwrap();
        let lift = 6.8e-5;
        let z = 3.0 + lift;
        let bow = NurbCurve::new(
            vec![
                CPoint::new(0.2, 0.3, z, NOW),
                CPoint::new(0.9, 0.5, z, NOW),
                CPoint::new(0.3, 1.7, z, NOW),
            ],
            2,
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        )
        .unwrap();
        let bow = BSplineCurve::from_nurb(bow, 3, false);
        let faces = crate::query::api_queries::get_faces(&b).unwrap();
        let run = |f, within: [f64; 2]| {
            curve_face_gap_bound_within(&k, &b, f, &bow, [0.0, 1.0], 1e-9, within).unwrap()
        };
        let tight: Vec<f64> = faces
            .iter()
            .filter_map(|&f| run(f, [f64::NEG_INFINITY, f64::INFINITY]))
            .collect();
        let nearest = tight.iter().copied().fold(f64::INFINITY, f64::min);
        assert!(
            nearest >= lift && nearest <= lift * (1.0 + 1e-3),
            "{nearest:e} against {lift:e}: {tight:?}"
        );
        let top = faces
            .iter()
            .copied()
            .find(|&f| run(f, [f64::NEG_INFINITY, f64::INFINITY]) == Some(nearest))
            .unwrap();
        let within = run(top, [1.01 * lift, f64::INFINITY]);
        assert!(
            within.is_some_and(|g| g >= lift && g <= 1.01 * lift),
            "{within:?}"
        );
        assert_eq!(run(top, [0.5 * lift, 0.5 * lift]), Some(f64::INFINITY));
        // an empty range encloses nothing
        assert!(curve_face_gap_bound_within(
            &k,
            &b,
            top,
            &bow,
            [0.5, 0.5],
            1e-9,
            [f64::NEG_INFINITY, f64::INFINITY]
        )
        .unwrap()
        .is_none());
    }

    /// The top face of a box (its plane `surface`, its UV domain mapped to `[0, 1]^2` by
    /// `uv`), its unit normal, and a curve of `cps` control points (degree `p`, knots
    /// `knots`, each point `at(f)` of fractions `f` of the domain, lifted `lift` along the
    /// normal) as a B-spline of dimension `dim`.
    struct Top {
        k: Kernel,
        surface: Surface,
        lo: Point2,
        size: Point2,
        normal: Point3,
    }

    impl Top {
        fn new() -> Self {
            let mut k = Kernel::default();
            let b =
                crate::primitive::api_primitives::create_box(&mut k, Point3::ZERO, 1.0, 2.0, 3.0)
                    .unwrap();
            for f in crate::query::api_queries::get_faces(&b).unwrap() {
                let rec = b.face(f).unwrap();
                let surface = rec.surface.clone().unwrap();
                let d = rec.uv_domain;
                let lo = Point2::new(d.min().x, d.min().y);
                let size = Point2::new(d.max().x - lo.x, d.max().y - lo.y);
                let at = |x: f64, y: f64| {
                    surface
                        .evaluate_point(&k, Point2::new(lo.x + x * size.x, lo.y + y * size.y))
                        .unwrap()
                };
                let (o, a, c) = (at(0.0, 0.0), at(1.0, 0.0), at(0.0, 1.0));
                if (o.z - 3.0).abs() > 1e-12
                    || (a.z - 3.0).abs() > 1e-12
                    || (c.z - 3.0).abs() > 1e-12
                {
                    continue;
                }
                let n = (a - o).cross(c - o);
                let normal = n * (1.0 / n.length());
                return Self {
                    k,
                    surface,
                    lo,
                    size,
                    normal,
                };
            }
            panic!("no top face");
        }

        fn uv(&self, f: [f64; 2]) -> Point3 {
            Point3::new(
                self.lo.x + f[0] * self.size.x,
                self.lo.y + f[1] * self.size.y,
                0.0,
            )
        }

        fn point(&self, f: [f64; 2], lift: f64) -> Point3 {
            let q = self.uv(f);
            self.surface
                .evaluate_point(&self.k, Point2::new(q.x, q.y))
                .unwrap()
                + self.normal * lift
        }

        fn curve(points: &[Point3], p: usize, knots: Vec<f64>, two_d: bool) -> Curve {
            let cps = points
                .iter()
                .map(|q| CPoint::new(q.x, q.y, q.z, NOW))
                .collect();
            let c = NurbCurve::new(cps, p, knots).unwrap();
            let mut c = BSplineCurve::from_nurb(c, 3, false);
            if two_d {
                c.convert_to_2d().unwrap();
            }
            Curve::from(c)
        }

        fn bound(&self, curve: &Curve, trim: &Curve) -> Option<f64> {
            trim_image_gap_bound(&self.k, &self.surface, curve, trim, [0.0, 1.0], 1e-9).unwrap()
        }
    }

    /// [`clamped_trim_gap_bound`] of a line `lift` above the plane patch over `[0, 1]` and
    /// its shadow as a trim over `[0.25, 1]` only (evaluated clamped before 0.25): the
    /// unclamped bound encloses nothing past the trim's domain; the clamped one holds the true
    /// distance of `C(0)` from the image, `sqrt((L / 4)^2 + lift^2)` (`L` the line's length),
    /// and is at most `lift` plus the sliver's `L / 4`, within the bisection's closing fraction.
    #[test]
    fn a_trim_clamped_inside_the_range_is_bounded() {
        let t = Top::new();
        let lift = 1.0 / 4096.0;
        let (a, b) = ([0.2, 0.3], [0.7, 0.6]);
        let mid = [0.325, 0.375];
        let (pa, pb) = (t.point(a, lift), t.point(b, lift));
        let curve = Top::curve(&[pa, pb], 1, vec![0.0, 0.0, 1.0, 1.0], false);
        let trim = Top::curve(&[t.uv(mid), t.uv(b)], 1, vec![0.25, 0.25, 1.0, 1.0], true);
        let unclamped =
            trim_image_gap_bound(&t.k, &t.surface, &curve, &trim, [0.0, 1.0], 1e-9).unwrap();
        assert!(unclamped.is_none());
        let g = clamped_trim_gap_bound(&t.k, &t.surface, &curve, &trim, [0.0, 1.0], 1e-9)
            .unwrap()
            .unwrap();
        let quarter = 0.25 * pa.distance(pb);
        let truth = (quarter * quarter + lift * lift).sqrt();
        assert!(g >= truth, "{g:e} against {truth:e}");
        assert!(
            g <= (lift + quarter) * (1.0 + 2.0 * CLOSE_RELATIVE),
            "{g:e} against {:e}",
            lift + quarter
        );
        // a trim whose domain holds the range is not this case
        let whole = Top::curve(&[t.uv(a), t.uv(b)], 1, vec![0.0, 0.0, 1.0, 1.0], true);
        assert!(
            clamped_trim_gap_bound(&t.k, &t.surface, &curve, &whole, [0.0, 1.0], 1e-9)
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn trim_subdivision_reuses_certified_endpoints() {
        let t = Top::new();
        let lift = 1.0 / 4096.0;
        let (a, b) = ([0.2, 0.3], [0.7, 0.6]);
        let knots = vec![0.0, 0.0, 1.0, 1.0];
        let trim = Top::curve(&[t.uv(a), t.uv(b)], 1, knots.clone(), true);
        let curve = Top::curve(&[t.point(a, lift), t.point(b, 2.0 * lift)], 1, knots, false);
        let net = NetSurface::of(&t.k, &t.surface, &[]).unwrap().unwrap();
        let (cn, _) = exact_curve_data(&curve, false).unwrap().unwrap();
        let (wn, _) = exact_curve_data(&trim, true).unwrap().unwrap();
        let range = [0.0, 1.0];
        let psi = hermite_psi(&[(0.0, 0.0), (1.0, 1.0)], range).unwrap();
        let sides = Sides {
            curve: &cn,
            trim: &wn,
            psi: &psi,
            curve_kinks: vec![],
            trim_kinks: vec![],
            range,
        };
        let mut endpoints = BTreeMap::new();
        let mut evaluations = 0;
        for [a, b] in [[0.0, 1.0], [0.0, 0.5], [0.5, 1.0], [0.0, 0.5]] {
            let direct = piece_reparametrised(&sides, &net, a, b, false, |at| {
                reparametrised_endpoint(&sides, &net, at)
            })
            .unwrap()
            .unwrap();
            let reused = piece_reparametrised(&sides, &net, a, b, false, |at| {
                cached_trim_endpoint(&mut endpoints, at, || {
                    evaluations += 1;
                    reparametrised_endpoint(&sides, &net, at)
                })
            })
            .unwrap()
            .unwrap();
            assert!(reused.ends >= (1.0 + b) * lift);
            let bits = |p: PieceBound| [p.ends, p.term, p.slack, p.with_slack].map(f64::to_bits);
            assert_eq!(bits(direct), bits(reused));
        }
        // The parent, two children and a repeated visit use only three distinct endpoints.
        assert_eq!(evaluations, 3);
    }

    /// A trim of the edge curve lifted `lift` off the plane, the curve parameterised at another
    /// speed than the trim (a quadratic with its middle point off centre along the line): the
    /// same-parameter gap counts that slip (here about a tenth of the line), but the trim's image
    /// lies `lift` from the curve, so the bound is at least `lift` (it is an upper bound of a
    /// distance at least `lift` at the ends) and within twice the bisection's closing fraction
    /// (`CLOSE_RELATIVE`) above it.
    #[test]
    fn a_trim_is_bounded_by_its_distance_not_its_parameter_slip() {
        let t = Top::new();
        let lift = 3.0e-4;
        let (a, b) = ([0.2, 0.3], [0.7, 0.6]);
        let mid = [0.2 + 0.7 * 0.5, 0.3 + 0.7 * 0.3];
        let trim = Top::curve(&[t.uv(a), t.uv(b)], 1, vec![0.0, 0.0, 1.0, 1.0], true);
        let curve = Top::curve(
            &[t.point(a, lift), t.point(mid, lift), t.point(b, lift)],
            2,
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            false,
        );
        let slip = (t.point([0.45, 0.45], 0.0) - curve.evaluate_point(&t.k, 0.5).unwrap()).length();
        assert!(slip > 100.0 * lift, "{slip:e}");
        let g = t.bound(&curve, &trim).unwrap();
        assert!(
            g >= lift && g <= lift * (1.0 + 2.0 * CLOSE_RELATIVE),
            "{g:e} against {lift:e}"
        );
    }

    /// WR-450 (#18923): the slipping trim of the test above, and the same trim with the curve's
    /// middle point at the line's centre (no slip). The same-parameter bound counts the slip
    /// (it is at least the gap at `t = 0.5`, an outward-rounded witness) where the Hausdorff
    /// bound does not, and with `over` below it the bound is turned away as infinite; without
    /// slip it is within the bisection's closing fraction of `lift`, as the Hausdorff bound.
    #[test]
    fn a_same_parameter_bound_counts_the_slip() {
        let t = Top::new();
        let lift = 3.0e-4;
        let (a, b) = ([0.2, 0.3], [0.7, 0.6]);
        let trim = Top::curve(&[t.uv(a), t.uv(b)], 1, vec![0.0, 0.0, 1.0, 1.0], true);
        let quadratic = |mid: [f64; 2]| {
            Top::curve(
                &[t.point(a, lift), t.point(mid, lift), t.point(b, lift)],
                2,
                vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
                false,
            )
        };
        let same = |curve: &Curve, over: f64| {
            trim_same_parameter_gap_bound_within(
                &t.k,
                &t.surface,
                curve,
                &trim,
                [0.0, 1.0],
                1e-9,
                [f64::NEG_INFINITY, over],
                None,
            )
            .unwrap()
        };
        let slipping = quadratic([0.2 + 0.7 * 0.5, 0.3 + 0.7 * 0.3]);
        let w = trim.evaluate_point(&t.k, 0.5).unwrap();
        let at_half = (t
            .surface
            .evaluate_point(&t.k, Point2::new(w.x, w.y))
            .unwrap()
            - slipping.evaluate_point(&t.k, 0.5).unwrap())
        .length();
        assert!(at_half > 100.0 * lift, "{at_half:e}");
        let g = same(&slipping, f64::INFINITY).unwrap();
        assert!(g >= at_half, "{g:e} against {at_half:e}");
        assert!(t.bound(&slipping, &trim).unwrap() < 2.0 * lift);
        assert_eq!(same(&slipping, 10.0 * lift), Some(f64::INFINITY));
        let even = quadratic([0.45, 0.45]);
        let g = same(&even, f64::INFINITY).unwrap();
        assert!(
            g >= lift && g <= lift * (1.0 + 2.0 * CLOSE_RELATIVE),
            "{g:e} against {lift:e}"
        );
    }

    /// A trim bowed off its curve (a quadratic whose middle point is pushed across the line in
    /// UV): the bound must cover the image's real distance from the curve, sampled here (a
    /// lower bound of the true maximum), so a trim off its edge is never certified close.
    #[test]
    fn a_trim_off_its_curve_is_not_bounded_close() {
        let t = Top::new();
        let (a, b) = ([0.2, 0.3], [0.7, 0.6]);
        let bow = [0.45 - 0.03, 0.45 + 0.05];
        let trim = Top::curve(
            &[t.uv(a), t.uv(bow), t.uv(b)],
            2,
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            true,
        );
        let curve = Top::curve(
            &[t.point(a, 0.0), t.point(b, 0.0)],
            1,
            vec![0.0, 0.0, 1.0, 1.0],
            false,
        );
        let (pa, pb) = (t.point(a, 0.0), t.point(b, 0.0));
        let dir = (pb - pa) * (1.0 / (pb - pa).length());
        let mut seen = 0.0_f64;
        for i in 0..=1000 {
            let w = trim.evaluate_point(&t.k, f64::from(i) / 1000.0).unwrap();
            let q = t
                .surface
                .evaluate_point(&t.k, Point2::new(w.x, w.y))
                .unwrap();
            let off = q - pa;
            seen = seen.max((off - dir * off.dot(dir)).length());
        }
        assert!(seen > 1e-2, "{seen:e}");
        let g = t.bound(&curve, &trim).unwrap();
        assert!(g >= seen && g <= 2.0 * seen, "{g:e} against {seen:e}");
    }

    /// A trim that first steps back by a nanometre over a sub-micron knot span, then runs along
    /// its curve, `lift` off it (#18166, fillet1019's face 0): the nearest parameters on that
    /// span all clamp to the start, so the cubic `ψ` has a zero slope at the span's end, and the
    /// gap after it, whose middle sits on the chord of its ends, lags the image by up to 4/27 of
    /// its width along the curve (some 2e-4 here). `ψ` is checked against the image at each
    /// gap's middle, so the bound stays within the bisection's closing fraction of `lift`.
    #[test]
    fn a_trim_that_turns_back_over_a_tiny_span_is_bounded_by_its_distance() {
        let t = Top::new();
        let lift = 1.0e-4;
        let (a, b) = ([0.2, 0.3], [0.7, 0.6]);
        let eps = 5.0e-7;
        let back = [a[0] - 1.0e-9 * 0.5, a[1] - 1.0e-9 * 0.3];
        let trim = Top::curve(
            &[t.uv(a), t.uv(back), t.uv(b)],
            1,
            vec![0.0, 0.0, eps, 1.0, 1.0],
            true,
        );
        let curve = Top::curve(
            &[t.point(a, lift), t.point(b, lift)],
            1,
            vec![0.0, 0.0, 1.0, 1.0],
            false,
        );
        let g = t.bound(&curve, &trim).unwrap();
        assert!(
            g >= lift && g <= lift * (1.0 + 2.0 * CLOSE_RELATIVE) + 1.0e-8,
            "{g:e} against {lift:e}"
        );
    }

    /// A trim `lift` off its curve whose image stops `short` of the curve's end along it: near
    /// the end the image's nearest curve point is short of the end, while `ψ(hi) = hi` holds
    /// `ψ` to it. The two curves are within `sqrt(lift^2 + short^2)` of each other (the image's
    /// end against the curve's), so the bound is at least that and within the bisection's
    /// closing fraction of it: `ψ` is refined only where it bows `C(ψ)` off the image, not
    /// toward the pinned end, which would make it ever steeper there.
    #[test]
    fn a_trim_that_stops_short_of_its_curve_end_is_bounded_by_its_distance() {
        let t = Top::new();
        let (lift, short) = (1.0e-4, 1.0e-5);
        let (a, b) = ([0.2, 0.3], [0.7, 0.6]);
        let (pa, pb) = (t.point(a, 0.0), t.point(b, 0.0));
        let f = 1.0 - short / (pb - pa).length();
        let end = [a[0] + f * (b[0] - a[0]), a[1] + f * (b[1] - a[1])];
        let trim = Top::curve(&[t.uv(a), t.uv(end)], 1, vec![0.0, 0.0, 1.0, 1.0], true);
        let curve = Top::curve(
            &[t.point(a, lift), t.point(b, lift)],
            1,
            vec![0.0, 0.0, 1.0, 1.0],
            false,
        );
        let d = (lift * lift + short * short).sqrt();
        let g = t.bound(&curve, &trim).unwrap();
        // (the curve's end is `d` from the image, which `d` holds up to the rounding of the
        // construction, well inside a part in 1e9; a bound missing the shortfall along the
        // curve would sit near `lift`, half a per cent below)
        assert!(
            g >= d * (1.0 - 1e-9) && g <= d * (1.0 + 2.0 * CLOSE_RELATIVE) + 1.0e-8,
            "{g:e} against {d:e}"
        );
    }

    /// A trim `h` off its curve where the curve starts with a short drop from near the trim's
    /// image to `h` below it: the image's nearest curve point jumps from the drop's top to the
    /// long stretch below, so the nearest parameters step there, however finely the trim is
    /// cut. `ψ` is not halved past what the bisection can split, so the bound stays near the
    /// distance between the two curves (at least `h`, at the ends) and is not held up by a step
    /// of `ψ` a few units in the last place wide (#18166, `single_face_fillet1019_8`).
    #[test]
    fn a_trim_whose_nearest_curve_point_jumps_is_bounded_by_its_distance() {
        let t = Top::new();
        let h = 2.0e-4;
        let (x0, x1, y) = (0.2, 0.7, 0.3);
        let trim = Top::curve(
            &[t.uv([x0, y + h]), t.uv([x1, y + h])],
            1,
            vec![0.0, 0.0, 1.0, 1.0],
            true,
        );
        let curve = Top::curve(
            &[
                t.point([x0, y + 0.9 * h], 0.0),
                t.point([x0 + 1.0e-6, y], 0.0),
                t.point([x1, y], 0.0),
            ],
            1,
            vec![0.0, 0.0, 1.0e-3, 1.0, 1.0],
            false,
        );
        let d = t.point([x1, y + h], 0.0).distance(t.point([x1, y], 0.0));
        let g = t.bound(&curve, &trim).unwrap();
        assert!(
            g >= d * (1.0 - 1.0e-9) && g <= 2.0 * d,
            "{g:e} against {d:e}"
        );
    }

    /// The bisection of `[0, 1]` (32 first pieces, floor `floor`) of pieces whose end values
    /// are `ends`, whose second term is `0.1 h²` and whose slack is `slack(a, h)`.
    fn bisect_with_slack(ends: f64, floor: f64, slack: impl Fn(f64, f64) -> f64) -> f64 {
        bisect(
            [0.0, 1.0],
            32,
            &[],
            CLOSE_RELATIVE,
            floor,
            [f64::NEG_INFINITY, f64::INFINITY],
            None,
            |a, b| {
                let h = b - a;
                Ok(PieceBound::with(ends, Ivl::from(0.1 * h * h), slack(a, h)))
            },
        )
        .unwrap()
        .unwrap()
    }

    /// `psi_at` is `ψ` where its enclosure is: inside [`psi_over`]'s enclosure of a point (to
    /// a few units in the last place), at the points it passes through and between them.
    #[test]
    fn psi_at_is_within_psi_over() {
        let points = [
            (0.0, 0.0),
            (0.1, 0.13),
            (0.25, 0.24),
            (0.25 + 1e-9, 0.2400001),
            (0.6, 0.55),
            (0.61, 0.62),
            (1.0, 1.0),
        ];
        let psi = hermite_psi(&points, [0.0, 1.0]).unwrap();
        for &(s, t) in &points {
            let at = psi_at(&psi, s, [0.0, 1.0]).unwrap();
            assert!(
                (at - t).abs() <= 4.0 * f64::EPSILON,
                "{s}: {at} against {t}"
            );
        }
        for i in 0..=1000 {
            let s = f64::from(i) / 1000.0;
            let at = psi_at(&psi, s, [0.0, 1.0]).unwrap();
            let r = psi_over(&psi, Ivl::from(s), 0, [0.0, 1.0])
                .unwrap()
                .unwrap()[0];
            let pad = 4.0 * f64::EPSILON;
            assert!(
                r.lo - pad <= at && at <= r.hi + pad,
                "{s}: {at} not in {r:?}"
            );
        }
        assert_eq!(psi_at(&psi, -1e-9, [0.0, 1.0]), None);
        assert_eq!(psi_at(&psi, 1.0 + 1e-9, [0.0, 1.0]), None);
    }

    /// A budget the open pieces outlast leaves a gap just within `enough` not enclosed, where
    /// the whole budget bounds the pieces it stops as they stand (#18166); a budget the pieces
    /// close within gives the bound without one, bit for bit.
    #[test]
    fn a_budget_run_out_is_not_enclosed() {
        let run = |relative: f64, enough: f64, budget: Option<usize>| {
            bisect(
                [0.0, 1.0],
                32,
                &[],
                relative,
                0.0,
                [enough, f64::INFINITY],
                budget,
                |a, b| {
                    let h = b - a;
                    Ok(PieceBound::with(1.0, Ivl::from(0.1 * h * h), 0.0))
                },
            )
            .unwrap()
        };
        // (closing at 0.1 h² <= 5e-14 needs pieces of 7e-7: more than 1 << 11)
        let just_within = 1.0 + 1.0e-13;
        assert_eq!(run(0.0, just_within, Some(1 << 11)), None);
        assert!(run(0.0, just_within, None).is_some_and(|g| g >= 1.0));
        // (closing at 0.1 h² <= 1e-3 needs no cut of the 32 first pieces)
        assert_eq!(
            run(CLOSE_RELATIVE, f64::NEG_INFINITY, Some(1 << 11)).map(f64::to_bits),
            run(CLOSE_RELATIVE, f64::NEG_INFINITY, None).map(f64::to_bits)
        );
    }

    /// A piece whose end values are NaN (a non-finite control point) leaves the gap not
    /// enclosed, with or without a budget: its bound's interval sum is the whole line
    /// (`Ivl::checked`), so it is never dropped by the `max` of the closed pieces' bounds while
    /// the rest pass as the gap's bound (#18166).
    #[test]
    fn a_nan_piece_bound_is_not_enclosed() {
        for budget in [None, Some(64)] {
            let gap = bisect(
                [0.0, 1.0],
                32,
                &[],
                CLOSE_RELATIVE,
                0.0,
                [f64::NEG_INFINITY, f64::INFINITY],
                budget,
                |a, b| {
                    let h = b - a;
                    let ends = if (0.25..0.5).contains(&a) {
                        f64::NAN
                    } else {
                        1.0
                    };
                    Ok(PieceBound::with(ends, Ivl::from(0.1 * h * h), 0.0))
                },
            )
            .unwrap();
            assert_eq!(gap, None, "budget {budget:?}");
        }
    }

    /// With a budget, a gap whose end values pass `enough` is bounded with every piece, not the
    /// budget, whether the end value past it comes before or after the budget runs out (the
    /// budget only stops the search for a bound at most `enough`), a piece whose bound is
    /// within the largest end value closes as it stands, and an end value past `over` gives an
    /// infinite bound at once (#18166).
    #[test]
    fn a_budget_stops_only_the_search_below_enough() {
        // (end values 1 at the middle, 0.5 elsewhere; a term 0.1 h² closes at h of 1e-6)
        let piece = |a: f64, b: f64| {
            let h = b - a;
            let ends = if a <= 0.5 && 0.5 <= b { 1.0 } else { 0.5 };
            Ok(PieceBound::with(ends, Ivl::from(0.1 * h * h), 0.0))
        };
        let run = |[enough, over]: [f64; 2], budget: Option<usize>| {
            bisect(
                [0.0, 1.0],
                32,
                &[],
                0.0,
                1.0e-13,
                [enough, over],
                budget,
                piece,
            )
            .unwrap()
        };
        // (past `enough` = 0.9 at the middle: the budget of 64 does not stop it)
        let g = run([0.9, f64::INFINITY], Some(64));
        assert!(
            g.is_some_and(|g| (1.0..=1.0 + 1.0e-12).contains(&g)),
            "{g:?}"
        );
        // (the first pieces, within 1e-4 of `enough` = 0.5 + 1e-13, spend the budget before the
        // middle shows an end value past it: they are cut on after it, and close within it)
        let g = run([0.5 + 1.0e-13, f64::INFINITY], Some(64));
        assert!(
            g.is_some_and(|g| (1.0..=1.0 + 1.0e-12).contains(&g)),
            "{g:?}"
        );
        // (within `enough` = 1.0 + 1e-13 everywhere: the budget stops it)
        assert_eq!(run([1.0 + 1.0e-13, f64::INFINITY], Some(64)), None);
        // (an end value past `over`)
        assert_eq!(run([0.9, 0.95], Some(64)), Some(f64::INFINITY));
    }

    /// The look at the end values (#19889) changes no bound: over end-value profiles below,
    /// at and above `enough`, pieces left unbounded, cut first pieces (as at the knots of a
    /// reparametrisation), pieces left unbounded between known ends and budgets,
    /// [`bisect_with_ends`] gives [`bisect`]'s answer bit for
    /// bit, and where the budget stops a gap within `enough` on a thousand first pieces it
    /// bounds one of them, not all.
    #[test]
    fn looking_at_the_end_values_changes_no_bound() {
        let profiles: [fn(f64) -> Option<f64>; 6] = [
            |t| Some(0.5 + 0.25 * t),
            |t| Some(if (0.7..=0.71).contains(&t) { 1.0 } else { 0.5 }),
            |t| (!(0.3..0.4).contains(&t)).then_some(0.5),
            |t| (!(0.3..0.4).contains(&t)).then_some(if t > 0.9 { 2.0 } else { 0.5 }),
            |t| Some(0.75 - 1.0e-4 * det::sin(40.0 * t)),
            |_| Some(0.75),
        ];
        let cuts: Vec<f64> = (1..1000).map(|i| f64::from(i) / 1000.0 + 1.0e-7).collect();
        for (n, profile) in profiles.iter().enumerate() {
            for corners in [&[][..], &cuts[..]] {
                for enough in [0.4, 0.75, 0.75 + 1.0e-13, 1.5, 3.0] {
                    for budget in [None, Some(64), Some(1 << 11)] {
                        for (over, lost) in [f64::INFINITY, 1.75]
                            .into_iter()
                            .flat_map(|over| [(over, false), (over, true)])
                        {
                            let mut calls = [0usize; 2];
                            let mut run = |with: bool| {
                                let calls = &mut calls[usize::from(with)];
                                let piece = |a: f64, b: f64| {
                                    *calls += 1;
                                    // (`lost`: pieces left unbounded with both ends known, as
                                    // a second term that cannot be bounded leaves them)
                                    if lost && (0.5..0.6).contains(&a) {
                                        return Ok(None);
                                    }
                                    let (Some(ga), Some(gb)) = (profile(a), profile(b)) else {
                                        return Ok(None);
                                    };
                                    let h = b - a;
                                    let ends = 0.0_f64.max(ga).max(gb);
                                    Ok(PieceBound::with(ends, Ivl::from(0.1 * h * h), 0.0))
                                };
                                let mut end = |t: f64| Ok(profile(t));
                                let ends: Option<&mut dyn FnMut(f64) -> Result<Option<f64>>> =
                                    if with { Some(&mut end) } else { None };
                                bisect_with_ends(
                                    [0.0, 1.0],
                                    32,
                                    corners,
                                    0.0,
                                    1.0e-13,
                                    [enough, over],
                                    budget,
                                    piece,
                                    ends,
                                )
                                .unwrap()
                                .map(f64::to_bits)
                            };
                            let (without, with) = (run(false), run(true));
                            let case = format!(
                                "profile {n}, {} cuts, enough {enough}, budget {budget:?}, \
                                 over {over}, lost {lost}",
                                corners.len()
                            );
                            assert_eq!(with, without, "{case}");
                            assert!(calls[1] <= calls[0], "{case}: {calls:?}");
                            // (a gap of 0.75 throughout, within `enough` = 0.75 + 1e-13 only by
                            // pieces far finer than a thousand first pieces)
                            if n == 5
                                && corners.len() == cuts.len()
                                && enough == 0.75 + 1.0e-13
                                && budget == Some(64)
                                && over == f64::INFINITY
                            {
                                assert_eq!(without, None, "{case}");
                                assert_eq!(calls[1], 1, "{case}: {calls:?}");
                                assert!(calls[0] > 1000, "{case}: {calls:?}");
                            }
                        }
                    }
                }
            }
        }
    }

    /// A cancellation that arrives once the budget has parked the first piece cancels the
    /// look at the end values ([`polled_end`]), as it cancelled the pieces the look stands in
    /// for, instead of the bound finishing as "not within" (Ok(None)).
    #[test]
    fn a_cancellation_during_the_look_at_the_end_values_cancels_it() {
        use crate::kernel::CancelToken;
        let cuts: Vec<f64> = (1..1000).map(|i| f64::from(i) / 1000.0 + 1.0e-7).collect();
        for cancel in [false, true] {
            let mut k = Kernel::default();
            let token = CancelToken::new();
            k.set_cancel_token(token.clone());
            let k = k;
            let piece = |a: f64, b: f64| {
                k.check_cancelled(OP)?;
                // (the cancellation arrives right after the first piece's poll)
                if cancel {
                    token.cancel();
                }
                let h = b - a;
                Ok(PieceBound::with(0.75, Ivl::from(0.1 * h * h), 0.0))
            };
            let mut look = polled_end(&k, |_| Ok(Some(0.75)));
            let gap = bisect_with_ends(
                [0.0, 1.0],
                32,
                &cuts,
                0.0,
                1.0e-13,
                [0.75 + 1.0e-13, f64::INFINITY],
                Some(64),
                piece,
                Some(&mut look),
            );
            if cancel {
                assert!(matches!(gap, Err(SolidError::Cancelled { .. })), "{gap:?}");
            } else {
                assert_eq!(gap.unwrap(), None);
            }
        }
    }

    /// A slack no cut shrinks (a trim past its surface's net, #18166) does not hold a piece
    /// open: over half the range the pieces carry a slack above the closing threshold, and
    /// cutting them down to the deepest level would spend the pieces the other half needs,
    /// whose second-order term then stays at its first pieces' size (1e-4, against a bound of
    /// at most `ends + slack + floor`).
    #[test]
    fn a_slack_no_cut_shrinks_does_not_hold_the_bisection_open() {
        let (ends, slack, floor) = (1.0e-6, 1.0e-6, 1.0e-7);
        let g = bisect_with_slack(ends, floor, |a, _| if a < 0.5 { slack } else { 0.0 });
        assert!(g >= ends + slack && g <= ends + slack + floor, "{g:e}");
    }

    /// A slack that a cut shrinks (a box wider than the trim's own overshoot past the net,
    /// halved with the piece) is cut down as before: closing on the second term alone would
    /// stop with the slack still 1e-6 (at a piece of 1e-3), ten times the floor, where cutting
    /// on brings it below the floor.
    #[test]
    fn a_slack_a_cut_shrinks_is_cut_down() {
        let (ends, floor) = (1.0e-6, 1.0e-7);
        let g = bisect_with_slack(ends, floor, |a, h| if a < 0.5 { 1.0e-3 * h } else { 0.0 });
        assert!(g >= ends && g <= ends + floor, "{g:e}");
    }

    /// Newton's step toward the nearest parameter is `(target - C) . C' / |C'|^2`: on a stretch
    /// where the curve is slow (here its first three control points 1e-9 apart) it overshoots
    /// to a far part of the curve, and the steps after need not come back (#18166, `brep_mirror`
    /// `mat0094`, a `ψ` point 0.011 off along the curve). The parameter returned is never
    /// farther from the target than the guess.
    #[test]
    fn the_nearest_parameter_is_never_farther_than_its_guess() {
        let k = Kernel::default();
        let at = |x: f64, y: f64| Point3::new(x, y, 0.0);
        let curve = Top::curve(
            &[at(0.0, 0.0), at(1.0e-9, 0.0), at(2.0e-9, 0.0), at(1.0, 1.0)],
            3,
            vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
            false,
        );
        let target = at(1.0e-6, 1.0e-3);
        let near = |t: f64| curve.evaluate_point(&k, t).unwrap().distance(target);
        for guess in [0.0, 1.0e-4, 1.0e-3] {
            let (t, _) = nearest_param(&k, &curve, target, guess, [0.0, 1.0]).unwrap();
            assert!(
                near(t) <= near(guess),
                "{guess:e}: {t:e} at {:e}, guess at {:e}",
                near(t),
                near(guess)
            );
        }
    }

    /// The bowed trim of [`a_trim_off_its_curve_is_not_bounded_close`] asked only whether it is
    /// above `over`: at or above its full bound the answer is that bound, below it infinity.
    #[test]
    fn a_bound_up_to_a_cutoff_answers_as_the_full_bound() {
        let t = Top::new();
        let (a, b) = ([0.2, 0.3], [0.7, 0.6]);
        let bow = [0.45 - 0.03, 0.45 + 0.05];
        let trim = Top::curve(
            &[t.uv(a), t.uv(bow), t.uv(b)],
            2,
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            true,
        );
        let curve = Top::curve(
            &[t.point(a, 0.0), t.point(b, 0.0)],
            1,
            vec![0.0, 0.0, 1.0, 1.0],
            false,
        );
        let up_to = |over: f64| {
            trim_image_gap_bound_up_to(&t.k, &t.surface, &curve, &trim, [0.0, 1.0], 1e-9, over)
                .unwrap()
                .unwrap()
        };
        let g = up_to(f64::INFINITY);
        assert_eq!(g, t.bound(&curve, &trim).unwrap());
        assert_eq!(up_to(g).to_bits(), g.to_bits());
        assert_eq!(up_to(2.0 * g).to_bits(), g.to_bits());
        assert_eq!(up_to(0.5 * g), f64::INFINITY);
    }

    /// A line edge whose point `P` is far from the piece, so its evaluation carries a slack
    /// (`line_evaluation_slack`), over a straight trim `lift` below it: asked whether the bound
    /// is above a cutoff between the bisected gap and the gap plus the slack, the answer is
    /// that it is (infinity), as the full bound says; at the full bound it is that bound.
    #[test]
    fn a_cutoff_counts_a_line_edges_slack() {
        use crate::curve::line::BoundedLineOptions;
        use crate::geom::extent1d::Extent1d;
        let t = Top::new();
        let lift = 2.0e-4;
        let (a, b) = ([0.2, 0.3], [0.7, 0.6]);
        let (pa, pb) = (t.point(a, lift), t.point(b, lift));
        let len = (pb - pa).length();
        let unit = (pb - pa) * (1.0 / len);
        let far = 1e6;
        let mut line = Line::bounded(
            pa - unit * far,
            unit,
            &Extent1d::from_min_max(far, far + len),
            &BoundedLineOptions::default(),
        );
        line.edit_parameterization(&Extent1d::from_min_max(0.0, 1.0))
            .unwrap();
        let slack = line_evaluation_slack(&line, false).unwrap();
        assert!(slack > 0.0, "{slack:e}");
        let curve = Curve::from(line);
        let trim = Top::curve(&[t.uv(a), t.uv(b)], 1, vec![0.0, 0.0, 1.0, 1.0], true);
        let up_to = |over: f64| {
            trim_image_gap_bound_up_to(&t.k, &t.surface, &curve, &trim, [0.0, 1.0], 1e-9, over)
                .unwrap()
                .unwrap()
        };
        let g = up_to(f64::INFINITY);
        assert_eq!(g, t.bound(&curve, &trim).unwrap());
        assert!(
            g >= lift && slack > g - g.next_down(),
            "{g:e}, slack {slack:e}"
        );
        assert_eq!(up_to(g).to_bits(), g.to_bits());
        // (at most the gap plus a part of the slack: the bisection's gap is below it)
        assert_eq!(up_to(g - 0.5 * slack), f64::INFINITY);
        assert_eq!(up_to(g.next_down()), f64::INFINITY);
    }

    /// A curve with a corner (a degree-1 polyline with an interior knot of full multiplicity)
    /// and its trim with the same corner, lifted `lift`: the corner is bounded by the Lipschitz
    /// term, which still closes, so the bound stays at least `lift` and within twice the
    /// bisection's closing fraction above it.
    #[test]
    fn a_trim_with_a_corner_is_bounded() {
        let t = Top::new();
        let lift = 2.0e-4;
        let pts = [[0.2, 0.3], [0.5, 0.7], [0.8, 0.35]];
        let knots = vec![0.0, 0.0, 0.5, 1.0, 1.0];
        let trim = Top::curve(&pts.map(|f| t.uv(f)), 1, knots.clone(), true);
        let curve = Top::curve(&pts.map(|f| t.point(f, lift)), 1, knots, false);
        let g = t.bound(&curve, &trim).unwrap();
        assert!(
            g >= lift && g <= lift * (1.0 + 2.0 * CLOSE_RELATIVE),
            "{g:e} against {lift:e}"
        );
        // a range past the curve's domain encloses nothing
        let past = trim_image_gap_bound(&t.k, &t.surface, &curve, &trim, [0.0, 1.5], 1e-9).unwrap();
        assert!(past.is_none());
    }

    /// [`curve_uv_gap_bound`] of a line `lift` above the bilinear plane patch z = 0 (x, y
    /// in 0..1), at the UV line under it with the same parameters: at least `lift` and no
    /// more than rounding above it. The same line read at the UV line's reversed parameters
    /// (the same image, other points) is bounded by its true gap, which at either end is
    /// the shadow's whole length (about 0.5831); an empty range encloses nothing. A corner of
    /// the curve inside a first piece (a spike to 1e-3 between two ends on the plane) is
    /// seen: the pieces are cut there.
    #[test]
    fn a_line_over_its_uv_line_is_bounded_by_its_height() {
        use crate::nurbs::b_spline_curve::KnotType;
        use crate::nurbs::b_spline_surface::{
            BSplineSurface, BSplineSurfaceForm, CanonicalSurfaceData,
        };
        let k = Kernel::default();
        let plane = BSplineSurface::create_canonical(&CanonicalSurfaceData {
            u_degree: 1,
            v_degree: 1,
            control_points: &[
                Point3::new(0.0, 0.0, 0.0),
                Point3::new(0.0, 1.0, 0.0),
                Point3::new(1.0, 0.0, 0.0),
                Point3::new(1.0, 1.0, 0.0),
            ],
            form: BSplineSurfaceForm::Unspecified,
            u_multiplicities: &[2, 2],
            v_multiplicities: &[2, 2],
            u_knots: &[0.0, 1.0],
            v_knots: &[0.0, 1.0],
            knot_type: KnotType::Unspecified,
            weights: Some(&[1.0; 4]),
            uv_domain: None,
        })
        .unwrap();
        let surface = Surface::from(plane);
        let line = |a: [f64; 3], b: [f64; 3]| {
            let c = NurbCurve::new(
                vec![
                    CPoint::new(a[0], a[1], a[2], NOW),
                    CPoint::new(b[0], b[1], b[2], NOW),
                ],
                1,
                vec![0.0, 0.0, 1.0, 1.0],
            )
            .unwrap();
            BSplineCurve::from_nurb(c, 3, false)
        };
        let lift = 4.2e-7;
        let curve = line([0.2, 0.3, lift], [0.7, 0.6, lift]);
        let uv = line([0.2, 0.3, 0.0], [0.7, 0.6, 0.0]);
        let g = curve_uv_gap_bound(&k, &curve, &uv, &surface, [0.0, 1.0], 1e-9)
            .unwrap()
            .unwrap();
        assert!(g >= lift && g <= lift * (1.0 + 1e-6), "{g:e}");
        let reversed = line([0.7, 0.6, 0.0], [0.2, 0.3, 0.0]);
        let g = curve_uv_gap_bound(&k, &curve, &reversed, &surface, [0.0, 1.0], 1e-9)
            .unwrap()
            .unwrap();
        // (at either end the curve is the shadow's length from its image: the whole gap, not
        // a part of it; its rounding is far below the 1e-12 allowed)
        let full = (0.5_f64 * 0.5 + 0.3 * 0.3 + lift * lift).sqrt();
        assert!(g >= full * (1.0 - 1e-12), "{g:e} against {full:e}");
        let empty = curve_uv_gap_bound(&k, &curve, &uv, &surface, [0.5, 0.5], 1e-9).unwrap();
        assert_eq!(empty, None);
        // (a corner of the curve inside a first piece, `[0, 1/32]`: the line over its UV
        // line but for a spike to 1e-3 at t = 1/64, back at t = 1/32; the piece's ends and
        // the spans' second derivatives are all 0, so only a cut at the corner sees it)
        let at = |t: f64| CPoint::new(0.2 + 0.5 * t, 0.3 + 0.3 * t, 0.0, NOW);
        let mut spike = at(1.0 / 64.0);
        spike.z = 1e-3;
        let c = NurbCurve::new(
            vec![at(0.0), spike, at(1.0 / 32.0), at(1.0)],
            1,
            vec![0.0, 0.0, 1.0 / 64.0, 1.0 / 32.0, 1.0, 1.0],
        )
        .unwrap();
        let spiked = BSplineCurve::from_nurb(c, 3, false);
        let g = curve_uv_gap_bound(&k, &spiked, &uv, &surface, [0.0, 1.0], 1e-9)
            .unwrap()
            .unwrap();
        assert!(g >= 1e-3, "{g:e}");
        // (a cancelled kernel stops the bisection: cancellation, not an unenclosed gap)
        let token = crate::kernel::CancelToken::default();
        token.cancel();
        let cancelled = Kernel {
            cancel: Some(token),
            ..Kernel::default()
        };
        let stopped = curve_uv_gap_bound(&cancelled, &curve, &uv, &surface, [0.0, 1.0], 1e-9);
        assert!(
            matches!(&stopped, Err(e) if e.is_cancelled()),
            "{stopped:?}"
        );
    }

    /// A half-unit piece of a line whose point `P` is `1e8` away: the piece lies near the origin,
    /// so its NURB's control points are small, but the analytic point `P + s V` rounds at the
    /// scale of `P` (its STEP parameter `s` is near `-1e8`), about `1e-8`. The slack is at
    /// least the measured distance between the analytic point and its NURB's point at every
    /// sampled parameter (this shows the measured gap only; the bound itself is derived), and
    /// a bound in the size of the control points alone (`γ_32` of `8 m`) falls short of it.
    #[test]
    fn a_line_piece_far_from_its_point_has_a_slack_at_the_point_scale() {
        use crate::curve::line::BoundedLineOptions;
        use crate::geom::extent1d::Extent1d;
        use crate::math::Vec3;
        let far = 1e8;
        for (dir, lo) in [
            (Vec3::new(1.0, 0.0, 0.0), -far + 0.25),
            (Vec3::new(3.0, 4.0, 12.0), -far + 0.1),
        ] {
            let unit = dir / dir.length();
            let p = Point3::new(far * unit.x, far * unit.y, far * unit.z);
            let mut line = Line::bounded(
                p,
                dir,
                &Extent1d::from_min_max(lo, lo + 0.5),
                &BoundedLineOptions::default(),
            );
            // (its NURB over `[0, 1]`: the STEP parameter is then computed from it, rounding
            // at the scale of `P`; over the STEP interval itself the NURB parameter carries
            // the same rounding and the two agree)
            line.edit_parameterization(&Extent1d::from_min_max(0.0, 1.0))
                .unwrap();
            let slack = line_evaluation_slack(&line, false).unwrap();
            let (cn, curve_slack) = exact_curve_data(&Curve::from(line.clone()), false)
                .unwrap()
                .unwrap();
            assert_eq!(slack.to_bits(), curve_slack.to_bits());
            let (t0, t1) = (cn.u[1], cn.u[2]);
            let q = |i: usize| [cn.pw[4 * i], cn.pw[4 * i + 1], cn.pw[4 * i + 2]];
            let (q0, q1) = (q(0), q(1));
            let m = q0.iter().chain(&q1).fold(0.0_f64, |a, x| a.max(x.abs()));
            assert!(m < 1.0, "the piece is near the origin: {m:e}");
            let old = crate::nurbs::math::gamma(32) * 8.0 * m;
            let mut measured = 0.0_f64;
            for i in 0..=1000 {
                let t = t0 + (t1 - t0) * f64::from(i) / 1000.0;
                let lam = (t - t0) / (t1 - t0);
                let a = line.evaluate_point(t);
                let d = [a.x, a.y, a.z]
                    .iter()
                    .zip(q0.iter().zip(&q1))
                    .map(|(a, (x0, x1))| a - ((1.0 - lam) * x0 + lam * x1))
                    .fold(0.0_f64, |s, d| s + d * d)
                    .sqrt();
                measured = measured.max(d);
            }
            assert!(measured > old, "{measured:e} against the old {old:e}");
            assert!(slack >= measured, "{slack:e} against {measured:e}");
            // and of the order of the point's rounding, not far beyond it
            assert!(slack < 1e-6, "{slack:e}");
        }
    }

    /// [`curve_uv_gap_lower_bound`] of a line `lift` above the bilinear plane patch z = 0 (x,
    /// y in 0..1) at its UV line: at every parameter the gap is exactly `lift`, and the lower
    /// bound is at most that (and at most [`curve_uv_gap_bound`]'s upper bound) and below it
    /// by no more than rounding, a UV point on the net's end (`u = 1`) included. Read at the
    /// reversed UV line, at `t = 0` the gap is the shadow's whole length. Nothing is enclosed
    /// at a parameter outside the domain or not finite, nor where the UV line runs far past
    /// the net's end.
    #[test]
    fn a_line_over_its_uv_line_has_its_height_as_lower_bound() {
        use crate::nurbs::b_spline_curve::KnotType;
        use crate::nurbs::b_spline_surface::{
            BSplineSurface, BSplineSurfaceForm, CanonicalSurfaceData,
        };
        let k = Kernel::default();
        let plane = BSplineSurface::create_canonical(&CanonicalSurfaceData {
            u_degree: 1,
            v_degree: 1,
            control_points: &[
                Point3::new(0.0, 0.0, 0.0),
                Point3::new(0.0, 1.0, 0.0),
                Point3::new(1.0, 0.0, 0.0),
                Point3::new(1.0, 1.0, 0.0),
            ],
            form: BSplineSurfaceForm::Unspecified,
            u_multiplicities: &[2, 2],
            v_multiplicities: &[2, 2],
            u_knots: &[0.0, 1.0],
            v_knots: &[0.0, 1.0],
            knot_type: KnotType::Unspecified,
            weights: Some(&[1.0; 4]),
            uv_domain: None,
        })
        .unwrap();
        let surface = Surface::from(plane);
        let line = |a: [f64; 3], b: [f64; 3]| {
            let c = NurbCurve::new(
                vec![
                    CPoint::new(a[0], a[1], a[2], NOW),
                    CPoint::new(b[0], b[1], b[2], NOW),
                ],
                1,
                vec![0.0, 0.0, 1.0, 1.0],
            )
            .unwrap();
            BSplineCurve::from_nurb(c, 3, false)
        };
        let lift = 4.2e-7;
        let lower = |c: &BSplineCurve, w: &BSplineCurve, t: f64| {
            curve_uv_gap_lower_bound(&k, c, w, &surface, t).unwrap()
        };
        // (to the net's end u = 1 at t = 1)
        let curve = line([0.2, 0.3, lift], [1.0, 0.6, lift]);
        let uv = line([0.2, 0.3, 0.0], [1.0, 0.6, 0.0]);
        let upper = curve_uv_gap_bound(&k, &curve, &uv, &surface, [0.0, 1.0], 1e-9)
            .unwrap()
            .unwrap();
        // the bound gives up rounding only: coordinates near 1 cost a few ulps of 1 (at
        // t = 1 the UV box rounds past the net's end, and the continuation's slack, about
        // 6e-15, is taken off)
        for t in [0.0, 0.25, 0.5, 0.75, 1.0] {
            let lo = lower(&curve, &uv, t).unwrap_or_else(|| panic!("t {t}: not enclosed"));
            assert!(
                lo <= lift && lo <= upper && lo >= lift - 1e-13,
                "t {t}: {lo:e} against {lift:e} (upper {upper:e})"
            );
        }
        let reversed = line([1.0, 0.6, 0.0], [0.2, 0.3, 0.0]);
        let full = (0.8_f64 * 0.8 + 0.3 * 0.3 + lift * lift).sqrt();
        let lo = lower(&curve, &reversed, 0.0).unwrap();
        assert!(lo <= full && lo >= full * (1.0 - 1e-12), "{lo:e} {full:e}");
        for t in [-0.5, 1.5, f64::NAN, f64::INFINITY] {
            assert_eq!(lower(&curve, &uv, t), None, "t {t}");
        }
        let far = line([0.2, 0.3, 0.0], [1.5, 0.3, 0.0]);
        let over = line([0.2, 0.3, lift], [1.5, 0.3, lift]);
        assert!(lower(&over, &far, 0.0).is_some());
        assert_eq!(lower(&over, &far, 1.0), None);
    }

    /// The top face (`z = 3`) of a 1 x 2 x 3 box: its surface, a plane with a net.
    fn top_plane(k: &mut Kernel) -> Surface {
        let b =
            crate::primitive::api_primitives::create_box(k, Point3::ZERO, 1.0, 2.0, 3.0).unwrap();
        for f in crate::query::api_queries::get_faces(&b).unwrap() {
            let s = crate::topology::face::p2::surface(&b, f)
                .unwrap()
                .unwrap()
                .clone();
            if let crate::surface::surface::p2::SurfaceKind::Plane(p) = s.kind() {
                let uv = p.project_point_to_uv_domain(Point3::new(0.5, 1.0, 7.0));
                if (s.evaluate_point(k, uv).unwrap().z - 3.0).abs() < 1e-12 {
                    return s;
                }
            }
        }
        panic!("no top face");
    }

    /// The UV of `p` dropped onto the plane `s`.
    fn plane_uv(s: &Surface, p: Point3) -> Point2 {
        match s.kind() {
            crate::surface::surface::p2::SurfaceKind::Plane(pl) => pl.project_point_to_uv_domain(p),
            _ => panic!("not a plane"),
        }
    }

    /// A line piece `lift` above a plane, matched to it at its two feet: every point is
    /// exactly `lift` above it, the line and the plane are polynomial, so the bound is at
    /// least `lift` and no more than rounding above it, either way round the parameters run.
    #[test]
    fn a_line_piece_above_a_plane_is_bounded_by_its_height() {
        let mut k = Kernel::default();
        let s = top_plane(&mut k);
        let lift = 6.8e-5;
        let (a, b) = (
            Point3::new(0.2, 0.3, 3.0 + lift),
            Point3::new(0.7, 1.6, 3.0 + lift),
        );
        let line = Curve::from(
            Line::create_line_segment(
                3,
                a,
                b,
                Some(&crate::geom::extent1d::Extent1d::from_min_max(0.0, 1.0)),
            )
            .unwrap(),
        );
        let (ua, ub) = (plane_uv(&s, a), plane_uv(&s, b));
        for (t, uv) in [([0.0, 1.0], [ua, ub]), ([1.0, 0.0], [ub, ua])] {
            let g = curve_piece_gap_bound(&k, &line, t, PieceTarget::Surface(&s, uv), 0.0, 1.0)
                .unwrap()
                .unwrap();
            assert!(
                g >= lift && g <= lift * (1.0 + 1e-6),
                "{g:e} against {lift:e}"
            );
        }
        // the half piece matched to the wrong half of the plane: the witness is a bound
        // only, so the bound grows with the mismatch, never below the true gap
        let mid = plane_uv(&s, Point3::new(0.45, 0.95, 3.0));
        let g = curve_piece_gap_bound(
            &k,
            &line,
            [0.0, 1.0],
            PieceTarget::Surface(&s, [ua, mid]),
            0.0,
            1.0,
        )
        .unwrap()
        .unwrap();
        assert!(g >= lift, "{g:e}");
    }

    /// A segment against a point off its middle: the farthest point of the segment is an
    /// end, `sqrt(0.25 + d^2)` away (the segment's second derivative is zero, so the bound
    /// is the end values and rounding).
    #[test]
    fn a_segment_against_a_point_is_bounded_by_its_farther_end() {
        let k = Kernel::default();
        let line = Curve::from(
            Line::create_line_segment(
                3,
                Point3::ZERO,
                Point3::new(1.0, 0.0, 0.0),
                Some(&crate::geom::extent1d::Extent1d::from_min_max(0.0, 1.0)),
            )
            .unwrap(),
        );
        let d = 3.0e-3;
        let want = (0.25_f64 + d * d).sqrt();
        let g = curve_piece_gap_bound(
            &k,
            &line,
            [0.0, 1.0],
            PieceTarget::Point(Point3::new(0.5, d, 0.0)),
            0.0,
            10.0,
        )
        .unwrap()
        .unwrap();
        assert!(
            g >= want && g <= want * (1.0 + 1e-9),
            "{g:e} against {want:e}"
        );
    }

    /// An arc of radius `r` over `2 theta` against its chord: the arc's middle is the
    /// sagitta `r (1 - cos theta)` from the chord, and the bound, whatever witness map is
    /// used, is no smaller; at a limit below the sagitta the certificate does not accept.
    #[test]
    fn an_arc_against_its_chord_is_bounded_by_at_least_the_sagitta() {
        let k = Kernel::default();
        let (r, deg) = (2.0_f64, 10.0_f64);
        let arc = Curve::from(
            crate::primitive::api_curves::create_arc(Point3::ZERO, r, -deg, deg).unwrap(),
        );
        let base = NurbsCurve::of(arc.b_spline_base().unwrap()).unwrap();
        let (t0, t1) = (base.u[base.p], base.u[base.n]);
        let th = deg.to_radians();
        let (a, b) = (
            Point3::new(r * det::cos(th), -r * det::sin(th), 0.0),
            Point3::new(r * det::cos(th), r * det::sin(th), 0.0),
        );
        let chord = Curve::from(
            Line::create_line_segment(
                3,
                a,
                b,
                Some(&crate::geom::extent1d::Extent1d::from_min_max(0.0, 1.0)),
            )
            .unwrap(),
        );
        let sagitta = r * (1.0 - det::cos(th));
        let g = curve_piece_gap_bound(
            &k,
            &arc,
            [t0, t1],
            PieceTarget::Curve(&chord, [0.0, 1.0]),
            0.0,
            1.0,
        )
        .unwrap()
        .unwrap();
        assert!(
            g >= sagitta && g < 2.0 * sagitta,
            "{g:e} against {sagitta:e}"
        );
        let tol = 0.5 * sagitta;
        let g = curve_piece_gap_bound(
            &k,
            &arc,
            [t0, t1],
            PieceTarget::Curve(&chord, [0.0, 1.0]),
            0.01 * tol,
            tol,
        )
        .unwrap()
        .unwrap();
        assert!(g > tol, "{g:e} accepted at {tol:e}");
    }

    /// The near-tangent counterexample to a reach argued from the crossing angle: a curve
    /// that touches the plane at both ends, `z = 3 + k u (1 - u)(u^2 + eps)`, nearly
    /// tangent at `u = 0` (slope `k eps`), whose middle bows `k / 8`-ish off it. Both ends
    /// lie on the plane, any reach argued from them accepts the piece; the certificate
    /// bounds the bow and refuses at a tolerance below it.
    #[test]
    fn a_piece_on_the_plane_at_both_ends_that_bows_off_it_is_refused() {
        let mut k = Kernel::default();
        let s = top_plane(&mut k);
        let (kk, eps) = (8.0e-4_f64, 1.0e-6_f64);
        // z - 3 in Bernstein form of degree 4: (0, k eps / 4, k eps / 3, k (eps + 1) / 4, 0)
        let z = [
            0.0,
            kk * eps / 4.0,
            kk * eps / 3.0,
            kk * (eps + 1.0) / 4.0,
            0.0,
        ];
        let pts = (0..5)
            .map(|i| CPoint::new(0.2 + 0.5 * i as f64 / 4.0, 0.5, 3.0 + z[i], NOW))
            .collect();
        let bez = NurbCurve::new(
            pts,
            4,
            vec![0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0, 1.0],
        )
        .unwrap();
        let bow = Curve::from(BSplineCurve::from_nurb(bez, 3, false));
        // the true largest gap, from the polynomial on a fine grid (a lower bound)
        let peak = (0..=1000)
            .map(|i| {
                let u = f64::from(i) / 1000.0;
                kk * u * (1.0 - u) * (u * u + eps)
            })
            .fold(0.0_f64, f64::max);
        let uv = [
            plane_uv(&s, Point3::new(0.2, 0.5, 3.0)),
            plane_uv(&s, Point3::new(0.7, 0.5, 3.0)),
        ];
        let tol = 0.5 * peak;
        let g = curve_piece_gap_bound(
            &k,
            &bow,
            [0.0, 1.0],
            PieceTarget::Surface(&s, uv),
            0.01 * tol,
            tol,
        )
        .unwrap()
        .unwrap();
        assert!(g > tol, "{g:e} accepted at {tol:e} (peak {peak:e})");
        let g = curve_piece_gap_bound(&k, &bow, [0.0, 1.0], PieceTarget::Surface(&s, uv), 0.0, 1.0)
            .unwrap()
            .unwrap();
        assert!(
            g >= peak && g <= peak * (1.0 + 1e-2),
            "{g:e} against {peak:e}"
        );
    }

    /// A cap circle: its planar face, its curve and the curve's interval.
    type CapCircle = (crate::topology::FaceId, BSplineCurve, [f64; 2]);

    /// A cylinder of radius 12.5 (a round tube's profile, #20373): each of its two cap
    /// circles (an ellipse's B-spline, with its interval) and its planar cap face.
    fn cap_circles() -> (Kernel, crate::topology::Brep, Vec<CapCircle>) {
        use crate::curve::curve::p2::CurveKind;
        let mut k = Kernel::default();
        let b = crate::primitive::api_primitives::create_cylinder(&mut k, Point3::ZERO, 12.5, 50.0)
            .unwrap();
        let mut out = Vec::new();
        for e in crate::query::api_queries::get_edges(&b).unwrap() {
            let rec = b.edge(e).unwrap();
            let Some(CurveKind::Ellipse(el)) = rec.curve.as_ref().map(Curve::kind) else {
                continue;
            };
            for f in crate::topology::edge::faces(&b, e, None).unwrap() {
                let s = b.face(f).unwrap().surface.as_ref().unwrap();
                if matches!(s.kind(), crate::surface::surface::SurfaceKind::Plane(_)) {
                    let ivl = rec.interval;
                    out.push((f, el.base().clone_exact(), [ivl.min(), ivl.max()]));
                }
            }
        }
        (k, b, out)
    }

    /// tangency-labs/solidcraft#23213: the walls of a capped extrusion of a 6 x 4 section whose
    /// two short sides are arcs (planes and partial cylinders, as SolidCraft runs it with every
    /// fix on). Every edge of every wall and cap is bounded against each of its faces without
    /// the bisection: an arc or a ruling on a cylinder in closed form
    /// ([`cone_residual::cone_curve_gap_bound`]), a line on a plane's border in the one piece
    /// between its ends ([`ruled_line_gap_bound`]), an arc in a cap by the plane bound. Before,
    /// the bisection cut the cap arcs on the cylinders into 192 pieces and the plane walls' side
    /// lines into their 32 first pieces, once for each join the stitch's covers proved.
    #[test]
    fn an_extrusion_with_arcs_bounds_its_edges_without_bisecting_them() {
        use crate::curve::arc::ArcDefinition;
        use crate::curve::curve::p2::CurveKind;
        use crate::curve::ellipse::Ellipse;
        use crate::math::Vec3;
        let mut k = Kernel {
            fixes: crate::kernel::UpstreamFixes::all(),
            ..Kernel::default()
        };
        let (w, h) = (3.0_f64, 2.0_f64);
        let r = (w * w + h * h).sqrt();
        let half = det::atan(h / w);
        let pi = core::f64::consts::PI;
        let line = |a: (f64, f64), b: (f64, f64)| {
            Curve::from(
                crate::primitive::api_curves::create_line_segment(
                    Point3::new(a.0, a.1, 0.0),
                    Point3::new(b.0, b.1, 0.0),
                )
                .unwrap(),
            )
        };
        let arc = |k: &Kernel, start: f64, end: f64| {
            let d = ArcDefinition {
                centre: Point3::ZERO,
                axis: Vec3::Z,
                reference: Vec3::X,
                radius: r,
                start,
                end,
            };
            Curve::from(Ellipse::arc(k, &d).unwrap())
        };
        let profile = [
            line((-w, -h), (w, -h)),
            arc(&k, -half, half),
            line((w, h), (-w, h)),
            arc(&k, pi - half, pi + half),
        ];
        let refs: Vec<Option<&Curve>> = profile.iter().map(Some).collect();
        let b = crate::sweep::api_brep::create_linear_sweep(&mut k, &refs, Vec3::Z, 46.0, true)
            .unwrap();
        let mut checked = (0, 0);
        for e in crate::query::api_queries::get_edges(&b).unwrap() {
            let rec = b.edge(e).unwrap();
            let curve = match rec.curve.as_ref().map(Curve::kind) {
                Some(CurveKind::Line(l)) => l.base_with_nurb().unwrap().into_owned(),
                Some(CurveKind::Ellipse(el)) => el.base().clone_exact(),
                Some(CurveKind::BSpline(bs)) => bs.clone_exact(),
                _ => continue,
            };
            let range = [rec.interval.min(), rec.interval.max()];
            for f in crate::topology::edge::faces(&b, e, None).unwrap() {
                let on_cylinder = matches!(
                    b.face(f).unwrap().surface.as_ref().unwrap().kind(),
                    crate::surface::surface::SurfaceKind::Cone(_)
                );
                let within = [1e-5, f64::INFINITY];
                let (g, pieces) =
                    curve_face_gap_bound_within_counted(&k, &b, f, &curve, range, 1e-8, within)
                        .unwrap();
                assert!(
                    g.is_some_and(|g| (0.0..=1e-9).contains(&g)),
                    "{e:?} on {f:?}: {g:?}"
                );
                assert!(pieces <= 1, "{e:?} on {f:?}: {pieces} pieces");
                if on_cylinder {
                    checked.0 += 1;
                } else {
                    checked.1 += 1;
                }
            }
        }
        // two cylinder walls and two plane walls of four edges each, two caps of four
        assert_eq!(checked, (8, 16), "edge-face pairs on cylinders and planes");
    }

    /// tangency-labs/solidcraft#23213: a straight degree-1 curve with a knot inside its range,
    /// its speed along the line jumping there, is not taken as one piece by the ruled-net bound (the
    /// piece's second-order term would not see the jump), nor is a quadratic with a simple
    /// interior knot, while the same line as one span is; and a curve 1 off the plane at its
    /// interior knot is bounded by at least 1.
    #[test]
    fn a_line_with_an_interior_knot_is_not_one_ruled_piece() {
        let (k, b, caps) = cap_circles();
        let (f, _, _) = caps.first().unwrap();
        let surface = b.face(*f).unwrap().surface.clone().unwrap();
        let cn = |pw: Vec<f64>, u: Vec<f64>| NurbsCurve {
            p: 1,
            n: pw.len() / 4,
            u,
            pw,
        };
        // along x on the cap's plane (z = 0 or 50), its speed jumping at t = 0.5
        let z = surface.evaluate_point(&k, Point2::new(0.5, 0.5)).unwrap().z;
        let kinked = cn(
            vec![0.0, 0.0, z, 1.0, 1.0, 0.0, z, 1.0, 10.0, 0.0, z, 1.0],
            vec![0.0, 0.0, 0.5, 1.0, 1.0],
        );
        assert!(!line_on_ruled_net(&k, &surface, &kinked, 0.0, 1.0).unwrap());
        let span = cn(
            vec![0.0, 0.0, z, 1.0, 10.0, 0.0, z, 1.0],
            vec![0.0, 0.0, 1.0, 1.0],
        );
        assert!(line_on_ruled_net(&k, &surface, &span, 0.0, 1.0).unwrap());
        // a simple interior knot of a quadratic (no kink there) counts as well
        let quadratic = NurbsCurve {
            p: 2,
            n: 4,
            u: vec![0.0, 0.0, 0.0, 0.5, 1.0, 1.0, 1.0],
            pw: vec![
                0.0, 0.0, z, 1.0, 1.0, 0.0, z, 1.0, 4.0, 0.0, z, 1.0, 10.0, 0.0, z, 1.0,
            ],
        };
        assert!(!line_on_ruled_net(&k, &surface, &quadratic, 0.0, 1.0).unwrap());
        // and a degree-1 curve 1 off the cap's plane at its interior knot is bounded by at
        // least that gap
        let lifted = NurbCurve::new(
            vec![
                CPoint::new(-2.0, 0.0, z, NOW),
                CPoint::new(0.0, 0.0, z + 1.0, NOW),
                CPoint::new(2.0, 0.0, z, NOW),
            ],
            1,
            vec![0.0, 0.0, 0.5, 1.0, 1.0],
        )
        .unwrap();
        let lifted = BSplineCurve::from_nurb(lifted, 3, false);
        let within = [1e-5, f64::INFINITY];
        let g = curve_face_gap_bound_within(&k, &b, *f, &lifted, [0.0, 1.0], 1e-8, within).unwrap();
        assert!(g.is_none_or(|g| g >= 1.0), "{g:?}");
    }

    /// `cn` rebuilt as a B-spline with each control point moved by `dz` along z.
    fn moved(cn: &NurbsCurve, dz: f64) -> BSplineCurve {
        let cps = cn
            .pw
            .chunks_exact(4)
            .map(|q| CPoint::new(q[0], q[1], (q[2] / q[3] + dz) * q[3], q[3]))
            .collect();
        let c = NurbCurve::new(cps, cn.p, cn.u.clone()).unwrap();
        BSplineCurve::from_nurb(c, 3, false)
    }

    /// #20373: a circle lying in its plane face is shown within `1e-5` by its control points
    /// alone. Before the plane bound the bisection cut each circle into about 8160 pieces (the
    /// straight map between two feet is a chord of the circle's image, its sagitta the
    /// second-order term), about 60 ms each in a release build.
    #[test]
    fn a_circle_in_its_plane_face_is_bounded_without_cutting_it() {
        let (k, b, caps) = cap_circles();
        assert_eq!(caps.len(), 2, "two cap circles, each on its cap");
        for (f, circle, range) in &caps {
            let within = [1e-5, f64::INFINITY];
            let (g, pieces) =
                curve_face_gap_bound_within_counted(&k, &b, *f, circle, *range, 1e-8, within)
                    .unwrap();
            assert!(g.is_some_and(|g| (0.0..=1e-5).contains(&g)), "{g:?}");
            assert!(pieces <= FIRST_PIECES, "{pieces} pieces");
            // the bisection alone shows the same: within `enough` (only the value differs,
            // and the contract leaves any value up to `enough`)
            let cut = Cell::new(0);
            let alone =
                bisected_face_gap_bound(&k, &b, *f, circle, *range, 1e-8, within, &cut).unwrap();
            assert!(alone.is_some_and(|g| g <= 1e-5), "{alone:?}");
            assert!(cut.get() > 1000, "{} pieces", cut.get());
        }
    }

    /// A circle `2e-5` off its cap's plane is `2e-5` from it everywhere: the plane bound is at
    /// least that, above `enough = 1e-5`, so the bisection decides, exactly as without the
    /// plane bound, and the gap is still caught.
    #[test]
    fn a_circle_off_its_plane_face_is_bisected_as_before() {
        let (k, b, caps) = cap_circles();
        let (f, circle, range) = caps.first().unwrap();
        let cn = NurbsCurve::of(circle).unwrap();
        let lift = 2e-5;
        let off = moved(&cn, lift);
        let surface = b.face(*f).unwrap().surface.clone().unwrap();
        let plane = plane_face_gap_bound(&k, &surface, &NurbsCurve::of(&off).unwrap(), *range)
            .unwrap()
            .unwrap();
        assert!(plane >= lift && plane <= lift * (1.0 + 1e-6), "{plane:e}");
        for within in [[1e-5, f64::INFINITY], [1e-5, 1e-5]] {
            let (g, pieces) =
                curve_face_gap_bound_within_counted(&k, &b, *f, &off, *range, 1e-8, within)
                    .unwrap();
            let cut = Cell::new(0);
            let alone =
                bisected_face_gap_bound(&k, &b, *f, &off, *range, 1e-8, within, &cut).unwrap();
            assert_eq!(g.map(f64::to_bits), alone.map(f64::to_bits));
            assert_eq!(pieces, cut.get());
            assert!(pieces > 0);
            assert!(g.is_some_and(|g| g >= lift), "{g:?}");
        }
    }

    /// A cancelled kernel stops the plane shortcut too: cancellation, never a bound
    /// (a review of #20416).
    #[test]
    fn a_cancelled_kernel_stops_the_plane_shortcut() {
        let (_, b, caps) = cap_circles();
        let (f, circle, range) = caps.first().unwrap();
        let token = crate::kernel::CancelToken::default();
        token.cancel();
        let cancelled = Kernel {
            cancel: Some(token),
            ..Kernel::default()
        };
        let within = [1e-5, f64::INFINITY];
        let stopped =
            curve_face_gap_bound_within_counted(&cancelled, &b, *f, circle, *range, 1e-8, within);
        assert!(
            matches!(&stopped, Err(e) if e.is_cancelled()),
            "{stopped:?}"
        );
    }

    /// A plane whose stored net is moved `1e-6` off its analytic plane (each corner along the
    /// normal): the net is still a plane, so [`plane_gap_bound`] would bound against it, but
    /// the corner probes of [`plane_face_gap_bound`] see the net and the plane disagree and
    /// give no bound; the bisection decides, exactly as without the shortcut.
    #[test]
    fn a_plane_with_its_net_off_the_plane_gets_no_plane_bound() {
        use crate::nurbs::b_spline_curve::p2::ControlPointForm;
        use crate::surface::surface::SurfaceKind;
        let (k, mut b, caps) = cap_circles();
        let (f, circle, range) = caps.first().unwrap();
        let cn = NurbsCurve::of(circle).unwrap();
        let mut surface = b.face(*f).unwrap().surface.clone().unwrap();
        let SurfaceKind::Plane(plane) = surface.kind_mut() else {
            panic!("a cap is a plane");
        };
        let net = plane.base_mut();
        for (i, j) in [(0, 0), (0, 1), (1, 0), (1, 1)] {
            let (p, w) = net
                .control_point(ControlPointForm::NonRational, i, j)
                .unwrap();
            let moved = Point3::new(p.x, p.y, p.z + 1e-6);
            net.set_control_point(ControlPointForm::NonRational, i, j, moved, w)
                .unwrap();
        }
        // the moved net alone still takes the circle as lying in it, 1e-6 off
        let stored = NetSurface::of(&k, &surface, &[]).unwrap().unwrap().net;
        let g = plane_gap_bound(&cn, &stored, *range).unwrap();
        assert!(g >= 0.9e-6, "{g:e}");
        // the face's own surface is probed against the analytic plane at the corners
        assert_eq!(
            plane_face_gap_bound(&k, &surface, &cn, *range).unwrap(),
            None
        );
        b.face_mut(*f).unwrap().surface = Some(surface);
        let within = [1e-5, f64::INFINITY];
        let (g, pieces) =
            curve_face_gap_bound_within_counted(&k, &b, *f, circle, *range, 1e-8, within).unwrap();
        let cut = Cell::new(0);
        let alone =
            bisected_face_gap_bound(&k, &b, *f, circle, *range, 1e-8, within, &cut).unwrap();
        assert_eq!(g.map(f64::to_bits), alone.map(f64::to_bits));
        assert_eq!(pieces, cut.get());
    }

    /// `surface` (a plane) with its stored net moved `dz` along z at each corner.
    fn lifted_plane(surface: &Surface, dz: f64) -> Surface {
        use crate::nurbs::b_spline_curve::p2::ControlPointForm;
        use crate::surface::surface::SurfaceKind;
        let mut surface = surface.clone();
        let SurfaceKind::Plane(plane) = surface.kind_mut() else {
            panic!("a cap is a plane");
        };
        let net = plane.base_mut();
        for (i, j) in [(0, 0), (0, 1), (1, 0), (1, 1)] {
            let (p, w) = net
                .control_point(ControlPointForm::NonRational, i, j)
                .unwrap();
            let moved = Point3::new(p.x, p.y, p.z + dz);
            net.set_control_point(ControlPointForm::NonRational, i, j, moved, w)
                .unwrap();
        }
        surface
    }

    /// #20373 review: a plane whose stored net is `1e-8` off it, within the corner probes'
    /// `1e-9 (1 + |x| + |y| + |z|)` (the net still taken), and a circle moved `1e-8` with it:
    /// the circle lies in the net but `1e-8` off the plane. The plane bound and the structured
    /// trim bound each add the net's distance to the plane ([`net_to_surface_bound`], the
    /// largest at the corners), so both are at least `1e-8`; on the net alone each is a
    /// rounding.
    #[test]
    fn a_plane_net_off_its_plane_within_the_probes_is_counted_in_the_bounds() {
        use crate::surface::surface::SurfaceKind;
        let lift = 1e-8;
        let (k, b, caps) = cap_circles();
        let (f, circle, range) = caps.first().unwrap();
        let cn = NurbsCurve::of(circle).unwrap();
        let off = NurbsCurve::of(&moved(&cn, lift)).unwrap();
        let surface = lifted_plane(b.face(*f).unwrap().surface.as_ref().unwrap(), lift);
        let (u, v) = NetSurface::of(&k, &surface, &[]).unwrap().unwrap().domain();
        let corners = [
            Point2::new(u.lo, v.lo),
            Point2::new(u.hi, v.lo),
            Point2::new(u.lo, v.hi),
            Point2::new(u.hi, v.hi),
        ];
        let net = NetSurface::of(&k, &surface, &corners).unwrap().unwrap().net;
        assert!(plane_gap_bound(&off, &net, *range).unwrap() < 1e-10);
        let to_plane = net_to_surface_bound(&k, &surface, &net).unwrap().unwrap();
        assert!(to_plane >= lift && to_plane <= lift * 1.01, "{to_plane:e}");
        let g = plane_face_gap_bound(&k, &surface, &off, *range)
            .unwrap()
            .unwrap();
        assert!(g >= lift, "{g:e}");
        // the structured trim bound of a cap trim, the circle and the net moved alike
        let (k, trims) = cylinder_trims();
        let mut seen = 0;
        for (s, curve, trim, range) in &trims {
            if !matches!(s.kind(), SurfaceKind::Plane(_)) {
                continue;
            }
            let lifted = lifted_plane(s, lift);
            let crate::curve::curve::CurveKind::Ellipse(el) = curve.kind() else {
                continue;
            };
            let up = Curve::from(moved(&NurbsCurve::of(el.base()).unwrap(), lift));
            let Some(g) = structured_trim_image_gap_bound(&k, &lifted, &up, trim, *range).unwrap()
            else {
                continue;
            };
            assert!(g >= lift, "{g:e}");
            seen += 1;
        }
        assert!(seen >= 2, "{seen} cap trims structured");
    }

    /// #20373 review r4: a plane net's distance to its plane is held exactly at each corner
    /// ([`exact_corner_offset`]) and enclosed within a few ulps of it. The rotated plane of
    /// `topology.brep_local_operation` gen0014 over `[-1234567, 1234567]^2`: its net's corners
    /// are the plane's corners rounded, `1.6e-10` off it at most, where an interval evaluation
    /// of `O + u X + v Y` widens to `2.1e-9` (an ulp of `1.2e6` per step). The bound must be at
    /// least the exact largest corner distance (checked in expansions, [`crate::query::exact`])
    /// and within `1e-9` relative of it.
    #[test]
    fn a_plane_nets_distance_to_its_plane_is_enclosed_tightly() {
        use crate::geom::extent2d::Extent2d;
        use crate::math::{Vec2, Vec3};
        use crate::query::exact::{le, Exact};
        use crate::surface::plane::Plane;
        let k = Kernel::default();
        let a = 1_234_567.0;
        let plane = Plane::new(
            Point3::new(0.0, 2.5000000000000004, 0.055943466315470314),
            Vec3::new(
                -0.07001563037373039,
                0.9697429256825116,
                0.23387276368164822,
            ),
            Vec3::new(-0.9579909515227577, 0.0, -0.28679842538012873),
            Vec2::new(1.0, 1.0),
            &Extent2d::from_bounds(-a, -a, a, a),
        );
        let pos = *plane.position();
        let surface = Surface::from(plane);
        let net = NetSurface::of(&k, &surface, &[]).unwrap().unwrap().net;
        let r = net_to_surface_bound(&k, &surface, &net).unwrap().unwrap();
        let (o, x, y) = (pos.origin(), pos.x_axis(), pos.y_axis());
        let mut worst = Exact::of(0.0);
        for (i, u) in [net.u[1], net.u[2]].into_iter().enumerate() {
            for (j, v) in [net.v[1], net.v[2]].into_iter().enumerate() {
                let c = &net.pw[4 * (2 * i + j)..4 * (2 * i + j) + 4];
                assert_eq!(c[3], 1.0);
                let d2 = [
                    (c[0], o.x, x.x, y.x),
                    (c[1], o.y, x.y, y.y),
                    (c[2], o.z, x.z, y.z),
                ]
                .into_iter()
                .fold(Exact::of(0.0), |acc, (p, ok, xk, yk)| {
                    let d = Exact::of(p)
                        .sub(&Exact::of(ok))
                        .sub(&Exact::of(u).scale(xk))
                        .sub(&Exact::of(v).scale(yk));
                    acc.add(&d.square())
                });
                if d2.sub(&worst).sign() == std::cmp::Ordering::Greater {
                    worst = d2;
                }
            }
        }
        assert_ne!(
            worst.sign(),
            std::cmp::Ordering::Equal,
            "the net is off its plane"
        );
        // sound: worst <= r^2; tight: r^2 <= worst (1 + 1e-9)^2
        le(&worst, &Exact::of(r).square());
        le(&Exact::of(r).square(), &worst.scale(1.000_000_002));
        assert!(r < 3e-10, "{r:e}");
    }

    /// #20373 review r4: where the structured bound is above `enough`, the bisection answers,
    /// and it too adds the net's distance to the surface ([`bisection_residual`]). The cap
    /// trims with the plane's net and the circle both lifted `1e-8` (a gap of `1e-8` in z, a
    /// rounding on the net): asked within `5e-9`, the trim bound is at least `1e-8` (it was
    /// `4.7e-9` and `3.2e-9`, the net's alone); so is the face bound, where it is finite.
    #[test]
    fn a_plane_net_off_its_plane_is_counted_in_the_bisections() {
        use crate::surface::surface::SurfaceKind;
        let lift = 1e-8;
        let (k, trims) = cylinder_trims();
        let mut seen = 0;
        for (s, curve, trim, range) in &trims {
            if !matches!(s.kind(), SurfaceKind::Plane(_)) {
                continue;
            }
            let lifted = lifted_plane(s, lift);
            let crate::curve::curve::CurveKind::Ellipse(el) = curve.kind() else {
                continue;
            };
            let up = Curve::from(moved(&NurbsCurve::of(el.base()).unwrap(), lift));
            let structured = structured_trim_image_gap_bound(&k, &lifted, &up, trim, *range)
                .unwrap()
                .unwrap();
            assert!(structured > 5e-9, "{structured:e}");
            let g = trim_image_gap_bound_within(
                &k,
                &lifted,
                &up,
                trim,
                *range,
                1e-12,
                [5e-9, f64::INFINITY],
                None,
            )
            .unwrap()
            .unwrap();
            assert!(g >= lift, "{g:e}");
            seen += 1;
        }
        assert!(seen >= 2, "{seen} cap trims bisected");
        let (k, mut b, caps) = cap_circles();
        let (f, circle, range) = caps.first().unwrap();
        let lifted = lifted_plane(b.face(*f).unwrap().surface.as_ref().unwrap(), lift);
        b.face_mut(*f).unwrap().surface = Some(lifted);
        let up = moved(&NurbsCurve::of(circle).unwrap(), lift);
        let g = curve_face_gap_bound_within(&k, &b, *f, &up, *range, 1e-12, [5e-9, f64::INFINITY])
            .unwrap();
        assert!(g.is_none_or(|g| g >= lift), "{g:?}");
    }

    /// The plane bound holds only for positive weights and control points whose projections
    /// lie in the net's box; otherwise it gives none and the bisection decides.
    #[test]
    fn the_plane_bound_needs_positive_weights_and_projections_inside_the_box() {
        let (k, b, caps) = cap_circles();
        let (f, circle, range) = caps.first().unwrap();
        let surface = b.face(*f).unwrap().surface.clone().unwrap();
        let net = NetSurface::of(&k, &surface, &[]).unwrap().unwrap().net;
        let cn = NurbsCurve::of(circle).unwrap();
        let g = plane_gap_bound(&cn, &net, *range).unwrap();
        assert!(g <= 1e-9, "{g:e}");
        for w in [0.0, -1.0, f64::NAN] {
            let mut bad = cn.clone();
            bad.pw[7] = w;
            assert_eq!(plane_gap_bound(&bad, &net, *range), None, "weight {w}");
        }
        // a circle in the plane, its control polygon reaching past the net's box
        let (u, v) = NetSurface::of(&k, &surface, &[]).unwrap().unwrap().domain();
        let reach = 4.0 * (u.hi - u.lo).max(v.hi - v.lo);
        let mut wide = cn.clone();
        for q in wide.pw.chunks_exact_mut(4) {
            q[0] *= reach;
            q[1] *= reach;
        }
        assert_eq!(plane_gap_bound(&wide, &net, *range), None);
        // an empty or reversed range bounds nothing
        assert_eq!(plane_gap_bound(&cn, &net, [range[0], range[0]]), None);
        assert_eq!(plane_gap_bound(&cn, &net, [range[1], range[0]]), None);
    }

    /// A face's surface, its edge's curve, the edge use's trim and the edge's interval.
    type EdgeTrim = (Surface, Curve, Curve, [f64; 2]);

    /// The UV trims of a cylinder of radius 12.5 (a round tube's profile, #20373): each held
    /// trim with its surface, its edge's curve and the edge's interval.
    fn cylinder_trims() -> (Kernel, Vec<EdgeTrim>) {
        let mut k = Kernel::default();
        let b = crate::primitive::api_primitives::create_cylinder(&mut k, Point3::ZERO, 12.5, 50.0)
            .unwrap();
        let mut out = Vec::new();
        for e in crate::query::api_queries::get_edges(&b).unwrap() {
            let rec = b.edge(e).unwrap();
            let Some(curve) = rec.curve.as_ref() else {
                continue;
            };
            for &eu in &rec.edgeuses {
                let Some(trim) = b.edgeuse(eu).unwrap().uv_trim_curve.as_ref() else {
                    continue;
                };
                let f = crate::topology::edgeuse::p1::face(&b, eu).unwrap().unwrap();
                let s = b.face(f).unwrap().surface.as_ref().unwrap();
                let ivl = rec.interval;
                out.push((
                    s.clone_for_evaluation().unwrap(),
                    curve.clone(),
                    trim.clone(),
                    [ivl.min(), ivl.max()],
                ));
            }
        }
        (k, out)
    }

    /// The net and the curve and trim data [`trim_image_gap_bound_within`] bounds a trim on.
    fn trim_data(
        k: &Kernel,
        s: &Surface,
        curve: &Curve,
        trim: &Curve,
        range: [f64; 2],
    ) -> (NurbsCurve, NurbsCurve, Nurbs) {
        let (cn, _) = exact_curve_data(curve, false).unwrap().unwrap();
        let (wn, _) = exact_curve_data(trim, true).unwrap().unwrap();
        let probes: Vec<Point2> = (0..TRIM_PROBES)
            .map(|i| {
                let t = range[0] + (range[1] - range[0]) * (i as f64) / ((TRIM_PROBES - 1) as f64);
                let p = trim.evaluate_point(k, t).unwrap();
                Point2::new(p.x, p.y)
            })
            .collect();
        let net = NetSurface::of(k, s, &probes).unwrap().unwrap();
        (cn, wn, net.net)
    }

    /// #20373: a circle's trims in the UV of its plane caps, with the edge's knots and
    /// weights, and on its cylinder's side, the iso line along the whole side, are bounded by
    /// their control points at once: the bound is the structured one, far below the `1e-5`
    /// the bisection cut each of them for (about 1000 pieces, 17 ms a cap trim and 26 ms a
    /// side trim in a release build, the answer just under `1e-5`).
    #[test]
    fn a_circles_trims_on_its_caps_and_side_are_bounded_without_cutting_them() {
        use crate::surface::surface::SurfaceKind;
        let (k, trims) = cylinder_trims();
        let (mut planes, mut sides) = (0, 0);
        for (s, curve, trim, range) in &trims {
            let (cn, wn, net) = trim_data(&k, s, curve, trim, *range);
            let Some(g) = structured_trim_gap_bound(&cn, &wn, &net, *range) else {
                continue;
            };
            // (the seam's line, along `v` at the side's ends: the composed case bounds its
            // trims too (#22930), their boxes on the seam itself, clear of the circles' seam
            // tear `assert_trim_answered` looks for)
            if matches!(curve.kind(), crate::curve::curve::CurveKind::Line(_)) {
                assert!(
                    matches!(s.kind(), SurfaceKind::Cone(_)) && g <= 1e-9,
                    "{g:e}"
                );
                continue;
            }
            match s.kind() {
                SurfaceKind::Plane(_) => planes += 1,
                SurfaceKind::Cone(_) => sides += 1,
                _ => panic!("a structured trim off a plane or the side"),
            }
            assert_trim_answered(&k, s, curve, trim, *range, g);
        }
        assert!(
            planes >= 2 && sides >= 2,
            "{planes} cap and {sides} side trims structured"
        );
    }

    /// #20373: a round profile swept along a straight path (`sweep_along_segments`: the wall
    /// copied from a linear sweep, planar caps built from the circles, then
    /// `stitch_and_orient`, as SolidCraft's straight members are built) has every trim of its
    /// circle edges, on the caps and on the wall as the stitch and orientation leave it,
    /// answered by the structured bound far below `1e-5`: the bisection that cut each of them
    /// into about 1000 pieces is not reached.
    #[test]
    fn an_extruded_round_profiles_circle_trims_are_answered_at_once() {
        use crate::curve::arc::ArcDefinition;
        use crate::curve::ellipse::Ellipse;
        use crate::curve::path::{PathTolerances, Segment};
        use crate::math::Vec3;
        use crate::surface::surface::SurfaceKind;
        use crate::sweep::segments::sweep_along_segments;
        let mut k = Kernel::default();
        let d = ArcDefinition {
            centre: Point3::ZERO,
            axis: Vec3::X,
            reference: Vec3::Y,
            radius: 12.5,
            start: 0.0,
            end: std::f64::consts::TAU,
        };
        let profile = vec![Curve::from(Ellipse::arc(&k, &d).unwrap())];
        let path = [Segment::Line {
            start: Point3::ZERO,
            end: Point3::new(50.0, 0.0, 0.0),
        }];
        let tol = PathTolerances {
            gap: 1e-9,
            turn: 1e-12,
            length: 1e-12,
            closed: 1e-6,
        };
        let (b, _) = sweep_along_segments(&mut k, &profile, &path, true, &tol).unwrap();
        let (mut planes, mut sides) = (0, 0);
        for e in crate::query::api_queries::get_edges(&b).unwrap() {
            let rec = b.edge(e).unwrap();
            let Some(curve) = rec.curve.as_ref() else {
                continue;
            };
            if matches!(curve.kind(), crate::curve::curve::CurveKind::Line(_)) {
                continue;
            }
            for &eu in &rec.edgeuses {
                let Some(trim) = b.edgeuse(eu).unwrap().uv_trim_curve.as_ref() else {
                    continue;
                };
                let f = crate::topology::edgeuse::p1::face(&b, eu).unwrap().unwrap();
                let mut s = b
                    .face(f)
                    .unwrap()
                    .surface
                    .as_ref()
                    .unwrap()
                    .clone_for_evaluation()
                    .unwrap();
                let _ = s.set_owner(None);
                let range = [rec.interval.min(), rec.interval.max()];
                let g = structured_trim_image_gap_bound(&k, &s, curve, trim, range)
                    .unwrap()
                    .unwrap_or_else(|| {
                        panic!("edge {} trim on {:?} not structured", e.index(), s.kind())
                    });
                assert!(g <= trim_cap(&s), "{g:e}");
                match s.kind() {
                    SurfaceKind::Plane(_) => planes += 1,
                    _ => sides += 1,
                }
            }
        }
        // Both wall trims, and the cap trims there are (the stitch leaves the cap built at
        // the path's start without UV trims: a trimless face, covered as one).
        assert!(
            sides == 2 && planes >= 1,
            "{planes} cap and {sides} wall trims structured"
        );
    }

    /// The cap on a structured trim's answer on `s`: `1e-9` off a cone, and on the full-turn
    /// cylinders of radius 12.5 these tests build `1e-9` plus the seam snap's reach
    /// (#20643): `Ellipse::step_inversion` snaps a polar point within `τ = 1e-7` of the
    /// domain's end onto the seam, so the surface is up to `asin(τ / rx) r ≤ (π/3) τ r / rx`
    /// (the map's norm `1` for an orthonormal frame and a round circle; `r = rx = 12.5` here:
    /// 1.05e-7) off its net there (measured 4.5e-8 at 5e-8 before the end, 9e-8 at 1e-7:
    /// `a_full_turn_cones_seam_snap_is_inside_the_bound`), and the bound counts it; 1% over
    /// for the bound's frame factor and margins. Still far below the `1e-5` the bisection was
    /// asked for.
    fn trim_cap(s: &Surface) -> f64 {
        use crate::surface::surface::SurfaceKind;
        match s.kind() {
            SurfaceKind::Cone(_) => 1e-9 + std::f64::consts::FRAC_PI_3 * 1e-7 * 1.01,
            _ => 1e-9,
        }
    }

    /// That [`trim_image_gap_bound_within`] answers `[1e-5, ∞)` with the structured bound `g`
    /// (an edge curve's slack 0 and the net's distance to the surface added, rounded up:
    /// [`structured_trim_image_gap_bound`]) for a trim the bisection bounds at `g` or above.
    fn assert_trim_answered(
        k: &Kernel,
        s: &Surface,
        curve: &Curve,
        trim: &Curve,
        range: [f64; 2],
        g: f64,
    ) {
        assert!((0.0..=1e-9).contains(&g), "{g:e}");
        let within = trim_image_gap_bound_within(
            k,
            s,
            curve,
            trim,
            range,
            1e-8,
            [1e-5, f64::INFINITY],
            None,
        )
        .unwrap();
        let answer = structured_trim_image_gap_bound(k, s, curve, trim, range)
            .unwrap()
            .unwrap();
        assert!(
            answer >= (Ivl::from(g) + Ivl::from(0.0)).hi,
            "{answer:e} against {g:e}"
        );
        assert!(answer <= trim_cap(s), "{answer:e}");
        assert_eq!(within, Some(answer), "the structured bound is the answer");
        let bisected = trim_image_gap_bound_within(
            k,
            s,
            curve,
            trim,
            range,
            1e-8,
            [f64::NEG_INFINITY, f64::INFINITY],
            None,
        )
        .unwrap()
        .unwrap();
        assert!(bisected >= g, "{bisected:e} against {g:e}");
        // (#20643 review: both answers carry the net's own distance to the surface over the
        // trim's UV box, the cone's seam tear on a full-turn cylinder, which every trim here
        // reaches; `0` off a cone; at most the whole net's)
        let net = NetSurface::of(k, s, &[]).unwrap().unwrap();
        let (wn, _) = exact_curve_data(trim, true).unwrap().unwrap();
        let window = nurbs_uv_box(&wn);
        assert!(window.is_some());
        let residual = bisection_residual(k, s, &net, window).unwrap().unwrap();
        let whole = bisection_residual(k, s, &net, None).unwrap().unwrap();
        assert!(
            residual <= whole,
            "{residual:e} over the whole net's {whole:e}"
        );
        if matches!(s.kind(), crate::surface::surface::SurfaceKind::Cone(_))
            && window.is_some_and(|[u, _]| u[1] - u[0] > 1e-6)
        {
            assert!(residual > 1e-8, "the seam tear {residual:e}");
        }
        assert!(
            answer >= residual,
            "{answer:e} under the residual {residual:e}"
        );
        assert!(
            bisected >= residual,
            "{bisected:e} under the residual {residual:e}"
        );
    }

    /// The side of a cylinder of radius 12.5 and its net's row at the top (`v` its domain's
    /// end): the side's surface, its net, and the row as a curve over `[0, 1]` (the net's `u`
    /// knots scaled), as a round tube's extruded circle on its side.
    fn side_row() -> (Kernel, Surface, Nurbs, BSplineCurve) {
        use crate::surface::surface::SurfaceKind;
        let mut k = Kernel::default();
        let b = crate::primitive::api_primitives::create_cylinder(&mut k, Point3::ZERO, 12.5, 50.0)
            .unwrap();
        let s = crate::query::api_queries::get_faces(&b)
            .unwrap()
            .into_iter()
            .map(|f| {
                b.face(f)
                    .unwrap()
                    .surface
                    .as_ref()
                    .unwrap()
                    .clone_for_evaluation()
                    .unwrap()
            })
            .find(|s| matches!(s.kind(), SurfaceKind::Cone(_)))
            .unwrap();
        let net = NetSurface::of(&k, &s, &[]).unwrap().unwrap().net;
        assert!(
            net.q == 1 && net.nv == 2,
            "a cylinder's net is linear along its axis"
        );
        let last = net.u[net.u.len() - 1];
        let knots = net.u.iter().map(|x| x / last).collect();
        let cps = (0..net.nu)
            .map(|i| {
                let q = &net.pw[4 * (2 * i + 1)..4 * (2 * i + 2)];
                CPoint::new(q[0], q[1], q[2], q[3])
            })
            .collect();
        let row = NurbCurve::new(cps, net.p, knots).unwrap();
        (k, s, net, BSplineCurve::from_nurb(row, 3, false))
    }

    /// The largest distance at equal parameters between the curve data `cn` and the image of
    /// the trim data `wn` on `net`, sampled at `n + 1` parameters over `range` (at the
    /// enclosures' middles).
    fn sampled_data_gap(
        cn: &NurbsCurve,
        wn: &NurbsCurve,
        net: &Nurbs,
        [lo, hi]: [f64; 2],
        n: usize,
    ) -> f64 {
        let s = NetSurface {
            net: net.clone(),
            ends: EndContinuation::default(),
            offset: None,
            far_from_origin: is_far_from_origin(net),
        };
        let mid = |v: V3<Ivl>| crate::math::Vec3::new(v.x.mid(), v.y.mid(), v.z.mid());
        let mut worst = 0.0_f64;
        for i in 0..=n {
            let t = lo + (hi - lo) * (i as f64) / (n as f64);
            let c = mid(curve_derivs_over(cn, Ivl::from(t), 0, None).unwrap()[0]);
            let w = mid(curve_derivs_over(wn, Ivl::from(t), 0, None).unwrap()[0]);
            let p = s.point(Point2::new(w.x, w.y)).unwrap();
            worst = worst.max(c.distance(p));
        }
        worst
    }

    /// #22930: a trim that is its curve taken back through the net (here a polyline in the
    /// UV of a cylinder's side through the side's knots, at the breakpoints of the row it
    /// runs along, under that row) is bounded at once by the net's patches composed with its
    /// segments, far under `1e-5`, as the third case of the structured bound. Its points a few
    /// roundings past the knots cost only their move into the patch; a curve moved off the
    /// side, or a trim moved along it, still shows its gap; and every bound is at least the
    /// gap sampled at equal parameters.
    #[test]
    fn a_trim_that_is_its_curve_taken_back_through_the_net_is_bounded_by_the_composition() {
        let (k, _, net, row) = side_row();
        let v1 = net.v[net.v.len() - 1];
        let row = Curve::from(row);
        let (cn, _) = exact_curve_data(&row, false).unwrap().unwrap();
        let breaks = distinct_knots(&cn.u);
        let us = distinct_knots(&net.u);
        assert_eq!(breaks.len(), us.len(), "a row's spans are the side's");
        let polyline = |us: &[f64]| {
            let mut u = vec![breaks[0]];
            u.extend_from_slice(&breaks);
            u.push(breaks[breaks.len() - 1]);
            NurbsCurve {
                p: 1,
                n: us.len(),
                u,
                pw: us.iter().flat_map(|&x| [x, v1, 0.0, 1.0]).collect(),
            }
        };
        let range = [0.0, 1.0];
        let composed = |c: &NurbsCurve, w: &NurbsCurve| {
            composed_trim_gap_bound(&k, c, w, &net, range).unwrap()
        };
        let wn = polyline(&us);
        let g = composed(&cn, &wn).unwrap();
        assert!(g <= 1e-9, "{g:e}");
        assert!(g >= sampled_data_gap(&cn, &wn, &net, range, 1000));
        assert_eq!(structured_trim_gap_bound(&cn, &wn, &net, range), Some(g));
        assert_eq!(
            structured_trim_gap_bound_as(&k, &cn, &wn, &net, range, true).unwrap(),
            Some(g)
        );
        // (a cancelled kernel stops it: cancellation, not a trim it cannot bound)
        let token = crate::kernel::CancelToken::default();
        token.cancel();
        let cancelled = Kernel {
            cancel: Some(token),
            ..Kernel::default()
        };
        let stopped = composed_trim_gap_bound(&cancelled, &cn, &wn, &net, range);
        assert!(
            matches!(&stopped, Err(e) if e.is_cancelled()),
            "{stopped:?}"
        );
        // (the inner points 8 roundings past their knots, either way)
        for sign in [1.0, -1.0] {
            let mut past = us.clone();
            let last = past.len() - 1;
            for x in &mut past[1..last] {
                *x += sign * 8.0 * f64::EPSILON * x.abs();
            }
            let h = composed(&cn, &polyline(&past)).unwrap();
            assert!(h <= 1e-9, "{h:e}");
        }
        // (no pass-over: the curve 1e-3 off the side, a trim point 1e-3 of a span along it)
        let off = moved(&cn, 1e-3);
        let (mn, _) = exact_curve_data(&Curve::from(off), false).unwrap().unwrap();
        let mut along = us.clone();
        along[2] += 1e-3 * (us[2] - us[1]);
        for (c, w) in [(&mn, &wn), (&cn, &polyline(&along))] {
            let h = composed(c, w).unwrap();
            let seen = sampled_data_gap(c, w, &net, range, 1000);
            assert!(seen > 1e-5 && h >= seen, "{h:e} against {seen:e}");
        }
        // (other structures are left to the other cases or the bisection: a trim on other
        // breakpoints, a weight that is not positive, a trim past the net's end)
        let mut other = wn.clone();
        other.u = vec![0.0, 0.0, 0.3, 0.5, 0.75, 1.0, 1.0];
        assert_eq!(composed(&cn, &other), None);
        let mut weightless = wn.clone();
        weightless.pw[7] = 0.0;
        assert_eq!(composed(&cn, &weightless), None);
        let mut beyond = us.clone();
        let end = beyond.len() - 1;
        beyond[end] += 1e-3;
        assert_eq!(composed(&cn, &polyline(&beyond)), None);
    }

    /// #22930 (review of #23045): a trim whose hull passes its patch's neighbours would be
    /// moved through spans whose speed the bound does not take, so it is not bounded. On a
    /// degree 1 net in the plane `x = 0`, `u` knots `0, 1, 2, 3, 10`, `z` rising by 100 over
    /// `[0, 1]` and flat after, a trim from `u = 0.25` to `9.75` would be moved into
    /// `[3, 10]`, some 2.75, at the flat spans' speed (a bound near 5.5), where the curve on
    /// the flat part lies 75 from the trim's first point. A hull within the neighbours is
    /// still bounded, at least the gap.
    #[test]
    fn a_composed_trim_past_its_patchs_neighbours_is_not_bounded() {
        let k = Kernel::default();
        let net = |z: [f64; 5]| {
            let mut pw = Vec::new();
            for z in z {
                for v in [0.0, 1.0] {
                    pw.extend_from_slice(&[0.0, v, z, 1.0]);
                }
            }
            Nurbs {
                p: 1,
                q: 1,
                nu: 5,
                nv: 2,
                u: vec![0.0, 0.0, 1.0, 2.0, 3.0, 10.0, 10.0],
                v: vec![0.0, 0.0, 1.0, 1.0],
                pw,
            }
        };
        let range = [0.0, 1.0];
        let on_flat = segment([[0.0, 0.5, 100.0, 1.0], [0.0, 0.5, 100.0, 1.0]]);
        let rising = net([0.0, 100.0, 100.0, 100.0, 100.0]);
        let far = segment([[0.25, 0.5, 0.0, 1.0], [9.75, 0.5, 0.0, 1.0]]);
        let seen = sampled_data_gap(&on_flat, &far, &rising, range, 1000);
        assert!(seen >= 75.0 - 1e-9, "{seen:e}");
        let g = composed_trim_gap_bound(&k, &on_flat, &far, &rising, range).unwrap();
        assert_eq!(g, None, "a bound {g:?} under the gap {seen:e}");
        // (from `u = 2.5`, in `[3, 10]`'s neighbour, on a net rising over `[2, 3]`: moved
        // through that span, whose speed is taken)
        let late = net([0.0, 0.0, 0.0, 100.0, 100.0]);
        let near = segment([[2.5, 0.5, 0.0, 1.0], [9.75, 0.5, 0.0, 1.0]]);
        let seen = sampled_data_gap(&on_flat, &near, &late, range, 1000);
        assert!(seen >= 50.0 - 1e-9, "{seen:e}");
        let g = composed_trim_gap_bound(&k, &on_flat, &near, &late, range)
            .unwrap()
            .unwrap();
        assert!(g >= seen, "{g:e} under the gap {seen:e}");
    }

    /// #20373: the extrudes' other side trims run against the side's `u` (from its end to an
    /// ulp from its start), with the circle running the row backwards: still bounded by the
    /// control points at once, and a trim backwards against a curve forwards still shows its
    /// gap (the circle's diameter).
    #[test]
    fn a_circles_backward_iso_trim_on_its_cylinder_is_bounded_without_cutting_it() {
        let (k, s, net, row) = side_row();
        let (u0, u1) = (net.u[0], net.u[net.u.len() - 1]);
        let v1 = net.v[net.v.len() - 1];
        let last = net.u[net.u.len() - 1];
        let knots = net.u.iter().rev().map(|x| 1.0 - x / last).collect();
        let cps = (0..net.nu)
            .rev()
            .map(|i| {
                let q = &net.pw[4 * (2 * i + 1)..4 * (2 * i + 2)];
                CPoint::new(q[0], q[1], q[2], q[3])
            })
            .collect();
        let back = Curve::from(BSplineCurve::from_nurb(
            NurbCurve::new(cps, net.p, knots).unwrap(),
            3,
            false,
        ));
        let trim = iso_trim(u1, u0 + 2.842170943040401e-14, v1);
        let (cn, wn, probed) = trim_data(&k, &s, &back, &trim, [0.0, 1.0]);
        let g = structured_trim_gap_bound(&cn, &wn, &probed, [0.0, 1.0]).unwrap();
        assert_trim_answered(&k, &s, &back, &trim, [0.0, 1.0], g);
        let (fwd, _, _) = trim_data(&k, &s, &Curve::from(row), &trim, [0.0, 1.0]);
        let g = structured_trim_gap_bound(&fwd, &wn, &probed, [0.0, 1.0]).unwrap();
        assert!(g >= 25.0, "{g:e}");
    }

    /// The unit square net in `z = 0`, degree 1 by 1, its knots `[0, 0, 1, 1]` both ways.
    fn unit_plane_net() -> Nurbs {
        let mut pw = Vec::new();
        for (x, y) in [(0.0, 0.0), (0.0, 1.0), (1.0, 0.0), (1.0, 1.0)] {
            pw.extend_from_slice(&[x, y, 0.0, 1.0]);
        }
        Nurbs {
            p: 1,
            q: 1,
            nu: 2,
            nv: 2,
            u: vec![0.0, 0.0, 1.0, 1.0],
            v: vec![0.0, 0.0, 1.0, 1.0],
            pw,
        }
    }

    /// A curve of degree 1 over `[0, 1]` through `points`, `(x, y, z, w)` homogeneous.
    fn segment(points: [[f64; 4]; 2]) -> NurbsCurve {
        NurbsCurve {
            p: 1,
            n: 2,
            u: vec![0.0, 0.0, 1.0, 1.0],
            pw: points.concat(),
        }
    }

    /// #20373 review r4: [`product_enclosure`] takes a product as exact only where its fused
    /// residual cannot round to zero (`|r| >= 2^-969`). `a = 2 - 2^-52`, `w = a 2^-971`:
    /// `r = (2 - 2^-51) 2^-970`, the exact product `r + 2^-1075`, whose fused residual ties
    /// to `0`; the enclosure reaches above `r`. At `2^-500 2^-469 = 2^-969` the product is
    /// exact and taken as it is.
    #[test]
    fn a_product_whose_residual_ties_to_zero_is_enclosed() {
        let a = f64::from_bits(0x3fff_ffff_ffff_ffff);
        let w = f64::from_bits(0x034f_ffff_ffff_ffff);
        let r = a * w;
        assert_eq!(r.to_bits(), 0x035f_ffff_ffff_fffe);
        assert_eq!(a.mul_add(w, -r), 0.0, "the residual ties to zero");
        let (lo, hi) = product_enclosure(a, w);
        assert!(lo <= r && hi > r, "[{lo:e}, {hi:e}] around {r:e}");
        let (a, w) = (f64::from_bits(523 << 52), f64::from_bits(554 << 52));
        let r = a * w;
        assert_eq!(r, 2.0 * f64::MIN_POSITIVE / f64::EPSILON);
        assert_eq!(product_enclosure(a, w), (r, r));
    }

    /// #20373 (an extrude's rectangle sides): a trim whose points lie on its plane net's box
    /// edge is in the box, decided from the stored data, so the plane case bounds it (its
    /// fractions' enclosures round past `[0, 1]`, which refused it before). A side
    /// `(0, 0) -> (0, 1)`, a diagonal `(0, 0) -> (1, 1)` (no iso line: only the plane case
    /// takes it) and the diagonal with weights 2 (the box decided with enclosed products) each
    /// get a bound of a rounding, and a trim an ulp past the box gets none from the plane case.
    #[test]
    fn a_trim_on_its_plane_nets_edge_is_in_the_box() {
        let net = unit_plane_net();
        for (a, b, w) in [
            ([0.0, 0.0], [0.0, 1.0], 1.0),
            ([0.0, 0.0], [1.0, 1.0], 1.0),
            ([0.0, 0.0], [1.0, 1.0], 2.0),
        ] {
            let trim = segment([[a[0] * w, a[1] * w, 0.0, w], [b[0] * w, b[1] * w, 0.0, w]]);
            let curve = trim.clone();
            let plane = bilinear_trim_gap_bound(&curve, &trim, &net, [0.0, 1.0]);
            assert!(
                plane.is_some_and(|g| g <= 64.0 * f64::EPSILON),
                "{a:?} {b:?} {w}: {plane:?}"
            );
            let g = structured_trim_gap_bound(&curve, &trim, &net, [0.0, 1.0]);
            assert_eq!(g, plane);
        }
        let past = segment([[0.0, 0.0, 0.0, 1.0], [1.0, f64::EPSILON + 1.0, 0.0, 1.0]]);
        assert_eq!(
            bilinear_trim_gap_bound(&past, &past, &net, [0.0, 1.0]),
            None
        );
    }

    /// #20373 (the reporter's rectangle extrudes): a rectangle profile swept along a straight
    /// line (`create_linear_sweep`, as SolidCraft extrudes it) has every UV trim of its edges,
    /// on its sides (whose trims run along their nets' box edges) and on its caps, answered by
    /// the structured bound at once, a rounding: the bisection that cut each side trim into
    /// 32 pieces (about 1 ms each, 1040 of them in the reported case) is not reached. (A side
    /// trim is an iso line of its net, so either the plane case or the iso case answers it;
    /// which one is not pinned here: [`a_trim_on_its_plane_nets_edge_is_in_the_box`] pins
    /// the plane case's box test.)
    #[test]
    fn an_extruded_rectangles_trims_are_answered_at_once() {
        let mut k = Kernel::default();
        let c = [
            Point3::new(0.0, -3.0, -2.0),
            Point3::new(0.0, 3.0, -2.0),
            Point3::new(0.0, 3.0, 2.0),
            Point3::new(0.0, -3.0, 2.0),
        ];
        // (the sketch's sides as degree-1 B-splines, as SolidCraft hands them over: their trims
        // are B-splines too, evaluated exactly)
        let profile: Vec<Curve> = (0..4)
            .map(|i| {
                let cps = vec![CPoint::from_point(c[i]), CPoint::from_point(c[(i + 1) % 4])];
                let side = NurbCurve::new(cps, 1, vec![0.0, 0.0, 1.0, 1.0]).unwrap();
                Curve::from(BSplineCurve::from_nurb(side, 3, false))
            })
            .collect();
        let refs: Vec<Option<&Curve>> = profile.iter().map(Some).collect();
        let b = crate::sweep::api_brep::create_linear_sweep(
            &mut k,
            &refs,
            crate::math::Vec3::new(1.0, 0.0, 0.0),
            5.0,
            true,
        )
        .unwrap();
        let mut trims = 0;
        for e in crate::query::api_queries::get_edges(&b).unwrap() {
            let rec = b.edge(e).unwrap();
            let Some(curve) = rec.curve.as_ref() else {
                continue;
            };
            for &eu in &rec.edgeuses {
                let Some(trim) = b.edgeuse(eu).unwrap().uv_trim_curve.as_ref() else {
                    continue;
                };
                let f = crate::topology::edgeuse::p1::face(&b, eu).unwrap().unwrap();
                let mut s = b
                    .face(f)
                    .unwrap()
                    .surface
                    .as_ref()
                    .unwrap()
                    .clone_for_evaluation()
                    .unwrap();
                let _ = s.set_owner(None);
                let range = [rec.interval.min(), rec.interval.max()];
                // (the stitch bounds each side trim as the degree-1 B-spline of its stored
                // points, evaluated exactly: the line it becomes carries its own rounding)
                let spline;
                let trim = match trim.kind() {
                    crate::curve::curve::CurveKind::Line(l) => {
                        spline = Curve::from(l.base().clone_exact());
                        &spline
                    }
                    _ => trim,
                };
                let g = structured_trim_image_gap_bound(&k, &s, curve, trim, range)
                    .unwrap()
                    .unwrap_or_else(|| {
                        panic!("edge {} trim on {:?} not structured", e.index(), s.kind())
                    });
                assert!(g <= 1e-9, "{g:e}");
                let within = trim_image_gap_bound_within(
                    &k,
                    &s,
                    curve,
                    trim,
                    range,
                    1e-8,
                    [1e-5, f64::INFINITY],
                    Some(0),
                )
                .unwrap();
                assert_eq!(within, Some(g), "edge {}: no bisection", e.index());
                trims += 1;
            }
        }
        assert!(trims >= 16, "{trims} trims");
    }

    /// The trim of degree 1 from `(u0, v)` to `(u1, v)` over `[0, 1]`.
    fn iso_trim(u0: f64, u1: f64, v: f64) -> Curve {
        let c = NurbCurve::new(
            vec![CPoint::new(u0, v, 0.0, 1.0), CPoint::new(u1, v, 0.0, 1.0)],
            1,
            vec![0.0, 0.0, 1.0, 1.0],
        )
        .unwrap();
        Curve::from(BSplineCurve::from_nurb(c, 2, false))
    }

    /// #20373: a circle on the side of its cylinder, trimmed by the iso line along the whole
    /// side at its height, is bounded by its control points against the net's row there at
    /// once (a round tube's extruded circle: about 1000 pieces and 26 ms each before).
    #[test]
    fn a_circles_iso_trim_on_its_cylinder_is_bounded_without_cutting_it() {
        let (k, s, net, row) = side_row();
        let (u0, u1) = (net.u[0], net.u[net.u.len() - 1]);
        let v1 = net.v[net.v.len() - 1];
        let curve = Curve::from(row);
        let trim = iso_trim(u0, u1, v1);
        let (cn, wn, probed) = trim_data(&k, &s, &curve, &trim, [0.0, 1.0]);
        let g = structured_trim_gap_bound(&cn, &wn, &probed, [0.0, 1.0]).unwrap();
        assert_trim_answered(&k, &s, &curve, &trim, [0.0, 1.0], g);
        // (a trim an ulp short of the side's end, as the extrudes of #20373 give: bounded with
        // the row's speed times the ulp, still far under `1e-5`)
        let ulp_short = u1 - f64::EPSILON * u1;
        assert!(ulp_short < u1);
        let trim = iso_trim(u0, ulp_short, v1);
        let (_, short, _) = trim_data(&k, &s, &curve, &trim, [0.0, 1.0]);
        let g = structured_trim_gap_bound(&cn, &short, &probed, [0.0, 1.0]).unwrap();
        assert_trim_answered(&k, &s, &curve, &trim, [0.0, 1.0], g);
        // (a trim that stops halfway along the side: its gap, across the circle at the end,
        // is still seen; one with a weight not 1 is left to the bisection)
        let (_, half, _) = trim_data(&k, &s, &curve, &iso_trim(u0, 0.5 * u1, v1), [0.0, 1.0]);
        let g = structured_trim_gap_bound(&cn, &half, &probed, [0.0, 1.0]).unwrap();
        assert!(g >= 25.0, "{g:e}");
        let mut heavy = wn.clone();
        for x in &mut heavy.pw {
            *x *= 2.0;
        }
        assert_eq!(
            structured_trim_gap_bound(&cn, &heavy, &probed, [0.0, 1.0]),
            None
        );
        // (a curve with the row's knots but not its weights)
        let mut off_weight = cn.clone();
        off_weight.pw[7] *= 0.5;
        assert_eq!(
            structured_trim_gap_bound(&off_weight, &wn, &probed, [0.0, 1.0]),
            None
        );
    }

    /// The largest distance between `curve` and the image of `trim` on `s` at equal
    /// parameters, sampled at 2001 points of `range`: a lower bound on the same-parameter gap.
    fn sampled_same_parameter_gap(
        k: &Kernel,
        s: &Surface,
        curve: &Curve,
        trim: &Curve,
        [lo, hi]: [f64; 2],
    ) -> f64 {
        (0..=2000)
            .map(|i| {
                let t = lo + (hi - lo) * f64::from(i) / 2000.0;
                let c = curve.evaluate_point(k, t).unwrap();
                let w = trim.evaluate_point(k, t).unwrap();
                let p = s.evaluate_point(k, Point2::new(w.x, w.y)).unwrap();
                (det::powi(c.x - p.x, 2) + det::powi(c.y - p.y, 2) + det::powi(c.z - p.z, 2)).sqrt()
            })
            .fold(0.0, f64::max)
    }

    /// #22034: every trim of a cylinder's edges (the circles on the caps, a trim on a plane
    /// with the circle's knots and weights; the circles on the side, along its net's rows; the
    /// seam line, a piece of a line's long domain along the side's first and last columns) is
    /// proved within `1e-5` of its edge at equal parameters by its control points at once, as
    /// a boolean's carried trims are gated: no bisection runs, and each bound is at least the
    /// gap sampled at equal parameters.
    #[test]
    fn a_cylinders_trims_are_proved_at_equal_parameters_without_bisecting_them() {
        let (k, trims) = cylinder_trims();
        let mut lines = 0;
        for (s, curve, trim, range) in &trims {
            let before = k.work_counters.same_parameter_bisections();
            let g = trim_same_parameter_gap_bound_within(
                &k,
                s,
                curve,
                trim,
                *range,
                1e-8,
                [1e-5, 1e-5],
                Some(MAX_PIECES),
            )
            .unwrap();
            let Some(g) = g else {
                // (a pair with no exact data to bound it from: a UV line's)
                continue;
            };
            let line = matches!(curve.kind(), crate::curve::curve::CurveKind::Line(_));
            assert_eq!(
                k.work_counters.same_parameter_bisections(),
                before,
                "the trim over {range:?} (a line: {line}) was bisected"
            );
            // (on the side, the seam snap's reach: [`trim_cap`], #20643)
            assert!(g <= trim_cap(s), "{g:e}");
            let sampled = sampled_same_parameter_gap(&k, s, curve, trim, *range);
            assert!(g >= sampled, "{g:e} under the sampled {sampled:e}");
            lines += usize::from(line);
        }
        assert!(lines >= 2, "{lines} seam line trims bounded");
    }

    /// #22034: no pass-over at equal parameters. The side's circle with the row's control
    /// points but its knots moved (each knot `t` to `t² (3 − 2t)`, so the arcs run at other
    /// speeds) is the same set as the row: a reparametrisation `ψ` takes one onto the other,
    /// and the structured bound of a trim's image (`ψ` free) is a rounding. At equal parameters
    /// the two are far apart, and the bound there counts it: it is at least the gap sampled at
    /// equal parameters, over `1e-5`, so a carried trim like it is turned away.
    #[test]
    fn a_same_parameter_bound_counts_how_far_the_structured_map_slips() {
        let (k, s, net, _) = side_row();
        let (u0, u1) = (net.u[0], net.u[net.u.len() - 1]);
        let v1 = net.v[net.v.len() - 1];
        // (the row at the top, as `side_row` takes it, over the moved knots)
        let knots = net
            .u
            .iter()
            .map(|x| x / u1)
            .map(|t| t * t * (3.0 - 2.0 * t))
            .collect();
        let cps = (0..net.nu)
            .map(|i| {
                let q = &net.pw[4 * (2 * i + 1)..4 * (2 * i + 2)];
                CPoint::new(q[0], q[1], q[2], q[3])
            })
            .collect();
        let slipped = Curve::from(BSplineCurve::from_nurb(
            NurbCurve::new(cps, net.p, knots).unwrap(),
            3,
            false,
        ));
        let trim = iso_trim(u0, u1, v1);
        let (cn, wn, probed) = trim_data(&k, &s, &slipped, &trim, [0.0, 1.0]);
        let free = structured_trim_gap_bound(&cn, &wn, &probed, [0.0, 1.0]).unwrap();
        assert!(free <= 1e-9, "{free:e}");
        let sampled = sampled_same_parameter_gap(&k, &s, &slipped, &trim, [0.0, 1.0]);
        assert!(sampled > 1e-2, "{sampled:e}");
        let same = structured_trim_gap_bound_as(&k, &cn, &wn, &probed, [0.0, 1.0], true)
            .unwrap()
            .unwrap();
        assert!(same >= sampled, "{same:e} under the sampled {sampled:e}");
        let gate = trim_same_parameter_gap_bound_within(
            &k,
            &s,
            &slipped,
            &trim,
            [0.0, 1.0],
            1e-8,
            [1e-5, 1e-5],
            Some(MAX_PIECES),
        )
        .unwrap();
        assert!(gate.is_some_and(|g| g > 1e-5), "{gate:?}");
    }

    /// #22273: a circle split into pieces, as a boolean splits a cylinder's end circle where it
    /// meets the other operand, keeps the structure of the piece of its cylinder's end row each
    /// piece lies on, not of the whole row. Each piece's trim, the iso line along its piece of
    /// the row, is proved within `1e-5` at equal parameters by the control points of the row's
    /// restriction at once: no bisection runs (before, each was bisected down to just under
    /// `1e-5`, about 8 ms a piece), and each bound is at least the gap sampled at equal
    /// parameters. The same pieces under trims slid along the row by a thousandth of it, or
    /// running against it, are as near as sets but far at equal parameters, and their bounds
    /// count it.
    #[test]
    fn the_pieces_of_a_split_circle_are_proved_on_their_pieces_of_the_row_without_bisecting() {
        let (k, s, net, row) = side_row();
        let (u0, u1) = (net.u[0], net.u[net.u.len() - 1]);
        let v1 = net.v[net.v.len() - 1];
        let trim = |a: f64, b: f64, lo: f64, hi: f64| {
            let c = NurbCurve::new(
                vec![CPoint::new(a, v1, 0.0, 1.0), CPoint::new(b, v1, 0.0, 1.0)],
                1,
                vec![lo, lo, hi, hi],
            )
            .unwrap();
            Curve::from(BSplineCurve::from_nurb(c, 2, false))
        };
        let at = |t: f64| u0 + (u1 - u0) * t;
        let bound = |curve: &Curve, trim: &Curve, range: [f64; 2]| {
            trim_same_parameter_gap_bound_within(
                &k,
                &s,
                curve,
                trim,
                range,
                1e-8,
                [1e-5, 1e-5],
                Some(MAX_PIECES),
            )
            .unwrap()
            .unwrap()
        };
        // (the circle cut at 0.401 and 0.901: a piece over two quarters' parts, one across a
        // quarter's end, one within a quarter)
        let mut first = Curve::from(row);
        let mut middle = first.create_by_split_curve(&k, 0.401).unwrap();
        let last = middle.create_by_split_curve(&k, 0.901).unwrap();
        for (piece, range) in [
            (&first, [0.0, 0.401]),
            (&middle, [0.401, 0.901]),
            (&last, [0.901, 1.0]),
        ] {
            let (lo, hi) = (range[0], range[1]);
            let along = trim(at(lo), at(hi), lo, hi);
            let before = k.work_counters.same_parameter_bisections();
            let g = bound(piece, &along, range);
            assert_eq!(
                k.work_counters.same_parameter_bisections(),
                before,
                "the piece over {range:?} was bisected"
            );
            // (the seam snap's reach: [`trim_cap`], #20643)
            assert!(g <= trim_cap(&s), "{range:?}: {g:e}");
            let sampled = sampled_same_parameter_gap(&k, &s, piece, &along, range);
            assert!(
                g >= sampled,
                "{range:?}: {g:e} under the sampled {sampled:e}"
            );
            // (slid along the row, within it, and run against it)
            let slide = if lo == 0.0 { 1e-3 } else { -1e-3 } * (u1 - u0);
            for wrong in [
                trim(at(lo) + slide, at(hi) + slide, lo, hi),
                trim(at(hi), at(lo), lo, hi),
            ] {
                let sampled = sampled_same_parameter_gap(&k, &s, piece, &wrong, range);
                assert!(sampled > 1e-5, "{range:?}: {sampled:e}");
                let g = bound(piece, &wrong, range);
                assert!(
                    g >= sampled,
                    "{range:?}: {g:e} under the sampled {sampled:e}"
                );
            }
        }
    }

    /// A trim along a piece of a row whose ends are a rounding off the row's knots, as a screw
    /// sweep's flank holds one along each half turn beside a cylinder piece (stress corpus
    /// S0252, a modelled M100x6 thread): the quarter of a cylinder's end circle between two of
    /// its row's knots, under the iso line from an ulp before the first knot to an ulp past
    /// the second. It is proved on that piece of the row by its control points at once, the
    /// ends' move counted: at equal parameters and as sets (where the stitch's and a move's
    /// covers ask), no bisection runs, and the bound at equal parameters is at least the gap
    /// sampled there. Cut at the trim's own ends, the piece began and ended with a segment an
    /// ulp wide, its segments no longer faced the circle's, and each trim was bisected down to
    /// just under its tolerance.
    #[test]
    fn a_trim_along_a_piece_of_a_row_a_rounding_off_its_knots_is_proved_on_the_piece() {
        let (k, s, net, row) = side_row();
        let v1 = net.v[net.v.len() - 1];
        // (the row's first two interior knots, and the circle's parameters there: its knots
        // are the row's over the last)
        let mut knots = net.u.clone();
        knots.dedup();
        let (k1, k2, last) = (knots[1], knots[2], knots[knots.len() - 1]);
        let range = [k1 / last, k2 / last];
        let mut piece = Curve::from(row)
            .create_by_split_curve(&k, range[0])
            .unwrap();
        let _rest = piece.create_by_split_curve(&k, range[1]).unwrap();
        let c = NurbCurve::new(
            vec![
                CPoint::new(k1.next_down(), v1, 0.0, 1.0),
                CPoint::new(k2.next_up(), v1, 0.0, 1.0),
            ],
            1,
            vec![range[0], range[0], range[1], range[1]],
        )
        .unwrap();
        let along = Curve::from(BSplineCurve::from_nurb(c, 2, false));
        let (same, fitted) = (
            k.work_counters.same_parameter_bisections(),
            k.work_counters.fitted_trim_bisections(),
        );
        let at_equal = trim_same_parameter_gap_bound_within(
            &k,
            &s,
            &piece,
            &along,
            range,
            1e-8,
            [1e-5, 1e-5],
            Some(MAX_PIECES),
        )
        .unwrap()
        .unwrap();
        let as_sets = trim_image_gap_bound_within(
            &k,
            &s,
            &piece,
            &along,
            range,
            1e-8,
            [1e-5, f64::INFINITY],
            None,
        )
        .unwrap()
        .unwrap();
        assert_eq!(
            (
                k.work_counters.same_parameter_bisections(),
                k.work_counters.fitted_trim_bisections()
            ),
            (same, fitted),
            "a bound was bisected"
        );
        assert!(
            at_equal <= 1e-9 && as_sets <= 1e-9,
            "{at_equal:e}, {as_sets:e}"
        );
        let sampled = sampled_same_parameter_gap(&k, &s, &piece, &along, range);
        assert!(
            at_equal >= sampled,
            "{at_equal:e} under the sampled {sampled:e}"
        );
    }

    /// #22273 review: a trim along a piece of a row that keeps the whole row's structure. The
    /// net is `S(u, v) = (u, v, u²)` over `u` in `[0, 2]`, a chain of two quadratic spans with
    /// unit weights (degree 1 in `v`). The curve is its row at `v = 0.5` restricted to
    /// `[0.5, 1.5]`: still two quadratic spans with unit weights, so the full row's check
    /// ([`iso_row_gap_bound`]) applies. It compares the piece's ends with the row's
    /// (`u = 1.5` against `u = 2`) and gives a bound over 1, while the gap at equal
    /// parameters is 0. The row piece's certificate is tried as well, and the trim is proved
    /// at a rounding with no bisection. A trim slid along the row is still bounded at least
    /// its sampled gap.
    #[test]
    fn a_trim_along_a_piece_of_a_row_with_the_whole_rows_structure_is_proved_on_the_piece() {
        use crate::nurbs::b_spline_surface::BSplineSurface;
        use crate::nurbs::srf_basic::Surface as NurbSurface;
        let k = Kernel::default();
        // (the Bézier points of `u²` over `[0, 1]` and `[1, 2]`: `a², a b, b²`)
        let xz = [(0.0, 0.0), (0.5, 0.0), (1.0, 1.0), (1.5, 2.0), (2.0, 4.0)];
        let net: Vec<Vec<CPoint>> = xz
            .iter()
            .map(|&(x, z)| {
                [0.0, 1.0]
                    .iter()
                    .map(|&y| CPoint::new(x, y, z, 1.0))
                    .collect()
            })
            .collect();
        let s = NurbSurface::new(
            net,
            2,
            1,
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 2.0, 2.0, 2.0],
            vec![0.0, 0.0, 1.0, 1.0],
        )
        .unwrap();
        let s = Surface::from(BSplineSurface::from_nurb(s, false));
        // (the row at `v = 0.5` over `[0.5, 1.0]` and `[1.0, 1.5]`)
        let xz = [
            (0.5, 0.25),
            (0.75, 0.5),
            (1.0, 1.0),
            (1.25, 1.5),
            (1.5, 2.25),
        ];
        let cps = xz
            .iter()
            .map(|&(x, z)| CPoint::new(x, 0.5, z, 1.0))
            .collect();
        let knots = vec![0.5, 0.5, 0.5, 1.0, 1.0, 1.5, 1.5, 1.5];
        let curve = Curve::from(BSplineCurve::from_nurb(
            NurbCurve::new(cps, 2, knots).unwrap(),
            3,
            false,
        ));
        let range = [0.5, 1.5];
        let trim = |a: f64, b: f64| {
            let c = NurbCurve::new(
                vec![CPoint::new(a, 0.5, 0.0, 1.0), CPoint::new(b, 0.5, 0.0, 1.0)],
                1,
                vec![0.5, 0.5, 1.5, 1.5],
            )
            .unwrap();
            Curve::from(BSplineCurve::from_nurb(c, 2, false))
        };
        let bound = |trim: &Curve| {
            trim_same_parameter_gap_bound_within(
                &k,
                &s,
                &curve,
                trim,
                range,
                1e-8,
                [1e-5, 1e-5],
                Some(MAX_PIECES),
            )
            .unwrap()
            .unwrap()
        };
        let along = trim(0.5, 1.5);
        // (the full row's check applies and misses the cutoff)
        let (cn, wn, probed) = trim_data(&k, &s, &curve, &along, range);
        let full = structured_trim_gap_bound_as(&k, &cn, &wn, &probed, range, true)
            .unwrap()
            .unwrap();
        assert!(full > 1.0, "{full:e}");
        let before = k.work_counters.same_parameter_bisections();
        let g = bound(&along);
        assert_eq!(
            k.work_counters.same_parameter_bisections(),
            before,
            "the trim along the piece was bisected"
        );
        assert!(g <= 1e-9, "{g:e}");
        let sampled = sampled_same_parameter_gap(&k, &s, &curve, &along, range);
        assert!(g >= sampled, "{g:e} under the sampled {sampled:e}");
        // (slid along the row by a hundredth: far at equal parameters, and counted)
        let slid = trim(0.51, 1.51);
        let sampled = sampled_same_parameter_gap(&k, &s, &curve, &slid, range);
        assert!(sampled > 1e-5, "{sampled:e}");
        let g = bound(&slid);
        assert!(g >= sampled, "{g:e} under the sampled {sampled:e}");
    }

    /// #22273 review: the row piece's certificate polls the kernel's cancel token as it works
    /// through the row, and a cancellation there is the kernel's cancelled status, not a
    /// missing bound. On a piece of a split circle, the certificate alone polls, and a token
    /// cancelled from any of its polls cancels it. The whole same-parameter bound, whose answer
    /// is that certificate, is cancelled from each of its polls too, and answers one poll
    /// later.
    #[test]
    fn a_cancellation_during_the_row_piece_certificate_cancels_the_bound() {
        use crate::kernel::CancelToken;
        let (k0, s, net, row) = side_row();
        let (u0, u1) = (net.u[0], net.u[net.u.len() - 1]);
        let v1 = net.v[net.v.len() - 1];
        let at = |t: f64| u0 + (u1 - u0) * t;
        // (the circle's piece over `[0.401, 0.901]`)
        let mut piece = Curve::from(row).create_by_split_curve(&k0, 0.401).unwrap();
        let _last = piece.create_by_split_curve(&k0, 0.901).unwrap();
        let range = [0.401, 0.901];
        let c = NurbCurve::new(
            vec![
                CPoint::new(at(range[0]), v1, 0.0, 1.0),
                CPoint::new(at(range[1]), v1, 0.0, 1.0),
            ],
            1,
            vec![range[0], range[0], range[1], range[1]],
        )
        .unwrap();
        let along = Curve::from(BSplineCurve::from_nurb(c, 2, false));
        let (cn, wn, probed) = trim_data(&k0, &s, &piece, &along, range);
        let with = |token: CancelToken| {
            let mut k = Kernel::default();
            k.set_cancel_token(token);
            k
        };
        let cancelled = |r: &Result<Option<f64>>| matches!(r, Err(e) if e.is_cancelled());
        // (the certificate on its own)
        let counting = CancelToken::after_polls(u64::MAX);
        let k = with(counting.clone());
        let g = row_piece_trim_gap_bound(&k, &cn, &wn, &probed, range).unwrap();
        assert!(g.is_some_and(|g| g <= 1e-9), "{g:?}");
        let polls = counting.polls().unwrap();
        assert!(polls >= 2, "{polls} polls");
        for n in 1..=polls {
            let k = with(CancelToken::after_polls(n));
            let r = row_piece_trim_gap_bound(&k, &cn, &wn, &probed, range);
            assert!(cancelled(&r), "cancelled from poll {n} of {polls}: {r:?}");
        }
        // (the whole bound, answered by the certificate with no bisection)
        let gate = |k: &Kernel| {
            trim_same_parameter_gap_bound_within(
                k,
                &s,
                &piece,
                &along,
                range,
                1e-8,
                [1e-5, 1e-5],
                Some(MAX_PIECES),
            )
        };
        let counting = CancelToken::after_polls(u64::MAX);
        let k = with(counting.clone());
        let g = gate(&k).unwrap();
        assert!(g.is_some_and(|g| g <= 1e-9), "{g:?}");
        assert_eq!(k.work_counters.same_parameter_bisections(), 0);
        let total = counting.polls().unwrap();
        assert!(total >= polls, "{total} polls, the certificate's {polls}");
        for n in 1..=total {
            let r = gate(&with(CancelToken::after_polls(n)));
            assert!(cancelled(&r), "cancelled from poll {n} of {total}: {r:?}");
        }
        let r = gate(&with(CancelToken::after_polls(total + 1)));
        assert!(
            r.as_ref().is_ok_and(|g| g.is_some_and(|g| g <= 1e-9)),
            "{r:?}"
        );
    }

    /// #20373: the same side with `u` and `v` swapped (as the stitch's orientation leaves an
    /// extrude's side: degree 1 in `u`, the circle along `v`), with the trim's coordinates
    /// swapped, is the same surface under the same trim, and its iso trim gets the same bound
    /// bit for bit, whole and halfway; a trim that is not along the swapped side is left to
    /// the bisection.
    #[test]
    fn a_circles_iso_trim_on_its_swapped_cylinder_gets_the_same_bound() {
        let (k, s, net, row) = side_row();
        let (u0, u1) = (net.u[0], net.u[net.u.len() - 1]);
        let v1 = net.v[net.v.len() - 1];
        let curve = Curve::from(row);
        for end in [u1, 0.5 * u1] {
            let trim = iso_trim(u0, end, v1);
            let (cn, wn, probed) = trim_data(&k, &s, &curve, &trim, [0.0, 1.0]);
            let g = structured_trim_gap_bound(&cn, &wn, &probed, [0.0, 1.0]).unwrap();
            let (swapped, sw) = swapped_uv(&probed, &wn).unwrap();
            assert_eq!((swapped.p, swapped.q), (probed.q, probed.p));
            let h = structured_trim_gap_bound(&cn, &sw, &swapped, [0.0, 1.0]).unwrap();
            assert_eq!(g.to_bits(), h.to_bits());
            // (the unswapped trim on the swapped net runs across its circle, not along it)
            assert_eq!(
                structured_trim_gap_bound(&cn, &wn, &swapped, [0.0, 1.0]),
                None
            );
        }
    }

    /// #20373: no pass-over. A curve moved off the cylinder's side (one control point 1e-3
    /// out along z), or a cap trim moved off its circle (one point 1e-3 of the UV domain
    /// along u), still shows its gap through the structured bound, above `1e-5`.
    #[test]
    fn a_structured_trim_bound_still_sees_a_moved_curve_or_trim() {
        use crate::surface::surface::SurfaceKind;
        let (k, s, net, row) = side_row();
        let (u0, u1) = (net.u[0], net.u[net.u.len() - 1]);
        let v1 = net.v[net.v.len() - 1];
        let trim = iso_trim(u0, u1, v1);
        let (cn, wn, probed) = trim_data(&k, &s, &Curve::from(row), &trim, [0.0, 1.0]);
        let moved = Curve::from(moved(&cn, 1e-3));
        let (mn, _, _) = trim_data(&k, &s, &moved, &trim, [0.0, 1.0]);
        let g = structured_trim_gap_bound(&mn, &wn, &probed, [0.0, 1.0]).unwrap();
        assert!(g >= 1e-3, "{g:e}");
        let (k, trims) = cylinder_trims();
        let mut seen = false;
        for (s, curve, trim, range) in &trims {
            if !matches!(s.kind(), SurfaceKind::Plane(_)) {
                continue;
            }
            let (cn, wn, net) = trim_data(&k, s, curve, trim, *range);
            if structured_trim_gap_bound(&cn, &wn, &net, *range).is_none() {
                continue;
            }
            seen = true;
            let du = 1e-3 * (net.u[net.u.len() - 1] - net.u[0]);
            let mut off = wn.clone();
            off.pw[4] += du * off.pw[7];
            let g = structured_trim_gap_bound(&cn, &off, &net, *range);
            assert!(g.is_some_and(|g| g > 1e-5), "{g:?}");
            // (weights not the curve's: not the plane's case; the composed one (#22930)
            // bounds the trim at equal parameters, and sees its gap)
            let mut w = wn.clone();
            let last = w.pw.len() - 1;
            w.pw[last] *= 2.0;
            let g = structured_trim_gap_bound(&cn, &w, &net, *range);
            assert!(g.is_none_or(|g| g > 1e-5), "{g:?}");
            assert_eq!(
                structured_trim_gap_bound(&cn, &wn, &net, [range[0], range[0]]),
                None
            );
        }
        assert!(seen);
    }

    /// An offset face over a net extended past its natural domain (#18219, the hood's
    /// thickened faces): the base is the plane `z = 0.3 x + 0.2 y`, its `u` direction degree
    /// 1 with knots at the extension's joins (`0` and `1`, C^0 by count, straight in fact),
    /// offset by `d`. The trim crosses the join `u = 1` at a slant of `1e-13` (as the hood's
    /// trims run along it, crossing it by rounding), its curve the image lifted `lift` along
    /// the plane's normal, so the gap is `lift` exactly. The bound encloses the offset from
    /// its base's net, takes the part of a box past the join as an overshoot (the join is
    /// crossed at every depth), and closes: at least `lift` and within twice the bisection's
    /// closing fraction of it. Before #18219 an offset face had no bound at all.
    #[test]
    fn an_offset_trim_along_its_nets_join_is_bounded_by_its_distance() {
        use crate::nurbs::b_spline_surface::BSplineSurface;
        use crate::nurbs::srf_basic::Surface as NurbSurface;
        use crate::surface::offset_surface::OffsetSurface;
        let k = Kernel::default();
        let (e, d, lift) = (0.02, -2.0, 1.0e-4);
        let z = |x: f64, y: f64| 0.3 * x + 0.2 * y;
        let net: Vec<Vec<CPoint>> = [-e, 0.0, 1.0, 1.0 + e]
            .iter()
            .map(|&x| {
                [0.0, 1.0]
                    .iter()
                    .map(|&y| CPoint::new(x, y, z(x, y), NOW))
                    .collect()
            })
            .collect();
        let base = NurbSurface::new(
            net,
            1,
            1,
            vec![-e, -e, 0.0, 1.0, 1.0 + e, 1.0 + e],
            vec![0.0, 0.0, 1.0, 1.0],
        )
        .unwrap();
        let base = Surface::from(BSplineSurface::from_nurb(base, false));
        let surface = Surface::from(OffsetSurface::new(&k, d, base, true, 0).unwrap());
        let n = Point3::new(-0.3, -0.2, 1.0);
        let n = n * (1.0 / n.length());
        let (a, b) = ([1.0 - 1.0e-13, 0.1], [1.0 + 1.0e-13, 0.9]);
        let on = |f: [f64; 2]| surface.evaluate_point(&k, Point2::new(f[0], f[1])).unwrap();
        // (the offset is a plane parallel to the base: `n` is its normal too)
        let uv = |f: [f64; 2]| Point3::new(f[0], f[1], 0.0);
        let trim = Top::curve(&[uv(a), uv(b)], 1, vec![0.0, 0.0, 1.0, 1.0], true);
        let curve = Top::curve(
            &[on(a) + n * lift, on(b) + n * lift],
            1,
            vec![0.0, 0.0, 1.0, 1.0],
            false,
        );
        let g = trim_image_gap_bound(&k, &surface, &curve, &trim, [0.0, 1.0], 1e-9)
            .unwrap()
            .expect("the offset face's trim is enclosed");
        assert!(
            g >= lift && g <= lift * (1.0 + 2.0 * CLOSE_RELATIVE) + 1.0e-12,
            "{g:e} against {lift:e}"
        );
        // a box whose part past the join `u = 1` runs on past the net's end `1 + e`: the
        // end's part would continue the last span while the part past the join continues
        // the one before it, so the continued surface would jump at the end (#18219 review)
        let probes = [Point2::new(0.5, 0.5)];
        let net = NetSurface::of_exact(&k, &surface, &probes)
            .unwrap()
            .unwrap();
        let box_at = |hi: f64| V3 {
            x: Ivl::new(0.5, hi),
            y: Ivl::new(0.4, 0.6),
            z: Ivl::from(0.0),
        };
        assert!(net.partials(&[box_at(1.0 + 0.5 * e)], 1, 1).is_ok());
        assert!(net.partials(&[box_at(1.0 + 1.5 * e)], 1, 1).is_err());
    }

    /// The bound is to the image `S(W)` itself, not only to the surface's closure (#18219
    /// review), end to end: the base is flat for `u <= 1` and past it (degree 1
    /// in `u`, a C^0 join) tilts by `+10` degrees at `v = 0` and `v = 1` but by `-10`
    /// degrees at `v = 1/2` (its far row quadratic in `v`), offset by `d = 5`. The trim is at
    /// `u = 1.0005`, just past the join, at both ends and at `v* = 1/2` (an interior point of
    /// the one piece), and dips to about `0.97` between. Its curve is the flat sheet's plane
    /// continued, moved so it meets the image at the first end (and nearly at the other):
    /// `C = S~(W) + D`. Over the part past the join `g = C - S(W)` is `D - e` with
    /// `e = S(W) - S~(W)` the offset's jump, `+e` at the ends and nearly `-e` at `v*`, so the
    /// gap there is near `2 |e|` while the ends' gap is near 0: the bound must cover it. (Here the jump's enclosure over the
    /// piece's wide `v` range is loose enough that one `sup |e|` would too; the slack itself
    /// is checked against twice the jump where its enclosure is tight, in
    /// `an_offset_across_its_bases_kink_has_twice_its_jump_in_the_slack`.)
    #[test]
    fn a_trim_past_its_bases_kink_is_bounded_to_its_image_point() {
        use crate::nurbs::b_spline_surface::BSplineSurface;
        use crate::nurbs::srf_basic::Surface as NurbSurface;
        use crate::surface::offset_surface::OffsetSurface;
        let k = Kernel::default();
        let (tilt, d) = (det::tan(10.0_f64.to_radians()), 5.0);
        let rows = [
            [[0.0, 0.0, 0.0], [0.0, 0.5, 0.0], [0.0, 1.0, 0.0]],
            [[1.0, 0.0, 0.0], [1.0, 0.5, 0.0], [1.0, 1.0, 0.0]],
            [[2.0, 0.0, tilt], [2.0, 0.5, -3.0 * tilt], [2.0, 1.0, tilt]],
        ];
        let net: Vec<Vec<CPoint>> = rows
            .iter()
            .map(|r| {
                r.iter()
                    .map(|&[x, y, z]| CPoint::new(x, y, z, NOW))
                    .collect()
            })
            .collect();
        let base = NurbSurface::new(
            net,
            1,
            2,
            vec![0.0, 0.0, 1.0, 2.0, 2.0],
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        )
        .unwrap();
        let base = Surface::from(BSplineSurface::from_nurb(base, false));
        let surface = Surface::from(OffsetSurface::new(&k, d, base, true, 0).unwrap());
        let s_at = |u: f64, v: f64| surface.evaluate_point(&k, Point2::new(u, v)).unwrap();
        let flat = |u: f64, v: f64| Point3::new(u, v, d);
        // the tilt at v* is the other way: the jump there is nearly opposite the ends'
        let (e_end, e_mid) = (
            s_at(1.0005, 0.0) - flat(1.0005, 0.0),
            s_at(1.0005, 0.5) - flat(1.0005, 0.5),
        );
        assert!(e_end.dot(e_mid) < 0.0, "{e_end:?} {e_mid:?}");
        let us = [1.0005, 1.0005, 0.97, 1.0005, 1.0005, 0.97, 1.0005, 1.0005];
        let vs = [0.0, 0.1, 0.25, 0.45, 0.55, 0.75, 0.9, 1.0];
        let knots = vec![
            0.0,
            0.0,
            0.0,
            1.0 / 6.0,
            2.0 / 6.0,
            0.5,
            4.0 / 6.0,
            5.0 / 6.0,
            1.0,
            1.0,
            1.0,
        ];
        let trim_pts: Vec<Point3> = us
            .iter()
            .zip(vs)
            .map(|(&u, v)| Point3::new(u, v, 0.0))
            .collect();
        let curve_pts: Vec<Point3> = us
            .iter()
            .zip(vs)
            .map(|(&u, v)| flat(u, v) + e_end)
            .collect();
        let trim = Top::curve(&trim_pts, 2, knots.clone(), true);
        let curve = Top::curve(&curve_pts, 2, knots, false);
        let (cn, wn) = (
            NurbsCurve::of(curve.b_spline_base().unwrap()).unwrap(),
            NurbsCurve::of(trim.b_spline_base().unwrap()).unwrap(),
        );
        // the gap to the image point, sampled; at v* it is near twice the jump
        let mut gap = 0.0_f64;
        for i in 0..=1000 {
            let t = f64::from(i) / 1000.0;
            let w = trim.evaluate_point(&k, t).unwrap();
            gap = gap.max((curve.evaluate_point(&k, t).unwrap() - s_at(w.x, w.y)).length());
        }
        let w_mid = trim.evaluate_point(&k, 0.5).unwrap();
        assert!(w_mid.x > 1.0 && (w_mid.y - 0.5).abs() < 1e-12, "{w_mid:?}");
        assert!(
            gap > 1.5 * e_end.length(),
            "{gap:e} against {:e}",
            e_end.length()
        );
        let probes = [Point2::new(0.5, 0.5), Point2::new(1.5, 0.5)];
        let net = NetSurface::of_exact(&k, &surface, &probes)
            .unwrap()
            .unwrap();
        let (ends, rest) = piece_bound(&cn, &wn, &net, 0.0, 1.0)
            .unwrap()
            .expect("the piece is enclosed");
        assert!(ends + rest >= gap, "{ends:e} + {rest:e} against {gap:e}");
    }

    /// A short part past a low knot line holding another knot (#18219 review): a cubic
    /// net with a C^0 line at `1` and a simple knot at `1.01`. The short part `[1, 1.02]`
    /// would be two spans of the surface while its jump is enclosed on one, so it is not
    /// taken; `[1, 1.005]` is one span and is.
    #[test]
    fn a_short_part_past_a_low_line_is_one_span() {
        let knots = [
            0.0, 0.0, 0.0, 0.0, 0.5, 1.0, 1.0, 1.0, 1.01, 1.5, 2.0, 2.0, 2.0, 2.0,
        ];
        let n = knots.len() - 4;
        assert!(past_one_low_line(&knots, 3, n, 0.95, 1.02, 1, 0.1).is_none());
        let (cuts, sliver, lower) = past_one_low_line(&knots, 3, n, 0.95, 1.005, 1, 0.1).unwrap();
        assert!(!lower && (sliver - 0.005).abs() < 1e-15, "{cuts:?}");
    }

    /// An offset across a real kink of its base (#18219 review): the base is flat for
    /// `u <= 1` and at 45 degrees past it (degree 1, a C^0 join), offset by `d = 0.5`, so
    /// the offset's two sheets do not meet at the join. The trim dips twice from
    /// `u = 1.02` to `0.92` and back while `v` runs on; its curve is the flat sheet's
    /// plane continued, `Q~(W)`, moved by `D = Q_tilted(1.02, v) - Q~(1.02, v)`, so it lies
    /// on the tilted sheet where the trim is at 1.02 and runs `0.1` short of it, parallel
    /// to the flat sheet's plane, at each dip. A box across the join with its short part
    /// past it takes the flat sheet's polynomial continued there; were the offset's jump
    /// between the two not added, the bound would come out near the short part's slack
    /// (about 0.02) where the curve's distance to the surface is at least the smaller of
    /// its distances to the two sheets' planes at a dip (about 0.07). Any bound given is at
    /// least that; the slack assertion is the enclosure's proof, the end-to-end check only
    /// applies when a bound is given.
    #[test]
    fn an_offset_across_its_bases_kink_is_never_bounded_below_its_distance() {
        use crate::nurbs::b_spline_surface::BSplineSurface;
        use crate::nurbs::srf_basic::Surface as NurbSurface;
        use crate::surface::offset_surface::OffsetSurface;
        let k = Kernel::default();
        let (c, sn, d) = (
            std::f64::consts::FRAC_1_SQRT_2,
            std::f64::consts::FRAC_1_SQRT_2,
            0.5,
        );
        let net: Vec<Vec<CPoint>> = [[0.0, 0.0], [1.0, 0.0], [1.0 + c, sn]]
            .iter()
            .map(|&[x, z]| {
                [0.0, 1.0]
                    .iter()
                    .map(|&y| CPoint::new(x, y, z, NOW))
                    .collect()
            })
            .collect();
        let base = NurbSurface::new(
            net,
            1,
            1,
            vec![0.0, 0.0, 1.0, 2.0, 2.0],
            vec![0.0, 0.0, 1.0, 1.0],
        )
        .unwrap();
        let base = Surface::from(BSplineSurface::from_nurb(base, false));
        let surface = Surface::from(OffsetSurface::new(&k, d, base, true, 0).unwrap());
        // the tilted sheet at u = 1.02 and the flat sheet's plane continued there
        let tilted = Point3::new(1.0 + 0.02 * c - d * sn, 0.0, 0.02 * sn + d * c);
        let flat = Point3::new(1.02, 0.0, d);
        let shift = tilted - flat;
        assert!(
            (surface.evaluate_point(&k, Point2::new(1.02, 0.0)).unwrap() - tilted).length() < 1e-12
        );
        let us = [1.02, 0.82, 1.02, 0.82, 1.02];
        let vs = [0.1, 0.3, 0.5, 0.7, 0.9];
        let knots = vec![0.0, 0.0, 0.0, 0.5, 0.5, 1.0, 1.0, 1.0];
        let trim_pts: Vec<Point3> = us
            .iter()
            .zip(vs)
            .map(|(&u, v)| Point3::new(u, v, 0.0))
            .collect();
        let curve_pts: Vec<Point3> = us
            .iter()
            .zip(vs)
            .map(|(&u, v)| Point3::new(u, v, d) + shift)
            .collect();
        let trim = Top::curve(&trim_pts, 2, knots.clone(), true);
        let curve = Top::curve(&curve_pts, 2, knots, false);
        // at the first dip (t = 0.25, u = 0.92): its distances to the two sheets' planes
        let dip = curve.evaluate_point(&k, 0.25).unwrap();
        let n_tilted = Point3::new(-sn, 0.0, c);
        let to_tilted = (dip - tilted).dot(n_tilted).abs();
        let to_flat = (dip.z - d).abs();
        let lower = to_tilted.min(to_flat);
        assert!(lower > 0.06, "{lower:e}");
        // the enclosure itself: a box across the join whose upper part (0.02 of 0.1) is
        // past it takes the flat sheet's polynomial there, and its slack covers the
        // surface's own distance from that polynomial over the part (the sheets' jump), as
        // the bound's argument needs; without the jump it would be the overshoot's alone
        let probes = [Point2::new(0.5, 0.5), Point2::new(1.5, 0.5)];
        let net = NetSurface::of_exact(&k, &surface, &probes)
            .unwrap()
            .unwrap();
        let w = V3 {
            x: Ivl::new(0.92, 1.02),
            y: Ivl::new(0.4, 0.6),
            z: Ivl::from(0.0),
        };
        let (_, slack) = net.partials(&[w], 2, 1).unwrap();
        let jump = (surface.evaluate_point(&k, Point2::new(1.02, 0.5)).unwrap()
            - Point3::new(1.02, 0.5, d))
        .length();
        assert!(slack >= jump && jump > 0.3, "{slack:e} against {jump:e}");
        if let Some(g) =
            trim_image_gap_bound(&k, &surface, &curve, &trim, [0.0, 1.0], 1e-9).unwrap()
        {
            assert!(g >= lower, "{g:e} against at least {lower:e}");
        }
    }

    /// The jump's deviation from its chord along a piece reaches twice its size (#18219
    /// review): one way at a piece's ends, the other way at a point between, as
    /// where the base's kink tilts one way at the ends' `v` and the other at that point's.
    /// The bound to the image point `S(W)` (`g = g~ - e`, `e = S(W) - S~(W)`) needs
    /// `|e - ℓe| <= 2 sup |e|` on top of the ends' gap and the term, so the slack holds twice
    /// the jump: the flat-and-45-degree kink at `u = 1` offset by `0.5`, a box whose upper
    /// part `[1, 1.02]` is past it, where the jump's enclosure is tight (it is the same all
    /// along `v`). Without the second `J` the slack is about `0.41` against `0.77`.
    #[test]
    fn an_offset_across_its_bases_kink_has_twice_its_jump_in_the_slack() {
        use crate::nurbs::b_spline_surface::BSplineSurface;
        use crate::nurbs::srf_basic::Surface as NurbSurface;
        use crate::surface::offset_surface::OffsetSurface;
        let k = Kernel::default();
        let (c, sn, d) = (
            std::f64::consts::FRAC_1_SQRT_2,
            std::f64::consts::FRAC_1_SQRT_2,
            0.5,
        );
        let net: Vec<Vec<CPoint>> = [[0.0, 0.0], [1.0, 0.0], [1.0 + c, sn]]
            .iter()
            .map(|&[x, z]| {
                [0.0, 1.0]
                    .iter()
                    .map(|&y| CPoint::new(x, y, z, NOW))
                    .collect()
            })
            .collect();
        let base = NurbSurface::new(
            net,
            1,
            1,
            vec![0.0, 0.0, 1.0, 2.0, 2.0],
            vec![0.0, 0.0, 1.0, 1.0],
        )
        .unwrap();
        let base = Surface::from(BSplineSurface::from_nurb(base, false));
        let surface = Surface::from(OffsetSurface::new(&k, d, base, true, 0).unwrap());
        let probes = [Point2::new(0.5, 0.5), Point2::new(1.5, 0.5)];
        let net = NetSurface::of_exact(&k, &surface, &probes)
            .unwrap()
            .unwrap();
        let w = V3 {
            x: Ivl::new(0.92, 1.02),
            y: Ivl::new(0.4, 0.6),
            z: Ivl::from(0.0),
        };
        let jump = (0..=20)
            .map(|i| 1.0 + 0.001 * f64::from(i))
            .map(|u| {
                (surface.evaluate_point(&k, Point2::new(u, 0.5)).unwrap() - Point3::new(u, 0.5, d))
                    .length()
            })
            .fold(0.0_f64, f64::max);
        assert!(jump > 0.38, "{jump:e}");
        for (lk, continuity) in [(1, 0), (2, 1)] {
            let (_, slack) = net.partials(&[w], lk, continuity).unwrap();
            assert!(slack >= 2.0 * jump, "{slack:e} against twice {jump:e}");
        }
    }

    /// #23139: a join the net is smooth across has no jump to add. The base is
    /// `z = (x^2 / 4) (1 + y^2)` over `x` in `[0, 2]`, `y` in `[0, 1]`: two cubic Bézier
    /// pieces in `u` (a triple knot at `u = 1`: continuous by count only, one polynomial in
    /// fact), quadratic in `v`, offset by `0.5`. A box across the join with `1e-11` of it
    /// past the line, as a trim along the line crosses it by rounding, has that overshoot
    /// in its slack and nothing else: the overshoot times the offset's first partials,
    /// which are under 2 there (`|S_u| < 1.2`, the offset adding less than `0.5` times a
    /// curvature under 1) and enclosed under 10, so the slack is under `1e-10`, whether the
    /// box is `1/32` long or a half. The two sides enclosed apart differ by their
    /// enclosures' widths over the part's length along the line (`v` in `[0.4, 0.6]`):
    /// that gave a slack of `5e-2` here, and kept every piece of a trim along such a line
    /// open.
    #[test]
    fn an_offset_box_across_a_smooth_join_has_only_its_overshoot_in_the_slack() {
        use crate::nurbs::b_spline_surface::BSplineSurface;
        use crate::nurbs::srf_basic::Surface as NurbSurface;
        use crate::surface::offset_surface::OffsetSurface;
        let k = Kernel::default();
        let third = 1.0 / 3.0;
        let columns = [
            [0.0, 0.0],
            [third, 0.0],
            [2.0 * third, 1.0 / 12.0],
            [1.0, 0.25],
            [4.0 * third, 5.0 / 12.0],
            [5.0 * third, 2.0 * third],
            [2.0, 1.0],
        ];
        let net: Vec<Vec<CPoint>> = columns
            .iter()
            .map(|&[x, z]| {
                [[0.0, 1.0], [0.5, 1.0], [1.0, 2.0]]
                    .iter()
                    .map(|&[y, g]| CPoint::new(x, y, z * g, NOW))
                    .collect()
            })
            .collect();
        let base = NurbSurface::new(
            net,
            3,
            2,
            vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 2.0, 2.0, 2.0, 2.0],
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        )
        .unwrap();
        let base = Surface::from(BSplineSurface::from_nurb(base, false));
        let surface = Surface::from(OffsetSurface::new(&k, 0.5, base, true, 0).unwrap());
        let probes = [Point2::new(0.5, 0.5), Point2::new(1.5, 0.5)];
        let net = NetSurface::of_exact(&k, &surface, &probes)
            .unwrap()
            .unwrap();
        for length in [1.0 / 32.0, 0.5] {
            let w = V3 {
                x: Ivl::new(1.0 - length, 1.0 + 1.0e-11),
                y: Ivl::new(0.4, 0.6),
                z: Ivl::from(0.0),
            };
            let (_, slack) = net.partials(&[w], 2, 1).unwrap();
            assert!(slack > 0.0 && slack < 1.0e-10, "{slack:e} over {length}");
        }
    }

    /// A box whose upper end lies on its base's kink (#20544 review): the surface's value
    /// there is the next span's (the evaluator takes the span the knot starts), the tilted
    /// sheet's, `0.5 / sqrt(2)` high where the flat sheet's is `0.5`. The point values over
    /// `u` in `[31/32, 1]` hold it, and with the first partials (the flat sheet's polynomial
    /// over the box) the slack holds twice the jump at the end, as for a part past the line.
    #[test]
    fn an_offset_box_ending_on_its_bases_kink_holds_the_next_sheets_end() {
        use crate::nurbs::b_spline_surface::BSplineSurface;
        use crate::nurbs::srf_basic::Surface as NurbSurface;
        use crate::surface::offset_surface::OffsetSurface;
        let k = Kernel::default();
        let (c, sn, d) = (
            std::f64::consts::FRAC_1_SQRT_2,
            std::f64::consts::FRAC_1_SQRT_2,
            0.5,
        );
        let net: Vec<Vec<CPoint>> = [[0.0, 0.0], [1.0, 0.0], [1.0 + c, sn]]
            .iter()
            .map(|&[x, z]| {
                [0.0, 1.0]
                    .iter()
                    .map(|&y| CPoint::new(x, y, z, NOW))
                    .collect()
            })
            .collect();
        let base = NurbSurface::new(
            net,
            1,
            1,
            vec![0.0, 0.0, 1.0, 2.0, 2.0],
            vec![0.0, 0.0, 1.0, 1.0],
        )
        .unwrap();
        let base = Surface::from(BSplineSurface::from_nurb(base, false));
        let surface = Surface::from(OffsetSurface::new(&k, d, base, true, 0).unwrap());
        let probes = [Point2::new(0.5, 0.5), Point2::new(1.5, 0.5)];
        let net = NetSurface::of_exact(&k, &surface, &probes)
            .unwrap()
            .unwrap();
        let w = V3 {
            x: Ivl::new(31.0 / 32.0, 1.0),
            y: Ivl::new(0.4, 0.6),
            z: Ivl::from(0.0),
        };
        let end = surface.evaluate_point(&k, Point2::new(1.0, 0.5)).unwrap();
        assert!((end.z - d * c).abs() < 1e-12, "{end:?}");
        let (p, _) = net.partials(&[w], 0, 0).unwrap();
        let v = p.at(0, 0);
        assert!(
            v.x.lo <= end.x && end.x <= v.x.hi && v.z.lo <= end.z && end.z <= v.z.hi,
            "{v:?} against {end:?}"
        );
        let jump = (end - Point3::new(1.0, 0.5, d)).length();
        assert!(jump > 0.38, "{jump:e}");
        for (lk, continuity) in [(1, 0), (2, 1)] {
            let (_, slack) = net.partials(&[w], lk, continuity).unwrap();
            assert!(slack >= 2.0 * jump, "{slack:e} against twice {jump:e}");
        }
    }

    /// Constant-`u` degree-1 ruling trims on a ruled NURBS net (`q == 1` and swapped `p == 1`)
    /// are bounded analytically by [`iso_ruling_gap_bound`] without bisection, on both full
    /// intervals and sub-intervals, and reject unequal `v`-row weights or slanted trims.
    #[test]
    fn iso_ruling_trim_on_cylinder_net_is_bounded_without_bisection() {
        let (_, trims) = cylinder_trims();
        let k = Kernel::default();
        // Extract the exact cylinder net from the cylinder side face.
        let cylinder_net = trims
            .iter()
            .find_map(|(s, curve, trim, range)| {
                matches!(s.kind(), crate::surface::surface::SurfaceKind::Cone(_))
                    .then(|| trim_data(&k, s, curve, trim, *range).2)
            })
            .expect("cylinder side net");
        let (u0, u1) = (
            *cylinder_net.u.get(cylinder_net.p).unwrap(),
            *cylinder_net.u.get(cylinder_net.nu).unwrap(),
        );
        let (v0, v1) = (
            *cylinder_net.v.first().unwrap(),
            *cylinder_net.v.last().unwrap(),
        );
        let u_mid = 0.5 * (u0 + u1);
        // Evaluate exact ruling endpoints via `NetSurface`.
        let cyl_surf = trims
            .iter()
            .find_map(|(s, _, _, _)| {
                matches!(s.kind(), crate::surface::surface::SurfaceKind::Cone(_)).then_some(s)
            })
            .unwrap();
        let p_a = cyl_surf.evaluate_point(&k, Point2::new(u_mid, v0)).unwrap();
        let p_b = cyl_surf.evaluate_point(&k, Point2::new(u_mid, v1)).unwrap();

        let make_line = |a: [f64; 3], b: [f64; 3], t0: f64, t1: f64| NurbsCurve {
            p: 1,
            n: 2,
            u: vec![t0, t0, t1, t1],
            pw: vec![a[0], a[1], a[2], 1.0, b[0], b[1], b[2], 1.0],
        };
        let cn = make_line([p_a.x, p_a.y, p_a.z], [p_b.x, p_b.y, p_b.z], 0.0, 1.0);
        let wn = make_line([u_mid, v0, 0.0], [u_mid, v1, 0.0], 0.0, 1.0);

        // Full interval, exact ruling: near-zero certified bound.
        let g = structured_trim_gap_bound(&cn, &wn, &cylinder_net, [0.0, 1.0]).unwrap();
        assert!(g <= 1.0e-12, "exact cylinder ruling bound too loose: {g:e}");

        // Sub-interval `[0.25, 0.75]` on the same line: still exact.
        let g_sub = structured_trim_gap_bound(&cn, &wn, &cylinder_net, [0.25, 0.75]).unwrap();
        assert!(
            g_sub <= 1.0e-12,
            "sub-interval ruling bound too loose: {g_sub:e}"
        );

        // Perturbed endpoint by `delta = 2e-4` along x: bound covers `delta` tightly.
        let delta = 2.0e-4;
        let cn_off = make_line(
            [p_a.x + delta, p_a.y, p_a.z],
            [p_b.x, p_b.y, p_b.z],
            0.0,
            1.0,
        );
        let g_off = structured_trim_gap_bound(&cn_off, &wn, &cylinder_net, [0.0, 1.0]).unwrap();
        assert!(
            g_off >= delta && g_off <= delta + 1.0e-11,
            "perturbed ruling bound {g_off:e} vs {delta:e}"
        );

        // Swapped `(u, v)` net (`net.p == 1`) with matching swapped trim gives the same bound.
        let (swap_net, swap_wn) = swapped_uv(&cylinder_net, &wn).unwrap();
        let g_swap = structured_trim_gap_bound(&cn_off, &swap_wn, &swap_net, [0.0, 1.0]).unwrap();
        assert!(
            g_swap >= delta && g_swap <= delta + 1.0e-11,
            "swapped ruling bound {g_swap:e} vs {delta:e}"
        );

        // Slanted trim (`u_a != u_b`) is not a ruling: the ruling case returns `None`. The
        // composed case (#22930) still bounds it, at least the gap at its first point.
        let wn_slant = make_line([u0, v0, 0.0], [u_mid, v1, 0.0], 0.0, 1.0);
        assert_eq!(
            iso_ruling_gap_bound(&cn, &wn_slant, &cylinder_net, [0.0, 1.0]),
            None
        );
        let first = (p_a - cyl_surf.evaluate_point(&k, Point2::new(u0, v0)).unwrap()).length();
        let g_slant = structured_trim_gap_bound(&cn, &wn_slant, &cylinder_net, [0.0, 1.0]);
        assert!(
            g_slant.is_none_or(|g| g >= first),
            "slanted trim bound {g_slant:?} below its first point's gap {first:e}"
        );

        // Unequal weights along `v` breaks affinity in `v`: the ruling case returns `None`.
        let mut bad_net = cylinder_net.clone();
        bad_net.pw[7] *= 1.5;
        assert_eq!(iso_ruling_gap_bound(&cn, &wn, &bad_net, [0.0, 1.0]), None);
    }

    /// Even with `budget == None`, [`bisect`] stops immediately with `Some(INFINITY)` as soon
    /// as any piece's endpoint gap exceeds `over`, without subdividing it further.
    #[test]
    fn bisect_without_budget_stops_at_once_when_ends_exceed_over() {
        let mut evals = 0usize;
        let res = bisect(
            [0.0, 1.0],
            4,
            &[],
            0.0,
            1.0e-13,
            [0.0, 1.0],
            None,
            |_a, _b| {
                evals += 1;
                // Huge unclosed slack so without the early `p.ends > over` cutoff it would
                // bisect deeply before closing.
                Ok(PieceBound::with(2.0, Ivl::from(100.0), 0.0))
            },
        )
        .unwrap();
        assert_eq!(res, Some(f64::INFINITY));
        assert_eq!(
            evals, 1,
            "should return on the very first piece, got {evals}"
        );
    }

    /// #22037: `cylinder.smb`'s cap 1 (a bilinear B-spline patch over the circle's bounding
    /// square, `u` in `[-5, 5]`, `v` in `[-10, 0]`), its edge 0 (a radius-5 circle of four
    /// rational quadratic quarters) and its UV trim, as the file stores them.
    fn flat_bspline_cap() -> (Kernel, Surface, Curve, Curve, [f64; 2]) {
        use crate::nurbs::b_spline_surface::BSplineSurface;
        use crate::nurbs::srf_basic::Surface as NurbSurface;
        let k = Kernel::default();
        let net = vec![
            vec![
                CPoint::new(0.0, 4.999999999999999, -5.0, NOW),
                CPoint::new(0.0, 4.999999999999999, 5.0, NOW),
            ],
            vec![
                CPoint::new(0.0, -5.000000000000001, -5.0, NOW),
                CPoint::new(0.0, -5.000000000000001, 5.0, NOW),
            ],
        ];
        let surface = NurbSurface::new(
            net,
            1,
            1,
            vec![-4.999999999999999, -4.999999999999999, 5.0, 5.0],
            vec![-10.0, -10.0, 0.0, 0.0],
        )
        .unwrap();
        let surface = Surface::from(BSplineSurface::from_nurb(surface, false));
        let knots = vec![
            0.0,
            0.0,
            0.0,
            7.653668647301794,
            7.653668647301794,
            15.30733729460359,
            15.30733729460359,
            22.96100594190538,
            22.96100594190538,
            30.61467458920718,
            30.61467458920718,
            30.61467458920718,
        ];
        let c = |x: f64, y: f64, z: f64, w: f64| CPoint::new(x, y, z, w);
        let curve = vec![
            c(0.0, 0.0, 5.0, 1.0),
            c(
                0.0,
                -3.5355339059327373,
                3.5355339059327378,
                std::f64::consts::FRAC_1_SQRT_2,
            ),
            c(0.0, -5.0, 0.0000000000000014, 1.0),
            c(
                0.0,
                -3.5355339059327373,
                -3.535533905932736,
                0.7071067811865475,
            ),
            c(0.0, -0.0000000000000008, -4.999999999999998, 1.0),
            c(
                0.0,
                3.535533905932737,
                -3.535533905932737,
                0.7071067811865475,
            ),
            c(0.0, 4.999999999999999, 0.0000000000000006, 1.0),
            c(
                0.0,
                3.535533905932737,
                3.535533905932737,
                0.7071067811865475,
            ),
            c(0.0, 0.0, 5.0, 1.0),
        ];
        let curve = NurbCurve::new(curve, 2, knots.clone()).unwrap();
        let curve = Curve::from(BSplineCurve::from_nurb(curve, 3, false));
        let trim = vec![
            c(0.0, 0.0, 0.0, 1.0),
            c(
                3.5355339059327373,
                0.0,
                0.0,
                std::f64::consts::FRAC_1_SQRT_2,
            ),
            c(5.0, -4.999999999999998, 0.0, 1.0),
            c(
                3.5355339059327373,
                -7.071067811865474,
                0.0,
                0.7071067811865475,
            ),
            c(0.0000000000000008, -9.999999999999998, 0.0, 1.0),
            c(
                -3.535533905932737,
                -7.071067811865475,
                0.0,
                0.7071067811865475,
            ),
            c(-4.999999999999999, -4.999999999999999, 0.0, 1.0),
            c(
                -3.535533905932737,
                -0.0000000000000006,
                0.0,
                0.7071067811865475,
            ),
            c(0.0, 0.0, 0.0, 1.0),
        ];
        let trim = NurbCurve::new(trim, 2, knots).unwrap();
        let trim = Curve::from(BSplineCurve::from_nurb(trim, 2, false));
        (k, surface, curve, trim, [0.0, 30.61467458920718])
    }

    /// #22037: the circle trims of `cylinder.smb`'s flat B-spline cap are bounded below the
    /// bisection's floor, at least their sampled distance. The trim is tangent to the patch's
    /// four sides; its UV box over a piece, enclosed from the origin, ran past the side at
    /// `(0, -10)` by about `0.76 h` (the rational quotient's widening, first order in the
    /// piece), and that overshoot is the slack the bisection adds: it shrank only as fast as
    /// the pieces, and the pieces about each tangency ran out with the bound at `0.097` for
    /// the whole circle, `7.2e-4` for a quarter and no bound at all at equal parameters. Each
    /// piece closes once its second term with the slack is at most the floor `1e-7`, so the
    /// bound is at most the floor plus the largest end value (about `2e-13` here): `2e-7`.
    #[test]
    fn a_circle_trim_tangent_to_its_patchs_sides_is_bounded_below_the_floor() {
        let (k, s, curve, trim, range) = flat_bspline_cap();
        let knots = [
            range[0],
            7.653668647301794,
            15.30733729460359,
            22.96100594190538,
            range[1],
        ];
        let mut ranges = vec![range];
        ranges.extend(knots.windows(2).map(|w| [w[0], w[1]]));
        for r in ranges {
            let mut sampled = 0.0_f64;
            for i in 0..=1000 {
                let t = r[0] + (r[1] - r[0]) * f64::from(i) / 1000.0;
                let uv = trim.evaluate_point(&k, t).unwrap();
                let on = s.evaluate_point(&k, Point2::new(uv.x, uv.y)).unwrap();
                sampled = sampled.max((on - curve.evaluate_point(&k, t).unwrap()).length());
            }
            let image = trim_image_gap_bound(&k, &s, &curve, &trim, r, 1e-7)
                .unwrap()
                .unwrap();
            let same = trim_same_parameter_gap_bound_within(
                &k,
                &s,
                &curve,
                &trim,
                r,
                1e-7,
                [f64::NEG_INFINITY, f64::INFINITY],
                None,
            )
            .unwrap()
            .unwrap();
            for g in [image, same] {
                assert!(
                    sampled <= g && g <= 2e-7,
                    "{r:?}: {g:e} against {sampled:e}"
                );
            }
        }
    }

    /// #22037: the trim's UV box over a piece `h = 1.9e-3` long from its tangency with the
    /// patch's side `v = -10` (the knot `15.307...`, where `v' = 0`): enclosed from the
    /// origin it runs past the side by more than `0.5 h`; about the piece's middle
    /// ([`uv_derivs_over`]) by at most the curve's second-order term, `|v''| h^2 / 4` with
    /// `|v''|` about `0.2` (the UV circle of radius 5 at about unit speed), below `h^2`. The
    /// true trim stays within the side there (its control points do, and it is their convex
    /// combination), so either box holds it.
    #[test]
    fn a_trims_box_runs_past_the_side_it_touches_by_second_order() {
        let (_, _, _, trim, range) = flat_bspline_cap();
        let (wn, _) = exact_curve_data(&trim, true).unwrap().unwrap();
        let a = 15.30733729460359;
        let h = range[1] / 16384.0;
        let span = Ivl::new(a, a + h);
        let past = |w: &[V3<Ivl>]| (-10.0 - w[0].y.lo).max(0.0);
        let plain = past(&curve_derivs_over(&wn, span, 2, None).unwrap());
        let about = past(&uv_derivs_over(&wn, span, 2).unwrap());
        assert!(plain > 0.5 * h, "{plain:e} at h {h:e}");
        assert!(about <= h * h, "{about:e} at h {h:e}");
    }

    #[test]
    fn face_copy_bound_reuses_only_identical_inputs() {
        use crate::kernel::CancelToken;
        let (mut k, surface, net, row) = side_row();
        let edge = Curve::from(row);
        let end = |i: usize| Point3::new(net.u[i], net.v[net.nv], 0.0);
        let trim = Curve::from(BSplineCurve::create_line_segment(2, end(0), end(net.nu)).unwrap());
        let token = CancelToken::after_polls(u64::MAX);
        k.set_cancel_token(token.clone());
        let fit = 1e-5;
        let ask = |over: f64| {
            copy_trim_gap_bound(
                &k,
                &surface,
                &edge,
                &trim,
                [0.0, 1.0],
                fit,
                1e-3 * fit,
                [fit, over],
                Some(MAX_PIECES),
            )
        };
        let first = ask(fit).unwrap().expect("the row has an exact trim bound");
        assert!(first.is_finite());
        let before = token.polls().unwrap();
        assert_eq!(ask(fit).unwrap().map(f64::to_bits), Some(first.to_bits()));
        assert_eq!(
            token.polls(),
            Some(before + 1),
            "an identical bound hits and polls once"
        );
        assert_eq!(k.caches.trim_copy_bounds.borrow().len(), 1);
        token.cancel();
        let next = f64::from_bits(fit.to_bits() + 1);
        assert!(
            ask(fit).is_err_and(|e| e.is_cancelled()),
            "hits honor cancellation"
        );
        assert!(ask(next).is_err_and(|e| e.is_cancelled()));
        assert_eq!(
            k.caches.trim_copy_bounds.borrow().len(),
            1,
            "an error was stored"
        );
        token.reset();
        assert!(ask(next).unwrap().is_some());
        assert!(token.polls().unwrap() > 1, "one changed bit must miss");
        assert_eq!(k.caches.trim_copy_bounds.borrow().len(), 2);
    }

    /// #22467: `TrimBoundMemo` stores each key once behind an `Arc`, evicts oldest entries
    /// once the retained byte budget (`TRIM_MEMO_MAX_BYTES`) is reached, and updates existing
    /// keys in place without growing entry count or retained bytes.
    #[test]
    fn trim_bound_memo_enforces_retained_byte_budget() {
        let mut memo = TrimBoundMemo::default();
        let make_key = |id: u64, words: usize| {
            let mut bits = Vec::new();
            bits.try_reserve_exact(words).unwrap();
            bits.push(id);
            bits.resize(words, id.wrapping_mul(0x9e37_79b9_7f4a_7c15));
            TrimBoundKey { hash: id, bits }
        };
        // ~64 KiB per key: 300 keys (~19.2 MiB) exceed TRIM_MEMO_MAX_BYTES (16 MiB) well
        // before TRIM_MEMO_CAPACITY (4096).
        let words = 8192;
        for id in 0_u32..300 {
            memo.insert(
                make_key(u64::from(id), words),
                TrimBoundOutcome::Proved(f64::from(id)),
            );
            assert!(
                memo.retained_bytes() <= TRIM_MEMO_MAX_BYTES,
                "retained {} > {}",
                memo.retained_bytes(),
                TRIM_MEMO_MAX_BYTES
            );
        }
        assert!(memo.len() < 300, "byte cap did not evict oldest entries");
        assert_eq!(memo.get(&make_key(0, words)), None);
        assert_eq!(
            memo.get(&make_key(299, words)),
            Some(TrimBoundOutcome::Proved(299.0))
        );
        // Updating an existing key keeps len and retained_bytes unchanged.
        let len_before = memo.len();
        let bytes_before = memo.retained_bytes();
        memo.insert(make_key(299, words), TrimBoundOutcome::BudgetStopped);
        assert_eq!(memo.len(), len_before);
        assert_eq!(memo.retained_bytes(), bytes_before);
        assert_eq!(
            memo.get(&make_key(299, words)),
            Some(TrimBoundOutcome::BudgetStopped)
        );
    }

    /// #22820: `end_row` recognizes interior `C^0` knot rows of exact multiplicity `q`
    /// (such as a canonical sphere's equator at `v = 0.5`) as well as clamped end rows, while
    /// refusing simple interior knots where the surface does not interpolate a single row.
    #[test]
    fn end_row_finds_interior_c0_equator_of_sphere() {
        use crate::geom::axis2_placement::Axis2Placement;
        use crate::surface::sphere::Sphere;

        let k = Kernel::default();
        let sphere = Sphere::create_canonical(&k, &Axis2Placement::IDENTITY, 120.0).unwrap();
        let net = Nurbs::of(sphere.base().base()).unwrap();
        assert_eq!(net.q, 2);
        assert_eq!(net.nv, 5);
        // Clamped south pole (v = 0), interior double-knot equator (v = 0.5), clamped north pole (v = 1).
        let south = end_row(&net, 0.0).unwrap();
        let equator = end_row(&net, 0.5).unwrap();
        let north = end_row(&net, 1.0).unwrap();
        assert_eq!(south, (0..net.nu).map(|j| j * net.nv).collect::<Vec<_>>());
        assert_eq!(
            equator,
            (0..net.nu).map(|j| j * net.nv + 2).collect::<Vec<_>>()
        );
        assert_eq!(
            north,
            (0..net.nu).map(|j| j * net.nv + 4).collect::<Vec<_>>()
        );
        assert!(end_row(&net, 0.25).is_none());
        assert!(end_row(&net, 0.75).is_none());

        // Simple interior knot (multiplicity 1 < q = 2): not an interpolated control-point row.
        let simple_v = Nurbs {
            p: 1,
            q: 2,
            nu: 2,
            nv: 4,
            u: vec![0.0, 0.0, 1.0, 1.0],
            v: vec![0.0, 0.0, 0.0, 0.5, 1.0, 1.0, 1.0],
            pw: vec![0.0; 2 * 4 * 4],
        };
        assert!(end_row(&simple_v, 0.5).is_none());
    }

    /// #22820: `pure_nurbs_flags` accepts NURBS-evaluated analytic surfaces (`Sphere`) and
    /// curves (`Ellipse`), so `TrimBoundMemo` caches sphere/ellipse move bounds across moves.
    #[test]
    fn pure_nurbs_flags_accepts_sphere_and_ellipse() {
        use crate::geom::axis2_placement::Axis2Placement;
        use crate::nurbs::b_spline_surface::SurfParamType;
        use crate::surface::sphere::Sphere;

        let k = Kernel::default();
        let sphere = Sphere::create_canonical(&k, &Axis2Placement::IDENTITY, 120.0).unwrap();
        let iso = sphere
            .create_iso_parametric_curve(&k, SurfParamType::V, 0.5, None, true)
            .unwrap();
        let surface = Surface::from(sphere);
        let curve = iso.curve;
        let uv = Curve::from(
            BSplineCurve::create_line_segment(
                2,
                Point3::new(0.0, 0.5, 0.0),
                Point3::new(1.0, 0.5, 0.0),
            )
            .unwrap(),
        );
        assert!(pure_nurbs_flags(&surface, &curve, &uv).is_some());
    }

    /// #22467: `curve_derivs_over_centred` keeps rational curve derivative enclosures narrow
    /// far from the origin (`x = 2000`), matching `x = 0` instead of inflating by `|x| / r`.
    #[test]
    fn curve_derivs_over_centred_stays_narrow_far_from_origin() {
        use crate::curve::arc::ArcDefinition;
        use crate::curve::ellipse::Ellipse;
        use crate::math::Vec3;

        let k = Kernel::default();
        let make_arc = |x0: f64| {
            let def = ArcDefinition {
                centre: Point3::new(x0, 0.0, 0.0),
                axis: Vec3::Z,
                reference: Vec3::X,
                radius: 4.0,
                start: 0.0,
                end: std::f64::consts::FRAC_PI_2,
            };
            let el = Ellipse::arc(&k, &def).unwrap();
            NurbsCurve::of(el.base()).unwrap()
        };
        let near = make_arc(0.0);
        let far = make_arc(2000.0);
        let s = Ivl::new(0.25, 0.5);

        let d_near = curve_derivs_over_centred(&near, s, 2, None).unwrap();
        let d_far = curve_derivs_over_centred(&far, s, 2, None).unwrap();
        let d_far_plain = curve_derivs_over(&far, s, 2, None).unwrap();

        let width_x = |d: &[V3<Ivl>], order: usize| d[order].x.hi - d[order].x.lo;
        assert!(
            width_x(&d_far, 2) <= width_x(&d_near, 2) * 1.05 + 1e-12,
            "far centred C'' width {} vs near {}",
            width_x(&d_far, 2),
            width_x(&d_near, 2),
        );
        assert!(
            width_x(&d_far_plain, 2) > width_x(&d_far, 2) * 100.0,
            "expected uncentred C'' ({}) to be >100x wider than centred ({})",
            width_x(&d_far_plain, 2),
            width_x(&d_far, 2),
        );

        // Soundness check: centred intervals enclose point evaluations across `s`.
        for i in 0..=8 {
            let t = s.lo + (s.hi - s.lo) * f64::from(i) / 8.0;
            let pt = curve_derivs_over(&far, Ivl::from(t), 2, None).unwrap();
            for order in 0..=2 {
                assert!(d_far[order].x.lo <= pt[order].x.lo && pt[order].x.hi <= d_far[order].x.hi);
                assert!(d_far[order].y.lo <= pt[order].y.lo && pt[order].y.hi <= d_far[order].y.hi);
                assert!(d_far[order].z.lo <= pt[order].z.lo && pt[order].z.hi <= d_far[order].z.hi);
            }
        }
    }

    /// #22467: centred rational partials and curve derivatives let `bisected_surface_gap_bound`
    /// close a far-origin (`x = 2000`) rational arc/cylinder pair in the same piece count as at
    /// `x = 0` without exhausting `MAX_PIECES` before `recentred_retry`, and
    /// `trim_image_gap_bound_within_any` closes a `(p=2, q=2)` sphere end-row/equator trim at
    /// `x = 2000` within `1e-5`.
    #[test]
    fn far_origin_centred_gap_bounds_match_origin_pieces() {
        use crate::curve::arc::ArcDefinition;
        use crate::curve::ellipse::Ellipse;
        use crate::geom::axis2_placement::Axis2Placement;
        use crate::math::Vec3;
        use crate::nurbs::b_spline_surface::SurfParamType;
        use crate::surface::cone::Cone;
        use crate::surface::sphere::Sphere;

        let k = Kernel::default();
        let run_cyl = |x0: f64| -> (f64, usize) {
            let place = Axis2Placement::new(Point3::new(x0, 0.0, 0.0), Vec3::X, Vec3::Y);
            let cyl = Surface::from(Cone::create_canonical_cylinder(&k, &place, 4.0).unwrap());
            let dom = cyl.natural_uv_domain_with_nurb(&k).unwrap();
            let def = ArcDefinition {
                centre: Point3::new(x0, 0.0, 0.5),
                axis: Vec3::Z,
                reference: Vec3::X,
                radius: 4.0,
                start: 0.0,
                end: std::f64::consts::FRAC_PI_2,
            };
            let arc = Ellipse::arc(&k, &def).unwrap();
            let ivl = arc.base().natural_interval();
            let pieces = Cell::new(0);
            let bound = bisected_surface_gap_bound(
                &k,
                &cyl,
                &dom,
                arc.base(),
                [ivl.min(), ivl.max()],
                1e-9,
                [1e-5, f64::INFINITY],
                &pieces,
            )
            .unwrap()
            .unwrap();
            (bound, pieces.get())
        };
        let (b_near, p_near) = run_cyl(0.0);
        let (b_far, p_far) = run_cyl(2000.0);
        assert!(b_near <= 1e-5, "near bound {b_near:e}");
        assert!(b_far <= 1e-5, "far bound {b_far:e}");
        assert!(
            p_far <= p_near + 8,
            "far cylinder gap bound evaluated {p_far} pieces vs near {p_near}",
        );

        // `(p = 2, q = 2)` rational sphere equator trim at `x = 2000` via `trim_image_gap_bound_within_any`.
        let place = Axis2Placement::new(Point3::new(2000.0, 0.0, 0.0), Vec3::X, Vec3::Y);
        let sphere = Sphere::create_canonical(&k, &place, 4.0).unwrap();
        let iso = sphere
            .create_iso_parametric_curve(&k, SurfParamType::V, 0.5, None, true)
            .unwrap();
        let surface = Surface::from(sphere);
        let curve = iso.curve;
        let uv = Curve::from(
            BSplineCurve::create_line_segment(
                2,
                Point3::new(0.0, 0.5, 0.0),
                Point3::new(1.0, 0.5, 0.0),
            )
            .unwrap(),
        );
        let bound = trim_image_gap_bound_within_any(
            &k,
            &surface,
            &curve,
            &uv,
            [0.0, 1.0],
            1e-8,
            [1e-5, f64::INFINITY],
            None,
        )
        .unwrap()
        .unwrap();
        assert!(bound <= 1e-5, "far sphere iso trim bound {bound:e}");
    }

    /// A ruled triangle with one side collapsed to one point: between the curves `a` and `b`,
    /// cubic along them and linear across, both starting at that point (the patch a loft
    /// between two curves that meet at one end gives, as Surface › Boundary builds it, at the
    /// size of tangency-labs/solidcraft#23054: a quarter circle of radius 6 m in `z = 0` and a
    /// line to a corner 5 m up). The curves run along `u`, at `v = 0` and `v = 1`, and the side
    /// `u = 0` is collapsed; `transposed`, they run along `v`, at `u = 0` and `u = 1`, and the
    /// side `v = 0` is. Every control point has `z >= 0`, so the surface (in their hull) has
    /// too.
    fn collapsed_triangle(transposed: bool) -> (Kernel, Surface, [[f64; 3]; 4], [[f64; 3]; 4]) {
        use crate::nurbs::b_spline_surface::BSplineSurface;
        use crate::nurbs::srf_basic::Surface as NlSurface;
        let r = 6000.0;
        // a cubic Bezier quarter circle (its own curve: the test needs no circle)
        let k4 = 0.552_284_749_830_793_4 * r;
        let a = [[0.0, -r, 0.0], [k4, -r, 0.0], [r, -k4, 0.0], [r, 0.0, 0.0]];
        let (s, e) = (a[0], [3000.0, -1500.0, 5000.0]);
        let b: [[f64; 3]; 4] = std::array::from_fn(|i| {
            let t = i as f64 / 3.0;
            std::array::from_fn(|c| s[c] + t * (e[c] - s[c]))
        });
        let cp = |p: [f64; 3]| CPoint::new(p[0], p[1], p[2], NOW);
        let cubic = vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0];
        let linear = vec![0.0, 0.0, 1.0, 1.0];
        let net = if transposed {
            let rows = vec![a.map(cp).to_vec(), b.map(cp).to_vec()];
            NlSurface::new(rows, 1, 3, linear, cubic)
        } else {
            let rows = (0..4).map(|i| vec![cp(a[i]), cp(b[i])]).collect();
            NlSurface::new(rows, 3, 1, cubic, linear)
        }
        .unwrap();
        let surface = Surface::from(BSplineSurface::from_nurb(net, false));
        (Kernel::default(), surface, a, b)
    }

    /// The cubic through the control points `p` on `[0, 1]`.
    fn bezier(p: &[[f64; 3]; 4]) -> BSplineCurve {
        let c = NurbCurve::new(
            p.iter()
                .map(|q| CPoint::new(q[0], q[1], q[2], NOW))
                .collect(),
            3,
            vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
        )
        .unwrap();
        BSplineCurve::from_nurb(c, 3, false)
    }

    /// tangency-labs/solidcraft#23054: each side of a triangle with a side collapsed to a
    /// point is bounded by its distance from the face, not by the swing of a correspondence
    /// whose point at that corner took another parameter of the collapsed side than its
    /// neighbour's, with the collapsed side across either parameter. Both sides lie on the
    /// surface (each is a row of its net at a clamped end), so their gap is 0 and a bound closes
    /// at the end values (the drops' distances, rounding of points of size 6000, far under
    /// `floor`) plus `floor`: at most `2 floor`, whichever way the side runs. The quarter circle
    /// moved `d` down has its gap `d` (the surface is in `z >= 0`, and the circle's own points
    /// are on it): its bound is at least `d`, and closes within a [`CLOSE_RELATIVE`] of its end
    /// values (`d`) or `floor` above them.
    #[test]
    fn a_side_from_a_collapsed_corner_is_bounded_by_its_distance() {
        let floor = 1e-6;
        let rev = |p: &[[f64; 3]; 4]| [p[3], p[2], p[1], p[0]];
        for transposed in [false, true] {
            let (mut k, s, a, b) = collapsed_triangle(transposed);
            let (brep, face) = crate::topology::brep::sheet::sheet_on(&mut k, s, 1e-5).unwrap();
            let bound = |side: &[[f64; 3]; 4]| {
                curve_face_gap_bound(&k, &brep, face, &bezier(side), [0.0, 1.0], floor)
                    .unwrap()
                    .unwrap()
            };
            for (name, side) in [
                ("a", a),
                ("b", b),
                ("a reversed", rev(&a)),
                ("b reversed", rev(&b)),
            ] {
                let g = bound(&side);
                assert!(g <= 2.0 * floor, "{name} (transposed {transposed}): {g:e}");
            }
            let d = 0.5;
            for (name, side) in [("a moved", a), ("a moved, reversed", rev(&a))] {
                let g = bound(&side.map(|[x, y, z]| [x, y, z - d]));
                assert!(
                    g >= d && g <= d * (1.0 + 2.0 * CLOSE_RELATIVE) + 2.0 * floor,
                    "{name} (transposed {transposed}): {g:e} against {d:e}"
                );
            }
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
