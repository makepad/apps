
    use super::*;
    use crate::math::Point3;
    use crate::nurbs::crv_basic::Curve as NurbCurve;
    use crate::nurbs::math::{CPoint, NOW};
    use crate::surface::surface::trim_row_gap::affine_row_trim_gap_bound;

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

    /// [`curve_face_gap_bound_capped`] answers as [`curve_face_gap_bound`] does wherever the full
    /// bound is above the cap (the same bits), has a bound where it has one, and gives one at
    /// most the cap where the full bound is: a maximum with the cap is the same either way.
    #[test]
    fn a_capped_face_gap_bound_is_the_full_bound_above_its_cap() {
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
        let mut with_bound = 0;
        for f in crate::query::api_queries::get_faces(&b).unwrap() {
            let full = curve_face_gap_bound(&k, &b, f, &line, [0.0, 1.0], 1e-7).unwrap();
            let none =
                curve_face_gap_bound_capped(&k, &b, f, &line, [0.0, 1.0], 1e-7, None).unwrap();
            assert_eq!(full.map(f64::to_bits), none.map(f64::to_bits));
            for cap in [
                1e-6,
                lift,
                2.0 * lift,
                1e-3,
                1.0,
                100.0,
                f64::INFINITY,
                f64::NAN,
                -1.0,
            ] {
                let capped =
                    curve_face_gap_bound_capped(&k, &b, f, &line, [0.0, 1.0], 1e-7, Some(cap))
                        .unwrap();
                assert_eq!(full.is_some(), capped.is_some(), "face {f:?}, cap {cap:e}");
                if let (Some(full), Some(capped)) = (full, capped) {
                    if full > cap || cap.is_nan() {
                        assert_eq!(full.to_bits(), capped.to_bits(), "face {f:?}, cap {cap:e}");
                    } else {
                        assert!(capped <= cap, "face {f:?}, cap {cap:e}: {capped:e}");
                    }
                }
            }
            with_bound += usize::from(full.is_some());
        }
        assert!(with_bound > 0);
    }

    /// The pieces of a bisection that share a parameter share the end value there: a piece
    /// bounded with the end values the pieces before it kept is the piece bounded alone, to
    /// the bit, whichever order the pieces come in.
    #[test]
    fn a_piece_with_kept_end_values_is_the_piece_alone() {
        let mut k = Kernel::default();
        let b = crate::primitive::api_primitives::create_box(&mut k, Point3::ZERO, 1.0, 2.0, 3.0)
            .unwrap();
        let line = NurbCurve::new(
            vec![
                CPoint::new(0.2, 0.3, 3.0, NOW),
                CPoint::new(0.7, 1.6, 3.0, NOW),
            ],
            1,
            vec![0.0, 0.0, 1.0, 1.0],
        )
        .unwrap();
        let line = BSplineCurve::from_nurb(line, 3, false);
        let mut checked = 0;
        for f in crate::query::api_queries::get_faces(&b).unwrap() {
            let rec = b.face(f).unwrap();
            let Some(s) = rec.surface.as_ref() else {
                continue;
            };
            let s = s.clone_for_evaluation().unwrap();
            let Some((net, w)) = correspondence(&k, &s, &rec.uv_domain, &line, [0.0, 1.0]).unwrap()
            else {
                continue;
            };
            let (cn, wn) = (NurbsCurve::of(&line).unwrap(), NurbsCurve::of(&w).unwrap());
            let mut kept = std::collections::HashMap::new();
            let bits = |p: Option<PieceBound>| {
                p.map(|p| [p.ends, p.term, p.slack, p.with_slack].map(f64::to_bits))
            };
            // the halves of a piece, the piece, and the pieces either side, in turn
            for (a, c) in [
                (0.0, 0.5),
                (0.5, 1.0),
                (0.0, 1.0),
                (0.25, 0.75),
                (0.5, 0.75),
                (0.25, 0.5),
            ] {
                let alone = piece(&cn, &wn, &net, a, c).unwrap();
                let shared = piece_with_ends(&cn, &wn, &net, a, c, &mut kept).unwrap();
                assert_eq!(bits(alone), bits(shared), "face {f:?}, piece {a}..{c}");
                checked += 1;
            }
        }
        assert!(checked > 0);
    }

    /// A bisection that closes its pieces at `enough` keeps the flag of unbounded pieces clear
    /// where every piece it evaluated had a bound, answers at most `enough` where the full
    /// bound is, and is the full bound to the bit where that is above `enough`.
    #[test]
    fn a_bisection_closed_at_enough_flags_no_unbounded_piece_where_all_are_bounded() {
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
        let mut checked = 0;
        for f in crate::query::api_queries::get_faces(&b).unwrap() {
            let rec = b.face(f).unwrap();
            let Some(s) = rec.surface.as_ref() else {
                continue;
            };
            let s = s.clone_for_evaluation().unwrap();
            let Some((net, w)) = correspondence(&k, &s, &rec.uv_domain, &line, [0.0, 1.0]).unwrap()
            else {
                continue;
            };
            let full = certified_gap(&k, &line, &w, &net, [0.0, 1.0], FIRST_PIECES, 1e-7).unwrap();
            for enough in [1e-6, lift, 1e-3, 1.0] {
                let unbounded = Cell::new(false);
                let within = certified_gap_within(
                    &k,
                    &line,
                    &w,
                    &net,
                    [0.0, 1.0],
                    FIRST_PIECES,
                    1e-7,
                    enough,
                    Some(&unbounded),
                )
                .unwrap();
                assert_eq!(
                    full.is_some(),
                    within.is_some(),
                    "face {f:?}, enough {enough:e}"
                );
                assert!(!unbounded.get(), "face {f:?}, enough {enough:e}");
                if let (Some(full), Some(within)) = (full, within) {
                    if full > enough {
                        assert_eq!(full.to_bits(), within.to_bits(), "face {f:?}");
                    } else {
                        assert!(within <= full.max(enough), "face {f:?}");
                    }
                }
                checked += 1;
            }
            // a curve whose end values overflow has no piece with a bound: the flag is set and
            // nothing is answered
            let far = NurbCurve::new(
                vec![
                    CPoint::new(1e200, 1e200, 1e200, NOW),
                    CPoint::new(-1e200, 1e200, 1e200, NOW),
                ],
                1,
                vec![0.0, 0.0, 1.0, 1.0],
            )
            .unwrap();
            let far = BSplineCurve::from_nurb(far, 3, false);
            let unbounded = Cell::new(false);
            let none = certified_gap_within(
                &k,
                &far,
                &w,
                &net,
                [0.0, 1.0],
                FIRST_PIECES,
                1e-7,
                1.0,
                Some(&unbounded),
            )
            .unwrap();
            assert!(none.is_none() && unbounded.get(), "face {f:?}: {none:?}");
        }
        assert!(checked > 0);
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
                let residual = cone_net_offset(&k, &s, &net, Some(&w)).unwrap().unwrap();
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

    /// The full-turn cylinder of radius 12.5 that `create_cylinder` builds about `at`, its
    /// surface, the row of its net at the low `v` lifted `eps` off the axis (`x, y` of every
    /// control point scaled by `1 + eps`, its weights unchanged), the UV line under that row,
    /// and the net's `u` domain.
    ///
    /// At `at` far from the origin the enclosures round far below the seam's tear, and the
    /// net's probe passes at the tear (its scale is the point's coordinate sum), so a bound
    /// that leaves the tear out is seen there.
    fn lifted_row(
        k: &mut Kernel,
        at: Point3,
        eps: f64,
    ) -> (Surface, BSplineCurve, BSplineCurve, [f64; 2]) {
        use crate::surface::surface::SurfaceKind;
        let b = crate::primitive::api_primitives::create_cylinder(k, at, 12.5, 3.0).unwrap();
        for f in crate::query::api_queries::get_faces(&b).unwrap() {
            let Some(s) = b
                .face(f)
                .unwrap()
                .surface
                .as_ref()
                .map(|s| s.clone_for_evaluation().unwrap())
            else {
                continue;
            };
            if !matches!(s.kind(), SurfaceKind::Cone(_)) {
                continue;
            }
            let net = NetSurface::of(k, &s, &[]).unwrap().unwrap().net;
            // (the row at the low `v`, its `x` and `y` scaled by `1 + eps`, its weights kept)
            let cps = (0..net.nu)
                .map(|i| {
                    let c = &net.pw[4 * (i * net.nv)..4 * (i * net.nv) + 4];
                    CPoint::new(c[0] * (1.0 + eps), c[1] * (1.0 + eps), c[2], c[3])
                })
                .collect();
            let row = NurbCurve::new(cps, net.p, net.u.clone()).unwrap();
            let (t0, t1) = (net.u[net.p], net.u[net.nu]);
            let v0 = net.v[net.q];
            let uv = NurbCurve::new(
                vec![CPoint::new(t0, v0, 0.0, 1.0), CPoint::new(t1, v0, 0.0, 1.0)],
                1,
                vec![t0, t0, t1, t1],
            )
            .unwrap();
            return (
                s,
                BSplineCurve::from_nurb(row, 3, false),
                BSplineCurve::from_nurb(uv, 2, false),
                [t0, t1],
            );
        }
        panic!("no cylinder face");
    }

    /// The largest same-parameter gap `|C(t) − S(W(t))|` of the curve `C` from the surface
    /// `S` with the UV curve `W` under it, over `range`, at 4097 parameters.
    fn measured(
        k: &Kernel,
        curve: &BSplineCurve,
        uv: &BSplineCurve,
        surface: &Surface,
        [t0, t1]: [f64; 2],
    ) -> f64 {
        let mut worst = 0.0_f64;
        for i in 0..=4096 {
            let t = t0 + (t1 - t0) * f64::from(i) / 4096.0;
            let w = uv.evaluate_point(t).unwrap();
            let d = (curve.evaluate_point(t).unwrap()
                - surface.evaluate_point(k, Point2::new(w.x, w.y)).unwrap())
            .length();
            worst = worst.max(d);
        }
        worst
    }

    /// [`curve_uv_gap_bound`] counts a cone's own distance off its net (#21600): the row of a
    /// full-turn cylinder's net lifted `eps` off the axis is its own image at the UV line
    /// under it, so its gap to the net is `eps r`; over the last `2e-7` of the net's `u` range
    /// the net's seam snap tears the row from the formula by a hundred times that, and a bound
    /// on the net alone comes in an order below.
    #[test]
    fn a_cylinders_uv_gap_bound_counts_its_net_residual() {
        for eps in [0.0, 1.0e-9] {
            let mut k = Kernel::default();
            let at = Point3::new(1.0e4, 0.0, 0.0);
            let (s, row, uv, [_, t1]) = lifted_row(&mut k, at, eps);
            // (the seam's tear, where the net's probe passes at this distance of the point
            // from the axis and the enclosures round far below it)
            let range = [t1 - 2.0e-7, t1];
            let worst = measured(&k, &row, &uv, &s, range);
            assert!(worst > 1.0e-8, "eps {eps:e}: the tear is {worst:e}");
            let g = curve_uv_gap_bound(&k, &row, &uv, &s, range, 1.0e-14)
                .unwrap()
                .unwrap_or_else(|| panic!("eps {eps:e}: no bound"));
            assert!(g >= worst, "eps {eps:e}: {g:e} under the gap {worst:e}");
        }
    }

    /// tangency-labs/solidcore#3578: a trim's bound is the bisection's gap (at least zero) plus
    /// the curve's slack and the net's own distance off its cone; where that distance is
    /// already past `over`, the bound cannot come within `over`, and the answer is that it
    /// exceeds `over` once the gap is enclosed on the first pieces, none of them cut. The row of a full-turn cylinder's net against the
    /// UV line under it, over its last `2e-7` of `u` (the seam's tear, over `1e-8` there), asked
    /// within `1e-9`: the bisection cut 4179 pieces to find the same answer.
    #[test]
    fn a_trim_whose_net_is_off_its_cone_past_over_is_not_bisected() {
        let mut k = Kernel::default();
        let at = Point3::new(1.0e4, 0.0, 0.0);
        let (s, row, uv, [_, t1]) = lifted_row(&mut k, at, 0.0);
        let range = [t1 - 2.0e-7, t1];
        let worst = measured(&k, &row, &uv, &s, range);
        assert!(worst > 1.0e-8, "the tear is {worst:e}");
        let (curve, uv) = (
            Curve::from(row.clone_exact()),
            Curve::from(uv.clone_exact()),
        );
        k.work_counters.reset();
        let g = trim_image_gap_bound_within(
            &k,
            &s,
            &curve,
            &uv,
            range,
            1.0e-14,
            [1.0e-9, 1.0e-9],
            None,
        )
        .unwrap();
        assert_eq!(
            g,
            Some(f64::INFINITY),
            "a bound within 1e-9 of a gap of {worst:e}"
        );
        // (the first pieces, each enclosed once and not cut: enough to tell the gap is
        // enclosed, not the thousands a bound that cannot be within `over` was cut into)
        let pieces = k.work_counters.trim_bisection_pieces();
        assert!(
            (1..=FIRST_PIECES as u64).contains(&pieces),
            "{pieces} pieces cut for a bound that cannot be within `over`"
        );
    }

    /// [`curve_uv_gap_lower_bound`] takes a cone's own distance off its net off the bound
    /// (#21600): the formula's image of the UV line is on the surface, so its gap there is
    /// zero, and a lower bound that leaves the seam's tear in it is positive.
    #[test]
    fn a_cylinders_uv_gap_lower_bound_takes_its_net_residual_off() {
        let mut k = Kernel::default();
        let at = Point3::new(1.0e4, 0.0, 0.0);
        let (s, _, uv, [_, t1]) = lifted_row(&mut k, at, 0.0);
        let u = t1 - 5.0e-8;
        // the formula's image of the UV line at `u`: a straight generator, on the surface
        let w = uv.evaluate_point(0.0).unwrap();
        let (v0, v1) = (w.y, uv.evaluate_point(1.0).unwrap().y);
        let line = |a: f64, b: f64| {
            let (p, q) = (
                s.evaluate_point(&k, Point2::new(u, a)).unwrap(),
                s.evaluate_point(&k, Point2::new(u, b)).unwrap(),
            );
            BSplineCurve::from_nurb(
                NurbCurve::new(
                    vec![
                        CPoint::new(p.x, p.y, p.z, NOW),
                        CPoint::new(q.x, q.y, q.z, NOW),
                    ],
                    1,
                    vec![0.0, 0.0, 1.0, 1.0],
                )
                .unwrap(),
                3,
                false,
            )
        };
        let curve = line(v0, v1);
        let uv_line = NurbCurve::new(
            vec![CPoint::new(u, v0, 0.0, 1.0), CPoint::new(u, v1, 0.0, 1.0)],
            1,
            vec![0.0, 0.0, 1.0, 1.0],
        )
        .unwrap();
        let uv_line = BSplineCurve::from_nurb(uv_line, 2, false);
        for t in [0.0, 0.25, 0.5, 0.75, 1.0] {
            let lower = curve_uv_gap_lower_bound(&k, &curve, &uv_line, &s, t)
                .unwrap()
                .unwrap_or_else(|| panic!("t {t}: no lower bound"));
            // (the formula's point at `u` is on the surface: the gap there is zero)
            assert!(lower < 1.0e-9, "t {t}: {lower:e} for a gap of zero");
        }
    }

    /// [`curve_piece_gap_bound`] counts a cone target's own distance off its net (#21600), as
    /// [`curve_uv_gap_bound`] does: the same lifted row against the surface.
    #[test]
    fn a_cylinders_piece_gap_bound_counts_its_net_residual() {
        for eps in [0.0, 1.0e-9] {
            let mut k = Kernel::default();
            let at = Point3::new(1.0e4, 0.0, 0.0);
            let (s, row, uv, [_, t1]) = lifted_row(&mut k, at, eps);
            let v0 = uv.evaluate_point(0.0).unwrap().y;
            let range = [t1 - 2.0e-7, t1];
            let (w0, w1) = (Point2::new(range[0], v0), Point2::new(range[1], v0));
            let worst = measured(&k, &row, &uv, &s, range);
            assert!(worst > 1.0e-8, "eps {eps:e}: the tear is {worst:e}");
            let g = curve_piece_gap_bound(
                &k,
                &Curve::from(row.clone_exact()),
                range,
                PieceTarget::Surface(&s, [w0, w1]),
                1.0e-14,
                f64::INFINITY,
            )
            .unwrap()
            .unwrap_or_else(|| panic!("eps {eps:e}: no bound"));
            assert!(g >= worst, "eps {eps:e}: {g:e} under the gap {worst:e}");
        }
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
            curve_jumps: vec![],
            trim_jumps: vec![],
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
    /// A leaping bisection ([`bisect_core`]'s `leap`) of a gap whose pieces' terms fall with
    /// the cube of their length proves the same cutoff with the levels between skipped: the
    /// end values 0.7, a term `h^3` that closes under 0.3 at the fourth level below 32 first
    /// pieces. Without the leap 32 + 64 + 128 + 256 + 512 pieces are bounded; with it the
    /// first 32 and the 512 halves. Both bounds are at most the cutoff, and an end value past
    /// it ends the leaping pass as it ends the other.
    #[test]
    fn a_leaping_bisection_proves_the_cutoff_with_fewer_pieces() {
        let k_term = 0.3 * 0.999 * (512.0 * 512.0 * 512.0);
        let piece = |a: f64, b: f64| {
            let h = b - a;
            Ok(Some(PieceBound::exact(0.7, k_term * h * h * h)))
        };
        let run = |leap: bool, enough: f64| {
            bisect_core(
                [0.0, 1.0],
                32,
                &[],
                0.0,
                1.0e-13,
                [enough, enough],
                None,
                false,
                leap,
                piece,
                None,
            )
            .unwrap()
        };
        let (plain, plain_pieces) = run(false, 1.0);
        let (leapt, leapt_pieces) = run(true, 1.0);
        assert!(
            matches!(plain, BisectOutcome::Proved(g) if g <= 1.0),
            "{plain_pieces}"
        );
        assert!(
            matches!(leapt, BisectOutcome::Proved(g) if g <= 1.0),
            "{leapt_pieces}"
        );
        assert_eq!(plain_pieces, 32 + 64 + 128 + 256 + 512);
        assert_eq!(leapt_pieces, 32 + 512);
        assert_eq!(leap_levels(1.0, 0.3), 1);
        assert_eq!(leap_levels(1.0, 0.1), 2);
        assert_eq!(leap_levels(1.0, 0.0), 1);
        assert_eq!(leap_levels(1.0e9, 1.0), LEAP_LEVELS);
        // (end values past the cutoff: both stop at once)
        assert!(matches!(run(true, 0.5).0, BisectOutcome::ExceedsOver));
    }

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

    /// The bound of the gap of `curve` from `trim`'s image on `net` at equal parameters over
    /// `range`, and the pieces the bisection evaluates for it, as [`bound_trim_pair`] runs
    /// it with no cutoff and no budget.
    fn same_parameter_pieces(
        curve: &NurbsCurve,
        trim: &NurbsCurve,
        net: &NetSurface,
        range: [f64; 2],
        floor: f64,
    ) -> (f64, usize) {
        let [lo, hi] = range;
        let id = identity_psi(range);
        let sides = Sides {
            curve,
            trim,
            psi: &id,
            curve_kinks: kinks(curve, lo, hi),
            trim_kinks: kinks(trim, lo, hi),
            curve_jumps: jumps(curve, lo, hi),
            trim_jumps: jumps(trim, lo, hi),
            range,
        };
        let mut pieces = 0;
        let bound = bisect(
            range,
            FIRST_PIECES,
            &[],
            CLOSE_RELATIVE,
            floor,
            [f64::NEG_INFINITY, f64::INFINITY],
            None,
            |a, b| {
                pieces += 1;
                piece_reparametrised(&sides, net, a, b, false, |t| {
                    reparametrised_endpoint(&sides, net, t)
                })
            },
        )
        .unwrap()
        .expect("the gap is enclosed");
        (bound, pieces)
    }

    /// [`same_parameter_pieces`] through the reparametrisation `psi` in the identity's place.
    fn reparametrised_pieces(
        curve: &NurbsCurve,
        trim: &NurbsCurve,
        psi: &NurbsCurve,
        net: &NetSurface,
        range: [f64; 2],
        floor: f64,
    ) -> (f64, usize) {
        let [lo, hi] = range;
        let sides = Sides {
            curve,
            trim,
            psi,
            curve_kinks: kinks(curve, lo, hi),
            trim_kinks: kinks(trim, lo, hi),
            curve_jumps: jumps(curve, lo, hi),
            trim_jumps: jumps(trim, lo, hi),
            range,
        };
        let mut pieces = 0;
        let bound = bisect(
            range,
            FIRST_PIECES,
            &[],
            CLOSE_RELATIVE,
            floor,
            [f64::NEG_INFINITY, f64::INFINITY],
            None,
            |a, b| {
                pieces += 1;
                piece_reparametrised(&sides, net, a, b, false, |t| {
                    reparametrised_endpoint(&sides, net, t)
                })
            },
        )
        .unwrap()
        .expect("the gap is enclosed");
        (bound, pieces)
    }

    /// [`reparametrised_pieces`] for a caller that needs a bound of at most `enough`.
    fn reparametrised_pieces_within(
        curve: &NurbsCurve,
        trim: &NurbsCurve,
        psi: &NurbsCurve,
        net: &NetSurface,
        floor: f64,
        enough: f64,
    ) -> (f64, usize) {
        let range = [0.0, 1.0];
        let sides = Sides {
            curve,
            trim,
            psi,
            curve_kinks: kinks(curve, 0.0, 1.0),
            trim_kinks: kinks(trim, 0.0, 1.0),
            curve_jumps: jumps(curve, 0.0, 1.0),
            trim_jumps: jumps(trim, 0.0, 1.0),
            range,
        };
        let mut pieces = 0;
        let bound = bisect(
            range,
            FIRST_PIECES,
            &[],
            CLOSE_RELATIVE,
            floor,
            [enough, f64::INFINITY],
            None,
            |a, b| {
                pieces += 1;
                piece_reparametrised_within(&sides, net, a, b, false, enough, |t| {
                    reparametrised_endpoint(&sides, net, t)
                })
            },
        )
        .unwrap()
        .expect("the gap is enclosed");
        (bound, pieces)
    }

    /// tangency-labs/solidcraft#23139: a joint of the curve that is smooth in fact costs no
    /// piece where the bound needed is within reach of the second order. The curve is one
    /// parabola over a straight trim on a plane, `lift (2 t - t²)` above it, cut into two
    /// Bézier pieces at `0.99` (de Casteljau's points, so its two spans meet with one
    /// tangent up to their rounding). Through a fitted `ψ` the gap rises to `lift` at the
    /// end with `|g''| = 2 lift`: a first piece, `1 / 32` long, has a second-order term of
    /// `lift / 4096`, so each is within `1.001 lift` as it stands, the last one too, whose
    /// larger end value is `lift`. Across the joint that piece was bounded to the first
    /// order, `lift + h sup |g'| = lift (1 + 2 / 32²)`, above `1.001 lift`, and cut.
    ///
    /// A corner that is one keeps its cost: the curve of two straight pieces that meet
    /// `lift` above the trim at `0.51` has, over the first piece `[0.5, 0.53125]`, end
    /// values of `0.9804 lift` and `0.9566 lift` and no second derivative on either side,
    /// and its bound is `lift`, not the `0.99 lift` asked for.
    #[test]
    fn a_smooth_joint_of_the_curve_costs_no_piece_through_psi() {
        let t = Top::new();
        let lift = 2.0e-4;
        let (a, b) = ([0.2, 0.3], [0.8, 0.35]);
        let half = [0.5, 0.325];
        let data = |c: &Curve, two_d: bool| exact_curve_data(c, two_d).unwrap().unwrap().0;
        let probes = [a, half, b].map(|f| Point2::new(t.uv(f).x, t.uv(f).y));
        let net = NetSurface::of_exact(&t.k, &t.surface, &probes)
            .unwrap()
            .unwrap();
        let psi = hermite_psi(&[(0.0, 0.0), (1.0, 1.0)], [0.0, 1.0]).unwrap();
        assert!(!is_identity(&psi));
        let trim = Top::curve(&[t.uv(a), t.uv(b)], 1, vec![0.0, 0.0, 1.0, 1.0], true);
        let wn = data(&trim, true);

        // (the parabola's Bézier points, and de Casteljau's at the joint)
        let y = 0.99;
        let [b0, b1, b2] = [t.point(a, 0.0), t.point(half, lift), t.point(b, lift)];
        let between = |p: Point3, q: Point3| p + (q - p) * y;
        let (l1, r1) = (between(b0, b1), between(b1, b2));
        let joint = between(l1, r1);
        let smooth = Top::curve(
            &[b0, l1, joint, r1, b2],
            2,
            vec![0.0, 0.0, 0.0, y, y, 1.0, 1.0, 1.0],
            false,
        );
        let cn = data(&smooth, false);
        assert_eq!(kinks(&cn, 0.0, 1.0), [y]);
        let (g, pieces) = reparametrised_pieces_within(&cn, &wn, &psi, &net, 1e-9, 1.001 * lift);
        assert_eq!(pieces, FIRST_PIECES, "the pieces of the bisection");
        assert!(
            g >= lift * (1.0 - 1.0e-12) && g <= 1.001 * lift,
            "{g:e} against {lift:e}"
        );

        let corner = 0.51;
        let peak = [0.2 + 0.6 * corner, 0.3 + 0.05 * corner];
        let cornered = Top::curve(
            &[t.point(a, 0.0), t.point(peak, lift), t.point(b, 0.0)],
            1,
            vec![0.0, 0.0, corner, 1.0, 1.0],
            false,
        );
        let cn = data(&cornered, false);
        assert_eq!(kinks(&cn, 0.0, 1.0), [corner]);
        let (g, _) = reparametrised_pieces_within(&cn, &wn, &psi, &net, 1e-9, 0.99 * lift);
        assert!(
            g >= lift * (1.0 - 1.0e-12) && g <= lift * (1.0 + 2.0 * CLOSE_RELATIVE),
            "{g:e} against {lift:e}"
        );
    }

    /// tangency-labs/solidcraft#25065: a corner of the curve at a piece's end, at equal
    /// parameters, costs no piece. The polyline of `a_trim_with_a_corner_is_bounded` has its
    /// corner at `0.5`, the end of the sixteenth of the bisection's 32 first pieces. With
    /// the trim's own corner there, the gap is `lift` along the normal everywhere; with a
    /// straight trim under a curve whose corner alone is lifted, the gap rises straight to
    /// `lift` at the corner and falls straight after it. Either way the gap is linear over
    /// each first piece (a straight piece of the curve over a straight piece of the trim on
    /// a plane), its second derivative is zero, and every first piece closes as it stands:
    /// 32 pieces, and a bound within the closing fraction of `lift`, which the corner's own
    /// end value holds. Before, the two pieces that end on the corner were bounded with the
    /// curve's two directions hulled, and so were their halves that end there, down to the
    /// length that closes the first-order term.
    #[test]
    fn a_corner_of_the_curve_at_a_pieces_end_costs_no_piece_at_equal_parameters() {
        let t = Top::new();
        let lift = 2.0e-4;
        let (a, m, b) = ([0.2, 0.3], [0.5, 0.325], [0.8, 0.35]);
        let knots = vec![0.0, 0.0, 0.5, 1.0, 1.0];
        let data = |c: &Curve, two_d: bool| exact_curve_data(c, two_d).unwrap().unwrap().0;
        let probes = [a, m, b].map(|f| Point2::new(t.uv(f).x, t.uv(f).y));
        let net = NetSurface::of_exact(&t.k, &t.surface, &probes)
            .unwrap()
            .unwrap();
        let cornered = [a, [0.5, 0.7], b];
        let pairs = [
            (
                Top::curve(&cornered.map(|f| t.point(f, lift)), 1, knots.clone(), false),
                Top::curve(&cornered.map(|f| t.uv(f)), 1, knots.clone(), true),
            ),
            (
                Top::curve(
                    &[t.point(a, 0.0), t.point(m, lift), t.point(b, 0.0)],
                    1,
                    knots,
                    false,
                ),
                Top::curve(&[t.uv(a), t.uv(b)], 1, vec![0.0, 0.0, 1.0, 1.0], true),
            ),
        ];
        for (curve, trim) in &pairs {
            let (cn, wn) = (data(curve, false), data(trim, true));
            assert_eq!(kinks(&cn, 0.0, 1.0), [0.5]);
            let (g, pieces) = same_parameter_pieces(&cn, &wn, &net, [0.0, 1.0], 1e-9);
            assert_eq!(pieces, FIRST_PIECES, "the pieces of the bisection");
            assert!(
                g >= lift * (1.0 - 1.0e-12) && g <= lift * (1.0 + 2.0 * CLOSE_RELATIVE),
                "{g:e} against {lift:e}"
            );
            let same = trim_same_parameter_gap_bound_within(
                &t.k,
                &t.surface,
                curve,
                trim,
                [0.0, 1.0],
                1e-9,
                [f64::NEG_INFINITY, f64::INFINITY],
                None,
            )
            .unwrap()
            .unwrap();
            assert!(
                same >= lift * (1.0 - 1.0e-12) && same <= lift * (1.0 + 2.0 * CLOSE_RELATIVE),
                "{same:e} against {lift:e}"
            );
        }
    }

    /// A knot of multiplicity above the degree, where the trim or the curve may jump, on a
    /// piece's end. Along one line of the plane the curve runs from `0.1` of the face's width
    /// to `0.9` and the trim with it, at equal parameters, but for the stretch before `0.5`,
    /// the end of the sixteenth of the bisection's 32 first pieces: there one of the two
    /// covers `0.05` of the width less than the other and jumps to its place at `0.5`. The
    /// gap grows straight to `step`, that `0.05`, just before the jump, and is nothing at
    /// the jump and after it. The end value at the jump is the far side's, so it says
    /// nothing of the piece that ends there, and the gap has no second derivative: only the
    /// first-order term, from the piece's other end, holds the gap before the jump. The
    /// bound is `step`, within the closing fraction.
    ///
    /// The pairs: the trim jumps where the curve has a corner (bounded to the second order,
    /// and so by nothing, once a corner of the curve on a piece's end stopped counting,
    /// tangency-labs/solidcraft#25065); the curve jumps where the trim has a corner; the
    /// trim jumps where the curve has no knot (bounded to the second order before that
    /// too: the bound came out as the gap at the piece's start, `15/16` of `step`).
    #[test]
    fn a_jump_on_a_pieces_end_is_bounded_from_the_pieces_other_end() {
        let t = Top::new();
        let at = |x: f64| [x, 0.5];
        let step = (t.point(at(0.5), 0.0) - t.point(at(0.45), 0.0)).length();
        let data = |c: &Curve, two_d: bool| exact_curve_data(c, two_d).unwrap().unwrap().0;
        let probes = [0.1, 0.5, 0.9].map(|x| Point2::new(t.uv(at(x)).x, t.uv(at(x)).y));
        let net = NetSurface::of_exact(&t.k, &t.surface, &probes)
            .unwrap()
            .unwrap();
        let jumping = (
            [0.1, 0.4, 0.45, 0.5, 0.9],
            vec![0.0, 0.0, 0.46875, 0.5, 0.5, 1.0, 1.0],
        );
        let cornered = ([0.1, 0.4, 0.5, 0.9], vec![0.0, 0.0, 0.46875, 0.5, 1.0, 1.0]);
        let on_curve = |xs: &[f64], knots: &[f64]| {
            let points: Vec<_> = xs.iter().map(|&x| t.point(at(x), 0.0)).collect();
            Top::curve(&points, 1, knots.to_vec(), false)
        };
        let on_trim = |xs: &[f64], knots: &[f64]| {
            let points: Vec<_> = xs.iter().map(|&x| t.uv(at(x))).collect();
            Top::curve(&points, 1, knots.to_vec(), true)
        };
        let pairs = [
            (
                on_curve(&cornered.0, &cornered.1),
                on_trim(&jumping.0, &jumping.1),
            ),
            (
                on_curve(&jumping.0, &jumping.1),
                on_trim(&cornered.0, &cornered.1),
            ),
            (
                on_curve(&[0.1, 0.9], &[0.0, 0.0, 1.0, 1.0]),
                on_trim(&[0.1, 0.45, 0.5, 0.9], &[0.0, 0.0, 0.5, 0.5, 1.0, 1.0]),
            ),
        ];
        for (i, (curve, trim)) in pairs.iter().enumerate() {
            let (cn, wn) = (data(curve, false), data(trim, true));
            let (cj, wj) = (jumps(&cn, 0.0, 1.0), jumps(&wn, 0.0, 1.0));
            assert_eq!([cj, wj].concat(), [0.5], "pair {i}: one jump, at 0.5");
            let (g, _) = same_parameter_pieces(&cn, &wn, &net, [0.0, 1.0], 1e-9);
            assert!(
                g >= step * (1.0 - 1.0e-12) && g <= step * (1.0 + 2.0 * CLOSE_RELATIVE),
                "pair {i}: {g:e} against {step:e}"
            );
            let same = trim_same_parameter_gap_bound_within(
                &t.k,
                &t.surface,
                curve,
                trim,
                [0.0, 1.0],
                1e-9,
                [f64::NEG_INFINITY, f64::INFINITY],
                None,
            )
            .unwrap()
            .unwrap();
            assert!(
                same >= step * (1.0 - 1.0e-12),
                "pair {i}: {same:e} against {step:e}"
            );
        }
    }

    /// Two jumps inside one piece. Along one line of the plane the curve runs from `0.1` of
    /// the face's width to `0.9` and the trim with it, at equal parameters, but for the
    /// stretch between the parameters `0.51` and `0.52`, both inside the seventeenth of the
    /// bisection's 32 first pieces. There the two are `step`, `0.192` of the width, apart:
    /// the trim jumps away at `0.51` and back at `0.52`; or the curve does; or the trim
    /// jumps away at `0.51` and the curve after it at `0.52`. The gap is nothing at both
    /// ends of every piece and `step` all along the stretch, and it has no slope anywhere.
    /// The stretch is reached from neither end of its piece, so the two end values and the
    /// first-order term bound the piece by rounding. It is bounded from the gap at the jump
    /// it starts on. The bound is `step`, within the closing fraction.
    ///
    /// At equal parameters both jumps' parameters are known: the gap at the first is among
    /// the piece's end values and the piece closes as it stands, in 32 pieces. Through a
    /// `ψ` that is not the identity by its structure (the cubic through `(0, 0)` and
    /// `(1, 1)`), a jump of the trim is still at its own parameter (32 pieces), but a jump
    /// of the curve is where `ψ` crosses it, which nothing gives: the piece carries the
    /// sizes of the curve's jumps in its term, and stays open until a cut parts the two
    /// jumps (34 pieces).
    #[test]
    fn a_stretch_between_two_jumps_in_one_piece_is_bounded_from_the_jump_it_starts_on() {
        let t = Top::new();
        let at = |x: f64| [x, 0.5];
        let step = (t.point(at(0.7), 0.0) - t.point(at(0.508), 0.0)).length();
        let data = |c: &Curve, two_d: bool| exact_curve_data(c, two_d).unwrap().unwrap().0;
        let probes = [0.1, 0.5, 0.9].map(|x| Point2::new(t.uv(at(x)).x, t.uv(at(x)).y));
        let net = NetSurface::of_exact(&t.k, &t.surface, &probes)
            .unwrap()
            .unwrap();
        // (the fractions of the width at the control points, and the knots)
        let line: (&[f64], &[f64]) = (&[0.1, 0.9], &[0.0, 0.0, 1.0, 1.0]);
        let away_and_back: (&[f64], &[f64]) = (
            &[0.1, 0.508, 0.7, 0.708, 0.516, 0.9],
            &[0.0, 0.0, 0.51, 0.51, 0.52, 0.52, 1.0, 1.0],
        );
        // (`0.192` of the width back from `0.51` on, and from `0.52` on)
        let back_first: (&[f64], &[f64]) = (
            &[0.1, 0.508, 0.316, 0.708],
            &[0.0, 0.0, 0.51, 0.51, 1.0, 1.0],
        );
        let back_second: (&[f64], &[f64]) = (
            &[0.1, 0.516, 0.324, 0.708],
            &[0.0, 0.0, 0.52, 0.52, 1.0, 1.0],
        );
        let on_curve = |(xs, knots): (&[f64], &[f64])| {
            let points: Vec<_> = xs.iter().map(|&x| t.point(at(x), 0.0)).collect();
            Top::curve(&points, 1, knots.to_vec(), false)
        };
        let on_trim = |(xs, knots): (&[f64], &[f64])| {
            let points: Vec<_> = xs.iter().map(|&x| t.uv(at(x))).collect();
            Top::curve(&points, 1, knots.to_vec(), true)
        };
        // (the pair, and the pieces through `ψ`)
        let pairs = [
            (on_curve(line), on_trim(away_and_back), FIRST_PIECES),
            (on_curve(away_and_back), on_trim(line), FIRST_PIECES + 2),
            (on_curve(back_second), on_trim(back_first), FIRST_PIECES + 2),
        ];
        let psi = hermite_psi(&[(0.0, 0.0), (1.0, 1.0)], [0.0, 1.0]).unwrap();
        assert!(!is_identity(&psi));
        let mut wrong = Vec::new();
        // (a bound of the bisection alone is to be `step` within the closing fraction, in the
        // pieces given; the kernel's own, which adds what else it bounds, is to hold)
        let mut check = |what: &str, g: f64, pieces: Option<[usize; 2]>| {
            let close = pieces.is_none() || g <= step * (1.0 + 2.0 * CLOSE_RELATIVE);
            let held = g >= step * (1.0 - 1.0e-12) && close;
            if !held || pieces.is_some_and(|[got, expected]| got != expected) {
                wrong.push(format!("{what}: {g:e} against {step:e}, pieces {pieces:?}"));
            }
        };
        for (i, (curve, trim, through_psi)) in pairs.iter().enumerate() {
            let (cn, wn) = (data(curve, false), data(trim, true));
            let (cj, wj) = (jumps(&cn, 0.0, 1.0), jumps(&wn, 0.0, 1.0));
            assert_eq!(cj.len() + wj.len(), 2, "pair {i}: two jumps");
            assert!(
                cj.iter().chain(&wj).all(|&x| 0.5 < x && x < 0.53125),
                "pair {i}: both inside one first piece"
            );
            let (g, pieces) = same_parameter_pieces(&cn, &wn, &net, [0.0, 1.0], 1e-9);
            check(
                &format!("pair {i} at equal parameters"),
                g,
                Some([pieces, FIRST_PIECES]),
            );
            let (g, pieces) = reparametrised_pieces(&cn, &wn, &psi, &net, [0.0, 1.0], 1e-9);
            check(
                &format!("pair {i} through ψ"),
                g,
                Some([pieces, *through_psi]),
            );
            let same = trim_same_parameter_gap_bound_within(
                &t.k,
                &t.surface,
                curve,
                trim,
                [0.0, 1.0],
                1e-9,
                [f64::NEG_INFINITY, f64::INFINITY],
                None,
            )
            .unwrap()
            .unwrap();
            check(&format!("pair {i} from the kernel's bound"), same, None);
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    /// One jump of the curve crossed twice in one piece. `ψ` is one quadratic span that
    /// rises to its largest value at `0.515`, inside the seventeenth of the bisection's 32
    /// first pieces, and falls again. The curve runs along one line of the plane and steps
    /// `0.05` of the face's width aside at a parameter just below that value, which `ψ`
    /// crosses `1e-7` before its turn and again `1e-7` after it. The trim is the curve's
    /// line as it is before the step, taken through `ψ`. So the gap is `step`, that `0.05`,
    /// between the two crossings and nothing anywhere else, at every piece's end too, until
    /// a piece is `1e-7` long; and its slope is nothing but the width of `ψ'`'s enclosure,
    /// which falls with the piece and is under the floor from a piece `1.5e-5` long on. The
    /// first-order term reaches the stretch between the crossings from neither end: it
    /// bounded the gap by the floor. A `ψ` that may turn in a piece may cross a jump of the
    /// curve there as often as its degree, and the piece carries the jump's size for each.
    /// The bound is `step`, within the closing fraction.
    #[test]
    fn a_jump_of_the_curve_crossed_twice_in_one_piece_is_bounded_by_its_size() {
        let t = Top::new();
        let at = |x: f64| [x, 0.5];
        // (the fraction of the width the curve is at, before its step, at the parameter `v`)
        let on = |v: f64| 0.1 + 0.8 * v;
        let values = [0.3, 0.9, 0.335];
        let [c0, c1, c2] = values;
        // (`ψ(s) = top - bend (s - turn)^2`)
        let bend = 2.0 * c1 - c0 - c2;
        let turn = (c1 - c0) / bend;
        let top =
            c0 * (1.0 - turn) * (1.0 - turn) + 2.0 * c1 * turn * (1.0 - turn) + c2 * turn * turn;
        let apart = 1.0e-7;
        let y = top - bend * apart * apart;
        assert!(0.5 < turn - apart && turn + apart < 0.53125 && y < top);
        let psi = NurbsCurve {
            p: 2,
            n: 3,
            u: vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            pw: values.iter().flat_map(|&c| [c, 0.0, 0.0, 1.0]).collect(),
        };
        let aside = 0.05;
        let step = (t.point(at(on(y) + aside), 0.0) - t.point(at(on(y)), 0.0)).length();
        let stepped = [on(0.0), on(y), on(y) + aside, on(1.0) + aside];
        let curve = Top::curve(
            &stepped.map(|x| t.point(at(x), 0.0)),
            1,
            vec![0.0, 0.0, y, y, 1.0, 1.0],
            false,
        );
        let trim = Top::curve(
            &values.map(|c| t.uv(at(on(c)))),
            2,
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            true,
        );
        let data = |c: &Curve, two_d: bool| exact_curve_data(c, two_d).unwrap().unwrap().0;
        let (cn, wn) = (data(&curve, false), data(&trim, true));
        assert_eq!(jumps(&cn, 0.0, 1.0), [y]);
        assert!(jumps(&wn, 0.0, 1.0).is_empty());
        let probes = [0.1, 0.5, 0.9].map(|x| Point2::new(t.uv(at(x)).x, t.uv(at(x)).y));
        let net = NetSurface::of_exact(&t.k, &t.surface, &probes)
            .unwrap()
            .unwrap();
        let (g, _) = reparametrised_pieces(&cn, &wn, &psi, &net, [0.0, 1.0], 1e-9);
        assert!(
            g >= step * (1.0 - 1.0e-12) && g <= step * (1.0 + 2.0 * CLOSE_RELATIVE),
            "{g:e} against {step:e}"
        );
    }

    /// A quarter circle on a cone with a trim along it: the cone is one rational quadratic
    /// span around (`u` in `[0, 1]`) and straight along (`v` in `[0, 1]`, of radius
    /// `10 + 2.5 v` at height `10 v`); the curve is the cone's circle at `v = 0.5` over
    /// `[0, 1]`, as one span or (`cut`) with a knot of full multiplicity at `0.5`, the same
    /// curve to rounding (the two halves de Casteljau's step at `0.5` makes of its
    /// homogeneous points); the trim is the cubic `u = t` whose `v` control values are
    /// `0.5 - 1e-11` and `0.5 + 1e-11` in turn.
    fn quarter_circle_on_a_cone(cut: bool) -> (Kernel, Surface, Curve, Curve) {
        use crate::nurbs::b_spline_surface::BSplineSurface;
        use crate::nurbs::srf_basic::Surface as NurbSurface;
        let k = Kernel::default();
        let w = std::f64::consts::FRAC_1_SQRT_2;
        let around = [[1.0, 0.0, 1.0], [1.0, 1.0, w], [0.0, 1.0, 1.0]];
        let at = |[x, y, w]: [f64; 3], v: f64| {
            let r = 10.0 + 2.5 * v;
            [w * r * x, w * r * y, w * 10.0 * v, w]
        };
        let point = |[x, y, z, w]: [f64; 4]| CPoint::new(x, y, z, w);
        let net: Vec<Vec<CPoint>> = around
            .iter()
            .map(|&c| vec![point(at(c, 0.0)), point(at(c, 1.0))])
            .collect();
        let cone = NurbSurface::new(
            net,
            2,
            1,
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            vec![0.0, 0.0, 1.0, 1.0],
        )
        .unwrap();
        let surface = Surface::from(BSplineSurface::from_nurb(cone, false));
        let [p0, p1, p2] = around.map(|c| at(c, 0.5));
        let mean = |a: [f64; 4], b: [f64; 4]| [0, 1, 2, 3].map(|i| 0.5 * (a[i] + b[i]));
        let (points, knots) = if cut {
            let (before, after) = (mean(p0, p1), mean(p1, p2));
            (
                vec![p0, before, mean(before, after), after, p2],
                vec![0.0, 0.0, 0.0, 0.5, 0.5, 1.0, 1.0, 1.0],
            )
        } else {
            (vec![p0, p1, p2], vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0])
        };
        let circle = NurbCurve::new(points.into_iter().map(point).collect(), 2, knots).unwrap();
        let curve = Curve::from(BSplineCurve::from_nurb(circle, 3, false));
        let mut knots = vec![0.0; 4];
        knots.extend((1..8).map(|i| 0.125 * f64::from(i)));
        knots.extend([1.0; 4]);
        // (`u` at the knots' averages: the cubic is `u = t`)
        let points: Vec<Point3> = (0..11)
            .map(|i| {
                let u = (knots[i + 1] + knots[i + 2] + knots[i + 3]) / 3.0;
                let side = if i % 2 == 0 { -1.0e-11 } else { 1.0e-11 };
                Point3::new(u, 0.5 + side, 0.0)
            })
            .collect();
        let trim = Top::curve(&points, 3, knots, true);
        (k, surface, curve, trim)
    }

    /// tangency-labs/solidcraft#25065: at equal parameters, a piece that ends on a knot of
    /// full multiplicity of its curve is bounded as that piece of the same curve without
    /// the knot, and the bisection takes as many pieces. The circle of
    /// `quarter_circle_on_a_cone` cut at `0.5` is the uncut one to rounding, so its gap from
    /// the trim's image is the same function and has the same second-order term
    /// `h² / 8 sup |g''|` over any piece; the knot is the end of a first piece of the
    /// bisection of `[0.25, 0.75]`, and of every piece below that ends there. `ψ` is the
    /// identity, so such a piece sweeps `[a, b]` of the curve and no more, and the curve's
    /// derivatives over it are those of the span it lies in ([`piece_reparametrised`]).
    /// Before, the range was the enclosure of `ψ`'s evaluation, a few units in the last
    /// place past the knot, and the piece took the first-order term `h sup |g'|` with the
    /// two spans' derivatives hulled, which falls only with the square of the piece's length
    /// at the size of the circle's own second derivative: the pieces beside the knot were
    /// halved further than any other.
    #[test]
    fn a_piece_that_ends_on_a_knot_of_its_curve_is_bounded_as_one_with_no_knot_there() {
        let (k, surface, plain, trim) = quarter_circle_on_a_cone(false);
        let cut = quarter_circle_on_a_cone(true).2;
        let data = |c: &Curve| NurbsCurve::of(c.b_spline_base().unwrap()).unwrap();
        let (cn, cc, wn) = (data(&plain), data(&cut), data(&trim));
        assert!(kinks(&cn, 0.0, 1.0).is_empty());
        assert_eq!(kinks(&cc, 0.0, 1.0), [0.5]);
        let net = NetSurface::of_exact(&k, &surface, &[Point2::new(0.5, 0.5)])
            .unwrap()
            .unwrap();
        let range = [0.25, 0.75];
        let id = identity_psi(range);
        let term = |curve: &NurbsCurve, a: f64, b: f64| {
            let sides = Sides {
                curve,
                trim: &wn,
                psi: &id,
                curve_kinks: kinks(curve, 0.25, 0.75),
                trim_kinks: vec![],
                curve_jumps: jumps(curve, 0.25, 0.75),
                trim_jumps: vec![],
                range,
            };
            let p = piece_reparametrised(&sides, &net, a, b, false, |t| {
                reparametrised_endpoint(&sides, &net, t)
            })
            .unwrap()
            .expect("the piece is enclosed");
            (p.ends, p.with_slack)
        };
        for cuts in [8_u32, 32, 128, 512] {
            let h = 1.0 / f64::from(cuts);
            for (a, b) in [(0.5 - h, 0.5), (0.5, 0.5 + h)] {
                let (ends, with_knot) = term(&cc, a, b);
                let (_, without) = term(&cn, a, b);
                assert!(
                    with_knot <= without * (1.0 + 1.0e-6) + 1.0e-13,
                    "[{a}, {b}]: {with_knot:e} with the knot against {without:e} without"
                );
                // and the bound holds: the trim's image is within the cone's slope times
                // its wobble of the circle
                let mut sampled = 0.0_f64;
                for j in 0..=16 {
                    let t = a + (b - a) * f64::from(j) / 16.0;
                    let uv = trim.evaluate_point(&k, t).unwrap();
                    let on = surface.evaluate_point(&k, Point2::new(uv.x, uv.y)).unwrap();
                    sampled = sampled.max((on - cut.evaluate_point(&k, t).unwrap()).length());
                }
                assert!(
                    sampled <= ends + with_knot,
                    "{sampled:e} against {ends:e} + {with_knot:e}"
                );
            }
        }
        let (with_knot, pieces) = same_parameter_pieces(&cc, &wn, &net, range, 1.0e-6);
        let (without, plain_pieces) = same_parameter_pieces(&cn, &wn, &net, range, 1.0e-6);
        assert!(
            pieces <= plain_pieces + plain_pieces / 32,
            "{pieces} pieces with the knot against {plain_pieces} without"
        );
        assert!(
            with_knot <= without + 1.0e-9,
            "{with_knot:e} against {without:e}"
        );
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

    /// The pieces on the surface bisection's stack worked out ahead beside each other
    /// ([`StackAhead`]) give its bound bit for bit, and its piece count: a circle in its cap's
    /// plane (over 1000 pieces, within `enough`) and one `2e-5` off it (past `enough`), with
    /// and without `over`, each bounded by a kernel that works pieces out ahead and by one that
    /// declines to (its cancel token counts its polls).
    #[test]
    fn surface_pieces_worked_out_ahead_are_the_pieces_one_by_one() {
        let (k, b, caps) = cap_circles();
        let (f, circle, range) = caps.first().unwrap();
        let off = moved(&NurbsCurve::of(circle).unwrap(), 2e-5);
        let mut alone = Kernel::default();
        alone.set_cancel_token(crate::kernel::CancelToken::after_polls(u64::MAX));
        assert!(crate::beside::declines(&alone));
        let bound = |k: &Kernel, curve: &BSplineCurve, within: [f64; 2]| {
            let cut = Cell::new(0);
            STACK_AHEAD_TAKEN.with(|t| t.set(0));
            let g = bisected_face_gap_bound(k, &b, *f, curve, *range, 1e-8, within, &cut).unwrap();
            (
                (g.map(f64::to_bits), cut.get()),
                STACK_AHEAD_TAKEN.with(Cell::get),
            )
        };
        let mut most = 0;
        for (i, curve) in [circle, &off].into_iter().enumerate() {
            for within in [[1e-5, f64::INFINITY], [1e-5, 1e-5]] {
                let (one_by_one, taken) = bound(&alone, curve, within);
                assert_eq!(taken, 0);
                // (again while another test's call holds the kept pool, which leaves the
                // pieces one by one)
                for _ in 0..100 {
                    let (worked_ahead, taken) = bound(&k, curve, within);
                    assert_eq!(worked_ahead, one_by_one, "{within:?}");
                    if taken > 0 || crate::beside::declines(&k) {
                        most = most.max(taken);
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
                if i == 0 && within[1].is_infinite() {
                    assert!(one_by_one.1 > 1000, "{} pieces", one_by_one.1);
                }
            }
        }
        assert!(
            crate::beside::declines(&k) || most > 100,
            "{most} pieces worked out ahead"
        );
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
            memo: Box::default(),
            def: None,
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
        // (#24801: its end points 8 roundings past the net's ends, as a boolean's trim on a
        // bore's cylinder passes its net's first knot by an ulp: moved into the end spans, at
        // least the gap, and a curve 1e-3 off the side still shows its gap)
        let last = us.len() - 1;
        let mut out = us.clone();
        out[0] -= 8.0 * f64::EPSILON * (us[1] - us[0]).max(us[0].abs());
        out[last] += 8.0 * f64::EPSILON * (us[last] - us[last - 1]).max(us[last].abs());
        assert!(out[0] < us[0] && out[last] > us[last]);
        let ends = polyline(&out);
        let h = composed(&cn, &ends).unwrap();
        assert!(h <= 1e-9, "{h:e}");
        assert!(h >= sampled_data_gap(&cn, &ends, &net, range, 1000));
        assert_eq!(structured_trim_gap_bound(&cn, &ends, &net, range), Some(h));
        let same = structured_trim_gap_bound_as(&k, &cn, &ends, &net, range, true).unwrap();
        assert!(same.is_some_and(|b| b <= 1e-9), "{same:?}");
        let off = moved(&cn, 1e-3);
        let (mn, _) = exact_curve_data(&Curve::from(off), false).unwrap().unwrap();
        let h = composed(&mn, &ends).unwrap();
        let seen = sampled_data_gap(&mn, &ends, &net, range, 1000);
        assert!(seen > 1e-5 && h >= seen, "{h:e} against {seen:e}");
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
        // (#24801: a trim on other breakpoints, its points the same, runs along the side at
        // other speeds: bounded on the union of the breakpoints, at least its gap)
        let mut other = wn.clone();
        other.u = vec![0.0, 0.0, 0.3, 0.5, 0.75, 1.0, 1.0];
        let h = composed(&cn, &other).unwrap();
        let seen = sampled_data_gap(&cn, &other, &net, range, 1000);
        assert!(seen > 1e-5 && h >= seen, "{h:e} against {seen:e}");
        // (other structures are left to the other cases or the bisection: a weight that is
        // not positive, a trim past the net's end)
        let mut weightless = wn.clone();
        weightless.pw[7] = 0.0;
        assert_eq!(composed(&cn, &weightless), None);
        let mut beyond = us.clone();
        let end = beyond.len() - 1;
        beyond[end] += 1e-3;
        assert_eq!(composed(&cn, &polyline(&beyond)), None);
    }

    /// #22930 (review of #23045): a trim whose hull passes its patch's neighbours would be
    /// moved through spans whose speed the bound does not take, so it is not bounded that way.
    /// On a degree 1 net in the plane `x = 0`, `u` knots `0, 1, 2, 3, 10`, `z` rising by 100
    /// over `[0, 1]` and flat after, a trim from `u = 0.25` to `9.75` would be moved into
    /// `[3, 10]`, some 2.75, at the flat spans' speed (a bound near 5.5), where the curve on
    /// the flat part lies 75 from the trim's first point. Cut at the knots it crosses, each
    /// piece in one patch, it is bounded, at least the gap; with no cuts left (a trim crossing
    /// more knots than [`COMPOSED_MAX_CUTS`] allows) it is not. A hull within the neighbours
    /// is bounded, at least the gap.
    #[test]
    fn a_composed_trim_past_its_patchs_neighbours_is_cut_at_the_knots_or_not_bounded() {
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
        let g = composed_trim_gap_bound(&k, &on_flat, &far, &rising, range)
            .unwrap()
            .unwrap();
        assert!(g >= seen, "{g:e} under the gap {seen:e}");
        let knots = [distinct_knots(&rising.u), distinct_knots(&rising.v)];
        let ivl = |h: [f64; 4]| h.map(Ivl::from);
        let cw = [ivl([0.0, 0.5, 100.0, 1.0]), ivl([0.0, 0.5, 100.0, 1.0])];
        let tw = vec![
            [Ivl::from(0.25), Ivl::from(0.5), Ivl::from(1.0)],
            [Ivl::from(9.75), Ivl::from(0.5), Ivl::from(1.0)],
        ];
        let reference = [0.0, 0.5, 100.0].map(Ivl::from);
        let mut none = 0;
        let unbounded = composed_piece_bound(&cw, tw, &rising, &knots, reference, &mut none, None);
        assert_eq!(
            unbounded, None,
            "a bound {unbounded:?} under the gap {seen:e}"
        );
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

    /// #24801: a trim piece's hull a rounding past its net's first or last knot (at most
    /// [`COMPOSED_CUT_PAST`] of the end span) is moved into the end span by at least its
    /// overshoot, at either end, wholly past or past both ends of a single span, and refused
    /// further past; ends exactly on knots far from the origin stay inside. Past the end, the
    /// end span's polynomial run on is counted ([`past_end_slack`]): on a rational quadratic
    /// net whose end weight is 1e-10, the point run on 4.95e-11 below `u = 0` lies some 99 from
    /// the surface's end, and the composed bound is not under that.
    #[test]
    fn a_composed_trim_a_rounding_past_its_nets_ends_is_moved_into_the_end_span() {
        let knots = [0.0, 1.0, 2.0];
        let pt = |u: f64| [Ivl::from(u), Ivl::from(0.5), Ivl::from(1.0)];
        let d = 8.0 * f64::EPSILON;
        let fit = |pts: &[f64], k: &[f64]| {
            let mut tw: Vec<[Ivl; 3]> = pts.iter().map(|&u| pt(u)).collect();
            fit_in_span(&mut tw, 0, k).map(|got| (got, tw))
        };
        let inside = |tw: &[[Ivl; 3]], a: f64, b: f64| {
            tw.iter().all(|t| {
                let x = coordinate(t[0], t[2]);
                a <= x.lo && x.hi <= b
            })
        };
        let ((a, reach, shift), tw) = fit(&[-d, 0.5], &knots).unwrap();
        assert_eq!((a, reach), (0, [0, 0]));
        assert!(shift >= d && inside(&tw, 0.0, 1.0), "{shift:e}");
        let ((a, reach, shift), tw) = fit(&[1.5, 2.0 + 2.0 * d], &knots).unwrap();
        assert_eq!((a, reach), (1, [1, 1]));
        assert!(shift >= 2.0 * d && inside(&tw, 1.0, 2.0), "{shift:e}");
        // (wholly past, at either end)
        let ((a, _, shift), _) = fit(&[-2.0 * d, -d], &knots).unwrap();
        assert!(a == 0 && shift >= 2.0 * d, "{shift:e}");
        let ((a, _, shift), _) = fit(&[2.0 + 2.0 * d, 2.0 + 4.0 * d], &knots).unwrap();
        assert!(a == 1 && shift >= 4.0 * d, "{shift:e}");
        // (the share, at either end)
        for (past, kept) in [(1e-11, true), (1e-9, false), (1e-3, false)] {
            assert_eq!(fit(&[-past, 0.5], &knots).is_some(), kept, "{past:e}");
            assert_eq!(fit(&[1.5, 2.0 + past], &knots).is_some(), kept, "{past:e}");
        }
        // (one span, past both ends)
        let ((a, reach, shift), tw) = fit(&[-d, 1.0 + d], &[0.0, 1.0]).unwrap();
        assert_eq!((a, reach), (0, [0, 0]));
        assert!(shift >= d && inside(&tw, 0.0, 1.0), "{shift:e}");
        // (on the knots exactly, far from the origin: inside, not moved)
        let far = [1.0e6, 1.0e6 + 1.0e-3];
        assert_eq!(fit(&far, &far).map(|(got, _)| got), Some((0, [0, 0], 0.0)));

        // a degree 2 by 1 net on [0, 1]^2, `x` of its rows 0, 1, 1, weights 1e-10, 1, 1
        let k = Kernel::default();
        let w = [1.0e-10, 1.0, 1.0];
        let x = [0.0, 1.0, 1.0];
        let mut pw = Vec::new();
        for (&xi, &wi) in x.iter().zip(&w) {
            for v in [0.0, 1.0] {
                pw.extend_from_slice(&[xi * wi, v * wi, 0.0, wi]);
            }
        }
        let net = Nurbs {
            p: 2,
            q: 1,
            nu: 3,
            nv: 2,
            u: vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            v: vec![0.0, 0.0, 1.0, 1.0],
            pw,
        };
        let (u0, u1) = (-4.95e-11, 5.0e-11);
        let trim = segment([[u0, 0.5, 0.0, 1.0], [u1, 0.5, 0.0, 1.0]]);
        let curve = segment([[0.0, 0.5, 0.0, 1.0], [0.0, 0.5, 0.0, 1.0]]);
        // (the end span's polynomial at `u0`, run on: `x = Σ w_i x_i B_i / Σ w_i B_i`)
        let b = [(1.0 - u0) * (1.0 - u0), 2.0 * u0 * (1.0 - u0), u0 * u0];
        let num: f64 = b
            .iter()
            .zip(&w)
            .zip(&x)
            .map(|((bi, wi), xi)| wi * xi * bi)
            .sum();
        let den: f64 = b.iter().zip(&w).map(|(bi, wi)| wi * bi).sum();
        let run_on = (num / den).abs();
        assert!(run_on > 90.0, "{run_on:e}");
        let g = composed_trim_gap_bound(&k, &curve, &trim, &net, [0.0, 1.0]).unwrap();
        assert!(g.is_none_or(|g| g >= run_on), "{g:?} under {run_on:e}");
    }

    /// A trim segment across knots of its net is cut where it crosses them, and the curve's
    /// segment at the same parameter, so each piece is composed with the one patch it lies
    /// in. On a degree 1 net in the plane `x = 0` (`S(u, v) = (0, v, u)`, `u` knots `0, 1, 2,
    /// 3, 10`), a trim from `u = 0.25` to `2.75` under the segment of its own image is bounded
    /// under `1e-9` (the parts' move into their patches, a few roundings each), where scaling
    /// it into `[1, 2]` would add the net's speed times a move of about 0.75; moved `1e-3` off
    /// the plane, the bound is the move. A rational
    /// segment is cut as a polynomial one ([`split_bezier`]: its homogeneous points), and the
    /// parts' points enclose the exact ones.
    #[test]
    fn a_composed_trim_across_knots_is_cut_where_it_crosses_them() {
        let k = Kernel::default();
        let mut pw = Vec::new();
        for z in [0.0, 1.0, 2.0, 3.0, 10.0] {
            for v in [0.0, 1.0] {
                pw.extend_from_slice(&[0.0, v, z, 1.0]);
            }
        }
        let net = Nurbs {
            p: 1,
            q: 1,
            nu: 5,
            nv: 2,
            u: vec![0.0, 0.0, 1.0, 2.0, 3.0, 10.0, 10.0],
            v: vec![0.0, 0.0, 1.0, 1.0],
            pw,
        };
        let range = [0.0, 1.0];
        let trim = segment([[0.25, 0.5, 0.0, 1.0], [2.75, 0.5, 0.0, 1.0]]);
        for (x, low, high) in [(0.0, 0.0, 1e-9), (1e-3, 1e-3, 1e-3 + 1e-9)] {
            let curve = segment([[x, 0.5, 0.25, 1.0], [x, 0.5, 2.75, 1.0]]);
            let g = composed_trim_gap_bound(&k, &curve, &trim, &net, range)
                .unwrap()
                .unwrap();
            let seen = sampled_data_gap(&curve, &trim, &net, range, 1000);
            assert!(g >= seen && g >= low && g <= high, "{g:e} against {seen:e}");
        }
        // (a rational quadratic quarter circle cut at 0.3: each part's points enclose the
        // exact ones, and the parts meet at the circle's point there)
        let h = std::f64::consts::FRAC_1_SQRT_2;
        let quarter = [
            [1.0, 0.0, 0.0, 1.0].map(Ivl::from),
            [h, h, 0.0, h].map(Ivl::from),
            [0.0, 1.0, 0.0, 1.0].map(Ivl::from),
        ];
        let (left, right) = split_bezier(&quarter, 0.3);
        assert_eq!((left.len(), right.len()), (3, 3));
        let point = |p: [Ivl; 4]| (p[0] / p[3], p[1] / p[3]);
        let (x, y) = point(left[2]);
        let (x2, y2) = point(right[0]);
        assert!(x.lo <= x2.hi && x2.lo <= x.hi && y.lo <= y2.hi && y2.lo <= y.hi);
        let radius = (x * x + y * y).sqrt();
        assert!(radius.lo <= 1.0 && 1.0 <= radius.hi && radius.hi - radius.lo < 1e-14);
        // (the parts keep the ends: the first point, then the last, as they were)
        assert_eq!(left[0], quarter[0]);
        assert_eq!(right[2], quarter[2]);
    }

    /// #24801: a curve and a trim that are Bézier chains on different breakpoints (a
    /// boolean's trim on a bore's cylinder has 110 segments against its edge curve's 39) are
    /// bounded span by span on the union of their breakpoints, not left to the bisection. The
    /// cylinder side's row under a polyline trim with a breakpoint added in each span (`t` and
    /// `u` the middles: the same map) is bounded under `1e-9`, at least the gap; moved `1e-3`
    /// off the side it still shows its gap. On the plane `S(u, v) = (0, v, u)`, a straight
    /// curve with a breakpoint at `0.4` against a trim with breakpoints at `0.25` and `0.7`,
    /// each the same line at the same speed, is bounded under `1e-9`; a trim whose breakpoint
    /// at `0.25` is moved `0.1` along `u` shows that gap. A trim on another parameter range is
    /// left to the bisection.
    #[test]
    fn a_composed_trim_on_other_breakpoints_than_its_curve_is_bounded_on_their_union() {
        let (k, _, net, row) = side_row();
        let v1 = net.v[net.v.len() - 1];
        let (cn, _) = exact_curve_data(&Curve::from(row), false).unwrap().unwrap();
        let breaks = distinct_knots(&cn.u);
        let us = distinct_knots(&net.u);
        // (a degree 1 chain through `pts` (homogeneous) at the breakpoints `at`)
        let chain = |at: &[f64], pts: &[[f64; 4]]| {
            let mut u = vec![at[0]];
            u.extend_from_slice(at);
            u.push(at[at.len() - 1]);
            NurbsCurve {
                p: 1,
                n: pts.len(),
                u,
                pw: pts.concat(),
            }
        };
        let (mut at, mut pts) = (Vec::new(), Vec::new());
        for j in 0..breaks.len() - 1 {
            at.extend([breaks[j], 0.5 * (breaks[j] + breaks[j + 1])]);
            pts.extend([
                [us[j], v1, 0.0, 1.0],
                [0.5 * (us[j] + us[j + 1]), v1, 0.0, 1.0],
            ]);
        }
        at.push(breaks[breaks.len() - 1]);
        pts.push([us[us.len() - 1], v1, 0.0, 1.0]);
        let fine = chain(&at, &pts);
        assert_ne!(distinct_knots(&fine.u), breaks);
        let range = [0.0, 1.0];
        let g = composed_trim_gap_bound(&k, &cn, &fine, &net, range)
            .unwrap()
            .unwrap();
        assert!(g <= 1e-9, "{g:e}");
        assert!(g >= sampled_data_gap(&cn, &fine, &net, range, 1000));
        let (mn, _) = exact_curve_data(&Curve::from(moved(&cn, 1e-3)), false)
            .unwrap()
            .unwrap();
        let h = composed_trim_gap_bound(&k, &mn, &fine, &net, range)
            .unwrap()
            .unwrap();
        let seen = sampled_data_gap(&mn, &fine, &net, range, 1000);
        assert!(seen > 1e-5 && h >= seen, "{h:e} against {seen:e}");

        // the plane `x = 0`, `u` knots `0, 1, 2, 3, 10`, degree 1 both ways
        let mut pw = Vec::new();
        for z in [0.0, 1.0, 2.0, 3.0, 10.0] {
            for v in [0.0, 1.0] {
                pw.extend_from_slice(&[0.0, v, z, 1.0]);
            }
        }
        let plane = Nurbs {
            p: 1,
            q: 1,
            nu: 5,
            nv: 2,
            u: vec![0.0, 0.0, 1.0, 2.0, 3.0, 10.0, 10.0],
            v: vec![0.0, 0.0, 1.0, 1.0],
            pw,
        };
        // (`u = z = 0.25 + 2.5 t` on both)
        let line = |t: f64| 0.25 + 2.5 * t;
        let curve = chain(
            &[0.0, 0.4, 1.0],
            &[0.0, 0.4, 1.0].map(|t| [0.0, 0.5, line(t), 1.0]),
        );
        let trim_at = |t: f64, off: f64| [line(t) + off, 0.5, 0.0, 1.0];
        let ts = [0.0, 0.25, 0.7, 1.0];
        let trim = chain(&ts, &ts.map(|t| trim_at(t, 0.0)));
        let g = composed_trim_gap_bound(&k, &curve, &trim, &plane, range)
            .unwrap()
            .unwrap();
        assert!(g <= 1e-9, "{g:e}");
        assert!(g >= sampled_data_gap(&curve, &trim, &plane, range, 1000));
        let bent = chain(
            &ts,
            &ts.map(|t| trim_at(t, if t == 0.25 { 0.1 } else { 0.0 })),
        );
        let g = composed_trim_gap_bound(&k, &curve, &bent, &plane, range)
            .unwrap()
            .unwrap();
        let seen = sampled_data_gap(&curve, &bent, &plane, range, 1000);
        // (the gap is the offset, 0.1 at `t = 0.25` and falling linearly to 0 at the next
        // breakpoints; each span's differences are linear, so their hull reaches no further)
        assert!(
            seen >= 0.1 - 1e-9 && g >= seen && g <= 0.1 + 1e-9,
            "{g:e} against {seen:e}"
        );
        // (another range: `[0, 0.9]` against the curve's `[0, 1]`)
        let short = chain(&[0.0, 0.9], &[trim_at(0.0, 0.0), trim_at(0.9, 0.0)]);
        let g = composed_trim_gap_bound(&k, &curve, &short, &plane, range).unwrap();
        assert_eq!(g, None);
    }

    #[test]
    fn composed_trim_gap_bound_covers_unequal_domains_over_shared_range() {
        let k = Kernel::default();
        let chain = |ts: &[f64], pts: &[[f64; 4]]| {
            let mut u = vec![ts[0]];
            u.extend_from_slice(ts);
            u.push(ts[ts.len() - 1]);
            let mut pw = Vec::with_capacity(4 * pts.len());
            for p in pts {
                pw.extend_from_slice(p);
            }
            NurbsCurve {
                p: 1,
                n: pts.len(),
                u,
                pw,
            }
        };
        let plane = Nurbs {
            p: 1,
            q: 1,
            nu: 2,
            nv: 2,
            u: vec![0.0, 0.0, 10.0, 10.0],
            v: vec![0.0, 0.0, 10.0, 10.0],
            pw: vec![
                0.0, 0.0, 0.0, 1.0, //
                0.0, 10.0, 0.0, 1.0, //
                0.0, 0.0, 10.0, 1.0, //
                0.0, 10.0, 10.0, 1.0, //
            ],
        };
        // Multi-span chains with unequal outer endpoints crossing interior knots, plus a
        // range `[0.15, 0.85]` strictly inside both spans.
        let z_of = |t: f64| 1.0 + 4.0 * t;
        let curve = chain(
            &[0.0, 0.5, 1.0],
            &[
                [0.0, 1.5, z_of(0.0), 1.0], // 0.5 away from trim's v=1.0 outside range
                [0.0, 1.0, z_of(0.5), 1.0],
                [0.0, 1.0, z_of(1.0), 1.0],
            ],
        );
        let trim_exact = chain(
            &[0.1, 0.4, 0.9],
            &[0.1, 0.4, 0.9].map(|t| [z_of(t), 1.0, 0.0, 1.0]),
        );
        let sub = [0.15, 0.85];
        let g = composed_trim_gap_bound(&k, &curve, &trim_exact, &plane, sub)
            .unwrap()
            .expect("both chains cover [0.15, 0.85]");
        let seen = sampled_data_gap(&curve, &trim_exact, &plane, sub, 500);
        // At t = 0.15 the curve's linear y interpolates 1.5 -> 1.0 across [0, 0.5]:
        // y(0.15) = 1.35, so the gap over [0.15, 0.85] is 0.35 (not 0.5 from t = 0).
        assert!(
            g >= seen && (0.35 - 1e-9..=0.35 + 1e-9).contains(&g),
            "{g:e} against {seen:e}"
        );
        // Reject when either chain fails to cover the requested range.
        assert_eq!(
            composed_trim_gap_bound(&k, &curve, &trim_exact, &plane, [0.05, 0.85]).unwrap(),
            None
        );
        assert_eq!(
            composed_trim_gap_bound(&k, &curve, &trim_exact, &plane, [0.15, 0.95]).unwrap(),
            None
        );

        // Partial rational quadratic quarter-circle arc on [0, 1], with its UV trim clipped
        // to [0, 0.7] and exact endpoints matching on `plane` (z = u, y = v).
        let w = std::f64::consts::FRAC_1_SQRT_2;
        let arc_pts = [
            [0.0, 1.0, 2.0, 1.0],
            [0.0, 2.0 * w, 2.0 * w, w],
            [0.0, 2.0, 1.0, 1.0],
        ];
        let arc = NurbsCurve {
            p: 2,
            n: 3,
            u: vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            pw: arc_pts.iter().flatten().copied().collect(),
        };
        let s = 0.7;
        let lerp = |a: [f64; 4], b: [f64; 4]| [0, 1, 2, 3].map(|i| (1.0 - s) * a[i] + s * b[i]);
        let q0 = arc_pts[0];
        let q1 = lerp(arc_pts[0], arc_pts[1]);
        let r1 = lerp(arc_pts[1], arc_pts[2]);
        let q2 = lerp(q1, r1);
        let to_uv = |p: [f64; 4]| [p[2], p[1], 0.0, p[3]];
        let trim_arc = NurbsCurve {
            p: 2,
            n: 3,
            u: vec![0.0, 0.0, 0.0, s, s, s],
            pw: [to_uv(q0), to_uv(q1), to_uv(q2)]
                .iter()
                .flatten()
                .copied()
                .collect(),
        };
        let ga = composed_trim_gap_bound(&k, &arc, &trim_arc, &plane, [0.0, s])
            .unwrap()
            .expect("clipped rational arc should be bounded");
        let seen_a = sampled_data_gap(&arc, &trim_arc, &plane, [0.0, s], 500);
        assert!(ga >= seen_a && ga <= 1e-12, "{ga:e} against {seen_a:e}");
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

    /// #17740: an edge on part of its circle's NURBS (a STEP turned part's arc: the curve's
    /// knots run past the edge's range), its trim the iso line over that part only, as a line
    /// and as a cubic with simple knots along it. The line, a Bézier chain like the curve,
    /// both covering the range, is taken by [`composed_inputs`] as it is; the cubic, not a
    /// chain of Bézier segments, is turned down, so [`trim_same_parameter_gap_bound_within`]
    /// bisects it near `enough`. [`trim_same_parameter_gap_bound_near`] bounds both through the
    /// composed case at once (the cubic cut into its Bézier segments, [`bezier_segment`]),
    /// at most the structured cap and at least the gap sampled at equal parameters. A cubic
    /// trim that runs past the range on both sides and leaves the iso line (its points `δ`
    /// below it, the first and last `3 δ`: a gap at the range's ends, inside its first and
    /// last spans, larger past them) is bounded the same way at most 5 % over that gap: only
    /// the spans cut to the range give it.
    #[test]
    fn an_edge_on_part_of_its_arc_is_bounded_without_bisecting_it() {
        let (k, s, net, _) = side_row();
        let v1 = net.v[net.v.len() - 1];
        // (the net's row at `v1`, on the net's own `u`, so the curve's parameter is the row's)
        let cps = (0..net.nu)
            .map(|i| {
                let q = &net.pw[4 * (2 * i + 1)..4 * (2 * i + 2)];
                CPoint::new(q[0], q[1], q[2], q[3])
            })
            .collect();
        let row = NurbCurve::new(cps, net.p, net.u.clone()).unwrap();
        let row = Curve::from(BSplineCurve::from_nurb(row, 3, false));
        let (u0, u1) = (net.u[0], net.u[net.u.len() - 1]);
        let range = [u0 + 0.3 * (u1 - u0), u0 + 0.8 * (u1 - u0)];
        let [a, b] = range;
        let line = NurbCurve::new(
            vec![CPoint::new(a, v1, 0.0, 1.0), CPoint::new(b, v1, 0.0, 1.0)],
            1,
            vec![a, a, b, b],
        )
        .unwrap();
        // (a cubic along the same line `u = t`: its points at the knots' Greville abscissae)
        let mut knots = vec![a; 4];
        knots.extend((1..8).map(|i| a + (b - a) * f64::from(i) / 8.0));
        knots.extend([b; 4]);
        let cubic: Vec<CPoint> = (0..knots.len() - 4)
            .map(|i| {
                let g = (knots[i + 1] + knots[i + 2] + knots[i + 3]) / 3.0;
                CPoint::new(g, v1, 0.0, 1.0)
            })
            .collect();
        let cubic = NurbCurve::new(cubic, 3, knots).unwrap();
        for (trim, chain) in [(line, true), (cubic, false)] {
            let trim = Curve::from(BSplineCurve::from_nurb(trim, 2, false));
            let (cn, wn, n) = trim_data(&k, &s, &row, &trim, range);
            assert_eq!(composed_inputs(&cn, &wn, &n, range, false).is_some(), chain);
            let before = k.work_counters.same_parameter_bisections();
            let g =
                trim_same_parameter_gap_bound_near(&k, &s, &row, &trim, range, 1e-8, [1e-5, 0.5])
                    .unwrap()
                    .unwrap();
            assert_eq!(
                k.work_counters.same_parameter_bisections(),
                before,
                "bisected"
            );
            assert!(g <= trim_cap(&s), "{g:e}");
            let sampled = sampled_same_parameter_gap(&k, &s, &row, &trim, range);
            assert!(g >= sampled, "{g:e} under the sampled {sampled:e}");
            let within = trim_same_parameter_gap_bound_within(
                &k,
                &s,
                &row,
                &trim,
                range,
                1e-8,
                [1e-5, 0.5],
                None,
            )
            .unwrap()
            .unwrap();
            assert!(within >= sampled && within <= 1e-5, "{within:e}");
            assert_eq!(
                k.work_counters.same_parameter_bisections() > before,
                !chain,
                "{within:e}"
            );
        }
        // (the cubic off the iso line, its knots past the range: the trim's `u` is still `t`,
        // so the gap is the net's height times the trim's distance below `v1` at `t`)
        let (v0, l) = (net.v[0], 0.1 * (b - a));
        let delta = 1e-4 * (v1 - v0);
        let mut knots = vec![a - l; 4];
        knots.extend((1..8).map(|i| a - l + (b - a + 2.0 * l) * f64::from(i) / 8.0));
        knots.extend([b + l; 4]);
        let n = knots.len() - 4;
        let off: Vec<CPoint> = (0..n)
            .map(|i| {
                let g = (knots[i + 1] + knots[i + 2] + knots[i + 3]) / 3.0;
                let below = if i == 0 || i == n - 1 { 3.0 } else { 1.0 };
                CPoint::new(g, v1 - below * delta, 0.0, 1.0)
            })
            .collect();
        let off = NurbCurve::new(off, 3, knots).unwrap();
        let trim = Curve::from(BSplineCurve::from_nurb(off, 2, false));
        let sampled = sampled_same_parameter_gap(&k, &s, &row, &trim, range);
        assert!(sampled > 0.0);
        let enough = 1.05 * sampled;
        let before = k.work_counters.same_parameter_bisections();
        let g =
            trim_same_parameter_gap_bound_near(&k, &s, &row, &trim, range, 1e-12, [enough, 0.5])
                .unwrap()
                .unwrap();
        assert_eq!(
            k.work_counters.same_parameter_bisections(),
            before,
            "bisected: {g:e} for {sampled:e}"
        );
        assert!(sampled <= g && g <= enough, "{g:e} for {sampled:e}");
    }

    /// #17740: [`bezier_segment`] of a clamped cubic with simple and double knots: each
    /// segment's ends and middle (de Casteljau on the enclosures' middles) are the curve's
    /// points there, within rounding, and a Bézier chain's segments are its own points.
    /// Knots that are not clamped, or that leave a gap in the curve (an interior knot of
    /// multiplicity `p + 1`), are refused.
    #[test]
    fn bezier_segments_are_the_curves_pieces() {
        let u = vec![0.0, 0.0, 0.0, 0.0, 0.2, 0.45, 0.45, 0.7, 1.0, 1.0, 1.0, 1.0];
        let pts = [
            [0.0, 0.0, 0.0, 1.0],
            [1.0, 2.0, 0.5, 0.8],
            [2.0, -1.0, 1.0, 1.2],
            [3.0, 0.5, -0.5, 1.0],
            [4.0, 1.5, 0.25, 0.9],
            [5.0, 0.0, 1.0, 1.1],
            [6.0, 1.0, 0.0, 1.0],
            [7.0, 2.0, 2.0, 1.0],
        ];
        // (homogeneous data: the points times their weights)
        let pw: Vec<f64> = pts
            .iter()
            .flat_map(|&[x, y, z, w]| [x * w, y * w, z * w, w])
            .collect();
        let c = NurbsCurve {
            p: 3,
            n: pts.len(),
            u: u.clone(),
            pw: pw.clone(),
        };
        let breaks = distinct_knots(&u);
        assert!(clamped(&c.u, c.p, c.n) && !bezier_chain(&c.u, c.p, c.n));
        let segments: Vec<Vec<[Ivl; 4]>> = breaks[..breaks.len() - 1]
            .iter()
            .map(|&a| bezier_segment(&c, false, a).unwrap())
            .collect();
        // (no segment past the last knot, nor from a value that is no knot)
        assert!(bezier_segment(&c, false, 1.0).is_none());
        assert!(bezier_segment(&c, false, 0.3).is_none());
        // (the kernel's control points are weighted, as `pw`)
        let cps = pw
            .chunks(4)
            .map(|q| CPoint::new(q[0], q[1], q[2], q[3]))
            .collect();
        let curve = Curve::from(BSplineCurve::from_nurb(
            NurbCurve::new(cps, 3, u).unwrap(),
            3,
            false,
        ));
        let k = Kernel::default();
        for (j, seg) in segments.iter().enumerate() {
            for f in [0.0, 0.5, 1.0] {
                let mut h: Vec<[f64; 4]> = seg.iter().map(|x| x.map(Ivl::mid)).collect();
                for level in 1..h.len() {
                    for i in 0..h.len() - level {
                        h[i] = core::array::from_fn(|d| (1.0 - f) * h[i][d] + f * h[i + 1][d]);
                    }
                }
                let t = breaks[j] + f * (breaks[j + 1] - breaks[j]);
                let want = curve.evaluate_point(&k, t).unwrap();
                let got = [h[0][0] / h[0][3], h[0][1] / h[0][3], h[0][2] / h[0][3]];
                let off =
                    (got[0] - want.x).abs() + (got[1] - want.y).abs() + (got[2] - want.z).abs();
                assert!(off <= 1e-12, "segment {j} at {f}: {off:e}");
            }
        }
        // a chain (every interior knot of multiplicity 3): its own points, exactly
        let chain = NurbsCurve {
            p: 3,
            n: 7,
            u: vec![0.0, 0.0, 0.0, 0.0, 0.5, 0.5, 0.5, 1.0, 1.0, 1.0, 1.0],
            pw: pw[..28].to_vec(),
        };
        assert!(bezier_chain(&chain.u, 3, 7));
        let own: Vec<f64> = [0.0, 0.5]
            .iter()
            .map(|&a| bezier_segment(&chain, true, a).unwrap())
            .enumerate()
            .flat_map(|(j, seg)| seg.into_iter().skip(usize::from(j > 0)))
            .flat_map(|x| {
                x.map(|c| {
                    assert_eq!(c.lo.to_bits(), c.hi.to_bits());
                    c.lo
                })
            })
            .collect();
        assert_eq!(own, pw[..28].to_vec());
        // not clamped: none
        let open = NurbsCurve {
            u: vec![0.0, 0.1, 0.2, 0.3, 0.4, 0.5, 0.6, 0.7, 0.8, 0.9, 1.0, 1.1],
            ..c
        };
        assert!(!clamped(&open.u, open.p, open.n));
        // a gap: the interior knot 0.45 four times (three is a corner, taken), and a knot not
        // finite
        let mut gap = c.u.clone();
        gap[4] = 0.45;
        gap[7] = 0.45;
        let mut corner = c.u.clone();
        corner[7] = 0.45;
        assert!(clamped(&corner, 3, 8));
        assert!(clamped(&c.u, 3, 8) && !clamped(&gap, 3, 8));
        let mut nan = c.u.clone();
        nan[5] = f64::NAN;
        assert!(!clamped(&nan, 3, 8));
        // a non-rational cubic of a thousand segments far along its parameter (a long helix's
        // trim): each segment is worked out on its own, so every weight stays exactly 1 and no
        // enclosure grows along the curve (knot insertion along it handed each segment's
        // points on, and at u = 500 they outgrew `fit_in_span`'s margin, 5e-13 of a unit span)
        let (a, b, spans) = (500.0, 516.0, 1000);
        let mut u = vec![a; 4];
        u.extend((1..spans).map(|i| a + (b - a) * f64::from(i) / f64::from(spans)));
        u.extend([b; 4]);
        let n = u.len() - 4;
        let pw: Vec<f64> = (0..n)
            .flat_map(|i| {
                let g = (u[i + 1] + u[i + 2] + u[i + 3]) / 3.0;
                [g, 0.25 * g, 0.0, 1.0]
            })
            .collect();
        let long = NurbsCurve { p: 3, n, u, pw };
        let breaks = distinct_knots(&long.u);
        assert_eq!(breaks.len(), 1001);
        for x in breaks[..1000]
            .iter()
            .flat_map(|&a| bezier_segment(&long, false, a).unwrap())
        {
            assert_eq!((x[3].lo, x[3].hi), (1.0, 1.0));
            // (a few roundings of 516: 1.1e-13 each)
            assert!(x[0].hi - x[0].lo <= 1e-11, "{x:?}");
        }
    }

    /// #17740: [`refined_ratio_bound`] of `G = 2 σ (1 - σ)` (Bernstein coefficients `0, 1, 0`,
    /// largest value `1/2` at `σ = 1/2`) over `D = 1`: uncut, the coefficients bound it by `1`;
    /// cut down to a target of `0.51`, the bound is at most that and still at least `1/2`.
    #[test]
    fn a_refined_ratio_bound_closes_on_the_largest_value() {
        let zero = vec![Ivl::from(0.0); 3];
        let g = vec![
            vec![Ivl::from(0.0), Ivl::from(1.0), Ivl::from(0.0)],
            zero.clone(),
            zero,
        ];
        let d = vec![Ivl::from(1.0); 3];
        let uncut = refined_ratio_bound(
            &g,
            &d,
            Refine {
                target: 0.51,
                floor: 0.0,
                pieces: 1,
            },
        )
        .unwrap();
        // (the quotient rounded outwards)
        assert!((1.0..=1.0 + 1e-12).contains(&uncut), "{uncut}");
        let cut = refined_ratio_bound(
            &g,
            &d,
            Refine {
                target: 0.51,
                floor: 0.0,
                pieces: 64,
            },
        )
        .unwrap();
        assert!((0.5..=0.51).contains(&cut), "{cut}");
        // (a floor stops it only once an end shows the gap past the target)
        let stopped = refined_ratio_bound(
            &g,
            &d,
            Refine {
                target: 0.4,
                floor: 0.02,
                pieces: 64,
            },
        )
        .unwrap();
        assert!((0.5..=0.52).contains(&stopped), "{stopped}");
        // `G = 3 σ (1 - σ)^2` (coefficients `0, 1, 0, 0`), largest `4/9` at `σ = 1/3`, off the
        // first cut: down to a target of `0.45` it takes several cuts; with two parts at most,
        // the cut at `1/2` leaves the left part's coefficients, `0, 1/2, 1/2, 3/8`
        let zero = vec![Ivl::from(0.0); 4];
        let g = vec![
            vec![
                Ivl::from(0.0),
                Ivl::from(1.0),
                Ivl::from(0.0),
                Ivl::from(0.0),
            ],
            zero.clone(),
            zero,
        ];
        let d = vec![Ivl::from(1.0); 4];
        let refine = |pieces| Refine {
            target: 0.45,
            floor: 0.0,
            pieces,
        };
        let cut = refined_ratio_bound(&g, &d, refine(64)).unwrap();
        assert!((4.0 / 9.0..=0.45).contains(&cut), "{cut}");
        let two = refined_ratio_bound(&g, &d, refine(2)).unwrap();
        assert!((0.5..=0.5 + 1e-12).contains(&two), "{two}");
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
        // is still seen; one with a weight not 1, every homogeneous coordinate doubled, is the
        // same trim, not the iso case but the composition's on the union of its breakpoints
        // and the row's (#24801): at least its gap, under `1e-9`)
        let (_, half, _) = trim_data(&k, &s, &curve, &iso_trim(u0, 0.5 * u1, v1), [0.0, 1.0]);
        let g = structured_trim_gap_bound(&cn, &half, &probed, [0.0, 1.0]).unwrap();
        assert!(g >= 25.0, "{g:e}");
        let mut heavy = wn.clone();
        for x in &mut heavy.pw {
            *x *= 2.0;
        }
        let h = structured_trim_gap_bound(&cn, &heavy, &probed, [0.0, 1.0]).unwrap();
        let seen = sampled_data_gap(&cn, &heavy, &probed, [0.0, 1.0], 1000);
        assert!(h <= 1e-9 && h >= seen, "{h:e} against {seen:e}");
        // (a curve with the row's knots but not its weights: off the row, its gap still seen
        // by the composition (#24801))
        let mut off_weight = cn.clone();
        off_weight.pw[7] *= 0.5;
        let h = structured_trim_gap_bound(&off_weight, &wn, &probed, [0.0, 1.0]).unwrap();
        let seen = sampled_data_gap(&off_weight, &wn, &probed, [0.0, 1.0], 1000);
        assert!(seen > 1e-5 && h >= seen, "{h:e} against {seen:e}");
    }

    /// The net digest a trim pair keys its bound by ([`TrimPair::net_digest`]) is made once
    /// per surface and is the digest of the net read afresh: a second pair on the surface and
    /// a copy of it give the same, and an edit that moves the net gives the new net's.
    #[test]
    fn a_trim_pairs_net_digest_is_its_nets_digest_made_once() {
        use crate::nurbs::b_spline_surface::SurfParamType;
        let (k, mut s, net, row) = side_row();
        assert!(k.memoize_curve_caches);
        let (u0, u1) = (net.u[0], net.u[net.u.len() - 1]);
        let v1 = net.v[net.v.len() - 1];
        let curve = Curve::from(row);
        let trim = iso_trim(u0, u1, v1);
        let fresh = |s: &Surface| net_digest(&NetSurface::of(&k, s, &[]).unwrap().unwrap().net);
        let digest = |s: &Surface| {
            TrimPair::of(&k, s, &curve, &trim, [0.0, 1.0])
                .unwrap()
                .unwrap()
                .net_digest
        };
        let want = fresh(&s);
        assert_eq!(digest(&s), Some(want));
        assert_eq!(digest(&s), Some(want));
        assert_eq!(digest(&s.clone()), Some(want));
        // (kept: a digest asked again is not made; a copy starts without it)
        assert_eq!(s.exact_net_digest(|| 0), want);
        assert_eq!(s.clone().exact_net_digest(|| 0), 0);
        // (an edit drops it: the reversed net's is made)
        s.reverse(&k, SurfParamType::V).unwrap();
        let moved = fresh(&s);
        assert_ne!(moved, want);
        assert_eq!(s.exact_net_digest(|| moved), moved);
        // (a kernel that keeps no memo keeps no digest)
        let off = Kernel {
            memoize_curve_caches: false,
            ..Kernel::default()
        };
        let s = side_row().1;
        assert_eq!(
            TrimPair::of(&off, &s, &curve, &trim, [0.0, 1.0])
                .unwrap()
                .unwrap()
                .net_digest,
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

    /// A loft's side wall as the skin makes it: cubic up its rails over the interior knots
    /// `knots` (simple, so C2 through the sections: no Bézier chain), linear across between its
    /// two rails, its rows at `v = 4` and `v = 5` (a pleat's sections, in mm). The wall, and its
    /// rail at `v = 5` as an edge curve: the net's row there over the net's own `u` knots.
    fn loft_wall(knots: [f64; 2]) -> (Kernel, Surface, Vec<CPoint>, Vec<f64>) {
        use crate::nurbs::b_spline_surface::BSplineSurface;
        use crate::nurbs::srf_basic::Surface as NurbSurface;
        let u = vec![0.0, 0.0, 0.0, 0.0, knots[0], knots[1], 1.0, 1.0, 1.0, 1.0];
        let rail = |y: f64| -> Vec<CPoint> {
            [
                (93.5, 0.0),
                (112.5, 30.0),
                (112.5, 85.0),
                (112.5, 140.0),
                (102.8, 160.0),
                (94.2, 170.0),
            ]
            .iter()
            .map(|&(x, z)| CPoint::new(x, y + 0.01 * x, z, 1.0))
            .collect()
        };
        let (r0, r1) = (rail(0.0), rail(7.0));
        let net: Vec<Vec<CPoint>> = r0.iter().zip(&r1).map(|(a, b)| vec![*a, *b]).collect();
        let s = NurbSurface::new(net, 3, 1, u.clone(), vec![4.0, 4.0, 5.0, 5.0]).unwrap();
        (
            Kernel::default(),
            Surface::from(BSplineSurface::from_nurb(s, false)),
            r1,
            u,
        )
    }

    /// The cubic curve through `points` over the knots `knots`.
    fn cubic(points: Vec<CPoint>, knots: Vec<f64>) -> Curve {
        Curve::from(BSplineCurve::from_nurb(
            NurbCurve::new(points, 3, knots).unwrap(),
            3,
            false,
        ))
    }

    /// The trim of degree 1 from `a` to `b` over `[0, 1]`.
    fn uv_segment(a: [f64; 2], b: [f64; 2]) -> Curve {
        let c = NurbCurve::new(
            vec![
                CPoint::new(a[0], a[1], 0.0, 1.0),
                CPoint::new(b[0], b[1], 0.0, 1.0),
            ],
            1,
            vec![0.0, 0.0, 1.0, 1.0],
        )
        .unwrap();
        Curve::from(BSplineCurve::from_nurb(c, 2, false))
    }

    /// A loft's rail trims at equal parameters: the iso line along the wall's end row, on the
    /// rail with the row's own knots (cubic, C2 through its sections, no Bézier chain), is
    /// proved at once from the control points; so are the trims a boolean drops onto the rail,
    /// about `1e-10` off the row's ends and off its `v`, and the trim running the row backwards
    /// on the rail reversed over the reflected knots. No bisection runs (before, each copy of
    /// such a trim a union carried in a joined circular pattern of lofted pleats was bisected
    /// down to just under `1e-5`, 30 to 50 ms each), and each bound is at least the gap sampled
    /// at equal parameters.
    #[test]
    fn a_lofts_rail_trims_are_proved_at_equal_parameters_without_bisecting_them() {
        let proved = |k: &Kernel, s: &Surface, curve: &Curve, trim: &Curve| {
            let before = k.work_counters.same_parameter_bisections();
            let g = trim_same_parameter_gap_bound_within(
                k,
                s,
                curve,
                trim,
                [0.0, 1.0],
                1e-8,
                [1e-5, 1e-5],
                Some(MAX_PIECES),
            )
            .unwrap()
            .unwrap();
            assert_eq!(
                k.work_counters.same_parameter_bisections(),
                before,
                "bisected ({g:e})"
            );
            let sampled = sampled_same_parameter_gap(k, s, curve, trim, [0.0, 1.0]);
            assert!(g >= sampled, "{g:e} under the sampled {sampled:e}");
            g
        };
        let (k, s, row, u) = loft_wall([0.478_668_653_799_649_24, 0.701_414_732_114_373_3]);
        let rail = cubic(row, u);
        let g = proved(&k, &s, &rail, &uv_segment([0.0, 5.0], [1.0, 5.0]));
        assert!(g <= 1e-12, "the iso line itself: {g:e}");
        // (a dropped trim: its ends short of the row's, its `v` drifting just under the row: the
        // row's speed and the wall's spread across times those, about 1e-8 here)
        let dropped = uv_segment([1.4e-13, 5.0 - 1.1e-9], [1.0 - 2.3e-11, 5.0 - 1.2e-9]);
        let g = proved(&k, &s, &rail, &dropped);
        assert!(g <= 1e-6, "a dropped trim: {g:e}");
        // (backwards: the rail reversed over the reflected knots, each reflected exactly)
        let (k, s, row, _) = loft_wall([0.25, 0.625]);
        let reflected = vec![0.0, 0.0, 0.0, 0.0, 0.375, 0.75, 1.0, 1.0, 1.0, 1.0];
        let reversed = cubic(row.into_iter().rev().collect(), reflected);
        let g = proved(&k, &s, &reversed, &uv_segment([1.0, 5.0], [0.0, 5.0]));
        assert!(g <= 1e-12, "the row backwards: {g:e}");
    }

    /// No pass-over for a rail off its row's knots: a rail with the row's points over other
    /// knots is a different curve, and nothing takes it for the row at equal parameters (the
    /// structured bound, where any case gives one, is at least the gap sampled there, and the
    /// gate turns its trim away); a trim whose `v` drifts on a net that is not linear across is
    /// left to the bisection.
    #[test]
    fn a_rail_off_its_rows_knots_is_not_taken_for_the_row() {
        use crate::nurbs::b_spline_surface::BSplineSurface;
        use crate::nurbs::srf_basic::Surface as NurbSurface;
        let (k, s, row, _) = loft_wall([0.25, 0.625]);
        let moved = cubic(row, vec![0.0, 0.0, 0.0, 0.0, 0.4, 0.7, 1.0, 1.0, 1.0, 1.0]);
        let trim = uv_segment([0.0, 5.0], [1.0, 5.0]);
        let sampled = sampled_same_parameter_gap(&k, &s, &moved, &trim, [0.0, 1.0]);
        assert!(sampled > 1e-2, "{sampled:e}");
        let (cn, wn, net) = trim_data(&k, &s, &moved, &trim, [0.0, 1.0]);
        assert_eq!(iso_row_gap_bound(&cn, &wn, &net, [0.0, 1.0], true), None);
        if let Some(g) = structured_trim_gap_bound_as(&k, &cn, &wn, &net, [0.0, 1.0], true).unwrap()
        {
            assert!(g >= sampled, "{g:e} under the sampled {sampled:e}");
        }
        let gate = trim_same_parameter_gap_bound_within(
            &k,
            &s,
            &moved,
            &trim,
            [0.0, 1.0],
            1e-8,
            [1e-5, 1e-5],
            Some(MAX_PIECES),
        )
        .unwrap();
        assert!(gate.is_some_and(|g| g > 1e-5), "{gate:?}");
        // (three rows, quadratic across: a drifting `v` is not linear in the net there)
        let (k, _, row, u) = loft_wall([0.25, 0.625]);
        let net: Vec<Vec<CPoint>> = row
            .iter()
            .map(|p| {
                (0..3)
                    .map(|j| CPoint::new(p.x, p.y + f64::from(j), p.z + f64::from(j * j), 1.0))
                    .collect()
            })
            .collect();
        let s = NurbSurface::new(net, 3, 2, u.clone(), vec![3.0, 3.0, 3.0, 5.0, 5.0, 5.0]).unwrap();
        let s = Surface::from(BSplineSurface::from_nurb(s, false));
        let top: Vec<CPoint> = row
            .iter()
            .map(|p| CPoint::new(p.x, p.y + 2.0, p.z + 4.0, 1.0))
            .collect();
        let rail = cubic(top, u);
        let drifting = uv_segment([0.0, 5.0], [1.0, 5.0 - 1e-9]);
        let (cn, wn, net) = trim_data(&k, &s, &rail, &drifting, [0.0, 1.0]);
        assert_eq!(iso_row_gap_bound(&cn, &wn, &net, [0.0, 1.0], true), None);
    }

    /// #29348: a translated copy of a trim pair reads back the bound proved for the pair, with
    /// no bisection of its own. The pair is a rail along the top row of a net quadratic across
    /// it, under a trim whose `v` drifts off the row: no structure proves it, so the first
    /// bound bisects. Its copies moved by `(0.1, 46.3, -7.7)` and by `(0, 46, 0)` (each control
    /// point rounded, as a move rounds it) are bounded without bisecting, at the first bound
    /// bit for bit, which is at least the gap sampled at equal parameters on each copy. The
    /// copy's bound is the same on a fresh kernel, with nothing kept, and on one that keeps no
    /// memo. A rail a hundredth off
    /// the row, moved the same way, is still turned away.
    #[test]
    fn a_translated_copy_of_a_trim_reads_back_its_proof_without_bisecting() {
        use crate::nurbs::b_spline_surface::BSplineSurface;
        use crate::nurbs::srf_basic::Surface as NurbSurface;
        let (_, _, row, u) = loft_wall([0.25, 0.625]);
        let pair = |t: [f64; 3], lift: f64| {
            let net: Vec<Vec<CPoint>> = row
                .iter()
                .map(|p| {
                    (0..3)
                        .map(|j| {
                            let (dy, dz) = (f64::from(j), f64::from(j * j));
                            CPoint::new(p.x + t[0], p.y + dy + t[1], p.z + dz + t[2], 1.0)
                        })
                        .collect()
                })
                .collect();
            let s =
                NurbSurface::new(net, 3, 2, u.clone(), vec![3.0, 3.0, 3.0, 5.0, 5.0, 5.0]).unwrap();
            let s = Surface::from(BSplineSurface::from_nurb(s, false));
            let top: Vec<CPoint> = row
                .iter()
                .map(|p| CPoint::new(p.x + t[0], p.y + 2.0 + t[1], p.z + 4.0 + lift + t[2], 1.0))
                .collect();
            (s, cubic(top, u.clone()))
        };
        let drifting = uv_segment([0.0, 5.0], [1.0, 5.0 - 1e-9]);
        let gate = |k: &Kernel, s: &Surface, rail: &Curve| {
            trim_same_parameter_gap_bound_within(
                k,
                s,
                rail,
                &drifting,
                [0.0, 1.0],
                1e-8,
                [1e-5, 1e-5],
                Some(MAX_PIECES),
            )
            .unwrap()
            .unwrap()
        };
        let k = Kernel::default();
        let (s, rail) = pair([0.0; 3], 0.0);
        let before = k.work_counters.same_parameter_bisections();
        let first = gate(&k, &s, &rail);
        assert!(
            k.work_counters.same_parameter_bisections() > before,
            "the pair was proved without a bisection ({first:e}): the test proves nothing"
        );
        assert!(first <= 1e-5, "{first:e}");
        assert!(first >= sampled_same_parameter_gap(&k, &s, &rail, &drifting, [0.0, 1.0]));
        for t in [[0.1, 46.3, -7.7], [0.0, 46.0, 0.0]] {
            let (s, rail) = pair(t, 0.0);
            let before = k.work_counters.same_parameter_bisections();
            let copy = gate(&k, &s, &rail);
            assert_eq!(
                k.work_counters.same_parameter_bisections(),
                before,
                "the copy moved by {t:?} was bisected ({copy:e})"
            );
            assert_eq!(
                copy.to_bits(),
                first.to_bits(),
                "{t:?}: {copy:e} against {first:e}"
            );
            let sampled = sampled_same_parameter_gap(&k, &s, &rail, &drifting, [0.0, 1.0]);
            assert!(
                copy >= sampled,
                "{t:?}: {copy:e} under the sampled {sampled:e}"
            );
            assert_eq!(
                gate(&Kernel::default(), &s, &rail).to_bits(),
                copy.to_bits()
            );
            // (and on a kernel that keeps no memo: the memo changes the work, not the bound)
            let unkept = Kernel {
                memoize_curve_caches: false,
                ..Kernel::default()
            };
            assert_eq!(
                gate(&unkept, &s, &rail).to_bits(),
                copy.to_bits(),
                "{t:?} with no memo"
            );
        }
        // (a rail a hundredth above the row: as far at equal parameters on every copy)
        for t in [[0.0; 3], [0.1, 46.3, -7.7]] {
            let (s, rail) = pair(t, 1e-2);
            assert!(gate(&k, &s, &rail) > 1e-5, "{t:?}");
        }
    }

    /// A translated copy of a fitted trim pair (a trim that runs along its edge on a
    /// correspondence of its own, as the stitch fits one) reads back the bound proved for the
    /// pair, with no bisection of its own, as a same-parameter pair's copy does (#29348). The
    /// pair is the one above, bounded as a fitted pair: its copies moved by `(0.1, 46.3, -7.7)`
    /// and by `(0, 46, 0)` are bounded at the first bound bit for bit, on a fresh kernel and on
    /// one that keeps no memo alike, and a rail a hundredth off the row is still turned away.
    #[test]
    fn a_translated_copy_of_a_fitted_trim_reads_back_its_proof_without_bisecting() {
        use crate::nurbs::b_spline_surface::BSplineSurface;
        use crate::nurbs::srf_basic::Surface as NurbSurface;
        let (_, _, row, u) = loft_wall([0.25, 0.625]);
        let pair = |t: [f64; 3], lift: f64| {
            let net: Vec<Vec<CPoint>> = row
                .iter()
                .map(|p| {
                    (0..3)
                        .map(|j| {
                            let (dy, dz) = (f64::from(j), f64::from(j * j));
                            CPoint::new(p.x + t[0], p.y + dy + t[1], p.z + dz + t[2], 1.0)
                        })
                        .collect()
                })
                .collect();
            let s =
                NurbSurface::new(net, 3, 2, u.clone(), vec![3.0, 3.0, 3.0, 5.0, 5.0, 5.0]).unwrap();
            let s = Surface::from(BSplineSurface::from_nurb(s, false));
            let top: Vec<CPoint> = row
                .iter()
                .map(|p| CPoint::new(p.x + t[0], p.y + 2.0 + t[1], p.z + 4.0 + lift + t[2], 1.0))
                .collect();
            (s, cubic(top, u.clone()))
        };
        let drifting = uv_segment([0.0, 5.0], [1.0, 5.0 - 1e-9]);
        let gate = |k: &Kernel, s: &Surface, rail: &Curve| {
            trim_image_gap_bound_within(
                k,
                s,
                rail,
                &drifting,
                [0.0, 1.0],
                1e-8,
                [1e-5, 1e-5],
                Some(MAX_PIECES),
            )
            .unwrap()
            .unwrap()
        };
        let k = Kernel::default();
        let (s, rail) = pair([0.0; 3], 0.0);
        let before = k.work_counters.fitted_trim_bisections();
        let first = gate(&k, &s, &rail);
        assert!(
            k.work_counters.fitted_trim_bisections() > before,
            "the pair was proved without a bisection ({first:e}): the test proves nothing"
        );
        assert!(first <= 1e-5, "{first:e}");
        for t in [[0.1, 46.3, -7.7], [0.0, 46.0, 0.0]] {
            let (s, rail) = pair(t, 0.0);
            let before = k.work_counters.fitted_trim_bisections();
            let copy = gate(&k, &s, &rail);
            assert_eq!(
                k.work_counters.fitted_trim_bisections(),
                before,
                "the copy moved by {t:?} was bisected ({copy:e})"
            );
            assert_eq!(
                copy.to_bits(),
                first.to_bits(),
                "{t:?}: {copy:e} against {first:e}"
            );
            assert_eq!(
                gate(&Kernel::default(), &s, &rail).to_bits(),
                copy.to_bits()
            );
            // (and on a kernel that keeps no memo: the memo changes the work, not the bound)
            let unkept = Kernel {
                memoize_curve_caches: false,
                ..Kernel::default()
            };
            assert_eq!(
                gate(&unkept, &s, &rail).to_bits(),
                copy.to_bits(),
                "{t:?} with no memo"
            );
        }
        // (a rail a hundredth above the row is that far from the surface on every copy)
        for t in [[0.0; 3], [0.1, 46.3, -7.7]] {
            let (s, rail) = pair(t, 1e-2);
            assert!(gate(&k, &s, &rail) > 1e-5, "{t:?}");
        }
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

    #[test]
    fn a_sweep_end_row_proves_the_trim_image_gap_without_bisection() {
        assert_sweep_end_row_proof(5);
        assert_sweep_end_row_proof(1);
    }

    fn assert_sweep_end_row_proof(transverse_degree: usize) {
        use crate::nurbs::b_spline_surface::BSplineSurface;
        use crate::nurbs::srf_basic::Surface as NurbSurface;

        let k = Kernel::default();
        let range = [0.0, 1.0];
        let tol = 1e-5;
        let gap = 1.0 / 1_048_576.0;
        let row = [
            (0.0, 0.0),
            (0.125, 0.5),
            (0.5, 0.75),
            (0.875, 0.5),
            (1.0, 0.0),
        ];
        let knots = vec![0.0, 0.0, 0.0, 0.0, 0.5, 1.0, 1.0, 1.0, 1.0];
        let net = row
            .iter()
            .map(|&(x, z)| {
                (0..=transverse_degree)
                    .map(|i| {
                        let y = i as f64 / transverse_degree as f64;
                        CPoint::new(x, y, z + y * y, 1.0)
                    })
                    .collect()
            })
            .collect();
        let order = transverse_degree + 1;
        let transverse_knots = [vec![0.0; order], vec![1.0; order]].concat();
        let surface = Surface::from(BSplineSurface::from_nurb(
            NurbSurface::new(net, 3, transverse_degree, knots.clone(), transverse_knots).unwrap(),
            false,
        ));
        // At v = 0 the row has the edge's own basis. The edge is its translation by
        // (0, gap, 0), so the gap is exactly gap at equal parameters and as sets.
        let edge = Curve::from(BSplineCurve::from_nurb(
            NurbCurve::new(
                row.map(|(x, z)| CPoint::new(x, gap, z, 1.0)).to_vec(),
                3,
                knots,
            )
            .unwrap(),
            3,
            false,
        ));
        let trim = Curve::from(BSplineCurve::from_nurb(
            NurbCurve::new(
                vec![
                    CPoint::new(0.0, 0.0, 0.0, 1.0),
                    CPoint::new(1.0, 0.0, 0.0, 1.0),
                ],
                1,
                vec![0.0, 0.0, 1.0, 1.0],
            )
            .unwrap(),
            2,
            false,
        ));
        // The first stitch cover uses the edge tolerance as its target and can leap over
        // the finer bisection. It can still prove a trim whose gap is above that target.
        let bound = trim_image_gap_bound_within_any(
            &k,
            &surface,
            &edge,
            &trim,
            range,
            1e-8,
            [tol, f64::INFINITY],
            None,
            true,
        )
        .unwrap()
        .unwrap();
        assert_eq!(k.work_counters.fitted_trim_bisections(), 0);
        assert!((gap..=gap + 1e-12).contains(&bound), "{bound:e}");
    }

    /// #35880 review: two surfaces with one control net whose stored `u` knots differ by
    /// `2^-45` at a double interior knot. Both borrow their NURB, so `from_nurb` keeps the
    /// knots as given (an owned NURB has close knots made equal). [`Nurbs::of`] groups knots
    /// within the scaled zero, so both give the same net, but only `exact`, stored with the
    /// net's own knots, may use
    /// the end-row proof ([`trim_on_exact_end_row`]). `grouped` alone is bisected. Asked after
    /// `exact`, it gets the bound it gets on a fresh kernel, bit for bit, and runs the same
    /// bisections.
    #[test]
    fn a_grouped_net_does_not_read_back_its_twins_end_row_proof() {
        use crate::nurbs::b_spline_surface::BSplineSurface;
        use crate::nurbs::srf_basic::Surface as NurbSurface;

        let range = [0.0, 1.0];
        let gap = 1.0 / 1_048_576.0;
        let row = [
            (0.0, 0.0),
            (0.125, 0.5),
            (0.375, 0.75),
            (0.625, 0.75),
            (0.875, 0.5),
            (1.0, 0.0),
        ];
        let knots = |second: f64| vec![0.0, 0.0, 0.0, 0.0, 0.5, second, 1.0, 1.0, 1.0, 1.0];
        let surface = |second: f64| {
            let net = row
                .iter()
                .map(|&(x, z)| {
                    [0.0, 1.0]
                        .iter()
                        .map(|&y| CPoint::new(x, y, z + y * y, 1.0))
                        .collect()
                })
                .collect();
            BSplineSurface::from_nurb(
                NurbSurface::new(net, 3, 1, knots(second), vec![0.0, 0.0, 1.0, 1.0]).unwrap(),
                true,
            )
        };
        let (exact, grouped) = (surface(0.5), surface(0.5 + 1.0 / 35_184_372_088_832.0));
        let stored = |s: &BSplineSurface| s.gw_nurb().map(|n| n.u_knots().to_vec());
        assert_ne!(stored(&exact), stored(&grouped));
        assert_eq!(Nurbs::of(&exact).unwrap(), Nurbs::of(&grouped).unwrap());
        let (exact, grouped) = (Surface::from(exact), Surface::from(grouped));
        let edge = Curve::from(BSplineCurve::from_nurb(
            NurbCurve::new(
                row.map(|(x, z)| CPoint::new(x, gap, z, 1.0)).to_vec(),
                3,
                knots(0.5),
            )
            .unwrap(),
            3,
            false,
        ));
        let trim = Curve::from(BSplineCurve::from_nurb(
            NurbCurve::new(
                vec![
                    CPoint::new(0.0, 0.0, 0.0, 1.0),
                    CPoint::new(1.0, 0.0, 0.0, 1.0),
                ],
                1,
                vec![0.0, 0.0, 1.0, 1.0],
            )
            .unwrap(),
            2,
            false,
        ));
        let bound = |k: &Kernel, surface: &Surface| {
            let before = k.work_counters.fitted_trim_bisections();
            let bound = trim_image_gap_bound_within_any(
                k,
                surface,
                &edge,
                &trim,
                range,
                1e-8,
                [1e-5, f64::INFINITY],
                None,
                true,
            )
            .unwrap();
            (
                bound.map(f64::to_bits),
                k.work_counters.fitted_trim_bisections() - before,
            )
        };
        let alone = bound(&Kernel::default(), &grouped);
        let k = Kernel::default();
        let proved = bound(&k, &exact);
        assert_eq!(proved.1, 0, "the end-row proof bisected");
        assert!(
            alone.1 > 0,
            "the grouped surface was proved without bisection"
        );
        assert!(
            alone.0.is_some_and(|bits| f64::from_bits(bits) >= gap),
            "{alone:?}"
        );
        assert_eq!(
            bound(&k, &grouped),
            alone,
            "the grouped net read back the twin's proof"
        );
    }

    #[test]
    fn affine_row_bound_uses_the_active_degree_one_span() {
        use crate::nurbs::b_spline_surface::BSplineSurface;
        use crate::nurbs::srf_basic::Surface as NurbSurface;

        let k = Kernel::default();
        let rows = [0.0, 0.5, 1.0]
            .map(|x| {
                [0.0, 0.25, 1.0]
                    .map(|y| CPoint::new(x, y, x * y, 1.0))
                    .to_vec()
            })
            .to_vec();
        let surface = BSplineSurface::from_nurb(
            NurbSurface::new(
                rows,
                2,
                1,
                vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
                vec![0.0, 0.0, 0.25, 1.0, 1.0],
            )
            .unwrap(),
            false,
        );
        let rail = |y| {
            let controls = [0.0, 0.5, 1.0].map(|x| CPoint::new(x, y, x * y, 1.0));
            Curve::from(BSplineCurve::from_nurb(
                NurbCurve::new(controls.to_vec(), 2, vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0]).unwrap(),
                3,
                false,
            ))
        };
        for y in [0.125, 0.25, 0.5, 1.0] {
            let ends = [Point2::new(0.0, y), Point2::new(1.0, y)];
            let gap =
                |curve: &Curve| affine_row_trim_gap_bound(&k, &surface, curve, ends, [0.0, 1.0]);
            assert!(gap(&rail(y)).unwrap().is_some_and(|bound| bound < 1e-12));
            assert!(gap(&rail(y + 0.125))
                .unwrap()
                .is_some_and(|bound| bound >= 0.125));
        }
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
    /// bit for bit, whole and halfway; a trim that is not along the swapped side still shows
    /// its gap where it lies in the swapped net.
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
            let (swapped, sw) = swapped_uv(&k, &probed, &wn).unwrap().unwrap();
            assert_eq!((swapped.p, swapped.q), (probed.q, probed.p));
            let h = structured_trim_gap_bound(&cn, &sw, &swapped, [0.0, 1.0]).unwrap();
            assert_eq!(g.to_bits(), h.to_bits());
            // (the unswapped trim on the swapped net runs across its circle, not along it. The
            // whole turn ends at `u1`, the circle's length, past the swapped net's `u` end, the
            // side's height 50: left to the bisection. Half the turn lies in the swapped net:
            // the composition bounds it on the union of its breakpoints and the row's
            // (#24801), at least its gap)
            assert!(
                swapped.u[swapped.u.len() - 1] < u1 && 0.5 * u1 < swapped.u[swapped.u.len() - 1]
            );
            let x = structured_trim_gap_bound(&cn, &wn, &swapped, [0.0, 1.0]);
            if end == u1 {
                assert_eq!(x, None);
            } else {
                let x = x.unwrap();
                let seen = sampled_data_gap(&cn, &wn, &swapped, [0.0, 1.0], 1000);
                assert!(seen > 1e-5 && x >= seen, "{x:e} against {seen:e}");
            }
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

    /// A quarter of a cone about `z` (radius `10 + 2.5 v`, height `10 v`, `v` in `[0, 2]`):
    /// rational of degree 2 around it (`u` in `[0, 1]`), and of degree 2 along it in two
    /// Bézier pieces, a double knot at `v = 1` (C^0 by count, one polynomial in fact: the
    /// rows are at the knots' averages, so the net is linear along `v`). With it, its
    /// circle at `v = 1` as a curve over `[0, 1]` (the net's row there), and a cubic trim
    /// along that circle, `u = t`, whose `v` control values are `1 + off - 1e-11` and
    /// `1 + off + 1e-11` in turn: with `off = 0` it crosses the join in every span of its
    /// knots, as a trim along a face's boundary crosses the join there by rounding; with
    /// `off = 3e-11` or `-3e-11` it runs beside the join.
    fn cone_with_a_trim_along_its_join(off: f64) -> (Kernel, Surface, Curve, Curve) {
        use crate::nurbs::b_spline_surface::BSplineSurface;
        use crate::nurbs::srf_basic::Surface as NurbSurface;
        let k = Kernel::default();
        let w = std::f64::consts::FRAC_1_SQRT_2;
        let around = [[1.0, 0.0, 1.0], [1.0, 1.0, w], [0.0, 1.0, 1.0]];
        let at = |[x, y, w]: [f64; 3], v: f64| {
            let r = 10.0 + 2.5 * v;
            CPoint::new(w * r * x, w * r * y, w * 10.0 * v, w)
        };
        let net: Vec<Vec<CPoint>> = around
            .iter()
            .map(|&c| (0..5).map(|j| at(c, 0.5 * f64::from(j))).collect())
            .collect();
        let cone = NurbSurface::new(
            net,
            2,
            2,
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 2.0, 2.0, 2.0],
        )
        .unwrap();
        let surface = Surface::from(BSplineSurface::from_nurb(cone, false));
        let circle = NurbCurve::new(
            around.iter().map(|&c| at(c, 1.0)).collect(),
            2,
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        )
        .unwrap();
        let curve = Curve::from(BSplineCurve::from_nurb(circle, 3, false));
        let mut knots = vec![0.0; 4];
        knots.extend((1..8).map(|i| 0.125 * f64::from(i)));
        knots.extend([1.0; 4]);
        // (`u` at the knots' averages: the cubic is `u = t`)
        let points: Vec<Point3> = (0..11)
            .map(|i| {
                let u = (knots[i + 1] + knots[i + 2] + knots[i + 3]) / 3.0;
                let side = if i % 2 == 0 { -1.0e-11 } else { 1.0e-11 };
                Point3::new(u, 1.0 + off + side, 0.0)
            })
            .collect();
        let trim = Top::curve(&points, 3, knots, true);
        (k, surface, curve, trim)
    }

    /// tangency-labs/solidcraft#25065: a piece of a trim along a join of a plain net (not
    /// an offset) that is smooth in fact is bounded as a piece beside the join. The cone
    /// of `cone_with_a_trim_along_its_join` is one polynomial across `v = 1`, so the same
    /// trim `3e-11` to either side of the join has the same `g = C - S(W)` to within the
    /// cone's slope (under 11) times the move, and its pieces take the second-order term
    /// `h^2 / 8 sup |g''|`. The trim across the join takes it on one side's polynomial
    /// continued over the sliver past the line, plus the sliver's slack: its width (under
    /// `2.1e-11`) times the first partials, and twice the net's jump there, which is at
    /// most that width times the two sides' partials' difference
    /// ([`NetSurface::continuous_jump`]): under `1e-8` in all, whatever the piece's
    /// length. Before, such a piece took the first-order bound `h sup |g'|` over the two
    /// sides' partials hulled, 27 to 31 times the second-order term here at `h = 1/8` and
    /// 1,800 to 2,000 times it at `h = 1/512`: a trim along a shelled round's end was cut
    /// into 26,430 pieces for a distance of `7.6e-7` at a tolerance of `4e-5`.
    #[test]
    fn a_piece_of_a_trim_along_a_smooth_join_of_a_plain_net_is_bounded_as_one_beside_it() {
        let (k, surface, curve, across) = cone_with_a_trim_along_its_join(0.0);
        let above = cone_with_a_trim_along_its_join(3.0e-11).3;
        let below = cone_with_a_trim_along_its_join(-3.0e-11).3;
        let data = |c: &Curve| NurbsCurve::of(c.b_spline_base().unwrap()).unwrap();
        let (cn, wn) = (data(&curve), data(&across));
        let (wa, wb) = (data(&above), data(&below));
        let probes = [Point2::new(0.5, 0.5), Point2::new(0.5, 1.5)];
        let net = NetSurface::of_exact(&k, &surface, &probes)
            .unwrap()
            .unwrap();
        assert!(net.offset.is_none());
        let mut crossed = 0;
        for cuts in [8_u32, 32, 128, 512] {
            let h = 1.0 / f64::from(cuts);
            for i in (cuts / 8)..(cuts - cuts / 8) {
                let (a, b) = (f64::from(i) * h, f64::from(i + 1) * h);
                let v = uv_derivs_over(&wn, Ivl::new(a, b), 0).unwrap()[0].y;
                if !(v.lo < 1.0 && 1.0 < v.hi) {
                    continue;
                }
                crossed += 1;
                let (ends, rest) = piece_bound(&cn, &wn, &net, a, b)
                    .unwrap()
                    .expect("the piece across the join is enclosed");
                let beside = [&wa, &wb].map(|w| {
                    piece_bound(&cn, w, &net, a, b)
                        .unwrap()
                        .expect("the piece beside the join is enclosed")
                        .1
                });
                let most = beside[0].max(beside[1]);
                assert!(
                    rest <= most * (1.0 + 1.0e-6) + 1.0e-8,
                    "[{a}, {b}]: {rest:e} across the join against {most:e} beside it"
                );
                // and the bound holds: the trim's image is within the cone's slope times
                // its wobble of the circle
                let mut sampled = 0.0_f64;
                for j in 0..=16 {
                    let t = a + (b - a) * f64::from(j) / 16.0;
                    let uv = across.evaluate_point(&k, t).unwrap();
                    let on = surface.evaluate_point(&k, Point2::new(uv.x, uv.y)).unwrap();
                    sampled = sampled.max((on - curve.evaluate_point(&k, t).unwrap()).length());
                }
                assert!(
                    sampled <= ends + rest,
                    "{sampled:e} against {ends:e} + {rest:e}"
                );
            }
        }
        assert!(crossed >= 30, "{crossed} pieces across the join");
        // the box across the join by a sliver, a thirty-second of the range long or half
        // of it: the slack is the sliver's
        for length in [1.0 / 32.0, 0.5] {
            let w = V3 {
                x: Ivl::new(0.25, 0.25 + length),
                y: Ivl::new(1.0 - 1.0e-11, 1.0 + 1.0e-11),
                z: Ivl::from(0.0),
            };
            assert!(net.partials(&[w], 2, 1).is_err());
            let (_, slack) = net.partials_along_line(&[w], false).unwrap();
            assert!(slack > 0.0 && slack < 1.0e-8, "{slack:e} over {length}");
        }
    }

    /// tangency-labs/solidcraft#25065, the bisection: the trim across the join of
    /// `cone_with_a_trim_along_its_join` is proved at equal parameters in as many pieces
    /// as the same trim beside the join, to the same bound: 4,064 pieces each, where the
    /// trim across the join took 5,246. (The counts are the pieces the bisection
    /// evaluates, [`crate::kernel::WorkCounters::trim_bisection_pieces`].)
    #[test]
    fn a_trim_along_a_smooth_join_of_a_plain_net_is_proved_in_the_pieces_of_one_beside_it() {
        let run = |off: f64| {
            let (k, surface, curve, trim) = cone_with_a_trim_along_its_join(off);
            let bound = trim_same_parameter_gap_bound_within(
                &k,
                &surface,
                &curve,
                &trim,
                [0.125, 0.875],
                1.0e-9,
                [f64::NEG_INFINITY, f64::INFINITY],
                None,
            )
            .unwrap()
            .expect("the trim is enclosed");
            // (a pair that is not proved comes back as an infinite bound, not as `None`)
            assert!(
                bound.is_finite(),
                "the trim {off:e} off the join is not proved"
            );
            (bound, k.work_counters.trim_bisection_pieces())
        };
        let (across, pieces) = run(0.0);
        let (beside, beside_pieces) = run(3.0e-11);
        assert!(
            pieces <= beside_pieces + beside_pieces / 8,
            "{pieces} pieces across the join against {beside_pieces} beside it"
        );
        assert!(across <= beside + 1.0e-8, "{across:e} against {beside:e}");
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
        let (swap_net, swap_wn) = swapped_uv(&Kernel::default(), &cylinder_net, &wn)
            .unwrap()
            .unwrap();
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
    /// curves (`Ellipse`), so the kernel's certificates keep sphere/ellipse move bounds across moves.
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
                false,
                false,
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
            false,
        )
        .unwrap()
        .unwrap();
        assert!(bound <= 1e-5, "far sphere iso trim bound {bound:e}");
    }
    /// [`trim_image_gap_within`] answers as the bound does, whatever the tolerance: a trim that
    /// leaves a sphere's parallel by `4e-4` in its middle, asked about within `1e-8` to `1e-2`.
    /// Where it lies past the tolerance it bisects nothing.
    #[test]
    fn a_trim_past_its_tolerance_is_answered_without_a_bisection() {
        use crate::geom::axis2_placement::Axis2Placement;
        use crate::math::Vec3;
        use crate::nurbs::b_spline_surface::SurfParamType;
        use crate::surface::sphere::Sphere;

        let k = Kernel::default();
        let place = Axis2Placement::new(Point3::new(0.0, 0.0, 0.0), Vec3::X, Vec3::Y);
        let sphere = Sphere::create_canonical(&k, &place, 4.0).unwrap();
        let curve = sphere
            .create_iso_parametric_curve(&k, SurfParamType::V, 0.5, None, true)
            .unwrap()
            .curve;
        let surface = Surface::from(sphere);
        let points = [[0.0, 0.5], [0.5, 0.5 + 1e-4], [1.0, 0.5]];
        let uv = Curve::from(
            BSplineCurve::from_data(
                2,
                2,
                5,
                2,
                &points.map(|[u, v]| CPoint::new(u, v, 0.0, NOW)),
                &[0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            )
            .unwrap(),
        );
        let (mut past, mut within, mut pieces) = (0, 0, [0, 0]);
        let mut tol = 1e-8;
        while tol < 1e-2 {
            tol *= 1.7;
            let k = Kernel::default();
            let bound = trim_image_gap_bound_within_any(
                &k,
                &surface,
                &curve,
                &uv,
                [0.0, 1.0],
                1e-9,
                [tol, tol],
                None,
                false,
            )
            .unwrap();
            let old = matches!(bound, Some(b) if b <= tol);
            let old_pieces = k.work_counters.trim_bisection_pieces();
            let k = Kernel::default();
            let new =
                trim_image_gap_within(&k, &surface, &curve, &uv, [0.0, 1.0], 1e-9, tol).unwrap();
            let new_pieces = k.work_counters.trim_bisection_pieces();
            assert_eq!(new, old, "within {tol:e}");
            assert!(
                new_pieces <= old_pieces,
                "{tol:e}: {new_pieces} {old_pieces}"
            );
            if old {
                within += 1;
            } else {
                past += 1;
                pieces = [pieces[0] + old_pieces, pieces[1] + new_pieces];
            }
        }
        assert!(past > 5 && within > 5, "{past} past, {within} within");
        assert_eq!(pieces[1], 0, "pieces before {}", pieces[0]);
        assert!(pieces[0] > 0);
    }

    #[test]
    fn bound_before_past_over_returns_exceeds_without_bisecting() {
        use crate::geom::axis2_placement::Axis2Placement;
        use crate::math::Vec3;
        use crate::nurbs::b_spline_surface::SurfParamType;
        use crate::surface::sphere::Sphere;

        let k = Kernel::default();
        let place = Axis2Placement::new(Point3::new(0.0, 0.0, 0.0), Vec3::X, Vec3::Y);
        let sphere = Sphere::create_canonical(&k, &place, 4.0).unwrap();
        let curve = sphere
            .create_iso_parametric_curve(&k, SurfParamType::V, 0.5, None, true)
            .unwrap()
            .curve;
        let surface = Surface::from(sphere);
        let points = [[0.0, 0.5], [0.5, 0.5 + 1e-4], [1.0, 0.5]];
        let uv = Curve::from(
            BSplineCurve::from_data(
                2,
                2,
                5,
                2,
                &points.map(|[u, v]| CPoint::new(u, v, 0.0, NOW)),
                &[0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            )
            .unwrap(),
        );
        let id = [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ];
        let moved = moved_pair_data(
            &k,
            (&surface, &curve, &uv),
            (&surface, &curve, &uv),
            [0.0, 1.0],
            id,
        )
        .unwrap()
        .expect("sphere iso trim yields moved pair");
        // Strictly past `over = 1e-7`: early-exits with `ExceedsOver` and zero bisection pieces.
        let k_past = Kernel::default();
        let out = moved
            .bound_before(
                &k_past,
                &surface,
                &curve,
                &uv,
                1e-9,
                [1e-7, 1e-7],
                Some(128),
                true,
            )
            .unwrap();
        assert_eq!(out, TrimBoundOutcome::ExceedsOver);
        assert_eq!(k_past.work_counters.move_trim_bisection_pieces(), 0);
        // Well within `over = 1e-2`: still matches `trim_image_gap_bound_within_any`.
        let k_in = Kernel::default();
        let within = moved
            .bound_before(&k_in, &surface, &curve, &uv, 1e-9, [1e-2, 1e-2], None, true)
            .unwrap();
        assert!(
            matches!(within, TrimBoundOutcome::Proved(b) if b <= 1e-2),
            "{within:?}"
        );
    }

    /// [`gap_shown_past`] polls the kernel's cancel token before each parameter it looks at, and
    /// a cancellation there is the kernel's cancelled status, not a gap that shows nothing: a
    /// line lifted `lift` to `2 lift` off its trim's image, looked at end to end against a far
    /// tolerance, is cancelled from any of its polls. Against half `lift` it is past at its first
    /// parameter.
    #[test]
    fn a_cancel_while_looking_for_a_gap_past_the_tolerance_cancels_it() {
        use crate::kernel::CancelToken;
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
        let psi = identity_psi(range);
        let sides = Sides {
            curve: &cn,
            trim: &wn,
            psi: &psi,
            curve_kinks: vec![],
            trim_kinks: vec![],
            curve_jumps: vec![],
            trim_jumps: vec![],
            range,
        };
        let shown = |token: CancelToken, over: f64| {
            let mut k = Kernel::default();
            k.set_cancel_token(token);
            gap_shown_past(&k, &sides, &net, 0.0, over)
        };
        let counting = CancelToken::after_polls(u64::MAX);
        assert!(!shown(counting.clone(), 1.0).unwrap());
        let polls = counting.polls().unwrap();
        assert!(
            polls > u64::try_from(SHOWN_PAST_PIECES).unwrap(),
            "{polls} polls"
        );
        for n in 1..=polls {
            let r = shown(CancelToken::after_polls(n), 1.0);
            assert!(
                matches!(&r, Err(e) if e.is_cancelled()),
                "cancelled from poll {n} of {polls}: {r:?}"
            );
        }
        let counting = CancelToken::after_polls(u64::MAX);
        assert!(shown(counting.clone(), 0.5 * lift).unwrap());
        assert_eq!(counting.polls(), Some(1));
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

    /// A side with a kink, and a face that turns back over it: the side is the polyline
    /// (0,0,0), (5,0,0), (10,3,0); across `v` the face runs out to `y = 4`, up to the height
    /// `h(u)` and back over its own side to `y = -4`, with `h` = -0.98, 0.02, 1.02 at the three
    /// points. The curve is the side moved `d` = 0.02 up, on the same parameter, so it is at
    /// most `d` from the face. At the middle the sheet coming back passes through the curve, so
    /// the nearest points are there and not on the side: over them the bound is `|h(u) - d|`,
    /// 1 at the ends, or larger where they jump back to the side. Bounded along the side, each
    /// point has the point `d` below it: the answer is `d`. Moved 2 up, a real gap, it is 2.
    #[test]
    fn a_side_the_face_turns_back_over_is_bounded_along_the_side() {
        use crate::nurbs::b_spline_surface::BSplineSurface;
        use crate::nurbs::srf_basic::Surface as NlSurface;
        let floor = 1e-6;
        let side = [[0.0, 0.0], [5.0, 0.0], [10.0, 3.0]];
        let heights = [-0.98, 0.02, 1.02];
        let rows = side
            .iter()
            .zip(heights)
            .map(|(&[x, y], h)| {
                [(0.0, 0.0), (4.0, 0.0), (4.0, h), (-4.0, h)]
                    .iter()
                    .map(|&(out, z)| CPoint::new(x, y + out, z, NOW))
                    .collect()
            })
            .collect();
        let along = vec![0.0, 0.0, 0.5, 1.0, 1.0];
        let across = vec![0.0, 0.0, 1.0, 2.0, 3.0, 3.0];
        let net = NlSurface::new(rows, 1, 1, along.clone(), across).unwrap();
        let mut k = Kernel::default();
        let (brep, face) = crate::topology::brep::sheet::sheet_on(
            &mut k,
            Surface::from(BSplineSurface::from_nurb(net, false)),
            1e-5,
        )
        .unwrap();
        let lifted = |d: f64| {
            let points = side
                .iter()
                .map(|&[x, y]| CPoint::new(x, y, d, NOW))
                .collect();
            let c = NurbCurve::new(points, 1, along.clone()).unwrap();
            BSplineCurve::from_nurb(c, 3, false)
        };
        let whole = curve_face_gap_bound(&k, &brep, face, &lifted(0.02), [0.0, 1.0], floor);
        assert!(whole.unwrap().is_none_or(|g| g > 0.5));
        for d in [0.02, 2.0] {
            let g = curve_face_side_gap_bound(&k, &brep, face, &lifted(d), [0.0, 1.0], floor)
                .unwrap()
                .unwrap();
            assert!(
                g >= d && g <= d * (1.0 + 2.0 * CLOSE_RELATIVE) + 2.0 * floor,
                "{g} against {d}"
            );
        }
    }

    /// A tube closed round in `u`: cubic along `u` through four Bezier quarter circles of
    /// radius 10 from 0° (each its own curve: the test needs no circle), linear along `v` from
    /// `z = 0` to `z = 20`, its first and last control columns one point each (the seam at 0°,
    /// `u = 0` and `u = 4`), as a sheet face; and its top row read from 90° (the same control
    /// points, the first quarter last), so that the curve crosses the seam at `t = 3`.
    fn tube_and_rim() -> (
        Kernel,
        crate::topology::Brep,
        crate::topology::FaceId,
        BSplineCurve,
    ) {
        use crate::nurbs::b_spline_surface::BSplineSurface;
        use crate::nurbs::srf_basic::Surface as NlSurface;
        let (r, k4) = (10.0, 0.552_284_749_830_793_4);
        let at = |q: usize| {
            // the cosine and sine of `q` quarter turns
            let (c, s) = match q {
                1 => (0.0, 1.0),
                2 => (-1.0, 0.0),
                3 => (0.0, -1.0),
                _ => (1.0, 0.0),
            };
            ([r * c, r * s], [-s, c])
        };
        // 13 control points round the circle, the last the first
        let mut ring: Vec<[f64; 2]> = vec![at(0).0];
        for q in 0..4 {
            let ((p0, t0), (p3, t3)) = (at(q), at(q + 1));
            let p3 = if q == 3 { at(0).0 } else { p3 };
            ring.push([p0[0] + k4 * r * t0[0], p0[1] + k4 * r * t0[1]]);
            ring.push([p3[0] - k4 * r * t3[0], p3[1] - k4 * r * t3[1]]);
            ring.push(p3);
        }
        let knots = vec![
            0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 2.0, 2.0, 2.0, 3.0, 3.0, 3.0, 4.0, 4.0, 4.0, 4.0,
        ];
        let rows = ring
            .iter()
            .map(|p| {
                vec![
                    CPoint::new(p[0], p[1], 0.0, NOW),
                    CPoint::new(p[0], p[1], 20.0, NOW),
                ]
            })
            .collect();
        let net = NlSurface::new(rows, 3, 1, knots.clone(), vec![0.0, 0.0, 1.0, 1.0]).unwrap();
        let mut k = Kernel::default();
        let (brep, face) = crate::topology::brep::sheet::sheet_on(
            &mut k,
            Surface::from(BSplineSurface::from_nurb(net, false)),
            1e-5,
        )
        .unwrap();
        let rim: Vec<CPoint> = ring[3..]
            .iter()
            .chain(&ring[1..4])
            .map(|p| CPoint::new(p[0], p[1], 20.0, NOW))
            .collect();
        let rim = BSplineCurve::from_nurb(NurbCurve::new(rim, 3, knots).unwrap(), 3, false);
        (k, brep, face, rim)
    }

    /// tangency-labs/solidcraft#35147 review: a curve on a tube, proved in pieces cut at the
    /// tube's seam, is bounded by its distance from the face however the cut falls about the
    /// seam: at it, or up to 1e-3 of a quarter to either side, and however short the piece is. The
    /// points of a piece near the seam have their nearest point at either end of `u`, and a
    /// correspondence through one at each end made the bound the tube's width (20).
    ///
    /// The rim lies on the face (its control points are the top row's), so its gap is rounding
    /// and a bound closes at the end values plus `floor`. A piece `h` of the parameter past the
    /// seam is that much of the curve from the seam at most: the cubic's speed at a quarter's end
    /// is three times its first leg, `3 k r` = 16.57 per unit of parameter, and nowhere on the
    /// quarter more than that, so its points are at most `16.6 h` from the seam; the bound is
    /// held to twice that, for the swing of the cubic about the points held at the seam.
    /// [`curve_face_gap_bound`], which reads each point wherever it drops, answers the tube's
    /// width for a piece 1e-5 past the seam: what the reading on one side is for.
    #[test]
    fn a_curve_cut_near_a_tubes_seam_is_bounded_by_its_distance() {
        let floor = 1e-6;
        let (k, brep, face, rim) = tube_and_rim();
        let across = curve_face_gap_bound(&k, &brep, face, &rim, [0.0, 3.0 + 1e-5], floor)
            .unwrap()
            .unwrap();
        assert!(across > 10.0, "{across}");
        for h in [0.0, 1e-13, 1e-11, 1e-9, 1e-7, 1e-5, 1e-3] {
            let mut ranges = vec![
                [0.0, 3.0 + h],
                [3.0 - h, 4.0],
                [2.5, 3.0 + h],
                [3.0 - h, 3.5],
                [3.0 - h, 3.0 + 2.0 * h + 1e-6],
                [3.0 - 2.0 * h - 1e-6, 3.0 + h],
            ];
            // a piece short of the seam, or from just past it, by itself (its 257 points need
            // that many parameters between its ends)
            if h > 1e-10 {
                ranges.extend([[3.0 - h, 3.0], [3.0, 3.0 + h]]);
            }
            for range in ranges {
                let g = curve_closed_face_gap_bound(&k, &brep, face, &rim, range, floor)
                    .unwrap()
                    .unwrap();
                assert!(g <= 3.0 * floor + 33.2 * h, "{range:?}, {h:e}: {g:e}");
            }
        }
    }

    /// tangency-labs/solidcraft#35147 review: a curve that lies on a tube is bounded by its
    /// distance from it whatever pace its parameter runs at. The rim of the tube above, its four
    /// quarters over parameters 1, 2, 1 and 3 long (the same control points, so the same curve):
    /// its speed jumps at each quarter's end, and so does the pace of its nearest point's `u`.
    /// One cubic through points `s` apart cuts a corner of slope change `j` by about `0.09 s j`:
    /// here `s = 3.5/256` and `j = 1/2`, so 6e-4 of `u`, 0.01 along the rim (its speed there is
    /// 16.57 per unit of `u`), and that is about the bound of [`curve_face_gap_bound`], which has
    /// no cut there, though the gap is rounding. Cut there, each part's `u` is linear in the
    /// parameter, and the bound closes at the end values plus `floor`.
    #[test]
    fn a_rim_whose_pace_jumps_is_bounded_by_its_distance() {
        let floor = 1e-6;
        let (k, brep, face, rim) = tube_and_rim();
        let paced = vec![
            0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 3.0, 3.0, 3.0, 4.0, 4.0, 4.0, 7.0, 7.0, 7.0, 7.0,
        ];
        let net = rim.nurb.as_ref().unwrap();
        let rim = BSplineCurve::from_nurb(
            NurbCurve::new(net.cpts().to_vec(), 3, paced).unwrap(),
            3,
            false,
        );
        // to the seam (the end of the third quarter), and past it
        for range in [[0.0, 3.5], [0.5, 4.0], [4.0, 7.0]] {
            let g = curve_closed_face_gap_bound(&k, &brep, face, &rim, range, floor)
                .unwrap()
                .unwrap();
            assert!(g <= 3.0 * floor, "{range:?}: {g:e}");
        }
        let whole = curve_face_gap_bound(&k, &brep, face, &rim, [0.0, 3.5], floor)
            .unwrap()
            .unwrap();
        assert!(whole > 1000.0 * floor, "{whole:e}");
    }

    /// The knots a curve may bend at, by its continuity C^(p−m): a cubic's double and triple
    /// knots, not its simple ones; only those inside the range.
    #[test]
    fn a_curve_bends_at_knots_it_is_not_c2_at() {
        let u = vec![
            0.0, 0.0, 0.0, 0.0, 1.0, 2.0, 2.0, 3.0, 3.0, 3.0, 4.0, 4.0, 4.0, 4.0,
        ];
        let points = (0..10)
            .map(|i| CPoint::new(f64::from(i), 0.0, 0.0, NOW))
            .collect();
        let c = BSplineCurve::from_nurb(NurbCurve::new(points, 3, u).unwrap(), 3, false);
        let cn = NurbsCurve::of(&c).unwrap();
        assert_eq!(bends(&cn, 0.0, 4.0), [2.0, 3.0]);
        assert_eq!(bends(&cn, 2.0, 4.0), [3.0]);
        assert_eq!(kinks(&cn, 0.0, 4.0), [3.0]);
    }

    /// What [`on_one_side_of_the_seam`] moves, on the tube above (`u` from 0 to 4, closed): the
    /// samples across the seam from their neighbours go to the end of `u` on the neighbours'
    /// side, wherever in the piece they are, and a piece read all on one side, or running round
    /// the whole tube, keeps every sample. A surface that is not closed keeps them whatever they
    /// are: the triangle of [`collapsed_triangle`], whose two ends of `u` are different curves.
    #[test]
    fn samples_across_a_seam_are_read_on_their_neighbours_side() {
        let of = |us: &[f64]| us.iter().map(|u| Point2::new(*u, 1.0)).collect::<Vec<_>>();
        let (k, brep, face, _) = tube_and_rim();
        let rec = brep.face(face).unwrap();
        let surface = rec
            .surface
            .as_ref()
            .unwrap()
            .clone_for_evaluation()
            .unwrap();
        for (read, kept) in [
            // the last point, and the last few, read past the seam
            (&[3.5, 3.9, 3.99, 0.0][..], &[3.5, 3.9, 3.99, 4.0][..]),
            (&[3.9, 3.99, 1e-9, 2e-9], &[3.9, 3.99, 4.0, 4.0]),
            // the first few
            (&[4.0, 3.9999, 0.1, 0.2], &[0.0, 0.0, 0.1, 0.2]),
            // a short piece at the seam, read at either end in turn
            (
                &[0.0, 4.0, 1e-7, 4.0, 2e-7, 4.0],
                &[0.0, 0.0, 1e-7, 0.0, 2e-7, 0.0],
            ),
            // on one side, and once round
            (&[0.0, 0.1, 0.2], &[0.0, 0.1, 0.2]),
            (&[0.0, 1.0, 2.0, 3.0, 4.0], &[0.0, 1.0, 2.0, 3.0, 4.0]),
        ] {
            let mut uvs = of(read);
            on_one_side_of_the_seam(&k, &surface, &rec.uv_domain, &mut uvs).unwrap();
            assert_eq!(uvs, of(kept), "{read:?}");
        }
        let (mut k, open, _, _) = collapsed_triangle(true);
        let (brep, face) = crate::topology::brep::sheet::sheet_on(
            &mut k,
            open.clone_for_evaluation().unwrap(),
            1e-5,
        )
        .unwrap();
        let domain = &brep.face(face).unwrap().uv_domain;
        let (lo, hi) = (domain.min(), domain.max());
        let read = [lo, Point2::new(hi.x, lo.y), hi, Point2::new(lo.x, hi.y)];
        let mut uvs = read.to_vec();
        on_one_side_of_the_seam(&k, &open, domain, &mut uvs).unwrap();
        assert_eq!(uvs, read);
    }

    #[test]
    fn point_face_gap_bound_covers_plane_cylinder_sphere_and_bspline() {
        use crate::eval::vec::VecExt;
        use crate::surface::surface::SurfaceKind;
        use crate::Vec3;

        let mid = |d: &crate::geom::extent2d::Extent2d| {
            Point2::new(0.5 * (d.min().x + d.max().x), 0.5 * (d.min().y + d.max().y))
        };

        let mut k = Kernel::default();
        // Plane face (top face of a box at z = 3.0)
        let box_b =
            crate::primitive::api_primitives::create_box(&mut k, Point3::ZERO, 2.0, 2.0, 3.0)
                .unwrap();
        let top_face = crate::query::api_queries::get_faces(&box_b)
            .unwrap()
            .into_iter()
            .find(|&f| {
                let rec = box_b.face(f).unwrap();
                let s = rec.surface.as_ref().unwrap();
                let uv = mid(&rec.uv_domain);
                (s.evaluate_point(&k, uv).unwrap().z - 3.0).abs() < 1e-9
            })
            .unwrap();
        let uv_plane = mid(&box_b.face(top_face).unwrap().uv_domain);
        let s_plane = box_b
            .face(top_face)
            .unwrap()
            .surface
            .as_ref()
            .unwrap()
            .evaluate_point(&k, uv_plane)
            .unwrap();
        let lift = 3.5e-4;
        let pt_plane = Point3::new(s_plane.x, s_plane.y, s_plane.z + lift);
        let b_plane = point_face_gap_bound(&k, &box_b, top_face, pt_plane, uv_plane)
            .unwrap()
            .unwrap();
        assert!(
            b_plane >= lift && (b_plane - lift).abs() < 1e-9,
            "plane {b_plane:e} vs {lift:e}"
        );

        // Cylinder (`Cone`) face
        let cyl = crate::primitive::api_primitives::create_cylinder(&mut k, Point3::ZERO, 5.0, 4.0)
            .unwrap();
        let cyl_face = crate::query::api_queries::get_faces(&cyl)
            .unwrap()
            .into_iter()
            .find(|&f| {
                matches!(
                    cyl.face(f).unwrap().surface.as_ref().unwrap().kind(),
                    SurfaceKind::Cone(_)
                )
            })
            .unwrap();
        let uv_cyl = mid(&cyl.face(cyl_face).unwrap().uv_domain);
        let s_cyl = cyl
            .face(cyl_face)
            .unwrap()
            .surface
            .as_ref()
            .unwrap()
            .evaluate_point(&k, uv_cyl)
            .unwrap();
        let radial = Vec3::new(s_cyl.x, s_cyl.y, 0.0).normalized().unwrap();
        let pt_cyl = s_cyl + radial * lift;
        let b_cyl = point_face_gap_bound(&k, &cyl, cyl_face, pt_cyl, uv_cyl)
            .unwrap()
            .unwrap();
        assert!(
            b_cyl >= lift && b_cyl <= lift + 1e-7,
            "cyl {b_cyl:e} vs {lift:e}"
        );

        // Sphere face
        let sph =
            crate::primitive::api_primitives::create_sphere(&mut k, Point3::ZERO, 4.0).unwrap();
        let sph_face = crate::query::api_queries::get_faces(&sph)
            .unwrap()
            .into_iter()
            .find(|&f| {
                matches!(
                    sph.face(f).unwrap().surface.as_ref().unwrap().kind(),
                    SurfaceKind::Sphere(_)
                )
            })
            .unwrap();
        let uv_sph = mid(&sph.face(sph_face).unwrap().uv_domain);
        let s_sph = sph
            .face(sph_face)
            .unwrap()
            .surface
            .as_ref()
            .unwrap()
            .evaluate_point(&k, uv_sph)
            .unwrap();
        let n_sph = s_sph.normalized().unwrap();
        let pt_sph = s_sph + n_sph * lift;
        let b_sph = point_face_gap_bound(&k, &sph, sph_face, pt_sph, uv_sph)
            .unwrap()
            .unwrap();
        assert!(
            b_sph >= lift && (b_sph - lift).abs() < 1e-9,
            "sphere {b_sph:e} vs {lift:e}"
        );

        // BSpline face
        let mut bs_brep = box_b;
        let s_bs = bs_brep
            .face(top_face)
            .unwrap()
            .surface
            .as_ref()
            .unwrap()
            .clone();
        let bs = as_b_spline(&k, &s_bs).unwrap().unwrap().into_owned();
        let bs_domain = bs.natural_uv_domain();
        {
            let f = bs_brep.face_mut(top_face).unwrap();
            f.surface = Some(Surface::from(bs));
            f.uv_domain = bs_domain;
        }
        let uv_bs = mid(&bs_domain);
        let s_pt = bs_brep
            .face(top_face)
            .unwrap()
            .surface
            .as_ref()
            .unwrap()
            .evaluate_point(&k, uv_bs)
            .unwrap();
        let b_bs = point_face_gap_bound(
            &k,
            &bs_brep,
            top_face,
            s_pt + Vec3::new(0.0, 0.0, lift),
            uv_bs,
        )
        .unwrap()
        .unwrap();
        assert!(
            b_bs >= lift && (b_bs - lift).abs() < 1e-9,
            "bspline {b_bs:e} vs {lift:e}"
        );

        // Plane face whose stored net is lifted 1e-8 along z (within the 20x20x10 corner probe,
        // so the net is kept and the residual adds 1e-8)
        let mut lifted_brep =
            crate::primitive::api_primitives::create_box(&mut k, Point3::ZERO, 20.0, 20.0, 10.0)
                .unwrap();
        let lifted_top = crate::query::api_queries::get_faces(&lifted_brep)
            .unwrap()
            .into_iter()
            .find(|&f| {
                let rec = lifted_brep.face(f).unwrap();
                let s = rec.surface.as_ref().unwrap();
                let uv = mid(&rec.uv_domain);
                (s.evaluate_point(&k, uv).unwrap().z - 10.0).abs() < 1e-9
            })
            .unwrap();
        let dz = 1e-8;
        let uv_lifted = mid(&lifted_brep.face(lifted_top).unwrap().uv_domain);
        let orig_surf = lifted_brep
            .face(lifted_top)
            .unwrap()
            .surface
            .clone()
            .unwrap();
        let s_lifted = orig_surf.evaluate_point(&k, uv_lifted).unwrap();
        lifted_brep.face_mut(lifted_top).unwrap().surface = Some(lifted_plane(&orig_surf, dz));
        let b_lifted = point_face_gap_bound(
            &k,
            &lifted_brep,
            lifted_top,
            Point3::new(s_lifted.x, s_lifted.y, s_lifted.z + dz),
            uv_lifted,
        )
        .unwrap()
        .unwrap();
        assert!(
            b_lifted >= dz && b_lifted <= dz * 1.05,
            "lifted plane {b_lifted:e} vs {dz:e}"
        );
    }

    #[test]
    fn point_face_gap_bound_stays_sub_nanometre_far_from_origin() {
        let mut k = Kernel::default();
        let origin = Point3::new(100_000.0, -200_000.0, 50_000.0);
        let box_b = crate::primitive::api_primitives::create_box(
            &mut k, origin, 20_000.0, 20_000.0, 30_000.0,
        )
        .unwrap();
        let top_face = crate::query::api_queries::get_faces(&box_b)
            .unwrap()
            .into_iter()
            .find(|&f| {
                let rec = box_b.face(f).unwrap();
                let s = rec.surface.as_ref().unwrap();
                let uv = Point2::new(
                    0.5 * (rec.uv_domain.min().x + rec.uv_domain.max().x),
                    0.5 * (rec.uv_domain.min().y + rec.uv_domain.max().y),
                );
                (s.evaluate_point(&k, uv).unwrap().z - (origin.z + 30_000.0)).abs() < 1.0
            })
            .unwrap();
        let mut bs_brep = box_b;
        let s_bs = bs_brep
            .face(top_face)
            .unwrap()
            .surface
            .as_ref()
            .unwrap()
            .clone();
        let bs = as_b_spline(&k, &s_bs).unwrap().unwrap().into_owned();
        let bs_domain = bs.natural_uv_domain();
        {
            let f = bs_brep.face_mut(top_face).unwrap();
            f.surface = Some(Surface::from(bs));
            f.uv_domain = bs_domain;
        }
        let u0 = bs_domain.min().x;
        let u1 = bs_domain.max().x;
        let v0 = bs_domain.min().y;
        let v1 = bs_domain.max().y;
        for uv in [
            Point2::new(u0, v0),
            Point2::new(u0 + 0.37 * (u1 - u0), v0 + 0.61 * (v1 - v0)),
        ] {
            let pt = bs_brep
                .face(top_face)
                .unwrap()
                .surface
                .as_ref()
                .unwrap()
                .evaluate_point(&k, uv)
                .unwrap();
            let on_surf = point_face_gap_bound(&k, &bs_brep, top_face, pt, uv)
                .unwrap()
                .unwrap();
            assert!(
                on_surf < 1e-10,
                "far-from-origin on-surface bound too loose at {uv:?}: {on_surf:e}"
            );
            let lift = 1e-8;
            let lifted_pt = Point3::new(pt.x, pt.y, pt.z + lift);
            let actual_lift = lifted_pt.z - pt.z;
            let lifted = point_face_gap_bound(&k, &bs_brep, top_face, lifted_pt, uv)
                .unwrap()
                .unwrap();
            assert!(
                lifted >= actual_lift && lifted <= actual_lift * 1.05,
                "far-from-origin lifted bound at {uv:?}: {lifted:e} vs {actual_lift:e}"
            );
        }
    }

    #[test]
    fn full_turn_cone_bisection_windows_its_residual_to_visited_uv() {
        let mut k = Kernel::default();
        let center = Point3::new(120.0, 110.0, 125.0);
        let b =
            crate::primitive::api_primitives::create_cylinder(&mut k, center, 25.0, 7.0).unwrap();
        let cyl_face = crate::query::api_queries::get_faces(&b)
            .unwrap()
            .into_iter()
            .find(|&f| {
                matches!(
                    b.face(f).unwrap().surface.as_ref().map(Surface::kind),
                    Some(crate::surface::surface::SurfaceKind::Cone(_))
                )
            })
            .unwrap();
        let surface = b.face(cyl_face).unwrap().surface.clone().unwrap();
        // Along a ruling away from the seam (u = 1.0, i.e. 90 degrees around the turn),
        // the whole-cone net carries a seam snap residual elsewhere, while the visited UV
        // window around u = 1.0 has near-zero residual.
        let p0 = surface.evaluate_point(&k, Point2::new(1.0, 0.0)).unwrap();
        let p1 = surface.evaluate_point(&k, Point2::new(1.0, 7.0)).unwrap();
        let p_mid = surface.evaluate_point(&k, Point2::new(1.0, 3.5)).unwrap();
        let limit = 4.5e-4;
        let floor = 9.0e-6;
        // 1. Ruling line shifted slightly in tangent direction (~1.4e-4 off surface, within limit)
        let shifted = Point3::new(p0.x + 1.4e-4, p0.y, p0.z);
        let line = Line::create_line_segment(3, shifted, p1, None).unwrap();
        let range = [
            line.base.natural_interval().min(),
            line.base.natural_interval().max(),
        ];
        let gap =
            curve_face_gap_bound_within(&k, &b, cyl_face, &line.base, range, floor, [limit, limit])
                .unwrap()
                .unwrap();
        assert!(
            gap.is_finite() && gap <= limit,
            "shifted ruling gap={gap:e}"
        );

        // 2. Curved NURBS arc span centered at u = 1.0 (goes through full bisection, not
        // `ruled_line_gap_bound`), also staying away from the seam.
        let p_a = surface.evaluate_point(&k, Point2::new(0.999, 0.0)).unwrap();
        let p_b = surface.evaluate_point(&k, Point2::new(1.001, 7.0)).unwrap();
        let arc_like = BSplineCurve::from_nurb(
            NurbCurve::new(
                vec![
                    CPoint::new(p_a.x, p_a.y, p_a.z, NOW),
                    CPoint::new(p_mid.x, p_mid.y, p_mid.z, NOW),
                    CPoint::new(p_b.x, p_b.y, p_b.z, NOW),
                ],
                2,
                vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            )
            .unwrap(),
            3,
            false,
        );
        let arc_gap =
            curve_face_gap_bound_within(&k, &b, cyl_face, &arc_like, [0.0, 1.0], floor, [1.0, 1.0])
                .unwrap()
                .unwrap();
        assert!(arc_gap.is_finite() && arc_gap < 0.05, "arc gap={arc_gap:e}");
    }

    /// A bisection stopped open is not enclosed (#32004 review): the arch
    /// `z = h - c (x - 8)^2` (`c` 1e-9) over x 0..16 at y = 7, its top `h` a picometre under the
    /// tolerance 1e-6, above the plane sheet z = 0 (a degree-1 net over [0, 16] x [0, 10]). The
    /// bisection proves it within the tolerance. With the pieces stopped at the first ones
    /// ([`with_depth_cap`]), each still open with its second term (about 6e-11) above the
    /// picometre and no end value past the tolerance: `curve_surface_gap_bound_within` says not
    /// enclosed (`None`), the face bisection past the tolerance (infinite), as before.
    #[test]
    fn a_bisection_stopped_open_is_not_enclosed() {
        use crate::nurbs::b_spline_surface::BSplineSurface;
        use crate::surface::surface::Surface;
        let k = Kernel::default();
        let tol = 1e-6;
        let pw: Vec<Vec<CPoint>> = [0.0, 16.0]
            .iter()
            .map(|&x| {
                [0.0, 10.0]
                    .iter()
                    .map(|&y| CPoint::new(x, y, 0.0, 1.0))
                    .collect()
            })
            .collect();
        let knots = [0.0, 0.0, 1.0, 1.0];
        let sheet = Surface::from(
            BSplineSurface::from_data(1, 1, 1, 1, 3, 3, &pw, &knots, &knots).unwrap(),
        );
        let dom = sheet.natural_uv_domain_with_nurb(&k).unwrap();
        let (h, c) = (tol - 1e-12, 1e-9);
        let net = [
            CPoint::new(0.0, 7.0, h - 64.0 * c, 1.0),
            CPoint::new(8.0, 7.0, h + 64.0 * c, 1.0),
            CPoint::new(16.0, 7.0, h - 64.0 * c, 1.0),
        ];
        let arch =
            BSplineCurve::from_data(3, 2, 5, 2, &net, &[0.0, 0.0, 0.0, 1.0, 1.0, 1.0]).unwrap();
        let bound = |unenclosed: bool| {
            bisected_surface_gap_bound(
                &k,
                &sheet,
                &dom,
                &arch,
                [0.0, 1.0],
                1e-8,
                [tol, tol],
                &Cell::new(0),
                true,
                unenclosed,
            )
            .unwrap()
        };
        let proved = bound(true).unwrap();
        assert!(proved <= tol && proved >= h, "{proved:e}");
        assert_eq!(with_depth_cap(0, || bound(false)), Some(f64::INFINITY));
        assert_eq!(with_depth_cap(0, || bound(true)), None);
        let public = curve_surface_gap_bound_within(
            &k,
            &sheet,
            &dom,
            &arch,
            [0.0, 1.0],
            1e-8,
            [tol, tol],
            true,
        );
        assert!(public.unwrap().is_some_and(|g| g <= tol));
        let stopped = with_depth_cap(0, || {
            curve_surface_gap_bound_within(
                &k,
                &sheet,
                &dom,
                &arch,
                [0.0, 1.0],
                1e-8,
                [tol, tol],
                true,
            )
        });
        assert_eq!(stopped.unwrap(), None);
    }

    #[test]
    fn plane_affine_fast_path_certifies_lines_and_bsplines_and_falls_back_cleanly() {
        use crate::curve::line::BoundedLineOptions;
        use crate::geom::extent1d::Extent1d;
        use crate::geom::extent2d::Extent2d;
        use crate::math::{Point3, Vec2, Vec3};
        use crate::nurbs::b_spline_surface::BSplineSurface;
        use crate::surface::plane::Plane;

        let k = Kernel::default();
        let x_axis = Vec3::new(3.0, 4.0, 0.0).unitize().unwrap();
        let z_axis = Vec3::new(-4.0, 3.0, 5.0).unitize().unwrap();
        let y_axis = z_axis.cross(x_axis).unitize().unwrap();
        let uv_dom = Extent2d::from_bounds(-10.0, -10.0, 10.0, 10.0);
        let plane = Plane::new(
            Point3::new(1.5, -2.25, 3.75),
            x_axis,
            y_axis,
            Vec2::new(2.0, 3.0),
            &uv_dom,
        );
        let surf = Surface::from(plane.clone());

        let uv0 = Point2::new(-2.0, 1.5);
        let uv1 = Point2::new(4.5, -3.0);
        let p0 = plane.evaluate_point(uv0);
        let p1 = plane.evaluate_point(uv1);

        // 1. Exact on-plane 3D Line + 2D Line UV trim on [0, 1].
        let unit_dom = Extent1d::from_min_max(0.0, 1.0);
        let dp = p1 - p0;
        let duv = Vec3::new(uv1.x - uv0.x, uv1.y - uv0.y, 0.0);
        let c_line_unit = Line::bounded(
            p0,
            dp,
            &unit_dom,
            &BoundedLineOptions {
                scale: dp.length(),
                dim: 3,
                nurb: None,
                inside_out: false,
            },
        );
        let uv_line_same_range = Line::bounded(
            Point3::new(uv0.x, uv0.y, 0.0),
            duv,
            &unit_dom,
            &BoundedLineOptions {
                scale: duv.length(),
                dim: 2,
                nurb: None,
                inside_out: false,
            },
        );
        let b_line = plane_affine_line_trim_gap_bound(
            &surf,
            &Curve::from(c_line_unit.clone()),
            &uv_line_same_range,
            [0.0, 1.0],
            1e-6,
        )
        .unwrap();
        assert!(b_line < 1e-12, "exact on-plane lines bound = {b_line:e}");

        // 2. Inside-out 3D Line + inside-out 2D Line on a sub-interval.
        let c_rev = Line::bounded(
            p0,
            dp,
            &unit_dom,
            &BoundedLineOptions {
                scale: dp.length(),
                dim: 3,
                nurb: None,
                inside_out: true,
            },
        );
        let uv_rev = Line::bounded(
            Point3::new(uv0.x, uv0.y, 0.0),
            duv,
            &unit_dom,
            &BoundedLineOptions {
                scale: duv.length(),
                dim: 2,
                nurb: None,
                inside_out: true,
            },
        );
        let b_rev = plane_affine_line_trim_gap_bound(
            &surf,
            &Curve::from(c_rev),
            &uv_rev,
            [0.2, 0.85],
            1e-6,
        )
        .unwrap();
        assert!(b_rev < 1e-12, "inside_out sub-interval bound = {b_rev:e}");

        // 3. Degree-1 polynomial BSpline 3D curve + degree-1 BSpline UV trim (sub-interval),
        //    plus parity with `trim_image_gap_bound` on offset curves (`1e-7` and `1e-4`).
        let uv_bs = Curve::from(
            BSplineCurve::create_line_segment(
                2,
                Point3::new(uv0.x, uv0.y, 0.0),
                Point3::new(uv1.x, uv1.y, 0.0),
            )
            .unwrap(),
        );
        let bs_range = [0.15, 0.9];
        for shift in [0.0, 1e-7, 1e-4] {
            let off = z_axis * shift;
            let c_bs =
                Curve::from(BSplineCurve::create_line_segment(3, p0 + off, p1 + off).unwrap());
            let fast = plane_affine_trim_gap_bound(&surf, &c_bs, &uv_bs, bs_range, 1e-6).unwrap();
            let general = trim_image_gap_bound(&k, &surf, &c_bs, &uv_bs, bs_range, 1e-10)
                .unwrap()
                .unwrap();
            assert!(
                fast >= shift * (1.0 - 1e-12),
                "shift={shift:e}: fast bound {fast:e} must not underestimate true gap"
            );
            assert!(
                (fast - shift).abs() <= 1e-11_f64.max(1e-6 * shift),
                "shift={shift:e}: fast={fast:e} vs general={general:e}"
            );
            let within = trim_image_gap_bound_within(
                &k,
                &surf,
                &c_bs,
                &uv_bs,
                bs_range,
                1e-10,
                [1e-6, f64::INFINITY],
                None,
            )
            .unwrap()
            .unwrap();
            let same_p = trim_same_parameter_gap_bound_within(
                &k,
                &surf,
                &c_bs,
                &uv_bs,
                bs_range,
                1e-10,
                [1e-6, f64::INFINITY],
                None,
            )
            .unwrap()
            .unwrap();
            assert!(within >= shift * (1.0 - 1e-12));
            assert!(same_p >= shift * (1.0 - 1e-12));
            if shift <= 1e-7 {
                assert!(within <= 1e-6 && same_p <= 1e-6);
            } else {
                assert!(within > 1e-6 && same_p > 1e-6);
            }
        }

        // 4. Far-from-origin coordinates (`1e6`): centered exact-expansion refinement stays tight.
        let far_plane = Plane::new(
            Point3::new(1.2e6, -2.3e6, 3.4e6),
            x_axis,
            y_axis,
            Vec2::new(1.0, 1.0),
            &uv_dom,
        );
        let far_surf = Surface::from(far_plane.clone());
        let fp0 = far_plane.evaluate_point(uv0);
        let fp1 = far_plane.evaluate_point(uv1);
        let far_c = Curve::from(BSplineCurve::create_line_segment(3, fp0, fp1).unwrap());
        let far_bound =
            plane_affine_trim_gap_bound(&far_surf, &far_c, &uv_bs, [0.0, 1.0], 1e-12).unwrap();
        assert!(
            far_bound < 1e-8,
            "far-from-origin exact expansion bound should stay tight, got {far_bound:e}"
        );

        // 4b. Boundary edges lying right on `dom_min`/`dom_max` of a clamping plane:
        // `±w.eval_err` pokes ~1e-15 past the domain boundary, which clamping-overshoot
        // enclosure handles soundly without falling back (crucial for extruded side walls!).
        assert!(!plane.is_out_of_bounds_enabled());
        let b_uv0 = Point2::new(-10.0, -10.0);
        let b_uv1 = Point2::new(-10.0, 10.0);
        let bp0 = plane.evaluate_point(b_uv0);
        let bp1 = plane.evaluate_point(b_uv1);
        let b_dp = bp1 - bp0;
        let b_duv = Vec3::new(0.0, 20.0, 0.0);
        let c_boundary = Line::bounded(
            bp0,
            b_dp,
            &unit_dom,
            &BoundedLineOptions {
                scale: b_dp.length(),
                dim: 3,
                nurb: None,
                inside_out: false,
            },
        );
        let uv_boundary = Line::bounded(
            Point3::new(b_uv0.x, b_uv0.y, 0.0),
            b_duv,
            &unit_dom,
            &BoundedLineOptions {
                scale: b_duv.length(),
                dim: 2,
                nurb: None,
                inside_out: false,
            },
        );
        let b_edge = plane_affine_line_trim_gap_bound(
            &surf,
            &Curve::from(c_boundary.clone()),
            &uv_boundary,
            [0.0, 1.0],
            1e-6,
        )
        .unwrap();
        assert!(
            b_edge < 1e-11,
            "clamping plane boundary-edge bound should certify tightly, got {b_edge:e}"
        );
        // Tiny 1e-13 overshoot of a BSpline trim outside `dom_min` must enclose at least the
        // true clamped surface gap (`1e-13 * sx`).
        let tiny_out = 1.0e-11;
        let uv_tiny_out = Curve::from(
            BSplineCurve::create_line_segment(
                2,
                Point3::new(-10.0 - tiny_out, -10.0, 0.0),
                Point3::new(-10.0 - tiny_out, 10.0, 0.0),
            )
            .unwrap(),
        );
        let b_tiny = plane_affine_trim_gap_bound(
            &surf,
            &Curve::from(c_boundary),
            &uv_tiny_out,
            [0.0, 1.0],
            1e-6,
        )
        .unwrap();
        assert!(
            b_tiny >= tiny_out * 2.0 * (1.0 - 1e-6) && b_tiny < 1e-9,
            "tiny boundary overshoot bound = {b_tiny:e}"
        );

        // 5. Out-of-domain UV trim on a clamping plane MUST return None (fallback).
        let uv_out = Curve::from(
            BSplineCurve::create_line_segment(
                2,
                Point3::new(0.0, 0.0, 0.0),
                Point3::new(12.0, 0.0, 0.0),
            )
            .unwrap(),
        );
        assert_eq!(
            plane_affine_trim_gap_bound(
                &surf,
                &Curve::from(c_line_unit.clone()),
                &uv_out,
                [0.0, 1.0],
                1e-6
            ),
            None
        );

        // 6. Non-plane (bilinear BSplineSurface) and non-affine (degree-2 BSpline) MUST return None.
        let pw: Vec<Vec<CPoint>> = [0.0, 1.0]
            .iter()
            .map(|&u| {
                [0.0, 1.0]
                    .iter()
                    .map(|&v| CPoint::new(u, v, 0.0, 1.0))
                    .collect()
            })
            .collect();
        let knots = [0.0, 0.0, 1.0, 1.0];
        let bspline_surf = Surface::from(
            BSplineSurface::from_data(1, 1, 1, 1, 3, 3, &pw, &knots, &knots).unwrap(),
        );
        assert_eq!(
            plane_affine_trim_gap_bound(
                &bspline_surf,
                &Curve::from(c_line_unit),
                &uv_bs,
                [0.0, 1.0],
                1e-6
            ),
            None
        );
        let quad = Curve::from(
            BSplineCurve::from_data(
                3,
                2,
                5,
                2,
                &[
                    CPoint::new(p0.x, p0.y, p0.z, 1.0),
                    CPoint::new(
                        0.5 * (p0.x + p1.x) + y_axis.x,
                        0.5 * (p0.y + p1.y) + y_axis.y,
                        0.5 * (p0.z + p1.z) + y_axis.z,
                        1.0,
                    ),
                    CPoint::new(p1.x, p1.y, p1.z, 1.0),
                ],
                &[0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            )
            .unwrap(),
        );
        assert_eq!(
            plane_affine_trim_gap_bound(&surf, &quad, &uv_bs, [0.0, 1.0], 1e-6),
            None
        );

        // 7. Tiny knot span below `EFF_ZERO_SQ` (`basis_eval_into` rejects interior eval) must
        //    decline the affine shortcut rather than returning a finite certificate.
        let tiny_span = 1.0e-25;
        let tiny_3d = Curve::from(
            BSplineCurve::from_data(
                3,
                1,
                3,
                1,
                &[
                    CPoint::new(0.0, 0.0, 0.0, NOW),
                    CPoint::new(0.0, 1.0, 0.0, NOW),
                ],
                &[0.0, 0.0, tiny_span, tiny_span],
            )
            .unwrap(),
        );
        let tiny_uv = Curve::from(
            BSplineCurve::from_data(
                2,
                1,
                3,
                1,
                &[
                    CPoint::new(0.0, 0.0, crate::nurbs::math::NOZ, NOW),
                    CPoint::new(0.0, 1.0, crate::nurbs::math::NOZ, NOW),
                ],
                &[0.0, 0.0, tiny_span, tiny_span],
            )
            .unwrap(),
        );
        assert!(affine_curve_endpoints(&tiny_3d, [0.0, tiny_span], false).is_none());
        assert_eq!(
            analytic_affine_trim_gap_bound(&surf, &tiny_3d, &tiny_uv, [0.0, tiny_span], 1e-6),
            None
        );

        // 8. Interior B-spline evaluation rounding at large offset M must be enclosed by the
        //    affine plane certificate (must not understate the 2^-12 displacement at t = 0.1).
        let big_m = 1.5 * ((1_u64 << 40) as f64) + 2.0 / ((1_u64 << 12) as f64);
        let plane_big = Surface::from(Plane::new(
            Point3::new(-big_m, 0.0, 0.0),
            Vec3::X,
            Vec3::Y,
            Vec2::new(1.0, 1.0),
            &Extent2d::from_bounds(0.0, 0.0, 2.0 * big_m, 2.0),
        ));
        let uv_big = Curve::from(
            BSplineCurve::from_data(
                2,
                1,
                3,
                1,
                &[
                    CPoint::new(big_m, 0.0, crate::nurbs::math::NOZ, NOW),
                    CPoint::new(big_m, 1.0, crate::nurbs::math::NOZ, NOW),
                ],
                &[0.0, 0.0, 1.0, 1.0],
            )
            .unwrap(),
        );
        let c3d_unit = Curve::from(
            BSplineCurve::from_data(
                3,
                1,
                3,
                1,
                &[
                    CPoint::new(0.0, 0.0, 0.0, NOW),
                    CPoint::new(0.0, 1.0, 0.0, NOW),
                ],
                &[0.0, 0.0, 1.0, 1.0],
            )
            .unwrap(),
        );
        let bound_big =
            analytic_affine_trim_gap_bound(&plane_big, &c3d_unit, &uv_big, [0.0, 1.0], 1e-8)
                .unwrap();
        let eval_uv = uv_big.evaluate_point(&k, 0.1).unwrap();
        let eval_c = c3d_unit.evaluate_point(&k, 0.1).unwrap();
        let eval_s = plane_big
            .evaluate_point(&k, Point2::new(eval_uv.x, eval_uv.y))
            .unwrap();
        let actual_gap = eval_c.distance(eval_s);
        assert!(
            bound_big >= actual_gap && bound_big > 1e-8,
            "bound_big={bound_big:e} actual_gap={actual_gap:e}"
        );

        // 9. Opposite-sign cancellation on a degree-1 B-spline with A = 2^52 encloses interior
        //    rounding error.
        let big_a = (1_u64 << 52) as f64;
        let c_cancel = Curve::from(
            BSplineCurve::from_data(
                3,
                1,
                3,
                1,
                &[
                    CPoint::new(2.0, 0.0, -big_a, NOW),
                    CPoint::new(2.0, 0.0, big_a, NOW),
                ],
                &[0.0, 0.0, big_a, big_a],
            )
            .unwrap(),
        );
        let ep_cancel =
            affine_curve_endpoints(&c_cancel, [0.5 * big_a - 1.0, 0.5 * big_a + 1.0], false)
                .unwrap();
        let p_mid = c_cancel.evaluate_point(&k, 0.5 * big_a - 0.25).unwrap();
        let actual_z_err = (p_mid.z - (-0.5)).abs();
        assert!(
            ep_cancel.eval_err[2] >= actual_z_err,
            "eval_err_z={} actual_z_err={}",
            ep_cancel.eval_err[2],
            actual_z_err
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
