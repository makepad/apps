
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

    /// "Certify geometry" off: the same edges are lowered as with the proof, to twice their
    /// sampled distance from the trim (the distance returned is the sampled one, which
    /// `SetUVTrimCurve` doubles), and the tolerance that leaves covers the trim's proved bound.
    #[test]
    fn with_certify_off_a_sphere_s_edges_are_lowered_to_their_sampled_gap() {
        let (mut k, mut b, edges) = sphere_edges(Point3::new(0.0, 0.0, 0.0));
        assert!(!edges.is_empty());
        for (e, eu, trim) in &edges {
            let fit = fit_tolerance(&k, &mut b, *e).unwrap();
            let proved =
                trim_deviation_bound_exact(&k, &b, *eu, trim, fit, [0.0, f64::INFINITY], None)
                    .unwrap()
                    .unwrap();
            k.certify_geometry = false;
            let seen = super::sampled_trim_gap(&k, &b, *eu, trim).unwrap().unwrap();
            let raise = trim_raise_distance(&k, &mut b, *eu, trim, 1.0).unwrap();
            k.certify_geometry = true;
            assert_eq!(raise, seen);
            let tol = b.edge(*e).unwrap().tolerance;
            assert!(
                tol.max(2.0 * raise) >= proved,
                "left {:e} under the proved {proved:e}",
                tol.max(2.0 * raise)
            );
        }
    }

    /// "Certify geometry" off: a trim moved `3 T` off its edge (`T = 1e-5`), given upstream's
    /// distance `0.6 T` (a raise to `1.2 T`), raises the edge to twice its sampled distance,
    /// which covers the trim's proved bound: the shifted trim's gap is smooth, its samples see
    /// it within a small part of itself, and twice them is past it.
    #[test]
    fn with_certify_off_a_trim_off_its_edge_raises_it_past_its_proved_bound() {
        let (mut k, mut b, edges) = sphere_edges(Point3::new(0.0, 0.0, 0.0));
        let (e, eu, trim) = edges.first().cloned().expect("a sphere edge");
        let tol = b.edge(e).unwrap().tolerance;
        let fit = fit_tolerance(&k, &mut b, e).unwrap();
        // (the smallest shift `2^i 1e-10` along u that leaves the trim `3 T` away)
        let shifted = std::iter::successors(Some(1e-10_f64), |du| Some(2.0 * du))
            .take(60)
            .map(|du| {
                let mut moved = trim.clone_for_evaluation().unwrap();
                let mut p = Axis2Placement::IDENTITY;
                p.translate(Vec3::new(du, 0.0, 0.0));
                moved.transform(&k, &p, None).unwrap();
                moved
            })
            .find(|moved| {
                super::sampled_trim_gap(&k, &b, eu, moved)
                    .unwrap()
                    .is_some_and(|seen| seen > 3.0 * tol)
            })
            .expect("a shift of 3 T");
        let proved =
            trim_deviation_bound_exact(&k, &b, eu, &shifted, fit, [0.0, f64::INFINITY], None)
                .unwrap()
                .unwrap();
        k.certify_geometry = false;
        let seen = super::sampled_trim_gap(&k, &b, eu, &shifted)
            .unwrap()
            .unwrap();
        let raise = trim_raise_distance(&k, &mut b, eu, &shifted, 0.6 * tol).unwrap();
        assert_eq!(raise, seen);
        assert!(
            2.0 * raise >= proved,
            "raised to {:e} under {proved:e}",
            2.0 * raise
        );
    }

    /// "Certify geometry" off: a raise the sample would take past the record's 1 mm limit
    /// (twice the sampled gap past its zone limit, on an edge within it) is left to the proof,
    /// which keeps upstream's raise where it does not enclose the trim. (NIST `ctc_01`'s face 0
    /// offset by 2 mm: trims already on the moved face, 2 mm from their edges' curves, which
    /// the offset moves later, raised the edges to 4 mm and the body could not be read back.)
    #[test]
    fn with_certify_off_a_raise_past_the_record_s_limit_is_left_to_the_proof() {
        let (mut k, mut b, edges) = sphere_edges(Point3::new(0.0, 0.0, 0.0));
        // a body tolerance of 1e-2 lets the B-rep check take raises up to 10, past the record's
        // zone limit of 0.5
        crate::topology::brep::p2::set_tolerance(&k, &mut b, 1e-2, true, true).unwrap();
        let (e, eu, trim) = edges.first().cloned().expect("a sphere edge");
        let tol = b.edge(e).unwrap().tolerance;
        let zone_limit = crate::curve::from_parameters::zone_tolerance(
            crate::curve::from_parameters::MAX_TOLERANCE,
        );
        assert!(tol <= zone_limit);
        // (the smallest shift `2^i 1e-10` along u that leaves the trim more than half the zone
        // limit away: twice that is past it, and within the check's limit)
        let shifted = std::iter::successors(Some(1e-10_f64), |du| Some(2.0 * du))
            .take(60)
            .map(|du| {
                let mut moved = trim.clone_for_evaluation().unwrap();
                let mut p = Axis2Placement::IDENTITY;
                p.translate(Vec3::new(du, 0.0, 0.0));
                moved.transform(&k, &p, None).unwrap();
                moved
            })
            .find(|moved| {
                super::sampled_trim_gap(&k, &b, eu, moved)
                    .unwrap()
                    .is_some_and(|seen| 2.0 * seen > zone_limit)
            })
            .expect("a shift past half the record's zone limit");
        let seen = super::sampled_trim_gap(&k, &b, eu, &shifted)
            .unwrap()
            .unwrap();
        assert!(within_edge_tolerance_limit(&b, 2.0 * seen));
        let proved = trim_raise_distance(&k, &mut b, eu, &shifted, 0.6 * tol).unwrap();
        k.certify_geometry = false;
        let raise = trim_raise_distance(&k, &mut b, eu, &shifted, 0.6 * tol).unwrap();
        assert_eq!(
            raise, proved,
            "raised by {raise:e} where the proof raises by {proved:e} (seen {seen:e})"
        );
    }

    /// "Certify geometry" off: a trim whose image runs along its edge's curve but stops short of
    /// the curve's end (its parameters stretched over the edge's interval) is seen on the curve
    /// all along and off it only at that end. It raises the edge as the proof does, not by twice
    /// the end gap: the sampled raise is left to the proof there. (NIST `ctc_01`'s face 0 offset by
    /// 2 mm raised edges by such slips, mid-offset, where the proof keeps upstream's raise.)
    #[test]
    fn with_certify_off_a_trim_short_of_its_edge_s_end_is_raised_as_the_proof_raises_it() {
        let (mut k, mut b, edges) = sphere_edges(Point3::new(0.0, 0.0, 0.0));
        let (e, eu, trim) = edges.first().cloned().expect("a sphere edge");
        let tol = b.edge(e).unwrap().tolerance;
        let ivl = b.edge(e).unwrap().interval;
        let CurveKind::BSpline(spline) = trim.kind() else {
            panic!("a B-spline trim");
        };
        // the trim's parameters stretched by 1 / (1 - f) from the interval's start: over the
        // edge's interval its image is its own first 1 - f, so it stops short of the end; the
        // largest `f = 2^-i` that leaves the end more than `3 T` short and the raise to twice
        // that within the B-rep check's limit (past it the proof decides anyway)
        let stretched = |f: f64| {
            let mut nurb = spline.nurb_ref().unwrap().clone();
            let natural = trim.natural_interval();
            let hi = natural.min() + (natural.max() - natural.min()) / (1.0 - f);
            nurb.reparam(natural.min(), hi).unwrap();
            Curve::from(BSplineCurve::from_nurb(nurb, 2, false))
        };
        let short = std::iter::successors(Some(0.25_f64), |f| Some(0.5 * f))
            .take(58)
            .map(stretched)
            .filter(|c| c.natural_interval().min() <= ivl.min())
            .find(|c| {
                sampled_trim_gap_parts(&k, &b, eu, c)
                    .unwrap()
                    .is_some_and(|(along, ends)| {
                        along <= 0.6 * tol
                            && ends > 3.0 * tol
                            && within_edge_tolerance_limit(&b, 2.0 * ends)
                    })
            })
            .expect("a trim 3 T short of its edge's end, on the curve all along");
        let proved = trim_raise_distance(&k, &mut b, eu, &short, 0.6 * tol).unwrap();
        k.certify_geometry = false;
        let (_, ends) = sampled_trim_gap_parts(&k, &b, eu, &short).unwrap().unwrap();
        let raise = trim_raise_distance(&k, &mut b, eu, &short, 0.6 * tol).unwrap();
        assert_eq!(
            raise, proved,
            "raised by {raise:e} where the proof raises by {proved:e} (end gap {ends:e})"
        );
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

    /// The largest distance, over `n + 1` even parameters of edge `e`'s interval, between its
    /// curve and use `eu`'s UV trim's image on its face (sampled, a lower bound of the gap).
    fn sampled_trim_gap(k: &Kernel, b: &Brep, e: EdgeId, eu: EdgeuseId, n: u32) -> f64 {
        let rec = b.edge(e).unwrap();
        let (lo, hi) = (rec.interval.min(), rec.interval.max());
        let curve = rec.curve.as_ref().unwrap();
        let trim = b.edgeuse(eu).unwrap().uv_trim_curve.as_ref().unwrap();
        let (_, surface) = trim_pair_surface(b, eu).unwrap().unwrap();
        (0..=n)
            .map(|i| {
                let t = lo + (hi - lo) * f64::from(i) / f64::from(n);
                let uv = trim.evaluate_point(k, t).unwrap();
                let on = surface.evaluate_point(k, Point2::new(uv.x, uv.y)).unwrap();
                (curve.evaluate_point(k, t).unwrap() - on).length()
            })
            .fold(0.0, f64::max)
    }

    /// #22596 (`CodeRabbit` on solidcraft#26342): a temporary move's move back proves a changed
    /// edge twice, first against its trims from before the move away (the round trip), then
    /// against its trims from before the move back, which hold the uses the operation in
    /// between made. Where the first proof raised the edge, the second used to see a tolerance
    /// it had not proved and leave the edge, so a use the first did not know kept a gap past
    /// the raise. A sphere edge at `T = 1e-5` with two trimmed uses `A` and `B`: the round trip
    /// knows only `A`, whose trim the operation shifts to about `3 T` from the curve, so the
    /// first proof raises the edge to about that; `B` lies within `T` before the move back,
    /// and the move back (here the identity, the shift of `B`'s trim standing in for its
    /// rounding) leaves it about `9 T` away. The edge ends covering `B`'s gap.
    #[test]
    fn the_move_back_proves_an_edge_the_round_trip_raised() {
        let (k, mut b, edges) = sphere_edges(Point3::new(0.0, 0.0, 0.0));
        let trimmed = |b: &Brep, e: EdgeId| -> Vec<EdgeuseId> {
            b.edge(e)
                .unwrap()
                .edgeuses
                .iter()
                .copied()
                .filter(|&eu| {
                    b.edgeuse(eu).unwrap().uv_trim_curve.is_some()
                        && trim_pair_surface(b, eu).unwrap().is_some()
                })
                .collect()
        };
        let (e, ua, ub) = edges
            .iter()
            .find_map(|&(e, _, _)| {
                let uses = trimmed(&b, e);
                (uses.len() >= 2).then(|| (e, uses[0], uses[1]))
            })
            .expect("a sphere edge with two trimmed uses");
        let t = b.edge(e).unwrap().tolerance;
        assert_eq!(t, 1e-5);
        let c0 = edge_move_content(&b, e)
            .unwrap()
            .expect("the edge's content");
        let shifted = |b: &Brep, eu: EdgeuseId, du: f64| -> Curve {
            let mut trim = b
                .edgeuse(eu)
                .unwrap()
                .uv_trim_curve
                .as_ref()
                .unwrap()
                .clone_for_evaluation()
                .unwrap();
            let mut p = Axis2Placement::IDENTITY;
            p.translate(Vec3::new(du, 0.0, 0.0));
            trim.transform(&k, &p, None).unwrap();
            trim
        };
        let gap_with = |b: &mut Brep, eu: EdgeuseId, trim: Curve| -> f64 {
            let was = b.edgeuse_mut(eu).unwrap().uv_trim_curve.replace(trim);
            let gap = sampled_trim_gap(&k, b, e, eu, 64);
            b.edgeuse_mut(eu).unwrap().uv_trim_curve = was;
            gap
        };
        // (the smallest shift `2^i 1e-10` of `A`'s trim that leaves it `3 T` away)
        let du = std::iter::successors(Some(1e-10_f64), |d| Some(2.0 * d))
            .take(60)
            .find(|&du| {
                let trim = shifted(&b, ua, du);
                gap_with(&mut b, ua, trim) >= 3.0 * t
            })
            .expect("a shift of 3 T");
        // (before the move away: both uses within `T`; the round trip knows only `A`)
        let mut away = edge_before_move(&b, e).unwrap().unwrap();
        away.trims.retain(|tr| tr.eu == ua);
        assert_eq!(away.trims.len(), 1);
        assert!(sampled_trim_gap(&k, &b, e, ub, 64) <= t);
        // (the operation: `A` about `3 T` away)
        let trim_a = shifted(&b, ua, du);
        b.edgeuse_mut(ua).unwrap().uv_trim_curve = Some(trim_a);
        let gap_a = sampled_trim_gap(&k, &b, e, ua, 64);
        // (before the move back: `B` still within `T`, its trims the ones the move back proves)
        let mut back = edge_before_move(&b, e).unwrap().unwrap();
        back.trims.retain(|tr| tr.eu == ub);
        assert_eq!(back.trims.len(), 1);
        // (the move back: `B` three times as far as `A`, shifted to the side where its trim stays
        // within its surface's knot box, so that the distance after the move is proved, as a
        // move's rounding leaves it: a trim off the box is not enclosed, and no move raises
        // for it)
        let rec = b.edge(e).unwrap();
        let range = [rec.interval.min(), rec.interval.max()];
        let curve = rec.curve.as_ref().unwrap().clone_for_evaluation().unwrap();
        let (_, surface_b) = trim_pair_surface(&b, ub).unwrap().unwrap();
        let limit = crate::geom::tol::LARGE_SMALL_SIZE_RATIO * b.tolerance();
        let trim_b = [3.0 * du, -3.0 * du]
            .into_iter()
            .map(|d| shifted(&b, ub, d))
            .find(|trim| {
                crate::query::curve_surface_gap::trim_image_gap_bound_for_move(
                    &k,
                    &surface_b,
                    &curve,
                    trim,
                    range,
                    TRIM_BOUND_FLOOR * t,
                    [t, limit],
                    Some(MOVE_COVER_PIECES),
                )
                .unwrap()
                .is_some_and(|g| g.is_finite() && g > t)
            })
            .expect("a shift of B's trim whose distance is proved");
        b.edgeuse_mut(ub).unwrap().uv_trim_curve = Some(trim_b);
        let gap_b = sampled_trim_gap(&k, &b, e, ub, 64);
        assert!(gap_b > 2.0 * gap_a, "{gap_b:e} {gap_a:e}");
        assert!(within_edge_tolerance_limit(&b, 2.0 * gap_b));
        let before = BeforeTemporaryMove {
            trims: Some(TrimsBeforeMove { edges: vec![back] }),
            contents: None,
            back: Some((
                MovedAway {
                    before: Some(TrimsBeforeMove { edges: vec![away] }),
                    contents: [(e, [c0, c0])].into_iter().collect(),
                },
                std::collections::BTreeSet::new(),
            )),
        };
        prove_temporary_move(
            &k,
            &mut b,
            before,
            ROUND_TRIP,
            &mut TemporaryMove::default(),
        )
        .unwrap();
        let tol = b.edge(e).unwrap().tolerance;
        eprintln!("T {t:e}, gap A {gap_a:e}, gap B {gap_b:e}, tolerance after {tol:e}");
        assert!(
            tol >= gap_a,
            "the round trip raised the edge to {tol:e}, below {gap_a:e}"
        );
        assert!(
            tol >= gap_b,
            "use B {gap_b:e} from the curve, past the edge's {tol:e}"
        );
        assert!(
            tol <= 2.0 * gap_b,
            "edge raised to {tol:e}, past twice {gap_b:e}"
        );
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
        // zero additional move bisection pieces on the second pass. (Since #24801 the composed
        // bound settles these trims, so neither pass bisects; a bisected pair read back from
        // the memo is checked by
        // `a_translated_copy_of_a_trim_reads_back_its_proof_without_bisecting`.)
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

    /// tangency-labs/solidcore#3513: copies of one body placed each by its own rigid move (an
    /// assembly's instances) prove the distance of their trims before the move once. The
    /// trims before the move are the same data bit for bit in every copy; only the move's
    /// rounding (`room`) and `‖A‖` differ. Both moves here round by far less than a
    /// [`TRIM_BOUND_FLOOR`] of `T`, so the proof before the move is asked at the same cutoff,
    /// and the second copy's move reads it back and bisects no piece (since #24801 neither
    /// move bisects: the composed bound settles each trim). The answer read back
    /// from the first move leaves the second copy the tolerances its own move gives on a
    /// kernel with no memo at all.
    #[test]
    fn rigid_moves_of_copies_prove_the_trims_before_the_move_once() {
        let centre = Point3::new(1.5, -2.25, 3.125);
        let place = |angle: f64, shift: f64| {
            let (s, c) = (det::sin(angle), det::cos(angle));
            // (a turn by `angle` about the oblique axis (0, -0.8, 0.6), then a shift)
            let x = Vec3::new(c, s * 0.6, s * 0.8);
            let y = Vec3::new(-s, c * 0.6, c * 0.8);
            Axis2Placement::new(Point3::new(shift, -0.4 * shift, 0.25 * shift), x, y)
        };
        let first_move = place(0.47, 100.0);
        let second_move = place(0.84, 200.0);
        let tolerances = |b: &Brep| -> Vec<(EdgeId, u64)> {
            b.edges()
                .iter()
                .map(|(e, rec)| (e, rec.tolerance.to_bits()))
                .collect()
        };

        let (mut k, mut first, _) = sphere_edges(centre);
        let (_, mut second, _) = sphere_edges(centre);
        k.caches.clear();
        k.work_counters.reset();
        crate::topology::brep::p5::transform(&mut k, &mut first, &first_move, None, false).unwrap();
        let first_pieces = k.work_counters.move_trim_bisection_pieces();
        // (#24801: the sphere's edge curves and trims are Bézier chains on different
        // breakpoints, which the composed bound now settles before the move at once, so no
        // move bisects; the second copy's tolerances must still be the memo-free move's. A
        // bisected pair read back from the memo is checked by
        // `a_translated_copy_of_a_trim_reads_back_its_proof_without_bisecting`, the cutoff
        // by `the_cutoff_before_a_move_is_a_step_of_the_tolerance_within_covered`)
        assert_eq!(
            first_pieces, 0,
            "the first move bisected {first_pieces} pieces"
        );
        k.work_counters.reset();
        crate::topology::brep::p5::transform(&mut k, &mut second, &second_move, None, false)
            .unwrap();
        let second_pieces = k.work_counters.move_trim_bisection_pieces();

        let (mut fresh_k, mut fresh, _) = sphere_edges(centre);
        fresh_k.memoize_curve_caches = false;
        crate::topology::brep::p5::transform(&mut fresh_k, &mut fresh, &second_move, None, false)
            .unwrap();
        assert_eq!(
            tolerances(&second),
            tolerances(&fresh),
            "the second copy's tolerances differ from the same move without a memo"
        );
        assert_eq!(
            second_pieces, 0,
            "the second copy's move bisected {second_pieces} pieces again (first: {first_pieces})"
        );
    }

    /// tangency-labs/solidcore#3513: the cutoff the bound before a move is asked at is never
    /// above the distance the move leaves covered, is the same for moves whose rounding leaves
    /// nearly the same distance, and leaves at most twice its margin below the tolerance (one
    /// [`TRIM_BOUND_FLOOR`] of it where that margin is smaller).
    #[test]
    fn the_cutoff_before_a_move_is_a_step_of_the_tolerance_within_covered() {
        let tol = 6.931683163198159e-3;
        let margin = |covered: f64| tol - covered;
        for covered in [
            tol,
            tol * (1.0 - 1.0e-6),
            tol * 0.999,
            tol * 0.99,
            tol * 0.7,
            tol * 0.5,
        ] {
            let step = pre_move_cutoff(tol, covered).unwrap();
            assert!(step <= covered, "step {step} above covered {covered}");
            assert!(
                margin(step) <= 2.0 * margin(covered).max(TRIM_BOUND_FLOOR * tol) * (1.0 + 1.0e-12),
                "step {step} leaves more than twice the margin of covered {covered}"
            );
        }
        assert_eq!(
            pre_move_cutoff(tol, tol * 0.97).map(f64::to_bits),
            pre_move_cutoff(tol, tol * 0.975).map(f64::to_bits),
            "two moves rounding alike ask different questions"
        );
        assert_eq!(pre_move_cutoff(tol, tol * 0.4), None);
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

    /// A closed NURBS wall of radius 5 round the z axis, its seam at angle 0: the rational
    /// circle in u (a quarter turn per knot span, u in [0, 4]), straight in v (v = z in [0, 3]).
    fn closed_nurbs_wall() -> Surface {
        use crate::nurbs::b_spline_surface::p1::{BSplineSurfaceForm, CanonicalSurfaceData};
        use crate::nurbs::b_spline_surface::BSplineSurface;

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
        Surface::from(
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
        )
    }

    /// A closed NURBS wall whose face box leaves out the stretch of the period an edge crosses
    /// (an import's face before its seams are completed): the point-drop trim still covers the
    /// whole edge, continuing across the seam, instead of the part inside the box.
    #[test]
    fn point_drop_over_a_face_box_narrower_than_the_edge_covers_the_whole_edge() {
        use crate::nurbs::b_spline_curve::p1::NurbCircleParam;
        use crate::primitive::api_primitives::create_cylinder;

        let mut k = Kernel::default();
        let mut b = create_cylinder(&mut k, Vec3::ZERO, 5.0, 3.0).unwrap();
        let (eu, e) = b
            .edgeuses()
            .iter()
            .find_map(|(eu, u)| u.edge.map(|e| (eu, e)))
            .unwrap();
        let surface = closed_nurbs_wall();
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

    /// An edge whose last samples all drop onto the same point of the face's border: a line
    /// down the side of a cylinder (radius 5) that ends 0.025 below the face's lower border
    /// `v = 0`, so its last three of the 101 samples solve to that border's point under it.
    /// The point-drop trim still ends where its edge ends (a trim shares its edge's
    /// interval, Edgeuse test 25), at that point, instead of at the first of those samples
    /// (0.98), and on its way there stays on the face without slowing to a stop.
    #[test]
    fn point_drop_whose_last_samples_meet_on_the_border_ends_where_its_edge_ends() {
        use crate::curve::line::Line;
        use crate::primitive::api_primitives::{create_cylinder, create_cylinder_surface};

        let mut k = Kernel::default();
        let mut b = create_cylinder(&mut k, Vec3::ZERO, 5.0, 3.0).unwrap();
        let (eu, e) = b
            .edgeuses()
            .iter()
            .find_map(|(eu, u)| u.edge.map(|e| (eu, e)))
            .unwrap();
        let surface = Surface::from(create_cylinder_surface(&k, Vec3::ZERO, 5.0, 3.0).unwrap());
        let natural = surface.natural_uv_domain_with_nurb(&k).unwrap();
        let face = crate::geom::extent2d::Extent2d::from_bounds(
            natural.u_min(),
            0.0,
            natural.u_max(),
            3.0,
        );
        let curve = Curve::from(
            Line::create_line_segment(
                3,
                Vec3::new(5.0, 0.0, 1.0),
                Vec3::new(5.0, 0.0, -0.025),
                None,
            )
            .unwrap(),
        );
        let interval = curve.natural_interval();
        let mut fail = DropCurveFail::default();
        let made = brute_force(
            &k, &mut b, eu, e, &surface, &face, &curve, &interval, false, true, &mut fail,
        )
        .unwrap();
        let span = made.curve.natural_interval();
        assert!(
            (span.min() - interval.min()).abs() < 1e-12
                && (span.max() - interval.max()).abs() < 1e-12,
            "the trim runs over [{}, {}], the edge over [{}, {}]",
            span.min(),
            span.max(),
            interval.min(),
            interval.max()
        );
        // and its end is the border's point under the edge's end
        let uv = made.curve.evaluate_point(&k, interval.max()).unwrap();
        let end = surface.evaluate_point(&k, Point2::new(uv.x, uv.y)).unwrap();
        assert!(
            end.distance(Vec3::new(5.0, 0.0, 0.0)) < 1e-9,
            "the trim ends at {end:?}"
        );
        // Between its samples it stays on the face (v >= 0) and keeps moving: the samples
        // at 0.98 and 0.99 alone would leave a gap after the bend at the border, past which
        // the cubic dips to v = -0.005 and nearly stops (SmBSplineCurve test 11).
        let n = 4000;
        let at = |i: u32| {
            let t = interval.min() + interval.length() * f64::from(i) / f64::from(n);
            (t, made.curve.evaluate_point(&k, t).unwrap())
        };
        let (_, mut previous) = at(0);
        let mut slowest = f64::INFINITY;
        for i in 1..=n {
            let (t, uv) = at(i);
            assert!(
                uv.y >= -1e-12,
                "the trim leaves the face at {t}: v = {}",
                uv.y
            );
            slowest = slowest.min(uv.distance(previous));
            previous = uv;
        }
        // as fast on average as the edge falls in v, 1.025 per unit of parameter
        let step = 1.025 * interval.length() / f64::from(n);
        assert!(
            slowest > step / 100.0,
            "the trim's slowest step is {slowest}, against {step} on average"
        );
        // and its distance from the surface is the edge's end, 0.025 under the border
        assert!(
            (made.max_dist_to_surf - 0.025).abs() < 1e-9,
            "the trim's distance from the surface is {}",
            made.max_dist_to_surf
        );
    }

    /// The samples a point-drop trim fills in before its edge's end are measured at the
    /// surface's own point, also where the edge has crossed the seam of a closed NURBS
    /// wall and its lift runs below `u = 0`: an edge that winds round the wall from 10
    /// degrees before the seam to 20 degrees past it, falling to `v = 0.1`, then drops
    /// straight down to 0.025 below the face's lower border, so its last samples meet on
    /// that border under it. Its distance from the surface is that 0.025, not the
    /// distance from the point the NURBS's first span gives past its domain (at the end,
    /// 17.5 degrees round instead of 20, 0.22 away).
    #[test]
    fn point_drop_filled_past_a_closed_walls_seam_measures_on_the_wall() {
        use crate::primitive::api_primitives::create_cylinder;

        let mut k = Kernel::default();
        let mut b = create_cylinder(&mut k, Vec3::ZERO, 5.0, 3.0).unwrap();
        let (eu, e) = b
            .edgeuses()
            .iter()
            .find_map(|(eu, u)| u.edge.map(|e| (eu, e)))
            .unwrap();
        let surface = closed_nurbs_wall();
        let natural = surface.natural_uv_domain_with_nurb(&k).unwrap();
        // round the wall a degree per unit of parameter, from 10 to -20 degrees and from
        // z = 1 to 0.1; then down to z = -0.025 over the last 6 units
        let mut points = Vec::new();
        let mut knots = Vec::new();
        for i in 0..=30_u32 {
            let degrees = 10.0 - f64::from(i);
            let (s, c) = det::sin_cos(degrees.to_radians());
            points.push(Point3::new(5.0 * c, 5.0 * s, 1.0 - 0.03 * f64::from(i)));
            knots.push(f64::from(i));
        }
        let (s, c) = det::sin_cos((-20.0_f64).to_radians());
        points.push(Point3::new(5.0 * c, 5.0 * s, -0.025));
        knots.push(36.0);
        let mut multiplicities = vec![1; knots.len()];
        multiplicities[0] = 2;
        multiplicities[knots.len() - 1] = 2;
        let curve = Curve::from(
            BSplineCurve::create_canonical(&CanonicalData {
                dim: 3,
                degree: 1,
                control_points: &points,
                form: BSplineCurveForm::Unspecified,
                knot_multiplicities: &multiplicities,
                knots: &knots,
                knot_type: KnotType::Unspecified,
                weights: None,
                trim: None,
            })
            .unwrap(),
        );
        let interval = curve.natural_interval();
        let mut fail = DropCurveFail::default();
        let made = brute_force(
            &k, &mut b, eu, e, &surface, &natural, &curve, &interval, false, true, &mut fail,
        )
        .unwrap();
        // the trim ends where its edge ends, past the seam, on the face's lower border
        let uv = made.curve.evaluate_point(&k, interval.max()).unwrap();
        assert!(
            uv.x < natural.u_min() && uv.y.abs() < 1e-9,
            "the trim ends at {uv:?}"
        );
        assert!(
            (made.max_dist_to_surf - 0.025).abs() < 1e-9,
            "the trim's distance from the surface is {}",
            made.max_dist_to_surf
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

    /// A stitch's face bounds worked out ahead are the bounds the cover works out itself, bit for
    /// bit, taken only at the tolerance and fit they were worked out at.
    #[test]
    fn joined_bounds_ahead_are_the_bounds_the_cover_works_out() {
        let (k, mut b, e, _) = box_with_moved_trim(0.0);
        // (an edge the stitch joined: its uses carry no UV trim yet)
        for eu in b.edge(e).unwrap().edgeuses.clone() {
            b.edgeuse_mut(eu).unwrap().uv_trim_curve = None;
        }
        let faces = crate::topology::edge::faces(&b, e, None).unwrap();
        assert_eq!(faces.len(), 2);
        let mut ahead = JoinedBoundsAhead::new(&k, &mut b, &[(e, faces.clone())]);
        if ahead.bounds.is_empty() {
            // (one core, or another test's call holds the workers: nothing worked out ahead)
            return;
        }
        let tol = b.edge(e).unwrap().tolerance;
        let fit = fit_tolerance(&k, &mut b, e).unwrap();
        let here: Vec<Option<f64>> = faces
            .iter()
            .map(|&f| edge_face_gap_bound(&k, &b, e, f, fit, [tol, f64::INFINITY]).unwrap())
            .collect();
        let taken = ahead
            .take(&k, e, faces[0], tol, fit)
            .expect("worked out ahead");
        assert_eq!(taken.gap.map(f64::to_bits), here[0].map(f64::to_bits));
        // (at another tolerance the bound is dropped, and the cover works it out)
        assert!(ahead.take(&k, e, faces[1], 2.0 * tol, fit).is_none());
        assert!(ahead.take(&k, e, faces[1], tol, fit).is_none());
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

    /// WR-450 (#18923) with "Certify geometry" off: the carried-trim gate samples the gap at
    /// equal parameters instead of proving it, and still refuses a trim that slips. On a box
    /// edge a held trim is replaced by a quadratic B-spline on the same UV segment whose middle
    /// control point is moved `s` of the way along it: the same image (its distance from the edge
    /// as curves is 0), but at the middle of the edge's interval its point is `s / 2` of the
    /// edge's length from the edge's point. Both settings give a bound past the tolerance for it
    /// (the sample sees the slip, so Fast proves it as Certify does), and both pass the trim the
    /// box came with (Fast from its samples, at twice the gap seen).
    #[test]
    fn a_slipped_trim_is_refused_at_equal_parameters_with_certify_off() {
        use crate::nurbs::b_spline_curve::BSplineCurve;
        use crate::nurbs::crv_basic::Curve as NlCurve;
        use crate::nurbs::math::{CPoint, NOW, NOZ};
        for certify in [true, false] {
            let (mut k, b, e, x) = box_with_moved_trim(0.0);
            k.certify_geometry = certify;
            let tol = b.edge(e).unwrap().tolerance;
            let iv = b.edge(e).unwrap().interval;
            let kept = b.edgeuse(x).unwrap().uv_trim_curve.clone().unwrap();
            let bound = |trim: &Curve| {
                trim_same_parameter_deviation_bound(&k, &b, x, trim, tol, [tol, tol], Some(64))
                    .unwrap()
                    .unwrap()
            };
            let held = bound(&kept);
            assert!(
                held <= tol,
                "certify {certify}: the box's own trim {held:e} within {tol:e}"
            );
            let [a, z] = [iv.min(), iv.max()].map(|t| kept.evaluate_point(&k, t).unwrap());
            let s = 0.2;
            let m = |c: f64, d: f64| 0.5 * (c + d) + s * (d - c);
            let pw = vec![
                CPoint::new(a.x, a.y, NOZ, NOW),
                CPoint::new(m(a.x, z.x), m(a.y, z.y), NOZ, NOW),
                CPoint::new(z.x, z.y, NOZ, NOW),
            ];
            let knots = vec![iv.min(), iv.min(), iv.min(), iv.max(), iv.max(), iv.max()];
            let nl = NlCurve::new(pw, 2, knots).unwrap();
            let slipped = Curve::from(BSplineCurve::from_nurb(nl, 2, false));
            let gap = bound(&slipped);
            assert!(
                gap > tol,
                "certify {certify}: a slipped trim {gap:e} past {tol:e}"
            );
        }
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
        assert!(pb_surface.content(&mut Digest::new()).is_some());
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

        // A kernel inside a Boolean (tangency-labs/solidcore#3521) finds the gaps its operand's
        // check measured: the gap sample never reads the Boolean flag.
        let mut k_boolean = Kernel::default();
        k_boolean.caches.fit_gap_memo = std::sync::Arc::clone(&k.caches.fit_gap_memo);
        k_boolean.context.set_doing_boolean(true);
        let fit_boolean = fit_tolerance(&k_boolean, &mut b, e).unwrap();
        assert_eq!(k_boolean.work_counters.fit_gap_calcs(), 0);
        assert_eq!(fit_boolean.to_bits(), fit_exact.to_bits());
    }

    /// T-5017, T-5010: a trim written with a run of micro-spans (a drop along a traced edge,
    /// here a box's straight trim as a cubic whose middle holds 20 spans of `1e-9`) has
    /// coincident control points the check refuses (test 15). It is refitted compact: fewer
    /// control points, no span under the floor, the check passes it, and its proved distance
    /// from the drop leaves the edge's tolerance unraised. A trim the check passes is kept.
    #[test]
    fn a_dropped_trim_the_check_refuses_for_micro_spans_is_refitted_compact() {
        use crate::geom::assert_array::ObjectKey;
        use crate::nurbs::b_spline_curve::p1::{BSplineCurveForm, CanonicalData, KnotType};
        let mut k = Kernel::default();
        let b = crate::primitive::api_primitives::create_box(
            &mut k,
            Point3::new(0.0, 0.0, 0.0),
            10.0,
            20.0,
            30.0,
        )
        .unwrap();
        let (eu, e, trim) = b
            .edgeuses()
            .iter()
            .find_map(|(eu, u)| Some((eu, u.edge?, u.uv_trim_curve.clone()?)))
            .unwrap();
        let domain = crate::topology::edge::interval(&b, e).unwrap();
        let (t0, t1) = (domain.min(), domain.max());
        let p0 = trim.evaluate_point(&k, t0).unwrap();
        let p1 = trim.evaluate_point(&k, t1).unwrap();
        // the straight trim as a cubic: knots t0 x4, the middle run, t1 x4; control points at
        // the knots' Greville abscissae (a cubic B-spline reproduces a line exactly there)
        let mid = 0.5 * (t0 + t1);
        let mut knots = vec![t0];
        knots.extend((0..20).map(|i| mid + 1e-9 * f64::from(i)));
        knots.push(t1);
        let mut mults = vec![4];
        mults.extend(std::iter::repeat_n(1, 20));
        mults.push(4);
        let flat: Vec<f64> = knots
            .iter()
            .zip(&mults)
            .flat_map(|(&t, &m)| std::iter::repeat_n(t, m))
            .collect();
        let points: Vec<Vec3> = (0..flat.len() - 4)
            .map(|i| {
                let g = (flat[i + 1] + flat[i + 2] + flat[i + 3]) / 3.0;
                let s = (g - t0) / (t1 - t0);
                Vec3::new(p0.x + s * (p1.x - p0.x), p0.y + s * (p1.y - p0.y), 0.0)
            })
            .collect();
        let mut dense = BSplineCurve::create_canonical(&CanonicalData {
            dim: 3,
            degree: 3,
            control_points: &points,
            form: BSplineCurveForm::Unspecified,
            knot_multiplicities: &mults,
            knots: &knots,
            knot_type: KnotType::Unspecified,
            weights: None,
            trim: None,
        })
        .unwrap();
        dense.convert_to_2d().unwrap();
        let fu = faceuse(&b, eu).unwrap().unwrap();
        let f = faceuse_face(&b, fu).unwrap().unwrap();
        let surface = b.face(f).unwrap().surface.clone().unwrap();
        let passes = |c: &BSplineCurve| {
            c.assert_valid_on(&k, None, true, ObjectKey(0), Some(&surface))
                .unwrap()
        };
        assert!(!passes(&dense), "the dense trim is refused");
        let made = compact_refused_trim(
            &k,
            &b,
            eu,
            CreatedUvTrimCurve {
                curve: Curve::from(dense),
                max_dist_to_surf: 0.0,
                max_deviation: None,
            },
        )
        .unwrap();
        let CurveKind::BSpline(compact) = made.curve.kind() else {
            panic!("a B-spline");
        };
        assert!(compact.nurb_ref().unwrap().cpts().len() < points.len());
        assert!(passes(compact), "the refit passes the check");
        let tol = b.edge(e).unwrap().tolerance;
        assert!(
            made.max_dist_to_surf <= 0.5 * tol,
            "{} raises {tol}",
            made.max_dist_to_surf
        );
        for i in 0..=100 {
            let t = t0 + (t1 - t0) * f64::from(i) / 100.0;
            let a = made.curve.evaluate_point(&k, t).unwrap();
            let s = (t - t0) / (t1 - t0);
            let gap = det::hypot(
                a.x - (p0.x + s * (p1.x - p0.x)),
                a.y - (p0.y + s * (p1.y - p0.y)),
            );
            assert!(gap <= made.max_dist_to_surf + 1e-12, "at {t}: {gap:e}");
        }
        // the box's own trim passes the check and is kept to the bit
        let kept = compact_refused_trim(
            &k,
            &b,
            eu,
            CreatedUvTrimCurve {
                curve: trim.clone(),
                max_dist_to_surf: 0.0,
                max_deviation: None,
            },
        )
        .unwrap();
        assert_eq!(format!("{:?}", kept.curve), format!("{trim:?}"));
    }

    #[test]
    fn finish_respects_hold_trim_raise_and_validate_only() {
        let call_finish = |k: &Kernel, b: &mut Brep, e: EdgeId| {
            let mut max_dist = 1.0e-2;
            let mut max_dev = None;
            finish(k, b, e, 2, false, &mut max_dist, &mut max_dev, 0.0).unwrap();
            b.edge(e).unwrap().tolerance
        };

        let (k, mut held_brep, edges) = sphere_edges(Point3::ZERO);
        let (e, _, _) = edges[0];
        let orig_tol = held_brep.edge(e).unwrap().tolerance;
        assert_eq!(orig_tol, 1e-5);
        let held_tol = k.with_held_trim_raise_ref(|k| call_finish(k, &mut held_brep, e));
        assert_eq!(held_tol, orig_tol);

        let (k, mut val_brep, edges) = sphere_edges(Point3::ZERO);
        let (e, _, _) = edges[0];
        val_brep.set_validate_only(true);
        let val_tol = call_finish(&k, &mut val_brep, e);
        assert_eq!(val_tol, orig_tol);

        let (k, mut normal_brep, edges) = sphere_edges(Point3::ZERO);
        let (e, _, _) = edges[0];
        let normal_tol = call_finish(&k, &mut normal_brep, e);
        assert!(
            normal_tol > orig_tol,
            "expected ordinary finish(ii=2) to raise tolerance from {orig_tol}, got {normal_tol}"
        );
    }

    #[test]
    fn evaluate_binormal_reads_inside_edge_interval_at_c0_knot() {
        use crate::nurbs::knots::Side;
        use crate::primitive::api_primitives::create_box;

        let mut k = Kernel::default();
        let mut b = create_box(&mut k, Point3::ZERO, 2.0, 2.0, 2.0).unwrap();

        // Find a planar face on z = 0 and one of its loop edgeuses.
        let (eu, e) = b
            .edgeuses()
            .ids()
            .find_map(|eu| {
                let e = b.edgeuse(eu).ok()?.edge?;
                let f = super::super::p1::face(&b, eu).ok()??;
                let s = b.face(f).ok()?.surface.as_ref()?;
                let p = s.evaluate_point(&k, Point2::new(0.0, 0.0)).ok()?;
                let n = s
                    .evaluate_normal(&k, Point2::new(0.0, 0.0), Side::Left, Side::Left)
                    .ok()?;
                (p.z.abs() < 1e-9 && n.z.abs() > 0.99).then_some((eu, e))
            })
            .unwrap();

        // Build one composite curve with a 90-degree C0 kink at `t = 1.0`:
        // `[0, 1]` runs along `+X` (`(0,0,0) -> (1,0,0)`),
        // `[1, 2]` runs along `+Y` (`(1,0,0) -> (1,1,0)`).
        let seg1 =
            BSplineCurve::create_line_segment(3, Point3::ZERO, Point3::new(1.0, 0.0, 0.0)).unwrap();
        let seg2 = BSplineCurve::create_line_segment(
            3,
            Point3::new(1.0, 0.0, 0.0),
            Point3::new(1.0, 1.0, 0.0),
        )
        .unwrap();
        let mut pieces = vec![seg1, seg2];
        let joined = BSplineCurve::create_by_joining(&mut pieces, None).unwrap();
        let nat = joined.natural_interval();
        let kink = 0.5 * (nat.min() + nat.max());
        b.edge_mut(e).unwrap().curve = Some(Curve::from(joined));
        b.edgeuse_mut(eu).unwrap().uv_trim_curve = None;

        // Sub-edge ending at `kink` (`[min, kink]`): must read the `+X` span
        // (`from_left = false` -> `knots::Side::Right`, span `(u-, kink]`), so its
        // binormal on the z = 0 plane lies along `+-Y`.
        b.edge_mut(e).unwrap().interval = Extent1d::from_min_max(nat.min(), kink);
        let upper =
            evaluate_binormal(&k, &mut b, eu, kink, true, &BinormalOptions::default()).unwrap();
        assert!(
            upper.binormal.y.abs() > 0.99 && upper.binormal.x.abs() < 1e-6,
            "upper endpoint at C0 knot must use left span (+X -> binormal +-Y), got {:?}",
            upper.binormal
        );

        // Sub-edge starting at `kink` (`[kink, max]`): must read the `+Y` span
        // (`from_left = true` -> `knots::Side::Left`, span `[kink, u+)`), so its
        // binormal on the z = 0 plane lies along `+-X`.
        b.edge_mut(e).unwrap().interval = Extent1d::from_min_max(kink, nat.max());
        let lower =
            evaluate_binormal(&k, &mut b, eu, kink, true, &BinormalOptions::default()).unwrap();
        assert!(
            lower.binormal.x.abs() > 0.99 && lower.binormal.y.abs() < 1e-6,
            "lower endpoint at C0 knot must use right span (+Y -> binormal +-X), got {:?}",
            lower.binormal
        );
    }

    /// A pole-straightened 2D trim holds no z in any control point, whether its points came in
    /// with z = 0 (as a drop onto a face leaves them) or with no z, rational or not.
    #[test]
    fn a_straightened_two_d_trim_holds_no_z_in_any_control_point() {
        use crate::nurbs::crv_basic::Curve as Nurb;
        use crate::nurbs::math::{CPoint, NOW, NOZ};
        for (z, rational) in [(0.0, false), (NOZ, false), (0.0, true), (NOZ, true)] {
            let w = |i: usize| if rational { 1.0 + 0.25 * i as f64 } else { NOW };
            let pw: Vec<CPoint> = (0..4)
                .map(|i| {
                    let (x, y) = (0.25 * i as f64, if i == 0 { 0.0 } else { 1.0 });
                    let s = if rational { w(i) } else { 1.0 };
                    CPoint::new(x * s, y * s, z, w(i))
                })
                .collect();
            let knots = vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0];
            let trim = BSplineCurve::from_nurb(Nurb::new(pw, 3, knots).unwrap(), 2, false);
            // the first two points on the line into the pole, the others kept
            let moved: Vec<([f64; 2], f64)> = (0..4)
                .map(|i| {
                    let p = if i < 2 {
                        [0.25, 0.5 * i as f64]
                    } else {
                        [0.25 * i as f64, 1.0]
                    };
                    (p, if rational { w(i) } else { 1.0 })
                })
                .collect();
            let out = with_control_points(&trim, &moved, rational).unwrap();
            assert_eq!(out.dim(), 2, "z {z}, rational {rational}");
            let zs: Vec<f64> = out.control_points().unwrap().iter().map(|c| c.z).collect();
            assert!(
                zs.iter().all(|&z| z == NOZ),
                "z {z}, rational {rational}: {zs:?}"
            );
            let at = out.evaluate_point(0.0).unwrap();
            assert!((at.x - 0.25).abs() < 1e-12 && at.y.abs() < 1e-12, "{at:?}");
        }
    }

    /// A trim into a pole whose end span strays off its meridian takes the parameter the trim has
    /// at that span's end (solidcraft#32235). The patch is the flat triangle
    /// `S(u, v) = v (1 - u, u, 0)`, its side `v = 0` the pole at the origin; the edge is the
    /// meridian `u = 0`, from the pole to (1, 0, 0), so the exact trim is `(0, t)`. The trim is
    /// two cubic spans of it meeting at `t = 1/8`, the pole's end thrown to `u = -0.5` and the
    /// control point after it to `u = 40`: they go back to `u = 0`, at either end of the trim,
    /// and nothing else moves. So do those of a trim thrown only inside the domain, at both
    /// points or at the second alone. The exact trim comes back as it was, and so does one whose
    /// control points past the end span are not on one meridian (`u = 0.3`, then 0): it has no
    /// meridian to take, and the straight course into the pole, which an exact pole's end gets
    /// then, is not proved. The same holds where the pole's two stored points are 3e-11 apart, a
    /// rounding at 2e5: a side collapsed within the surface's tolerance and not exactly. A second
    /// point 5e-7 off strays by 6e-8 at the span's end, below the 1e-7 the proof resolves, and
    /// stays; one 1e-4 off goes back. A trim whose first two points coincide at the pole, at
    /// `u = 1`, has them spread evenly along `u = 0`, on either patch.
    #[test]
    fn a_trim_thrown_off_the_surface_at_a_pole_takes_its_own_parameter() {
        use crate::nurbs::b_spline_surface::BSplineSurface;
        use crate::nurbs::crv_basic::Curve as Nurb;
        use crate::nurbs::math::{CPoint, NOW, NOZ};
        use crate::nurbs::srf_basic::Surface as Net;
        let p = |x: f64, y: f64| CPoint::new(x, y, 0.0, NOW);
        let k = Kernel::default();
        let patch = |apart: f64| -> Surface {
            let rows = vec![
                vec![p(0.0, 0.0), p(1.0, 0.0)],
                vec![p(0.0, apart), p(0.0, 1.0)],
            ];
            let ends = vec![0.0, 0.0, 1.0, 1.0];
            let net = Net::new(rows, 1, 1, ends.clone(), ends).unwrap();
            Surface::from(BSplineSurface::from_gw_nurb(&net))
        };
        let (exact, rounded) = (patch(0.0), patch(3e-11));
        let sides = |s: &Surface| {
            let found = s.get_singularities(&k, false, false).unwrap();
            (found.singular != 0, found.approx_singular != 0)
        };
        assert_eq!((sides(&exact).0, sides(&rounded)), (true, (false, true)));
        let edge = Extent1d::from_min_max(0.0, 1.0);
        let vs = [
            0.0,
            1.0 / 24.0,
            1.0 / 12.0,
            0.125,
            5.0 / 12.0,
            17.0 / 24.0,
            1.0,
        ];
        let run = |surface: &Surface, us: [f64; 7], second: f64, reversed: bool| {
            let mut given = vs;
            given[1] = second;
            let mut uv: Vec<[f64; 2]> = us.iter().zip(given).map(|(&u, v)| [u, v]).collect();
            let (mut knot, mut line) = (0.125, [Point3::ZERO, Point3::new(1.0, 0.0, 0.0)]);
            if reversed {
                uv.reverse();
                knot = 0.875;
                line.reverse();
            }
            let knots = [vec![0.0; 4], vec![knot; 3], vec![1.0; 4]].concat();
            let points = uv.iter().map(|c| CPoint::new(c[0], c[1], NOZ, NOW));
            let trim = Nurb::new(points.collect(), 3, knots).unwrap();
            let trim = Curve::from(BSplineCurve::from_nurb(trim, 2, false));
            let curve = BSplineCurve::create_line_segment(3, line[0], line[1]).unwrap();
            let out =
                straighten_pole_ends(&k, surface, &Curve::from(curve), &edge, trim, 1e-5).unwrap();
            let points = out.b_spline_base().unwrap().control_points().unwrap();
            let mut got: Vec<[f64; 2]> = points.iter().map(|c| [c.x, c.y]).collect();
            if reversed {
                got.reverse();
            }
            for (g, v) in got.iter().zip(vs) {
                assert!((g[1] - v).abs() <= 1e-15, "{g:?}: v {v}");
            }
            got.iter().map(|g| g[0]).collect::<Vec<f64>>()
        };
        for (surface, reversed) in [
            (&exact, false),
            (&exact, true),
            (&rounded, false),
            (&rounded, true),
        ] {
            let us = |us: [f64; 7]| run(surface, us, vs[1], reversed);
            let stacked = [1.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0];
            assert_eq!(run(surface, stacked, 0.0, reversed), [0.0; 7], "{reversed}");
            let thrown = [-0.5, 40.0, 0.0, 0.0, 0.0, 0.0, 0.0];
            assert_eq!(us(thrown), [0.0; 7], "{reversed}");
            assert_eq!(us([0.0; 7]), [0.0; 7], "{reversed}");
            let inside = [0.5, 0.9, 0.0, 0.0, 0.0, 0.0, 0.0];
            assert_eq!(us(inside), [0.0; 7], "{reversed}");
            let bulged = [0.0, 0.02, 0.0, 0.0, 0.0, 0.0, 0.0];
            assert_eq!(us(bulged), [0.0; 7], "{reversed}");
            let off = [-0.5, 40.0, 0.3, 0.3, 0.0, 0.0, 0.0];
            assert_eq!(us(off), off, "{reversed}");
            if !sides(surface).0 {
                let slight = [0.0, 5e-7, 0.0, 0.0, 0.0, 0.0, 0.0];
                assert_eq!(us(slight), slight, "{reversed}");
                let within = [0.0, 1e-4, 0.0, 0.0, 0.0, 0.0, 0.0];
                assert_eq!(us(within), [0.0; 7], "{reversed}");
            }
        }
    }

    #[test]
    fn plane_affine_fast_path_matches_raised_and_line_trim_bounds_on_box() {
        use crate::primitive::api_primitives::create_box;

        // 1. Exact box planar edges: fast path certifies both UV Line and BSpline trims <= tol.
        let mut k = Kernel::default();
        let mut b = create_box(&mut k, Point3::ZERO, 2.0, 3.0, 4.0).unwrap();
        let mut checked = 0usize;
        let eus: Vec<EdgeuseId> = b.edgeuses().ids().collect();
        for eu in eus {
            let Some(e) = edge(&b, eu).unwrap() else {
                continue;
            };
            let _ = get_or_create_uv_trim_curve(&k, &mut b, eu, false, false, true).unwrap();
            let Some(trim) = b.edgeuse(eu).unwrap().uv_trim_curve.clone() else {
                continue;
            };
            let tol = b.edge(e).unwrap().tolerance;
            let b_within = raised_trim_bound(&k, &b, eu, &trim, tol, true)
                .unwrap()
                .unwrap();
            let b_settle = raised_trim_bound(&k, &b, eu, &trim, tol, false)
                .unwrap()
                .unwrap();
            assert!(
                b_within <= tol,
                "exact box edge within bound {b_within:e} > {tol:e}"
            );
            assert!(
                b_settle <= tol,
                "exact box edge settle bound {b_settle:e} > {tol:e}"
            );
            if let CurveKind::Line(l) = trim.kind() {
                let b_line = line_trim_bound(&k, &b, eu, l, tol, [tol, f64::INFINITY])
                    .unwrap()
                    .unwrap();
                assert!(b_line <= tol, "line_trim_bound {b_line:e} > {tol:e}");
            } else {
                assert!(trim_deviation_within(&k, &b, eu, &trim, tol, tol).unwrap());
                let b_same = trim_same_parameter_deviation_bound(
                    &k,
                    &b,
                    eu,
                    &trim,
                    tol,
                    [tol, f64::INFINITY],
                    None,
                )
                .unwrap()
                .unwrap();
                assert!(b_same <= tol, "same-param bound {b_same:e} > {tol:e}");
            }
            checked += 1;
        }
        assert!(checked > 0, "expected box edges with UV trims");

        // 2. Moved trim (1e-4 off edge): fast path rejects (> tol) and falls back cleanly.
        let (k, b, e, x) = box_with_moved_trim(1e-4);
        let tol = b.edge(e).unwrap().tolerance;
        let trim = b.edgeuse(x).unwrap().uv_trim_curve.clone().unwrap();
        let moved_bound = raised_trim_bound(&k, &b, x, &trim, tol, true)
            .unwrap()
            .unwrap();
        assert!(
            (0.9e-4..=1.2e-4).contains(&moved_bound),
            "moved trim bound must reflect 1e-4 offset, got {moved_bound:e}"
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
