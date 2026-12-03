
    use super::*;
    use crate::math::det;
    use crate::topology::Edgeuse;

    fn lone() -> (Brep, EdgeuseId) {
        let mut b = Brep::new();
        let eu = b.add_edgeuse_record(Edgeuse::default()).unwrap();
        (b, eu)
    }

    /// A `sphere_no_pole` of radius 23.567 centred at `center` (built at the origin and moved
    /// there), each B-spline edge's tolerance set to 1e-5, with one trimmed use of each.
    fn sphere_edges(center: Point3) -> (Kernel, Brep, Vec<(EdgeId, EdgeuseId, Curve)>) {
        let mut k = Kernel::default();
        let mut b = crate::primitive::api_primitives::create_sphere_no_pole(&mut k, center, 23.567)
            .unwrap();
        let mut out = Vec::new();
        let edges: Vec<EdgeId> = b.edges().iter().map(|(e, _)| e).collect();
        for e in edges {
            let rec = b.edge(e).unwrap();
            if !matches!(
                rec.curve.as_ref().map(Curve::kind),
                Some(CurveKind::BSpline(_))
            ) {
                continue;
            }
            let Some((eu, trim)) = rec.edgeuses.iter().find_map(|&eu| {
                let t = b.edgeuse(eu).ok()?.uv_trim_curve.as_ref()?.clone();
                Some((eu, t))
            }) else {
                continue;
            };
            edge_set_tolerance(&mut b, e, 1e-5).unwrap();
            out.push((e, eu, trim));
        }
        (k, b, out)
    }

    /// gen1157's centre, about 8e8 from the origin.
    const FAR: Point3 = Point3::new(-423123980.82400393, -605023292.1569545, 445743038.3134029);

    /// #18166: at the origin a sphere's edges, given upstream's distance as 1 (so every
    /// enclosed bound below it is a lowering), are lowered below it.
    #[test]
    fn a_sphere_s_edges_are_lowered_to_their_bound() {
        let (k, mut b, edges) = sphere_edges(Point3::new(0.0, 0.0, 0.0));
        assert!(!edges.is_empty());
        for (_, eu, trim) in &edges {
            let raise = trim_raise_distance(&k, &mut b, *eu, trim, 1.0).unwrap();
            assert!(raise > 0.0 && raise < 1.0, "lowered, got {raise:e}");
        }
    }

    /// A file import's sampled trim raise makes the same edges keep upstream's distance, not be
    /// lowered to a proved bound: no trim is proved, and the proved raise is back afterwards.
    #[test]
    fn without_the_proof_a_sphere_s_edges_keep_upstream_s_raise() {
        let (mut k, mut b, edges) = sphere_edges(Point3::new(0.0, 0.0, 0.0));
        assert!(!edges.is_empty());
        k.with_sampled_trim_raise(|k| {
            for (_, eu, trim) in &edges {
                assert_eq!(trim_raise_distance(k, &mut b, *eu, trim, 1.0).unwrap(), 1.0);
            }
        });
        assert!(k.caches.prove_lazy_trim_raise);
    }

    /// #18166: a lowering must cover the evaluation's rounding where the edge lies. gen1157's
    /// proved bound `B = 7.392e-6`, lowered to `2 B`, covers it at the origin; 8e8 away the
    /// edge curves' evaluation rounding (`sqrt 3` times their point error bound there, about
    /// 4e-5) is more than `2 B` leaves over `B`. There [`trim_raise_distance`] keeps
    /// upstream's raise for an edge whose bound leaves the rounding uncovered, and lowers
    /// only where it is covered. The check is of the edge where the raise is made: gen1157
    /// itself is lowered at the origin, where it passes, and then moved 8e8 away, which this
    /// guard does not see (the move keeps the distance covered, #19910:
    /// [`cover_moved_trims`]).
    #[test]
    fn a_lowering_covers_the_evaluation_rounding_where_the_edge_lies() {
        let (b_proved, lowered) = (7.392e-6, 1.4784e-5);
        let (_, near, edges) = sphere_edges(Point3::new(0.0, 0.0, 0.0));
        assert!(!edges.is_empty());
        for (e, _, _) in &edges {
            assert!(lowered_covers_rounding(&near, *e, b_proved, lowered).unwrap());
        }
        let (k, mut far, far_edges) = sphere_edges(FAR);
        assert_eq!(far_edges.len(), edges.len());
        let mut kept = 0;
        for (e, eu, trim) in &far_edges {
            assert!(!lowered_covers_rounding(&far, *e, b_proved, lowered).unwrap());
            let raise = trim_raise_distance(&k, &mut far, *eu, trim, 1.0).unwrap();
            if raise == 1.0 {
                kept += 1;
            } else {
                // (a lowering far away: its tolerance covers the bound and the rounding)
                let tol = far.edge(*e).unwrap().tolerance;
                assert!(lowered_covers_rounding(&far, *e, raise, tol.max(2.0 * raise)).unwrap());
            }
        }
        assert!(kept > 0, "the rounding check keeps no far raise");
    }

    /// #19910: a rigid move after a tolerance was proved keeps it covering the trim. One
    /// edge of a sphere at the origin is lowered to `2 B0`, `B0` its trims' proved distance
    /// (what [`trim_raise_distance`]'s lowering leaves, below the build tolerance), then the
    /// body is turned by 0.3 rad about z and moved 8e8 away (gen1157's centre). The move
    /// rounds the control points of the edge curve and the sphere's net by up to about
    /// `eps * 8e8`, enclosed from the data before and after as `room` ([`moved_pair_room`]),
    /// which is above `2 B0`: the distance after the move is only proved within `‖A‖ B0 +
    /// room`, and [`cover_moved_trims`] raises the edge to cover it (at least `room`);
    /// without it the tolerance stays at `2 B0`, below `room`. The sphere's other edges, at
    /// their build tolerance, are left as they are.
    ///
    /// [`moved_pair_room`]: crate::query::curve_surface_gap::moved_pair_room
    #[test]
    fn a_rigid_move_keeps_a_proved_tolerance_covering_its_trims() {
        use crate::query::curve_surface_gap::{affine_linear_norm_upper, moved_pair_room};
        let (mut k, mut b, edges) = sphere_edges(Point3::new(0.0, 0.0, 0.0));
        let &(e, _, _) = edges.first().unwrap();
        // (the edge at the largest proved distance of its trims, the tightest proof)
        let mut b0 = 0.0_f64;
        let mut pairs = Vec::new();
        for &eu in &b.edge(e).unwrap().edgeuses {
            let Some(trim) = b.edgeuse(eu).unwrap().uv_trim_curve.as_ref() else {
                continue;
            };
            let bound = trim_deviation_bound(
                &k,
                &b,
                eu,
                trim,
                1e-5,
                [f64::NEG_INFINITY, f64::INFINITY],
                None,
            )
            .unwrap()
            .unwrap();
            b0 = b0.max(bound);
            let (_, surface) = trim_pair_surface(&b, eu).unwrap().unwrap();
            pairs.push((eu, trim.clone_for_evaluation().unwrap(), surface));
        }
        assert!(!pairs.is_empty() && b0 > 0.0);
        let lowered = 2.0 * b0;
        crate::topology::edge::set_tolerance(&mut b, e, lowered, false, true).unwrap();
        assert_eq!(b.edge(e).unwrap().tolerance, lowered);
        // (the other edges keep their build tolerance, far above their trims' distance plus
        // the move's rounding: the move leaves them as they are)
        let others: Vec<(EdgeId, f64)> = b
            .edges()
            .iter()
            .filter(|&(o, _)| o != e)
            .map(|(o, rec)| (o, rec.tolerance))
            .collect();
        let curve0 = b
            .edge(e)
            .unwrap()
            .curve
            .as_ref()
            .unwrap()
            .clone_for_evaluation()
            .unwrap();
        let (s, c) = (det::sin(0.3_f64), det::cos(0.3_f64));
        let placement = Axis2Placement::new(FAR, Vec3::new(c, s, 0.0), Vec3::new(-s, c, 0.0));
        crate::topology::brep::p5::transform(&mut k, &mut b, &placement, None, false).unwrap();
        let m = placement.matrix();
        let norm = affine_linear_norm_upper(m).unwrap();
        let rec = b.edge(e).unwrap();
        let range = [rec.interval.min(), rec.interval.max()];
        let curve1 = rec.curve.as_ref().unwrap().clone_for_evaluation().unwrap();
        let tol = rec.tolerance;
        let mut room = 0.0_f64;
        for (eu, trim0, surface0) in &pairs {
            let trim1 = b.edgeuse(*eu).unwrap().uv_trim_curve.as_ref().unwrap();
            let (_, surface1) = trim_pair_surface(&b, *eu).unwrap().unwrap();
            let r = moved_pair_room(
                &k,
                (surface0, &curve0, trim0),
                (&surface1, &curve1, trim1),
                range,
                m,
            )
            .unwrap()
            .unwrap();
            room = room.max(r);
        }
        assert!(
            norm >= 1.0 && room > lowered,
            "the rounding {room:e} is within {lowered:e}"
        );
        assert!(tol >= room, "edge {e:?}: {tol:e} below {room:e}");
        // (the raise is `‖A‖ B0' + room` for a bound `B0' <= 2 B0` of the trims before the
        // move, rounded up: one rounding of the interval product, one of the sum, and `4 eps` in
        // `up`, under `8 eps` relative with this bound's own two roundings; `16 eps` covers it)
        let most = (norm * lowered + room) * (1.0 + 16.0 * f64::EPSILON);
        assert!(tol <= most, "edge {e:?} raised past {most:e}: {tol:e}");
        for (o, before) in others {
            let after = b.edge(o).unwrap().tolerance;
            assert_eq!(
                after.to_bits(),
                before.to_bits(),
                "edge {o:?} moved to {after:e}"
            );
        }
    }

    /// #22467: a round-trip pure translation leaves covered edge tolerances bit-for-bit
    /// invariant across `Caches::clear()` and `memoize_curve_caches = false`, and reuses
    /// exact-input memo entries on repeated identical moves without re-bisecting.
    #[test]
    fn a_round_trip_translation_reuses_cached_trim_bounds() {
        let mut to_origin = Axis2Placement::IDENTITY;
        to_origin.translate(Vec3::new(-2000.3, 0.1, -0.2));
        assert!(is_identity_linear(to_origin.matrix()));
        let mut back = Axis2Placement::IDENTITY;
        back.translate(Vec3::new(2000.3, -0.1, 0.2));
        assert!(is_identity_linear(back.matrix()));

        let run = |clear_between: bool, memoize: bool| -> Vec<(EdgeId, f64)> {
            let (mut k, mut b, edges) = sphere_edges(Point3::new(2000.0, 0.0, 0.0));
            assert!(!edges.is_empty());
            k.memoize_curve_caches = memoize;
            k.caches.clear();
            crate::topology::brep::p5::transform(&mut k, &mut b, &to_origin, None, false).unwrap();
            if clear_between {
                k.caches.clear();
            }
            crate::topology::brep::p5::transform(&mut k, &mut b, &back, None, false).unwrap();
            b.edges()
                .iter()
                .map(|(e, rec)| (e, rec.tolerance))
                .collect()
        };

        let (_, base, _) = sphere_edges(Point3::new(2000.0, 0.0, 0.0));
        let before_tols: Vec<(EdgeId, f64)> = base
            .edges()
            .iter()
            .map(|(e, rec)| (e, rec.tolerance))
            .collect();
        let warm = run(false, true);
        let cleared = run(true, true);
        let uncached = run(false, false);

        assert_eq!(warm.len(), before_tols.len());
        for (((e, was), (e_w, w)), ((e_c, c), (e_u, u))) in before_tols
            .iter()
            .zip(&warm)
            .zip(cleared.iter().zip(&uncached))
        {
            assert_eq!(e, e_w);
            assert_eq!(e, e_c);
            assert_eq!(e, e_u);
            assert_eq!(
                w.to_bits(),
                was.to_bits(),
                "edge {e:?} tolerance shifted from {was:e} to {w:e}"
            );
            assert_eq!(
                w.to_bits(),
                c.to_bits(),
                "edge {e:?} tolerance changed after Caches::clear(): {w:e} vs {c:e}"
            );
            assert_eq!(
                w.to_bits(),
                u.to_bits(),
                "edge {e:?} tolerance changed with memoize_curve_caches = false: {w:e} vs {u:e}"
            );
        }

        // Running the exact same move twice on identical geometry reuses `TrimBoundMemo` with
        // zero additional move bisection pieces on the second pass.
        let (mut k, mut b1, _) = sphere_edges(Point3::new(2000.0, 0.0, 0.0));
        let (_, mut b2, _) = sphere_edges(Point3::new(2000.0, 0.0, 0.0));
        k.caches.clear();
        k.work_counters.reset();
        crate::topology::brep::p5::transform(&mut k, &mut b1, &to_origin, None, false).unwrap();
        let first_pieces = k.work_counters.move_trim_bisection_pieces();
        k.work_counters.reset();
        crate::topology::brep::p5::transform(&mut k, &mut b2, &to_origin, None, false).unwrap();
        let second_pieces = k.work_counters.move_trim_bisection_pieces();
        assert_eq!(
            second_pieces, 0,
            "second identical move evaluated {second_pieces} pieces (first: {first_pieces})"
        );
    }

    #[test]
    fn no_edge_is_an_error() {
        let (mut b, eu) = lone();
        let k = Kernel::default();
        assert!(create_uv_trim_curve(&k, &mut b, eu, false, None).is_err());
        assert!(evaluate_binormal(&k, &mut b, eu, 0.0, true, &BinormalOptions::default()).is_err());
        assert!(normalized_evaluate(&k, &mut b, eu, 0.5, false, false, true).is_err());
    }

    #[test]
    fn missing_curve_is_not_built_when_not_allowed() {
        let (mut b, eu) = lone();
        let k = Kernel::default();
        let r = get_or_create_uv_trim_curve(&k, &mut b, eu, false, false, false);
        // the mate lookup of an unlinked edge use fails like upstream's null dereference
        // or finds no curve; it never builds one
        if let Ok(r) = r {
            assert!(r.status.is_ok());
            assert_eq!(r.dist_to_surf, -1.0);
        }
    }

    /// The projected arc crosses the cylinder's 360-degree cut. Interpolating
    /// wrapped angles invents a curve across the opposite side of the cylinder.
    #[test]
    fn point_drop_interpolation_follows_an_arc_across_a_periodic_seam() {
        use crate::nurbs::b_spline_curve::p1::NurbCircleParam;
        use crate::primitive::api_primitives::{create_cylinder, create_cylinder_surface};

        let mut k = Kernel::default();
        let mut b = create_cylinder(&mut k, Vec3::ZERO, 5.0, 3.0).unwrap();
        let (eu, e) = b
            .edgeuses()
            .iter()
            .find_map(|(eu, u)| u.edge.map(|e| (eu, e)))
            .unwrap();
        let surface = Surface::from(create_cylinder_surface(&k, Vec3::ZERO, 5.0, 3.0).unwrap());
        let curve = Curve::from(
            BSplineCurve::create_circle_segment(
                3,
                &Axis2Placement::default(),
                5.0,
                -10.0,
                10.0,
                NurbCircleParam::Quadratic,
            )
            .unwrap(),
        );
        let interval = curve.natural_interval();
        let domain = surface.natural_uv_domain_with_nurb(&k).unwrap();
        let mut fail = DropCurveFail::default();
        let made = brute_force(
            &k, &mut b, eu, e, &surface, &domain, &curve, &interval, false, true, &mut fail,
        )
        .unwrap();
        let tolerance = b.edge(e).unwrap().tolerance;
        for i in 0..=400 {
            let t = interval.evaluate(f64::from(i) / 400.0);
            let uv = made.curve.evaluate_point(&k, t).unwrap();
            // Evaluate the periodic extension in the surface's own parameters.
            // The native evaluator clamps outside its active knot interval.
            let u = domain.u_interval();
            let wrapped_u = u.min() + (uv.x - u.min()).rem_euclid(u.length());
            let lifted = surface
                .evaluate_point(&k, Point2::new(wrapped_u, uv.y))
                .unwrap();
            let expected = curve.evaluate_point(&k, t).unwrap();
            assert!(
                lifted.distance(expected) <= tolerance,
                "at {t}: gap {}, tolerance {tolerance}",
                lifted.distance(expected)
            );
        }
    }

    /// A closed NURBS wall whose face box leaves out the stretch of the period an edge crosses
    /// (an import's face before its seams are completed): the point-drop trim still covers the
    /// whole edge, continuing across the seam, instead of the part inside the box.
    #[test]
    fn point_drop_over_a_face_box_narrower_than_the_edge_covers_the_whole_edge() {
        use crate::nurbs::b_spline_curve::p1::{KnotType, NurbCircleParam};
        use crate::nurbs::b_spline_surface::p1::{BSplineSurfaceForm, CanonicalSurfaceData};
        use crate::nurbs::b_spline_surface::BSplineSurface;
        use crate::primitive::api_primitives::create_cylinder;

        let mut k = Kernel::default();
        let mut b = create_cylinder(&mut k, Vec3::ZERO, 5.0, 3.0).unwrap();
        let (eu, e) = b
            .edgeuses()
            .iter()
            .find_map(|(eu, u)| u.edge.map(|e| (eu, e)))
            .unwrap();
        // The rational circle of radius 5 in u (a quarter turn per knot span), straight in v.
        let (r, w) = (5.0, std::f64::consts::FRAC_1_SQRT_2);
        let ring = [
            (r, 0.0, 1.0),
            (r, r, w),
            (0.0, r, 1.0),
            (-r, r, w),
            (-r, 0.0, 1.0),
            (-r, -r, w),
            (0.0, -r, 1.0),
            (r, -r, w),
            (r, 0.0, 1.0),
        ];
        let mut points = Vec::new();
        let mut weights = Vec::new();
        for (x, y, weight) in ring {
            for z in [0.0, 3.0] {
                points.push(Point3::new(x, y, z));
                weights.push(weight);
            }
        }
        let surface = Surface::from(
            BSplineSurface::create_canonical(&CanonicalSurfaceData {
                u_degree: 2,
                v_degree: 1,
                control_points: &points,
                form: BSplineSurfaceForm::Unspecified,
                u_multiplicities: &[3, 2, 2, 2, 3],
                v_multiplicities: &[2, 2],
                u_knots: &[0.0, 1.0, 2.0, 3.0, 4.0],
                v_knots: &[0.0, 3.0],
                knot_type: KnotType::Unspecified,
                weights: Some(&weights),
                uv_domain: None,
            })
            .unwrap(),
        );
        // The rim at v = 0 from 10 degrees before the seam to 10 degrees past it.
        let curve = Curve::from(
            BSplineCurve::create_circle_segment(
                3,
                &Axis2Placement::default(),
                5.0,
                -10.0,
                10.0,
                NurbCircleParam::Quadratic,
            )
            .unwrap(),
        );
        let interval = curve.natural_interval();
        let natural = surface.natural_uv_domain_with_nurb(&k).unwrap();
        // the box leaves out the first and the last tenth of the period, where the rim runs
        let narrow = crate::geom::extent2d::Extent2d::from_bounds(
            natural.u_min() + 0.1 * natural.x_length(),
            natural.v_min(),
            natural.u_max() - 0.1 * natural.x_length(),
            natural.v_max(),
        );
        let mut fail = DropCurveFail::default();
        let made = brute_force(
            &k, &mut b, eu, e, &surface, &narrow, &curve, &interval, false, true, &mut fail,
        )
        .unwrap();
        let span = made.curve.natural_interval();
        assert!(
            (span.min() - interval.min()).abs() < 1e-9
                && (span.max() - interval.max()).abs() < 1e-9,
            "the trim runs over [{}, {}], the edge over [{}, {}]",
            span.min(),
            span.max(),
            interval.min(),
            interval.max()
        );
        // and it is one lift: its ends are a fifth of a period apart, not a period or none
        let first = made.curve.evaluate_point(&k, interval.min()).unwrap();
        let last = made.curve.evaluate_point(&k, interval.max()).unwrap();
        assert!(
            (last.x - first.x - 4.0 * 20.0 / 360.0).abs() < 0.05,
            "the lift runs from u = {} to {}",
            first.x,
            last.x
        );
    }

    #[test]
    fn uv_trim_fix_survives_edge_zone_kernel() {
        use crate::nurbs::b_spline_curve::p1::NurbCircleParam;
        use crate::nurbs::b_spline_curve::BSplineCurve;

        {
            let k = Kernel::default();
            let uv = BSplineCurve::create_circle_segment(
                2,
                &Axis2Placement::default(),
                0.14,
                0.0,
                180.0,
                NurbCircleParam::Quadratic,
            )
            .unwrap();
            let domain = uv.natural_interval();
            let knot = uv.knots(None).unwrap().0[1];
            let original = Curve::from(uv);
            let mut b = Brep::new();
            let v0 = b.add_vertex(Vec3::ZERO).unwrap();
            let v1 = b.add_vertex(Vec3::X).unwrap();
            let edge = b.add_edge(v0, v1).unwrap();
            let this = b
                .add_edgeuse_record(Edgeuse {
                    edge: Some(edge),
                    ..Edgeuse::default()
                })
                .unwrap();
            let other = b
                .add_edgeuse_record(Edgeuse {
                    edge: Some(edge),
                    uv_trim_curve: Some(original.clone()),
                    ..Edgeuse::default()
                })
                .unwrap();
            b.edge_mut(edge).unwrap().edgeuses = vec![this, other];
            let mut ivl =
                Extent1d::from_min_max(knot - 3.5e-6 * domain.length(), domain.evaluate(0.9));
            trim_other_uv_curves(&k, &mut b, edge, this, &mut ivl).unwrap();
            let trimmed = b.edgeuse(other).unwrap().uv_trim_curve.as_ref().unwrap();
            let gap = (0..=64)
                .map(|i| {
                    let t = ivl.evaluate(f64::from(i) / 64.0);
                    let gap = (38.0
                        * (trimmed.evaluate_point(&k, t).unwrap()
                            - original.evaluate_point(&k, t).unwrap()))
                    .length();
                    assert!(gap.is_finite());
                    gap
                })
                .fold(0.0, f64::max);
            // the circle segment is rational: WR-575 keeps its short end span, and a UV
            // curve keeps it anyway (WR-441), so the trimmed curve is the original's sub-arc
            assert!(gap < 1e-12, "short UV end span was lost: gap {gap}");
        }
    }

    /// As [`uv_trim_fix_survives_edge_zone_kernel`] on a polynomial UV curve (weights
    /// 1), whose short end span upstream's cleanup removes: the edge-zone kernel the
    /// trim runs in keeps it (WR-441), so the curve does not move.
    #[test]
    fn uv_trim_fix_survives_edge_zone_kernel_on_a_polynomial_curve() {
        use crate::nurbs::b_spline_curve::BSplineCurve;
        use crate::nurbs::math::{CPoint, NOW};
        use crate::nurbs::nurbs_crv::allocate_nurb_curve;

        {
            let k = Kernel::default();
            let r = 0.14;
            let mut nurb = allocate_nurb_curve(4, 2, 7).unwrap();
            nurb.cpts_mut().copy_from_slice(&[
                CPoint::new(r, 0.0, 0.0, NOW),
                CPoint::new(r, r, 0.0, NOW),
                CPoint::new(0.0, r, 0.0, NOW),
                CPoint::new(-r, r, 0.0, NOW),
                CPoint::new(-r, 0.0, 0.0, NOW),
            ]);
            nurb.knots_mut()
                .copy_from_slice(&[0.0, 0.0, 0.0, 0.5, 0.5, 1.0, 1.0, 1.0]);
            let original = Curve::from(BSplineCurve::from_nurb(nurb, 2, false));
            let mut b = Brep::new();
            let v0 = b.add_vertex(Vec3::ZERO).unwrap();
            let v1 = b.add_vertex(Vec3::X).unwrap();
            let edge = b.add_edge(v0, v1).unwrap();
            let this = b
                .add_edgeuse_record(Edgeuse {
                    edge: Some(edge),
                    ..Edgeuse::default()
                })
                .unwrap();
            let other = b
                .add_edgeuse_record(Edgeuse {
                    edge: Some(edge),
                    uv_trim_curve: Some(original.clone()),
                    ..Edgeuse::default()
                })
                .unwrap();
            b.edge_mut(edge).unwrap().edgeuses = vec![this, other];
            let mut ivl = Extent1d::from_min_max(0.5 - 3.5e-6, 0.9);
            trim_other_uv_curves(&k, &mut b, edge, this, &mut ivl).unwrap();
            let trimmed = b.edgeuse(other).unwrap().uv_trim_curve.as_ref().unwrap();
            let gap = (0..=64)
                .map(|i| {
                    let t = ivl.evaluate(f64::from(i) / 64.0);
                    (trimmed.evaluate_point(&k, t).unwrap()
                        - original.evaluate_point(&k, t).unwrap())
                    .length()
                })
                .fold(0.0, f64::max);
            assert!(gap < 1e-12, "short UV end span was lost: gap {gap}");
        }
    }

    /// WR-543 (tangency-labs/solidcore#1383; the fork's tangency-labs/smlib@e36feb1):
    /// of three drop pieces, two that meet end to end (edge parameters [0, 0.4] and
    /// [0.4, 1], the same (u, v) where they meet) are joined on their own parameters and
    /// kept; a shorter piece apart from them is dropped.
    #[test]
    fn longest_drop_run_joins_the_pieces_that_meet() {
        use crate::math::Vec3;
        use crate::nurbs::crv_basic::Curve as NlCurve;
        use crate::nurbs::math::{CPoint, NOW};

        let piece = |t0: f64, t1: f64, a: [f64; 2], b: [f64; 2]| {
            let pts = vec![
                CPoint::new(a[0], a[1], 0.0, NOW),
                CPoint::new(b[0], b[1], 0.0, NOW),
            ];
            let nl = NlCurve::new(pts, 1, vec![t0, t0, t1, t1]).unwrap();
            Curve::from(BSplineCurve::from_nurb(nl, 2, false))
        };
        let k = Kernel::default();
        let plane = Surface::from(
            crate::primitive::api_primitives::create_plane_surface(
                Vec3::new(0.0, 0.0, 0.0),
                1.0,
                1.0,
            )
            .unwrap(),
        );
        let mut pieces = vec![
            piece(0.4, 1.0, [0.4, 0.0], [1.0, 0.0]),
            piece(-0.5, -0.3, [0.5, 0.5], [0.6, 0.5]),
            piece(0.0, 0.4, [0.0, 0.0], [0.4, 0.0]),
        ];
        longest_drop_run(&k, &plane, 1e-6, &mut pieces).unwrap();
        assert_eq!(pieces.len(), 1);
        let run = &pieces[0];
        let ivl = run.natural_interval();
        assert!(
            are_same(ivl.min(), 0.0) && are_same(ivl.max(), 1.0),
            "{ivl:?}"
        );
        let p = run.evaluate_point(&k, 0.4).unwrap();
        assert!((p.x - 0.4).abs() < 1e-12 && p.y.abs() < 1e-12, "{p:?}");
    }

    /// Two drop pieces on consecutive edge parameters whose ends are 0.54 apart in UV, the
    /// pair `remove_topo_edges_mouse_two_struts` drops at its edge's zone tolerance 3.63.
    /// The drop's UV tolerances (3.63 over one plus the plane's speeds, about 1.8) pass the
    /// gap; the join's own end test (`1000 sqrt(eps) (1 + 28.56) = 0.0296`) does not. They
    /// are no run: the longer piece is kept on its own, where joining them failed with
    /// `segments not end to end`.
    #[test]
    fn longest_drop_run_does_not_join_pieces_the_join_refuses() {
        use crate::math::Vec3;
        use crate::nurbs::crv_basic::Curve as NlCurve;
        use crate::nurbs::math::{CPoint, NOW};

        let piece = |t0: f64, t1: f64, a: [f64; 2], b: [f64; 2]| {
            let pts = vec![
                CPoint::new(a[0], a[1], 0.0, NOW),
                CPoint::new(b[0], b[1], 0.0, NOW),
            ];
            let nl = NlCurve::new(pts, 1, vec![t0, t0, t1, t1]).unwrap();
            Curve::from(BSplineCurve::from_nurb(nl, 2, false))
        };
        let k = Kernel::default();
        let plane = Surface::from(
            crate::primitive::api_primitives::create_plane_surface(
                Vec3::new(0.0, 0.0, 0.0),
                1.0,
                1.0,
            )
            .unwrap(),
        );
        let (a_end, b_start) = (
            [28.560_706_814_852_54, 2.175_278_413_029_963],
            [28.465_894_268_602_494, 1.641_316_435_609_047_7],
        );
        // the gap passes the drop's UV tolerances and fails the join's end test
        let gap = Vec3::new(a_end[0] - b_start[0], a_end[1] - b_start[1], 0.0).length();
        assert!(gap > 0.5 && gap < 3.63 / 2.0, "{gap}");
        assert!(!BSplineCurve::ends_meet_for_join(
            Vec3::new(a_end[0], a_end[1], 0.0),
            Vec3::new(b_start[0], b_start[1], 0.0)
        ));
        let mut pieces = vec![
            piece(
                0.0,
                0.847_722_980_184_200_7,
                [28.560_706_814_852_54, 0.0],
                a_end,
            ),
            piece(
                0.847_722_980_184_200_7,
                26.992_802_825_478_737,
                b_start,
                [0.651_850_362_241_519_7, 1.726_906_332_096_931],
            ),
        ];
        longest_drop_run(&k, &plane, 3.630_206_397_575_422_6, &mut pieces).unwrap();
        assert_eq!(pieces.len(), 1);
        let ivl = pieces[0].natural_interval();
        assert!(
            are_same(ivl.min(), 0.847_722_980_184_200_7)
                && are_same(ivl.max(), 26.992_802_825_478_737),
            "the longer piece is kept: {ivl:?}"
        );
    }

    /// A 1 x 2 x 3 box, one of its line edges with a trim moved `d` off it in UV, square to
    /// the trim and toward the middle of its plane's parameter box (a trim off the box is
    /// not bounded): the box, the edge and the edge use whose trim moved.
    fn box_with_moved_trim(d: f64) -> (Kernel, Brep, EdgeId, EdgeuseId) {
        moved_trim_box([1.0, 2.0, 3.0], d, 0).unwrap()
    }

    /// [`box_with_moved_trim`] for a box of sides `dims`, the trim moved the `n`-th of the
    /// held trims of the edges with two or more (in edge order, then use order); `None` past
    /// the last.
    fn moved_trim_box(
        dims: [f64; 3],
        d: f64,
        n: usize,
    ) -> Option<(Kernel, Brep, EdgeId, EdgeuseId)> {
        use crate::nurbs::b_spline_curve::BSplineCurve;
        use crate::nurbs::crv_basic::Curve as NlCurve;
        use crate::nurbs::math::{CPoint, NOW, NOZ};
        let mut k = Kernel::default();
        let mut b = crate::primitive::api_primitives::create_box(
            &mut k,
            Point3::new(0.0, 0.0, 0.0),
            dims[0],
            dims[1],
            dims[2],
        )
        .unwrap();
        let (e, x) = b
            .edge_list()
            .iter()
            .flat_map(|&e| {
                let uses = &b.edge(e).unwrap().edgeuses;
                let trimmed: Vec<EdgeuseId> = uses
                    .iter()
                    .copied()
                    .filter(|&x| b.edgeuse(x).unwrap().uv_trim_curve.is_some())
                    .collect();
                let held = if trimmed.len() >= 2 {
                    trimmed
                } else {
                    Vec::new()
                };
                held.into_iter().map(move |x| (e, x))
            })
            .nth(n)?;
        let iv = b.edge(e).unwrap().interval;
        let [a, z] = [iv.min(), iv.max()].map(|t| {
            let trim = b.edgeuse(x).unwrap().uv_trim_curve.as_ref().unwrap();
            trim.evaluate_point(&k, t).unwrap()
        });
        let f = crate::topology::edgeuse::p1::face(&b, x).unwrap().unwrap();
        let bx = b
            .face(f)
            .unwrap()
            .surface
            .as_ref()
            .unwrap()
            .natural_uv_domain_if_built();
        let (mx, my) = (0.5 * (bx.min.x + bx.max.x), 0.5 * (bx.min.y + bx.max.y));
        let (nx, ny) = (a.y - z.y, z.x - a.x);
        let len = (nx * nx + ny * ny).sqrt();
        let toward = if (mx - a.x) * nx + (my - a.y) * ny >= 0.0 {
            1.0
        } else {
            -1.0
        };
        let (dx, dy) = (toward * d * nx / len, toward * d * ny / len);
        let pw = vec![
            CPoint::new(a.x + dx, a.y + dy, NOZ, NOW),
            CPoint::new(z.x + dx, z.y + dy, NOZ, NOW),
        ];
        let nl = NlCurve::new(pw, 1, vec![iv.min(), iv.min(), iv.max(), iv.max()]).unwrap();
        b.edgeuse_mut(x).unwrap().uv_trim_curve =
            Some(Curve::from(BSplineCurve::from_nurb(nl, 2, false)));
        Some((k, b, e, x))
    }

    /// #20373 review: a joined edge's trim cover ([`cover_joined_edge_trims`]) keeps a raise
    /// only where the raised tube and vertex balls are proved clear of topology they do not
    /// bound. On a 1 x 2 x 3 box an edge whose trim moved `1e-4` is raised to its bound (the
    /// tube is `1` and more from every face and edge it does not bound). On a box `5e-5` thick
    /// the same raise would reach the face across the thickness: an edge whose trim moved
    /// `1e-4` in a wide face, with a bound above its tolerance, keeps the tolerances it came
    /// with, and so do its vertices.
    #[test]
    fn a_joined_trim_raise_whose_tube_would_reach_is_withheld() {
        let (k, mut b, e, x) = box_with_moved_trim(1e-4);
        let before = b.edge(e).unwrap().tolerance;
        let trim = b.edgeuse(x).unwrap().uv_trim_curve.clone().unwrap();
        let bound = raised_trim_bound(&k, &b, x, &trim, before, true)
            .unwrap()
            .unwrap();
        assert!(bound > before, "{bound:e} over {before:e}");
        cover_joined_edge_trims(&k, &mut b, e).unwrap();
        assert!(b.edge(e).unwrap().tolerance >= bound, "a clear raise kept");
        let mut withheld = 0;
        for n in 0.. {
            let Some((k, mut b, e, x)) = moved_trim_box([1.0, 2.0, 5e-5], 1e-4, n) else {
                break;
            };
            let before = b.edge(e).unwrap().tolerance;
            let trim = b.edgeuse(x).unwrap().uv_trim_curve.clone().unwrap();
            let Some(bound) = raised_trim_bound(&k, &b, x, &trim, before, true).unwrap() else {
                continue;
            };
            if !(bound > before && within_edge_tolerance_limit(&b, bound)) {
                continue;
            }
            let (v0, v1) = crate::topology::edge::start_end_vertices(&b, e).unwrap();
            let ends: Vec<_> = [v0, v1].into_iter().flatten().collect();
            let held: Vec<f64> = ends
                .iter()
                .map(|&v| b.vertex(v).unwrap().tolerance)
                .collect();
            // (the same box raised to the bound: its tube reaches)
            let (_, mut probe, _, _) = moved_trim_box([1.0, 2.0, 5e-5], 1e-4, n).unwrap();
            crate::topology::edge::set_tolerance(&mut probe, e, bound, true, true).unwrap();
            if !crate::topology::brep::validation::edge_tube_reaches(&k, &mut probe, e).unwrap() {
                continue;
            }
            cover_joined_edge_trims(&k, &mut b, e).unwrap();
            assert_eq!(b.edge(e).unwrap().tolerance, before, "edge {}", e.index());
            for (&v, &t) in ends.iter().zip(&held) {
                assert_eq!(b.vertex(v).unwrap().tolerance, t);
            }
            withheld += 1;
        }
        assert!(withheld >= 1, "no raise that would reach");
    }

    /// #20373 review r4: an error once a joined edge may be raised returns with the edge's
    /// and its vertices' old tolerances put back, so no raise stays without its reach proof.
    /// The box edge whose trim moved `1e-4` (a raise that is kept when nothing fails) is run
    /// cancelled at 24 polls spread over those the whole cover makes and at its last two:
    /// each cancelled run returns `Cancelled` with every tolerance as it came (without the
    /// restore, the run cancelled at poll 1401 of 4199 keeps a raise).
    #[test]
    fn a_joined_trim_raise_cut_short_by_an_error_is_put_back() {
        use crate::kernel::CancelToken;
        let state = |b: &Brep, e: EdgeId| {
            let (v0, v1) = crate::topology::edge::start_end_vertices(b, e).unwrap();
            let mut t = vec![b.edge(e).unwrap().tolerance];
            for v in [v0, v1].into_iter().flatten() {
                t.push(b.vertex(v).unwrap().tolerance);
            }
            t
        };
        // (the polls made, and for a run that failed: whether it was `Cancelled`, whether
        // every tolerance is back)
        let run = |n: u64| {
            let (mut k, mut b, e, _) = box_with_moved_trim(1e-4);
            let before = state(&b, e);
            let token = CancelToken::after_polls(n);
            k.set_cancel_token(token.clone());
            let r = cover_joined_edge_trims(&k, &mut b, e);
            k.clear_cancel_token();
            let made = token.polls().unwrap();
            match r {
                Ok(()) => (made, None, state(&b, e) != before),
                Err(err) => (
                    made,
                    Some((err.is_cancelled(), state(&b, e) == before)),
                    false,
                ),
            }
        };
        let (all, failed, raised) = run(u64::MAX);
        assert!(failed.is_none() && raised, "uncancelled, the raise is kept");
        assert!(all > 1, "the cover polls its kernel {all} times");
        // (24 polls spread over the run, and its last two: cancelled in the reach proofs,
        // after the raise)
        let step = usize::try_from(all.div_ceil(24)).unwrap().max(1);
        for n in (1..=all).step_by(step).chain([all - 1, all]) {
            let (_, r, _) = run(n);
            assert_eq!(r, Some((true, true)), "cancelled at poll {n} of {all}");
        }
    }

    /// #20373: a settle round ([`cover_raised_trims`] without `within`) takes a trim's bound
    /// only up to [`SETTLE_RISE`] above the edge's tolerance. A box edge with a trim moved
    /// `1e-4` off it, at a tolerance 1 % under the trim's bound, is left as it is by a settle
    /// round (and raised over the bound by a first round, which takes bounds uncapped); at
    /// a tolerance a thousandth under the bound it is raised to the bound.
    #[test]
    fn a_settle_round_refuses_a_bound_past_its_cap() {
        let (k, mut b, e, x) = box_with_moved_trim(1e-4);
        let trim = b.edgeuse(x).unwrap().uv_trim_curve.clone().unwrap();
        let bound = |b: &Brep, t: f64| {
            raised_trim_bound(&k, b, x, &trim, t, false)
                .unwrap()
                .unwrap()
        };
        let cap = |t: f64| t * (1.0 + SETTLE_RISE) * (1.0 + 4.0 * f64::EPSILON);
        let far = bound(&b, 1e-5) / 1.01;
        b.edge_mut(e).unwrap().tolerance = far;
        let over = bound(&b, far);
        assert!(over > cap(far), "{over:e} past the cap at {far:e}");
        cover_raised_trims(&k, &mut b, e, false).unwrap();
        assert_eq!(b.edge(e).unwrap().tolerance, far, "refused");
        cover_raised_trims(&k, &mut b, e, true).unwrap();
        assert!(
            b.edge(e).unwrap().tolerance >= over,
            "a first round takes it"
        );
        let near = over / (1.0 + 1e-3);
        b.edge_mut(e).unwrap().tolerance = near;
        let within = bound(&b, near);
        assert!(
            within > near && within <= cap(near),
            "{within:e} under the cap at {near:e}"
        );
        cover_raised_trims(&k, &mut b, e, false).unwrap();
        assert_eq!(b.edge(e).unwrap().tolerance, within, "taken");
    }

    /// #20373: a settle round's bound of a stitched round profile's circle trim is the
    /// structured bound, taken at once ([`structured_trim_deviation_bound`]), not the
    /// bisection's: the bound [`raised_trim_bound`] gives without `within` is that structured
    /// bound bit for bit, which the bisection's full bound at the same fit is not.
    #[test]
    fn a_settle_round_takes_a_circle_trims_structured_bound_at_once() {
        use crate::curve::arc::ArcDefinition;
        use crate::curve::ellipse::Ellipse;
        use crate::curve::path::{PathTolerances, Segment};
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
        let mut seen = 0;
        for (e, rec) in b.edges().iter() {
            if !matches!(
                rec.curve.as_ref().map(Curve::kind),
                Some(CurveKind::Ellipse(_))
            ) {
                continue;
            }
            for &x in &rec.edgeuses {
                let Some(trim) = b.edgeuse(x).unwrap().uv_trim_curve.as_ref() else {
                    continue;
                };
                if matches!(trim.kind(), CurveKind::Line(_)) {
                    continue;
                }
                let t = b.edge(e).unwrap().tolerance;
                let at_once = structured_trim_deviation_bound(&k, &b, x, trim)
                    .unwrap()
                    .unwrap();
                assert!(at_once <= t, "{at_once:e} within {t:e}");
                let full = trim_deviation_bound(&k, &b, x, trim, t, [0.0, f64::INFINITY], None)
                    .unwrap()
                    .unwrap();
                assert_ne!(full.to_bits(), at_once.to_bits(), "the bisection's differs");
                let settled = raised_trim_bound(&k, &b, x, trim, t, false)
                    .unwrap()
                    .unwrap();
                assert_eq!(settled.to_bits(), at_once.to_bits(), "{settled:e} at once");
                seen += 1;
            }
        }
        assert!(seen >= 1, "a circle trim that is not a UV line");
    }

    /// #20158: repeated `fit_tolerance` calls on an edge with uncached edge/face gaps (including
    /// a swept B-spline face carrying a `KeptDefinition`) calculate `calc_max_edge_face_gap`
    /// once per distinct face via `Kernel::caches.fit_gap_memo`, leave every edgeuse's
    /// `max_edge_face_gap` and the B-rep's write stamps untouched, respect `Caches::clear` and
    /// `memoize_curve_caches = false`, and return the exact same fit bit for bit.
    #[test]
    fn fit_tolerance_memoizes_uncached_gaps_including_defined_spline_faces() {
        use crate::curve::line::Line;
        use crate::curve::path::{PathTolerances, Segment};
        use crate::nurbs::math::CPoint;
        use crate::surface::procedural_sweep::ProceduralSweep;
        use crate::surface::surface::SurfaceKind;
        use crate::sweep::segments::sweep_along_segments;
        use crate::topology::edgeuse::p1 as eu1;

        let mut k = Kernel::default();
        // Closed profile with a curved cubic B-spline edge so the sweep produces a BSpline
        // wall face carrying a `KeptDefinition::Sweep` (where `Surface::content` is `None`
        // while `Surface::eval_content` still digests the evaluation net).
        let spline = Curve::from(
            BSplineCurve::create_canonical(&CanonicalData {
                dim: 3,
                degree: 3,
                control_points: &[
                    Point3::new(0.0, 0.0, 0.0),
                    Point3::new(0.0, 3.0, 1.5),
                    Point3::new(0.0, 7.0, 1.5),
                    Point3::new(0.0, 10.0, 0.0),
                ],
                form: BSplineCurveForm::Unspecified,
                knot_multiplicities: &[4, 4],
                knots: &[0.0, 1.0],
                knot_type: KnotType::Unspecified,
                weights: None,
                trim: None,
            })
            .unwrap(),
        );
        let profile = vec![
            spline,
            Curve::from(Line::from_points(
                Point3::new(0.0, 10.0, 0.0),
                Point3::new(0.0, 10.0, -5.0),
                3,
            )),
            Curve::from(Line::from_points(
                Point3::new(0.0, 10.0, -5.0),
                Point3::new(0.0, 0.0, -5.0),
                3,
            )),
            Curve::from(Line::from_points(
                Point3::new(0.0, 0.0, -5.0),
                Point3::new(0.0, 0.0, 0.0),
                3,
            )),
        ];
        let path = [Segment::Line {
            start: Point3::ZERO,
            end: Point3::new(20.0, 0.0, 0.0),
        }];
        let tol = PathTolerances {
            gap: 1e-9,
            turn: 1e-12,
            length: 1e-12,
            closed: 1e-6,
        };
        let (mut b, _) = sweep_along_segments(&mut k, &profile, &path, true, &tol).unwrap();

        // Find the curved extruded spline wall face (verifying `SurfOfExtrusion` itself gets
        // an `eval_content` digest), then replace its surface with its NURBS net carrying a
        // `KeptDefinition::Sweep` so `Surface::content` returns `None` while
        // `Surface::eval_content` still digests the evaluation net.
        let bs_face = b
            .face_list()
            .iter()
            .copied()
            .find(|&f| {
                matches!(
                    b.face(f).unwrap().surface.as_ref().map(Surface::kind),
                    Some(SurfaceKind::SurfOfExtrusion(_) | SurfaceKind::BSpline(_))
                )
            })
            .expect("swept spline solid should have a curved wall face");
        {
            let orig = b.face(bs_face).unwrap().surface.as_ref().unwrap();
            assert!(
                orig.eval_content(&mut Digest::new()).is_some(),
                "SurfOfExtrusion / BSpline wall should have an eval_content digest"
            );
            let owner = orig.owner();
            let owner_tol = orig.owner_zone_tol_3d();
            let nurb = match orig.kind() {
                SurfaceKind::SurfOfExtrusion(_) => {
                    orig.extrusion_base_with_nurb(&k).unwrap().into_owned()
                }
                SurfaceKind::BSpline(s) => s.clone_exact(),
                _ => unreachable!(),
            };
            let line_crv = |a: [f64; 3], c: [f64; 3]| {
                let pw = [
                    CPoint::new(a[0], a[1], a[2], 1.0),
                    CPoint::new(c[0], c[1], c[2], 1.0),
                ];
                BSplineCurve::from_data(3, 1, 3, 1, &pw, &[0.0, 0.0, 1.0, 1.0]).unwrap()
            };
            let (sweep_def, _) = ProceduralSweep::create_path_exact(
                &line_crv([0.0, 0.0, 0.0], [0.0, 10.0, 0.0]),
                &line_crv([0.0, 0.0, 0.0], [20.0, 0.0, 0.0]),
                Vec3::Y,
            )
            .unwrap();
            let mut defined = Surface::from(nurb);
            defined.set_owner(owner);
            defined.set_owner_zone_tol_3d(owner_tol);
            defined.set_sweep_definition(sweep_def);
            assert!(defined.procedural_definition().is_some());
            assert!(defined.content(&mut Digest::new()).is_none());
            assert!(defined.eval_content(&mut Digest::new()).is_some());
            b.face_mut(bs_face).unwrap().surface = Some(defined);
        }

        let e = b
            .edge_list()
            .iter()
            .copied()
            .find(|&e| {
                crate::topology::edge::faces(&b, e, None)
                    .unwrap()
                    .contains(&bs_face)
            })
            .expect("BSpline wall face should have a bounding edge");
        let eus = b.edge(e).unwrap().edgeuses.clone();
        let distinct_faces: std::collections::BTreeSet<_> = eus
            .iter()
            .filter_map(|&eu| eu1::face(&b, eu).unwrap())
            .collect();
        let expected_faces = u64::try_from(distinct_faces.len()).unwrap();
        assert!(expected_faces >= 2, "edge should bound two faces");

        // Raise edge tolerance above baseline and clear edgeuse gap caches so `fit_tolerance`
        // must measure the uncached edge/face gaps.
        b.edge_mut(e).unwrap().tolerance = 1e-3;
        for &eu in &eus {
            b.edgeuse_mut(eu).unwrap().max_edge_face_gap.reset();
        }
        let stamps_before = b.write_stamps();

        k.caches.clear();
        k.work_counters.reset();
        let first = fit_tolerance(&k, &mut b, e).unwrap();
        assert_eq!(k.work_counters.fit_gap_calcs(), expected_faces);
        assert_eq!(
            k.caches
                .fit_gap_memo
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .len(),
            distinct_faces.len()
        );
        for _ in 0..4 {
            let again = fit_tolerance(&k, &mut b, e).unwrap();
            assert_eq!(again.to_bits(), first.to_bits());
        }
        assert_eq!(
            k.work_counters.fit_gap_calcs(),
            expected_faces,
            "repeated calls must hit the content-keyed memo"
        );
        for &eu in &eus {
            assert!(
                !eu1::is_max_edge_face_gap_init(&b, eu).unwrap(),
                "edgeuse gap cache must stay untouched"
            );
        }
        assert_eq!(
            b.write_stamps(),
            stamps_before,
            "fit_tolerance must not mutate the B-rep"
        );

        // Clearing kernel caches forces recomputation with the exact same answer.
        k.caches.clear();
        let after_clear = fit_tolerance(&k, &mut b, e).unwrap();
        assert_eq!(after_clear.to_bits(), first.to_bits());
        assert_eq!(k.work_counters.fit_gap_calcs(), 2 * expected_faces);

        // Disabling `memoize_curve_caches` bypasses the memo and produces identical bits.
        let k_off = Kernel {
            memoize_curve_caches: false,
            ..Default::default()
        };
        for _ in 0..5 {
            let uncached = fit_tolerance(&k_off, &mut b, e).unwrap();
            assert_eq!(uncached.to_bits(), first.to_bits());
        }
        assert_eq!(k_off.work_counters.fit_gap_calcs(), 5 * expected_faces);
        assert_eq!(
            k_off
                .caches
                .fit_gap_memo
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .len(),
            0
        );
    }

    /// #20158: mutating an edge's interval, curve, scale, or adjacent surface owner tolerance
    /// without clearing `Edgeuse::max_edge_face_gap` changes the content key and recomputes a
    /// fresh gap instead of returning a stale cached entry.
    #[test]
    fn fit_tolerance_memo_invalidates_on_interval_curve_scale_and_owner_edits() {
        use crate::topology::edgeuse::p1 as eu1;

        let (mut k, mut b, e, _) = box_with_moved_trim(1e-4);
        let k_off = Kernel {
            memoize_curve_caches: false,
            ..Default::default()
        };

        let eus = b.edge(e).unwrap().edgeuses.clone();
        let faces: Vec<FaceId> = eus
            .iter()
            .filter_map(|&eu| eu1::face(&b, eu).unwrap())
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect();
        assert_eq!(faces.len(), 2);

        let half_def = 0.5 * k.tolerances.zone_tol_3d;
        let raised_tol = zone_tol3d(&k, gap_gain(&k) * 3e-4 - half_def);
        b.edge_mut(e).unwrap().tolerance = raised_tol;
        for &eu in &eus {
            b.edgeuse_mut(eu).unwrap().max_edge_face_gap.reset();
        }
        k.caches.clear();
        k.work_counters.reset();

        // Warm the memo, then confirm a hit.
        let base_fit = fit_tolerance(&k, &mut b, e).unwrap();
        assert_eq!(k.work_counters.fit_gap_calcs(), 2);
        assert_eq!(
            fit_tolerance(&k, &mut b, e).unwrap().to_bits(),
            base_fit.to_bits()
        );
        assert_eq!(k.work_counters.fit_gap_calcs(), 2);

        // 1. Mutating edge interval directly (as `edge::set_interval` does).
        let ivl = b.edge(e).unwrap().interval;
        b.edge_mut(e).unwrap().interval =
            Extent1d::from_raw(ivl.min(), ivl.min() + 0.5 * (ivl.max() - ivl.min()));
        let fit_ivl = fit_tolerance(&k, &mut b, e).unwrap();
        assert_eq!(k.work_counters.fit_gap_calcs(), 4);
        assert_eq!(
            fit_ivl.to_bits(),
            fit_tolerance(&k_off, &mut b, e).unwrap().to_bits()
        );

        // 2. Mutating edge curve directly (as edge split / trim in `topology/brep/p9.rs` does).
        // Shift toward the box center `(0.5, 1.0, 1.5)` by `3e-4` on each axis so the curve
        // stays inside both adjacent faces' domains at an exact `3e-4` perpendicular gap.
        let mid_t = 0.5 * (b.edge(e).unwrap().interval.min() + b.edge(e).unwrap().interval.max());
        let mid_pt = b
            .edge(e)
            .unwrap()
            .curve
            .as_ref()
            .unwrap()
            .evaluate_point(&k, mid_t)
            .unwrap();
        let toward_center = |coord: f64, center: f64| if coord < center { 3e-4 } else { -3e-4 };
        let shift = Axis2Placement::new(
            Point3::new(
                toward_center(mid_pt.x, 0.5),
                toward_center(mid_pt.y, 1.0),
                toward_center(mid_pt.z, 1.5),
            ),
            Vec3::X,
            Vec3::Y,
        );
        b.edge_mut(e)
            .unwrap()
            .curve
            .as_mut()
            .unwrap()
            .transform(&k, &shift, None)
            .unwrap();
        let fit_shifted = fit_tolerance(&k, &mut b, e).unwrap();
        assert_eq!(k.work_counters.fit_gap_calcs(), 6);
        assert_eq!(
            fit_shifted.to_bits(),
            fit_tolerance(&k_off, &mut b, e).unwrap().to_bits()
        );
        assert!(
            fit_shifted < base_fit,
            "shifted curve must recompute the new gap ({fit_shifted:e} < {base_fit:e})"
        );

        // 3. Scaling edge and faces uniformly (as `topology/brep/p5.rs` does) doubles the gap.
        let identity = Axis2Placement::default();
        let scale = Some(Vec3::new(2.0, 2.0, 2.0));
        b.edge_mut(e)
            .unwrap()
            .curve
            .as_mut()
            .unwrap()
            .transform(&k, &identity, scale)
            .unwrap();
        for &f in &faces {
            b.face_mut(f)
                .unwrap()
                .surface
                .as_mut()
                .unwrap()
                .transform(&k, &identity, scale)
                .unwrap();
        }
        b.edge_mut(e).unwrap().tolerance = zone_tol3d(&k, gap_gain(&k) * 6e-4 - half_def);
        let fit_scaled = fit_tolerance(&k, &mut b, e).unwrap();
        assert_eq!(k.work_counters.fit_gap_calcs(), 8);
        assert_eq!(
            fit_scaled.to_bits(),
            fit_tolerance(&k_off, &mut b, e).unwrap().to_bits()
        );
        assert!(
            fit_scaled > fit_shifted,
            "scaled edge/face must recompute the doubled gap ({fit_scaled:e} > {fit_shifted:e})"
        );

        // 4. Clearing a single face surface's owner (as `create_uv_trim_curve` does) misses only
        // that face and hits the other face.
        b.face_mut(faces[0])
            .unwrap()
            .surface
            .as_mut()
            .unwrap()
            .set_owner(None);
        let fit_owner = fit_tolerance(&k, &mut b, e).unwrap();
        assert_eq!(k.work_counters.fit_gap_calcs(), 9);
        assert_eq!(
            fit_owner.to_bits(),
            fit_tolerance(&k_off, &mut b, e).unwrap().to_bits()
        );
    }

    /// #20158: `FitGapMemo` stays bounded at `FIT_GAP_MEMO_CAPACITY` with FIFO eviction.
    #[test]
    fn fit_gap_memo_evicts_oldest_entries_past_capacity() {
        let mut memo = FitGapMemo::default();
        let total = FIT_GAP_MEMO_CAPACITY + 3;
        for i in 0..total {
            memo.insert(i as ContentId, CachedFitGap::Measured(i as f64));
        }
        assert_eq!(memo.len(), FIT_GAP_MEMO_CAPACITY);
        for i in 0..3 {
            assert_eq!(memo.get(i as ContentId), None);
        }
        for i in 3..total {
            assert_eq!(
                memo.get(i as ContentId),
                Some(CachedFitGap::Measured(i as f64))
            );
        }
    }

    /// #20158: `ProceduralBlend` faces get an iterative `eval_content` digest, are memoized by
    /// `fit_tolerance`, invalidate when `blend_net_tolerance` changes (`NetScope`), and share
    /// cached entries across kernels sharing `Caches::fit_gap_memo` (as boolean cache kernels do).
    #[test]
    fn fit_tolerance_memoizes_procedural_blends_and_tracks_blend_net_tolerance() {
        use crate::nurbs::b_spline_surface::BSplineSurface;
        use crate::surface::procedural_blend::{BlendDefinitionInput, NetScope, ProceduralBlend};
        use crate::topology::edgeuse::p1 as eu1;

        let (mut k, mut b, e, _) = box_with_moved_trim(1e-4);
        let eus = b.edge(e).unwrap().edgeuses.clone();
        let face = eus
            .iter()
            .find_map(|&eu| eu1::face(&b, eu).unwrap())
            .unwrap();
        let orig = b.face(face).unwrap().surface.as_ref().unwrap();
        let owner = orig.owner();
        let owner_tol = orig.owner_zone_tol_3d();

        let square = |z: f64| {
            BSplineSurface::create_bilinear_surface(
                Point3::new(0.0, 0.0, z),
                Point3::new(10.0, 0.0, z),
                Point3::new(0.0, 10.0, z),
                Point3::new(10.0, 10.0, z),
            )
            .unwrap()
        };
        let line = || {
            BSplineCurve::create_line_segment(
                3,
                Point3::new(0.0, 0.0, 0.0),
                Point3::new(1.0, 0.0, 0.0),
            )
            .unwrap()
        };
        let s0 = Surface::from(square(0.0));
        let s1 = Surface::from(square(1.0));
        let (leader, seed0, seed1) = (line(), line(), line());
        let input = BlendDefinitionInput {
            supports: [&s0, &s1],
            sides: [1.0, -1.0],
            offsets: [2.0, 2.0],
            law: None,
            order: 1,
            thumbweight: 0.0,
            leader: &leader,
            seeds: [&seed0, &seed1],
            bound: 1e-6,
            chamfer: None,
        };
        let pb = ProceduralBlend::create(&k, &square(0.0), &input, |_, w| w < 1.0).unwrap();
        let mut pb_surface = Surface::from(pb);
        pb_surface.set_owner(owner);
        pb_surface.set_owner_zone_tol_3d(owner_tol);
        assert!(pb_surface.content(&mut Digest::new()).is_none());
        assert!(pb_surface.eval_content(&mut Digest::new()).is_some());
        b.face_mut(face).unwrap().surface = Some(pb_surface);

        b.edge_mut(e).unwrap().tolerance = 1e-3;
        for &eu in &eus {
            b.edgeuse_mut(eu).unwrap().max_edge_face_gap.reset();
        }
        k.caches.clear();
        k.work_counters.reset();

        let k_off = Kernel {
            memoize_curve_caches: false,
            ..Default::default()
        };
        let fit_exact = fit_tolerance(&k, &mut b, e).unwrap();
        assert_eq!(k.work_counters.fit_gap_calcs(), 2);
        assert_eq!(
            fit_tolerance(&k, &mut b, e).unwrap().to_bits(),
            fit_exact.to_bits()
        );
        assert_eq!(k.work_counters.fit_gap_calcs(), 2);
        assert_eq!(
            fit_exact.to_bits(),
            fit_tolerance(&k_off, &mut b, e).unwrap().to_bits()
        );

        // Changing `blend_net_tolerance` (`NetScope`) changes the digest and recomputes.
        let fit_net = NetScope::with_net(&k, || {
            let first = fit_tolerance(&k, &mut b, e).unwrap();
            assert_eq!(k.work_counters.fit_gap_calcs(), 4);
            let second = fit_tolerance(&k, &mut b, e).unwrap();
            assert_eq!(k.work_counters.fit_gap_calcs(), 4);
            assert_eq!(second.to_bits(), first.to_bits());
            first
        });
        let fit_net_off = NetScope::with_net(&k_off, || fit_tolerance(&k_off, &mut b, e).unwrap());
        assert_eq!(fit_net.to_bits(), fit_net_off.to_bits());

        // A child kernel sharing `fit_gap_memo` (as boolean cache kernels do) hits immediately.
        let mut k_child = Kernel::default();
        k_child.caches.fit_gap_memo = std::sync::Arc::clone(&k.caches.fit_gap_memo);
        let fit_child = fit_tolerance(&k_child, &mut b, e).unwrap();
        assert_eq!(k_child.work_counters.fit_gap_calcs(), 0);
        assert_eq!(fit_child.to_bits(), fit_exact.to_bits());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
