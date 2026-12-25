
    use super::*;
    use crate::nurbs::math::CPoint;

    /// The quadratic `UV(t) = (t, -d - (t - 1/2)^2)` on `[0, 1]`, as a Bezier curve.
    fn dipping_uv_piece(d: f64) -> BSplineCurve {
        let pw = [
            CPoint::new(0.0, -d - 0.25, NOZ, NOW),
            CPoint::new(0.5, -d + 0.25, NOZ, NOW),
            CPoint::new(1.0, -d - 0.25, NOZ, NOW),
        ];
        BSplineCurve::from_data(2, 2, 5, 2, &pw, &[0.0, 0.0, 0.0, 1.0, 1.0, 1.0])
            .expect("a quadratic")
    }

    /// #21744 review (CodeRabbit): the piece `(t, -d - (t - 1/2)^2)`, `d = EFF_ZERO_SQRT /
    /// 4`, stays below the domain `[0, 1]^2` and never crosses its boundary, so no crossing
    /// cuts it, and its midpoint `(1/2, -d)` is inside within the UV point tolerance. Its
    /// ends `(0, -d - 1/4)` and `(1, -d - 1/4)` are `d + 1/4` outside, and the whole-piece
    /// test finds one of them. Without it the midpoint test alone kept the piece.
    #[test]
    fn a_piece_outside_with_its_midpoint_within_tolerance_is_refused() {
        let d = EFF_ZERO_SQRT / 4.0;
        let domain = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let piece = dipping_uv_piece(d);
        let mid = piece.evaluate_point(0.5).expect("the midpoint");
        let (inside, _) = domain.contains_point_dist(
            Point2::new(mid.x, mid.y),
            EFF_ZERO_SQRT * (1.0 + mid.max_dimension()),
        );
        assert!(inside, "the midpoint {mid:?} passes the midpoint test");
        assert_eq!(
            uv_piece_in_domain(&piece, &domain).expect("checked"),
            PieceInDomain::Outside(d + 0.25)
        );
    }

    /// The same parabola raised wholly into the domain (`d = -1/2`: `v` in `[1/4, 1/2]`)
    /// is certified inside. So is one whose control polygon leaves the domain while the
    /// curve does not: `d = -1/4 - 1e-3` puts the curve's `v` in `[1e-3, 1/4 + 1e-3]` and
    /// its middle control point at `v = 1/2 + 1e-3`, above a domain topped at `0.3`; one
    /// halving brings each half's control points to `v <= 1/4 + 1e-3`.
    #[test]
    fn a_piece_inside_is_certified_inside() {
        let domain = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        assert_eq!(
            uv_piece_in_domain(&dipping_uv_piece(-0.5), &domain).expect("checked"),
            PieceInDomain::Inside
        );
        let low_top = Extent2d::from_bounds(0.0, 0.0, 1.0, 0.3);
        assert_eq!(
            uv_piece_in_domain(&dipping_uv_piece(-0.25 - 1e-3), &low_top).expect("checked"),
            PieceInDomain::Inside
        );
    }

    /// [`remove_joint_copies`] with no cap: the bound alone.
    fn remove_exact_joint_knot(curve: &mut BSplineCurve, at: f64) -> Result<f64> {
        Ok(remove_joint_copies(curve, at, usize::MAX)?.1)
    }

    #[test]
    fn periodic_branch_ambiguity_is_not_an_unmated_edge() {
        let error = mating_result::<()>(Err(SolidError::offset(
            OP_MATE,
            OffsetFailure::PeriodicBranchAmbiguous,
        )))
        .unwrap_err();
        let failure = error.failure().unwrap();
        assert_eq!(failure.operation, OP_MATE);
        assert_eq!(failure.kind(), crate::error::ErrorKind::Unsupported);
        assert!(!error.is_defect());
        assert_eq!(
            failure.reason,
            Reason::Offset(OffsetFailure::PeriodicBranchAmbiguous)
        );
        assert_eq!(
            mating_result::<()>(Err(SolidError::Unsupported {
                operation: OP_MATE,
                reason: "ordinary trim miss",
            }))
            .unwrap(),
            None
        );
        assert_eq!(
            mating_result::<()>(Err(failed(OP_MATE, OffsetFailure::ExtendedEdgeUntrimmed)))
                .unwrap(),
            None
        );
        // a defect is passed on, never read as an edge that does not mate
        let defect =
            mating_result::<()>(Err(defect(OP_MATE, SSI_UV_CURVE_KIND, SM_ERR))).unwrap_err();
        assert!(defect.is_defect());
        assert_eq!(defect.upstream_status(), Some(SM_ERR));
        assert_eq!(mating_result(Ok(())).unwrap(), Some(()));
    }

    /// The cubic of the joint-knot tests (simple knot `1`, ends `0` and `2.5`), moved by
    /// `offset` along every axis, cut at `cut` and joined back: the joint knot `cut` at
    /// full multiplicity. With `kink`, the joint's control point (the one the curve passes
    /// through there) is moved by `kink` along `y`, which makes the joint a corner.
    fn rejoined_cubic(offset: f64, cut: f64, kink: f64) -> (BSplineCurve, f64) {
        let k = Kernel::default();
        let o = offset;
        let pw = [
            CPoint::new(o, o, o, NOW),
            CPoint::new(1.0 + o, 2.0 + o, 0.5 + o, NOW),
            CPoint::new(3.0 + o, 3.0 + o, -1.0 + o, NOW),
            CPoint::new(4.0 + o, 1.0 + o, 2.0 + o, NOW),
            CPoint::new(6.0 + o, o, 1.0 + o, NOW),
        ];
        let u = [0.0, 0.0, 0.0, 0.0, 1.0, 2.5, 2.5, 2.5, 2.5];
        let whole = BSplineCurve::from_data(3, 4, 8, 3, &pw, &u).unwrap();
        let mut head = Curve::from(whole.clone_exact());
        let tail = head.create_by_split_curve(&k, cut).unwrap();
        let piece = |c: &Curve| match c.kind() {
            CurveKind::BSpline(b) => b.clone_exact(),
            _ => panic!("not a B-spline"),
        };
        let mut segments = [piece(&head), piece(&tail)];
        let (mut joined, breaks) =
            BSplineCurve::create_by_joining_with_breaks(&mut segments, Some(&[true, true]))
                .unwrap();
        let at = breaks[1];
        assert_eq!(at, cut);
        if kink != 0.0 {
            let on = joined.evaluate_point(at).unwrap();
            let i = (0..joined.number_control_points().unwrap())
                .find(|&i| {
                    let (p, _) = joined
                        .control_point(ControlPointForm::EuclideanRational, i)
                        .unwrap();
                    p.distance(on) <= 1e-9 * (1.0 + offset.abs())
                })
                .expect("the curve passes through a control point at its joint");
            let (p, _) = joined
                .control_point(ControlPointForm::EuclideanRational, i)
                .unwrap();
            let moved = Point3::new(p.x, p.y + kink, p.z);
            joined
                .set_control_point(ControlPointForm::NonRational, i, moved, 1.0)
                .unwrap();
        }
        (joined, at)
    }

    /// A 3D curve and its two UV curves keep one knot vector at the joint
    /// (`docs/ssi.md` section 8, invariant 5): when one of them turns there (kink 1e-6),
    /// all three keep every copy of the knot, though the other two alone would lose them;
    /// when all three are smooth, all three lose the copies, and the 3D curve's bound is
    /// returned.
    #[test]
    fn a_joint_knot_is_kept_or_dropped_in_all_three_curves_together() {
        let kept = rejoined_cubic(0.0, 1.7, 0.0).0.knots(None).unwrap();
        assert_eq!(kept, (vec![0.0, 1.0, 1.7, 2.5], vec![4, 1, 3, 4]));
        let (smooth, at) = rejoined_cubic(0.0, 1.7, 0.0);
        let (kinked, at_kinked) = rejoined_cubic(0.0, 1.7, 1e-6);
        assert_eq!(at, at_kinked);
        for turning in 0..3 {
            let mut joined: [(BSplineCurve, f64); 3] = core::array::from_fn(|i| {
                if i == turning {
                    (kinked.clone_exact(), at)
                } else {
                    (smooth.clone_exact(), at)
                }
            });
            assert_eq!(remove_exact_joint_knot_together(&mut joined).unwrap(), 0.0);
            for (curve, _) in &joined {
                assert_eq!(curve.knots(None).unwrap(), kept, "{turning}");
            }
        }
        let mut joined: [(BSplineCurve, f64); 3] =
            core::array::from_fn(|_| (smooth.clone_exact(), at));
        let bound = remove_exact_joint_knot_together(&mut joined).unwrap();
        assert!(bound > 0.0, "{bound}");
        for (curve, _) in &joined {
            assert_eq!(
                curve.knots(None).unwrap(),
                (vec![0.0, 1.0, 2.5], vec![4, 1, 4])
            );
        }
    }

    /// When one of the three curves can lose only some copies of the joint knot, all three
    /// lose exactly that many: a cubic that already had a simple knot at the cut loses 2
    /// of its 3 copies, the rejoined cubic without one would lose all 3, and all three end
    /// with one copy left. The 3D curve's bound is its two copies' tolerance, rounded up.
    #[test]
    fn a_joint_knot_is_reduced_in_all_three_curves_to_the_fewest_removable() {
        let k = Kernel::default();
        let pw = [
            CPoint::new(0.0, 0.0, 0.0, NOW),
            CPoint::new(1.0, 2.0, 0.5, NOW),
            CPoint::new(2.0, 3.0, -0.5, NOW),
            CPoint::new(3.0, 3.0, -1.0, NOW),
            CPoint::new(4.0, 1.0, 2.0, NOW),
            CPoint::new(6.0, 0.0, 1.0, NOW),
        ];
        let u = [0.0, 0.0, 0.0, 0.0, 1.0, 1.7, 2.5, 2.5, 2.5, 2.5];
        let whole = BSplineCurve::from_data(3, 5, 9, 3, &pw, &u).unwrap();
        let mut head = Curve::from(whole.clone_exact());
        let tail = head.create_by_split_curve(&k, 1.7).unwrap();
        let piece = |c: &Curve| match c.kind() {
            CurveKind::BSpline(b) => b.clone_exact(),
            _ => panic!("not a B-spline"),
        };
        let mut segments = [piece(&head), piece(&tail)];
        let (had_knot, breaks) =
            BSplineCurve::create_by_joining_with_breaks(&mut segments, Some(&[true, true]))
                .unwrap();
        assert_eq!(breaks[1], 1.7);
        let joined_at = (vec![0.0, 1.0, 1.7, 2.5], vec![4, 1, 3, 4]);
        assert_eq!(had_knot.knots(None).unwrap(), joined_at);
        let mut alone = had_knot.clone_exact();
        assert_eq!(
            remove_joint_copies(&mut alone, 1.7, usize::MAX).unwrap().0,
            2
        );
        let (smooth, at) = rejoined_cubic(0.0, 1.7, 0.0);
        assert_eq!(smooth.knots(None).unwrap(), joined_at);
        let tol = joint_knot_tolerance(&had_knot).unwrap();
        for first in 0..3 {
            let mut joined: [(BSplineCurve, f64); 3] = core::array::from_fn(|i| {
                if i == first {
                    (had_knot.clone_exact(), at)
                } else {
                    (smooth.clone_exact(), at)
                }
            });
            let bound = remove_exact_joint_knot_together(&mut joined).unwrap();
            if first == 0 {
                assert_eq!(bound, (Ivl::from(2.0) * Ivl::from(tol)).hi);
            }
            for (curve, _) in &joined {
                assert_eq!(
                    curve.knots(None).unwrap(),
                    (vec![0.0, 1.0, 1.7, 2.5], vec![4, 1, 1, 4]),
                    "{first}"
                );
            }
        }
    }

    /// The joint-knot decision depends on the curve's shape, not on where it lies. The
    /// cubic rejoined at 1.7, moved 1000 out along every axis, loses its knot as at the
    /// origin, within the same bound. With a kink of 1e-10 at the joint it keeps its knot,
    /// at the origin and moved out alike, though a tolerance scaled by the largest
    /// coordinate (1e-9 out there) would take the kink's knot out.
    #[test]
    fn a_joint_far_from_the_origin_is_decided_as_at_the_origin() {
        // the curve's extent is 6 wherever it lies: tolerance EFF_ZERO (1 + 6)
        let tol = 7.0 * EFF_ZERO * (1.0 + 1e-12);
        for offset in [0.0, 1000.0] {
            let (mut smooth, at) = rejoined_cubic(offset, 1.7, 0.0);
            let whole = rejoined_cubic(offset, 1.7, 0.0).0;
            let bound = remove_exact_joint_knot(&mut smooth, at).unwrap();
            assert!(bound > 0.0 && bound <= 3.0 * tol, "{offset}: {bound}");
            assert_eq!(
                smooth.knots(None).unwrap(),
                (vec![0.0, 1.0, 2.5], vec![4, 1, 4])
            );
            for j in 0..=25 {
                let t = 0.1 * f64::from(j);
                let a = whole.evaluate_point(t).unwrap();
                let b = smooth.evaluate_point(t).unwrap();
                assert!(a.distance(b) <= bound, "{offset} {t}: {a:?} {b:?}");
            }

            let (mut kinked, at) = rejoined_cubic(offset, 1.7, 1e-10);
            let before = kinked.knots(None).unwrap();
            assert_eq!(
                remove_exact_joint_knot(&mut kinked, at).unwrap(),
                0.0,
                "{offset}"
            );
            assert_eq!(kinked.knots(None).unwrap(), before);
        }
        // a tolerance from the largest coordinate, 1e-12 (1 + 1002) out there, takes the
        // kink's knot out
        let (mut kinked, at) = rejoined_cubic(1000.0, 1.7, 1e-10);
        let by_coordinate = (Ivl::from(EFF_ZERO) * (Ivl::from(1.0) + Ivl::from(1002.0))).hi;
        assert!(kinked.remove_knot_certified(at, 3, by_coordinate).unwrap() > 0);
    }

    /// A vertex move with a NaN distance or a NaN tolerance does not fit.
    #[test]
    fn a_vertex_move_with_a_nan_does_not_fit() {
        assert!(move_within(1e-6, 1e-5));
        assert!(move_within(1e-5, 1e-5));
        assert!(!move_within(2e-5, 1e-5));
        assert!(!move_within(f64::NAN, 1e-5));
        assert!(!move_within(1e-6, f64::NAN));
        assert!(!move_within(f64::NAN, f64::NAN));
        assert_eq!(smallest_tolerance(&[1e-5, 2e-6, 1e-4]), Some(2e-6));
        assert_eq!(smallest_tolerance(&[f64::NAN, 1e-5]), None);
        assert_eq!(smallest_tolerance(&[1e-5, f64::NAN]), None);
        assert_eq!(smallest_tolerance(&[]), None);
    }

    /// A circle of radius 5 about `(10, 15)` from `start_deg` to `end_deg`, in the plane
    /// z = 10 (`dim` 3) or as the UV curve of that plane read as `(u, v) = (x, y)` (`dim`
    /// 2): one parametrisation, so the 3D curve is the UV curve lifted for every `t`.
    fn rim(dim: u64, start_deg: f64, end_deg: f64) -> Curve {
        let frame = Axis2Placement::new(Point3::new(10.0, 15.0, 10.0), Vec3::X, Vec3::Y);
        Curve::from(
            BSplineCurve::create_circle_segment(
                dim,
                &frame,
                5.0,
                start_deg,
                end_deg,
                NurbCircleParam::Quadratic,
            )
            .unwrap(),
        )
    }

    /// #34385 review (CodeRabbit): a closed edge's offset curve started at its crossing
    /// with a kept tangent edge, as `ExtendTrimEdges` then trims it. Its 3D curve and its
    /// UV curve are started there together, so both run over `[at, at + 2 pi r-length]`
    /// and the extension's common trim to that interval takes both, with the 3D curve
    /// still the lifted UV curve (the plane `(u, v, 10)`) all round and its old point at
    /// `at` its new start. Started alone, the 3D curve's interval runs past the UV
    /// curve's end and that trim fails: the 3D curve must not move without its UV curves.
    #[test]
    fn a_closed_edges_curves_are_started_again_together() {
        let k = Kernel::default();
        let (c3, uv) = (rim(3, 0.0, 360.0), rim(2, 0.0, 360.0));
        let ivl = c3.natural_interval();
        let at = ivl.min() + 0.3 * ivl.length();
        let old_at = c3.evaluate_point(&k, at).unwrap();
        let restarted = reseated_b_splines(&k, &[&c3, &uv], at).expect("both closed");
        let [c3_new, uv_new] = <[BSplineCurve; 2]>::try_from(restarted)
            .unwrap()
            .map(Curve::from);
        let new_ivl = c3_new.natural_interval();
        assert!((new_ivl.min() - at).abs() < 1e-12, "{new_ivl:?}");
        assert!(
            (new_ivl.length() - ivl.length()).abs() < 1e-12,
            "{new_ivl:?}"
        );
        assert!(c3_new.evaluate_point(&k, at).unwrap().distance(old_at) < 1e-9);
        // the extension's trim of the 3D curve and its UV curve to the edge's interval
        let ti = crate::surface::surface::exact_pieces::common_trim_interval(
            &k,
            &[&c3_new, &uv_new],
            new_ivl,
            OP_EXTEND,
        )
        .expect("one interval for both");
        let mut trimmed = [c3_new, uv_new];
        for c in &mut trimmed {
            crate::surface::surface::exact_pieces::trim_unsnapped(&k, c, ti, OP_EXTEND)
                .expect("each trims");
        }
        let [c3_new, uv_new] = trimmed;
        for i in 0..=16 {
            let t = ti.min() + ti.length() * f64::from(i) / 16.0;
            let p = c3_new.evaluate_point(&k, t).unwrap();
            let q = uv_new.evaluate_point(&k, t).unwrap();
            assert!(
                p.distance(Point3::new(q.x, q.y, 10.0)) < 1e-9,
                "{t}: {p:?} against {q:?}"
            );
        }
        // the 3D curve started alone: its UV curve cannot follow it to the new end
        let mut stale_uv = uv.copy(&k).unwrap();
        assert!(crate::surface::surface::exact_pieces::trim_unsnapped(
            &k,
            &mut stale_uv,
            new_ivl,
            OP_EXTEND
        )
        .is_err());
    }

    /// #34385 review (CodeRabbit): an open candidate (half the rim, the piece of a closed
    /// section cut at a surface's seam) is not started again, and that is no error: the
    /// mate goes on to its other candidates. Nor is a closed 3D curve whose UV curve is
    /// closed only round a periodic surface (the rim on a cylinder, `u` from 0 to 2 pi at
    /// one `v`: its pieces are not end to end in UV); nor one whose UV curve has another
    /// interval; nor at the old seam.
    #[test]
    fn curves_that_cannot_all_start_again_stay_as_they_were() {
        let k = Kernel::default();
        let half = rim(3, 0.0, 180.0);
        let ivl = half.natural_interval();
        let mid = ivl.min() + 0.5 * ivl.length();
        assert!(reseated_b_splines(&k, &[&half, &rim(2, 0.0, 180.0)], mid).is_none());
        assert!(reseated_b_splines(&k, &[&half], mid).is_none());

        let whole = rim(3, 0.0, 360.0);
        let ivl = whole.natural_interval();
        let at = ivl.min() + 0.3 * ivl.length();
        let line = |a: f64, b: f64| {
            let pw = [
                CPoint::new(0.0, 4.0, NOZ, NOW),
                CPoint::new(std::f64::consts::TAU, 4.0, NOZ, NOW),
            ];
            Curve::from(BSplineCurve::from_data(2, 1, 3, 1, &pw, &[a, a, b, b]).unwrap())
        };
        let round_cylinder = line(ivl.min(), ivl.max());
        assert!(reseated_b_splines(&k, &[&whole, &round_cylinder], at).is_none());
        let other_interval = line(ivl.min(), ivl.max() + 1.0);
        assert!(reseated_b_splines(&k, &[&whole, &other_interval], at).is_none());
        assert!(reseated_b_splines(&k, &[&whole, &rim(2, 0.0, 360.0)], ivl.min()).is_none());
    }

    /// A quarter circle of radius 18 continued ten of its lengths each way, as
    /// `ExtendTrimEdges` continues an edge's UV trim curve, runs round its circle several
    /// times: its two ends and its middle are each passed more than once, every passage of
    /// one of them the same point. Whichever passage of the middle the edge's middle drops
    /// onto, the two ends are taken on that turn, however their passages are listed: the
    /// curve between them is the quarter (it stays in the quarter's quadrant and passes
    /// the middle once), not the other three quarters nor more than a turn. A solution at
    /// another point stays a candidate, and nothing is dropped where the nearest the base
    /// vertex is such a point or the curve misses the image.
    #[test]
    fn a_continued_arcs_ends_are_taken_on_one_turn() {
        let k = Kernel::default();
        let quarter = BSplineCurve::create_circle_segment(
            3,
            &Axis2Placement::default(),
            18.0,
            0.0,
            90.0,
            NurbCircleParam::Quadratic,
        )
        .unwrap();
        let own = quarter.natural_interval();
        let reach = 10.0 * own.length();
        let continued = quarter
            .create_extended_curve(own.min() - reach, ContinuityType::G1G2, true)
            .unwrap()
            .unwrap()
            .create_extended_curve(own.max() + reach, ContinuityType::G1G2, true)
            .unwrap()
            .unwrap();
        let curve = Curve::from(continued);
        let whole = curve.natural_interval();
        assert!(whole.min() < own.min() - 9.0 * own.length());
        assert!(whole.max() > own.max() + 9.0 * own.length());
        let at = |t: f64| curve.evaluate_point(&k, t).unwrap();
        // the curve's passages of a point: where its distance to it, sampled 64 times a
        // quarter's length, has a minimum, narrowed to the point itself
        let passages_of = |point: Point3| {
            let off = |t: f64| distance(at(t), point);
            let step = own.length() / 64.0;
            let mut passages = Vec::new();
            let mut t = whole.min() + step;
            while t + step <= whole.max() {
                if off(t) < off(t - step) && off(t) <= off(t + step) {
                    let (mut low, mut high) = (t - step, t + step);
                    for _ in 0..80 {
                        let third = (high - low) / 3.0;
                        if off(low + third) < off(high - third) {
                            high -= third;
                        } else {
                            low += third;
                        }
                    }
                    let t = 0.5 * (low + high);
                    if off(t) < 1e-6 {
                        passages.push(t);
                    }
                }
                t += step;
            }
            passages
        };
        let (start, end) = (Point3::new(18.0, 0.0, 0.0), Point3::new(0.0, 18.0, 0.0));
        let half = 18.0 * std::f64::consts::FRAC_1_SQRT_2;
        let middle = Point3::new(half, half, 0.0);
        let (starts, ends, middles) = (passages_of(start), passages_of(end), passages_of(middle));
        assert!(starts.len() > 1 && ends.len() > 1 && middles.len() > 1);
        // the base vertices: the ends moved 2 off the curve's plane, as an offset leaves them
        let lift = Vec3::new(0.0, 0.0, 2.0);
        let tol = 1e-5;
        for &on in &middles {
            let mut trims = [0.0; 2];
            for (trim, (point, passages)) in trims.iter_mut().zip([(start, &starts), (end, &ends)])
            {
                let kept = passages_on_one_turn(&k, &curve, passages, point, point + lift, on, tol)
                    .unwrap();
                assert_eq!(kept.len(), 1, "{passages:?}");
                *trim = passages[kept[0]];
                // listed the other way round, the same passage
                let reversed: Vec<f64> = passages.iter().rev().copied().collect();
                let kept =
                    passages_on_one_turn(&k, &curve, &reversed, point, point + lift, on, tol)
                        .unwrap();
                assert_eq!(kept.len(), 1);
                assert_eq!(reversed[kept[0]], *trim);
            }
            let [from, to] = trims;
            assert!(distance(at(from), start) < 1e-6 && distance(at(to), end) < 1e-6);
            assert!(from < on && on < to, "{from} {on} {to}");
            let between = middles.iter().filter(|&&m| from < m && m < to).count();
            assert_eq!(between, 1, "{from} to {to} passes the middle once");
            for i in 0..=64 {
                let point = at(from + (to - from) * f64::from(i) / 64.0);
                assert!(point.x > -1e-6 && point.y > -1e-6, "{point:?}");
            }
        }
        // the edge's middle stands for the passage farthest from the curve's ends, the one
        // on the quarter itself (the curve reaches as far either way), however they are
        // listed; its base point is the middle moved 2 off the plane
        let own_middle = middle_passage(&k, &curve, &middles, middle + lift, tol)
            .unwrap()
            .unwrap();
        assert!(
            own.min() < own_middle && own_middle < own.max(),
            "{own_middle}"
        );
        assert!(distance(at(own_middle), middle) < 1e-6);
        let reversed: Vec<f64> = middles.iter().rev().copied().collect();
        assert_eq!(
            middle_passage(&k, &curve, &reversed, middle + lift, tol).unwrap(),
            Some(own_middle)
        );
        // a drop elsewhere is no passage of the nearest one's point
        let mut drops = vec![own.evaluate(0.9)];
        drops.extend(&middles);
        assert_eq!(
            middle_passage(&k, &curve, &drops, middle + lift, tol).unwrap(),
            Some(own_middle)
        );
        assert_eq!(middle_passage(&k, &curve, &[], middle, tol).unwrap(), None);
        // a solution at another point (a third of the way along the quarter) stays, beside
        // the one passage of the image left
        let mut mixed = starts.clone();
        mixed.push(own.evaluate(1.0 / 3.0));
        let other = mixed.len() - 1;
        let kept =
            passages_on_one_turn(&k, &curve, &mixed, start, start + lift, middles[0], tol).unwrap();
        assert_eq!(kept.len(), 2);
        assert_eq!(kept[1], other);
        // where the nearest the base vertex is that other point, the search takes it
        // whatever is kept: everything stays
        let kept =
            passages_on_one_turn(&k, &curve, &mixed, start, at(mixed[other]) + lift, 0.0, tol)
                .unwrap();
        assert_eq!(kept.len(), mixed.len());
        // a curve that misses the image passes it nowhere: its nearest points all stay
        let off_curve = start + Vec3::new(0.0, 0.0, 1.0);
        let kept = passages_on_one_turn(&k, &curve, &starts, off_curve, off_curve + lift, 0.0, tol)
            .unwrap();
        assert_eq!(kept.len(), starts.len());
        // nothing to take from no solution
        assert!(
            passages_on_one_turn(&k, &curve, &[], start, start + lift, 0.0, tol)
                .unwrap()
                .is_empty()
        );
    }

    /// WR-673: an open edge's second trim point is passed over only where it is the first
    /// trim point again, reached round a closed 3D curve (its twin across the seam). An
    /// open edge whose real second point lies within the "same point" tolerance of the
    /// first keeps it, on an open curve and on a closed one alike: a test of the distance
    /// alone (the guard as first retired) passed both over and left the edge with no
    /// second point.
    #[test]
    fn a_short_open_edge_keeps_its_second_trim_point() {
        let k = Kernel::default();
        let tol = 1e-5;
        // an open line: its second point 4e-6 along, within the tolerance of the first
        let line = Curve::from(
            BSplineCurve::create_line_segment(
                3,
                Point3::new(0.0, 0.0, 0.0),
                Point3::new(1.0, 0.0, 0.0),
            )
            .unwrap(),
        );
        let ivl = line.natural_interval();
        let (t0, t) = (ivl.min(), ivl.evaluate(4e-6));
        let near = distance(
            line.evaluate_point(&k, t0).unwrap(),
            line.evaluate_point(&k, t).unwrap(),
        );
        assert!(near > 0.0 && near <= tol, "{near}");
        assert!(!is_first_point_again(&k, &line, t0, t, tol, false).unwrap());

        // a closed circle of radius 10: the seam twin of its start is the first point
        // again; a point 5e-6 along the circle from the start is a real second point
        let circle = Curve::from(
            Ellipse::new_circle(
                &k,
                Point3::new(1.0, 2.0, 3.0),
                Vec3::new(1.0, 0.0, 0.0),
                Vec3::new(0.0, 1.0, 0.0),
                Extent1d::from_min_max(0.0, 360.0),
                10.0,
                &crate::curve::ellipse::EllipseOptions::default(),
            )
            .unwrap(),
        );
        let ivl = circle.natural_interval();
        let (t0, twin) = (ivl.min(), ivl.max());
        let same = distance(
            circle.evaluate_point(&k, t0).unwrap(),
            circle.evaluate_point(&k, twin).unwrap(),
        );
        assert!(same <= tol, "{same}");
        for ends_apart in [false, true] {
            assert!(is_first_point_again(&k, &circle, t0, twin, tol, ends_apart).unwrap());
            assert!(is_first_point_again(&k, &circle, twin, t0, tol, ends_apart).unwrap());
        }
        let step = 5e-6 / (10.0 * 2.0 * PI) * (ivl.max() - ivl.min());
        let short = t0 + step;
        let near = distance(
            circle.evaluate_point(&k, t0).unwrap(),
            circle.evaluate_point(&k, short).unwrap(),
        );
        assert!(near > 0.0 && near <= tol, "{near}");
        assert!(!is_first_point_again(&k, &circle, t0, short, tol, false).unwrap());
        // reversed: the first point at the natural end and the second 5e-6 across the
        // seam, the edge's ends as near as above. The span from the second point to the
        // first runs round the curve, its ends within the tolerance, but the edge is the
        // short arc across the seam: a real second point, kept as on the other side.
        assert!(!is_first_point_again(&k, &circle, twin, short, tol, false).unwrap());
        let before = twin - step;
        assert!(!is_first_point_again(&k, &circle, t0, before, tol, false).unwrap());
        // where the edge's own ends are apart, a span round the curve is its first
        // point again (WR-673 as merged)
        assert!(is_first_point_again(&k, &circle, twin, short, tol, true).unwrap());
        // a point half way round is not the first point at all
        for ends_apart in [false, true] {
            let half = ivl.evaluate(0.5);
            assert!(!is_first_point_again(&k, &circle, t0, half, tol, ends_apart).unwrap());
        }

        // an open half circle whose ends are apart: never the first point again
        let arc = Curve::from(
            Ellipse::new_circle(
                &k,
                Point3::new(0.0, 0.0, 0.0),
                Vec3::new(1.0, 0.0, 0.0),
                Vec3::new(0.0, 1.0, 0.0),
                Extent1d::from_min_max(0.0, 180.0),
                10.0,
                &crate::curve::ellipse::EllipseOptions::default(),
            )
            .unwrap(),
        );
        let ivl = arc.natural_interval();
        let t = ivl.min() + step / 2.0;
        assert!(!is_first_point_again(&k, &arc, ivl.min(), t, tol, true).unwrap());
    }

    /// The segment from `(0, 0)` to `(1, 0)` on two planes `z` apart, run either way, and one that
    /// ends elsewhere.
    #[test]
    fn offset_edges_meet_where_both_their_ends_do() {
        let k = Kernel::new(&crate::kernel::KernelOptions::default());
        let plane = |z: f64| {
            Surface::from(crate::surface::plane::Plane::from_normal(
                Vec3::new(0.0, 0.0, z),
                Vec3::Z,
            ))
        };
        let uv = |from: f64, to: f64| {
            let pw = [from, to].map(|x| CPoint::new(x, 0.0, NOZ, NOW));
            Curve::from(
                BSplineCurve::from_data(2, 1, 2, 1, &pw, &[0.0, 0.0, 1.0, 1.0]).expect("a segment"),
            )
        };
        let tol = 1e-3;
        let meet = |z: f64, from: f64, to: f64| {
            offset_edges_meet(
                &k,
                &plane(0.0),
                &uv(0.0, 1.0),
                &plane(z),
                &uv(from, to),
                tol,
            )
            .expect("evaluated")
        };
        assert!(meet(0.0, 0.0, 1.0) && meet(0.0, 1.0, 0.0));
        assert!(meet(0.5 * tol, 0.0, 1.0) && meet(0.5 * tol, 1.0, 0.0));
        assert!(!meet(2.0 * tol, 0.0, 1.0) && !meet(2.0 * tol, 1.0, 0.0));
        assert!(!meet(0.0, 0.0, 1.0 + 2.0 * tol) && !meet(0.0, 1.0 + 2.0 * tol, 0.0));
    }

    /// The UV curve `(t^2, 0)` lifted as the segment it runs along, at one speed: its middle is a
    /// quarter of the way along the segment. `(t, 0)` keeps its parameter.
    #[test]
    fn the_edges_middle_is_found_on_a_lift_that_runs_at_another_speed() {
        let k = Kernel::new(&crate::kernel::KernelOptions::default());
        let plane = Surface::from(crate::surface::plane::Plane::from_normal(
            Vec3::ZERO,
            Vec3::Z,
        ));
        let at = |u: f64| {
            plane
                .evaluate_point(&k, Point2::new(u, 0.0))
                .expect("a point")
        };
        let ends = [at(0.0), at(1.0)].map(|p| CPoint::new(p.x, p.y, p.z, NOW));
        let lifted = Curve::from(
            BSplineCurve::from_data(3, 1, 3, 1, &ends, &[0.0, 0.0, 1.0, 1.0]).expect("a segment"),
        );
        let uv = |x: [f64; 3]| {
            let pw = x.map(|x| CPoint::new(x, 0.0, NOZ, NOW));
            Curve::from(
                BSplineCurve::from_data(2, 2, 5, 2, &pw, &[0.0, 0.0, 0.0, 1.0, 1.0, 1.0])
                    .expect("a quadratic"),
            )
        };
        let squared = lifted_parameter_at(&k, &lifted, &plane, &uv([0.0, 0.0, 1.0]), 0.5, 1.0e-6)
            .expect("no error")
            .expect("a parameter");
        assert!((squared - 0.25).abs() < 1.0e-9, "{squared}");
        let even = lifted_parameter_at(&k, &lifted, &plane, &uv([0.0, 0.5, 1.0]), 0.5, 1.0e-6)
            .expect("no error");
        assert_eq!(even, Some(0.5));
    }

    /// The segment from the origin to `(length, 0, 0)` as a cubic of four Bezier pieces, each bowed
    /// to `y = 3 a s (1 - s)` over its own parameter `s`: on the segment at `t` = 0, 1/4, 1/2, 3/4
    /// and 1, and `45 a / 64` off it at 3/8 and 5/8 of each piece. Run backwards with `reversed`.
    fn bowed(length: f64, a: f64, reversed: bool) -> Curve {
        let mut pw: Vec<CPoint> = (0..=12)
            .map(|i| {
                let y = if i % 3 == 0 { 0.0 } else { a };
                CPoint::new(f64::from(i) / 12.0 * length, y, 0.0, NOW)
            })
            .collect();
        if reversed {
            pw.reverse();
        }
        let mut knots = vec![0.0; 4];
        knots.extend([0.25, 0.5, 0.75].iter().flat_map(|t| [*t; 3]));
        knots.extend([1.0; 4]);
        Curve::from(BSplineCurve::from_data(3, 12, 16, 3, &pw, &knots).expect("a cubic"))
    }

    /// #24961: two curves that agree at every point the test used to read and bow 2.8e-3 apart
    /// between are not one at a tolerance of 1e-5, proved or seen; bowed by 7e-7 they are.
    /// "Certify geometry" decides which: over a segment 1e6 long, whose points carry a rounding of
    /// `2 γ_40` of that, 8.9e-9, a bow of 1.4e-8 is seen past a tolerance of 1e-8 and not proved.
    #[test]
    fn a_curve_that_bows_off_another_between_shared_points_does_not_lie_on_it() {
        let certified = Kernel::new(&crate::kernel::KernelOptions::default());
        let mut uncertified = Kernel::new(&crate::kernel::KernelOptions::default());
        uncertified.certify_geometry = false;
        let ivl = Extent1d::from_min_max(0.0, 1.0);
        let one = |k: &Kernel, a: &Curve, b: &Curve, tol| {
            let [ab, ba] = [(a, b), (b, a)].map(|(a, b)| curve_lies_on(k, a, &ivl, b, &ivl, tol));
            let (ab, ba) = (ab.unwrap(), ba.unwrap());
            assert_eq!(ab, ba);
            ab
        };
        let straight = bowed(1.0, 0.0, false);
        for k in [&certified, &uncertified] {
            for reversed in [false, true] {
                assert!(!one(k, &straight, &bowed(1.0, 4.0e-3, reversed), 1.0e-5));
                assert!(one(k, &straight, &bowed(1.0, 1.0e-6, reversed), 1.0e-5));
            }
        }
        let (straight, barely) = (bowed(1.0e6, 0.0, false), bowed(1.0e6, 2.0e-8, false));
        assert!(one(&certified, &straight, &barely, 1.0e-8));
        assert!(!one(&uncertified, &straight, &barely, 1.0e-8));
    }

    /// WR-530: a tangent edge's drop passes only within its limit; a drop or limit that
    /// is not a number refuses the edge as loose rather than passing it.
    #[test]
    fn a_drop_that_is_not_a_number_is_loose() {
        assert!(!drop_is_loose(0.0, 1e-4));
        assert!(!drop_is_loose(1e-4, 1e-4));
        assert!(drop_is_loose(1.000_000_1e-4, 1e-4));
        assert!(drop_is_loose(f64::NAN, 1e-4));
        assert!(drop_is_loose(0.0, f64::NAN));
        assert!(drop_is_loose(f64::INFINITY, 1e-4));
    }

    /// WR-495 (`shell_file_problemShell4_face2_extend`): a range of values that covers the
    /// whole curve, ends to within `EFF_ZERO` relative, either way round, is a curve lying
    /// on the neighbour surface; a range that stops short of either end is not.
    #[test]
    fn a_range_covering_the_whole_curve_is_not_a_cut() {
        let ivl = Extent1d::from_min_max(0.0, 360.0);
        assert!(covers_curve(0.0, 360.0, &ivl));
        assert!(covers_curve(360.0, 0.0, &ivl));
        assert!(covers_curve(-1.0, 361.0, &ivl));
        assert!(covers_curve(0.0, 360.0 * (1.0 - 0.5 * EFF_ZERO), &ivl));
        assert!(!covers_curve(0.0, 359.0, &ivl));
        assert!(!covers_curve(1e-3, 360.0, &ivl));
        assert!(!covers_curve(f64::NAN, 360.0, &ivl));
    }

    /// WR-495 (`shell_file_problemShell4_face2_extend`): a closed exact circle running the
    /// other way round from the marched curve it replaces is reversed, so its arcs run as
    /// the edge's did; one running the same way is kept.
    #[test]
    fn an_exact_circle_running_backwards_is_reversed() {
        let k = Kernel::default();
        let circle = |y: f64| {
            Ellipse::new_circle(
                &k,
                Point3::new(0.0, 0.0, 0.0),
                Vec3::new(1.0, 0.0, 0.0),
                Vec3::new(0.0, y, 0.0),
                Extent1d::from_min_max(0.0, 360.0),
                50.8,
                &crate::curve::ellipse::EllipseOptions::default(),
            )
            .unwrap()
        };
        let tangent = |c: &Curve| {
            let ivl = c.natural_interval();
            c.evaluate(&k, ivl.evaluate(0.5), 1, true, true).unwrap()[1]
        };
        let marched = Curve::from(circle(-1.0));
        let mut backwards = ExactPiece::Conic(circle(1.0));
        assert!(tangent(&Curve::from(backwards.clone())).dot(tangent(&marched)) < 0.0);
        run_as(&k, &mut backwards, &marched, OP_MATE).unwrap();
        assert!(tangent(&Curve::from(backwards)).dot(tangent(&marched)) > 0.0);
        let mut forwards = ExactPiece::Conic(circle(-1.0));
        run_as(&k, &mut forwards, &marched, OP_MATE).unwrap();
        let (a, b) = (tangent(&Curve::from(forwards)), tangent(&marched));
        assert!(a.dot(b) > 0.0);
    }

    /// Two planes whose normals are 10° apart (the draft of `a_draft_moves_a_face`): a
    /// marched piece `2e-5` off their line along the normals' difference is within
    /// `2e-5 * sin(5°) = 1.74e-6` of each plane, so it lies on both faces within the
    /// tolerance `1e-5`, yet farther than it from the line. The line is taken only when the
    /// planes are given; a piece `2e-5` off along the normals' sum (about `2e-5` from each
    /// plane) is refused either way.
    #[test]
    fn a_piece_on_two_planes_at_a_small_angle_takes_their_line() {
        let k = Kernel::default();
        let tol = 1e-5;
        let phi = 10.0_f64.to_radians();
        let origin = Point3::new(20.0, 0.0, 10.0);
        let n1 = Vec3::new(1.0, 0.0, 0.0);
        let n2 = Vec3::new(det::cos(phi), 0.0, det::sin(phi));
        let planes = Some([(origin, n1), (origin, n2)]);
        let line = Curve::from(Line::from_points(
            Point3::new(20.0, -10.0, 10.0),
            Point3::new(20.0, 10.0, 10.0),
            3,
        ));
        let marched_along = |dir: Vec3| {
            let off = dir * (2e-5 / dir.length());
            Curve::from(Line::from_points(
                Point3::new(20.0, -5.0, 10.0) + off,
                Point3::new(20.0, 5.0, 10.0) + off,
                3,
            ))
        };
        let across = marched_along(n1 - n2);
        let exact = std::slice::from_ref(&line);
        assert!(exact_piece(&k, &across, exact, tol, None)
            .unwrap()
            .is_none());
        match exact_piece(&k, &across, exact, tol, planes).unwrap() {
            Some(ExactPiece::Line(l)) => {
                let c = Curve::from(l);
                let ivl = c.natural_interval();
                for (t, y) in [(ivl.min(), -5.0), (ivl.max(), 5.0)] {
                    let p = c.evaluate_point(&k, t).unwrap();
                    assert!(distance(p, Point3::new(20.0, y, 10.0)) <= 1e-12, "{p:?}");
                }
            }
            other => panic!("not the line: {other:?}"),
        }
        let off_both = marched_along(n1 + n2);
        assert!(exact_piece(&k, &off_both, exact, tol, planes)
            .unwrap()
            .is_none());
    }

    /// The pieces of one cubic split apart and joined back again: the joint knot (full
    /// multiplicity) comes out, the curve is the original to rounding at every sample, and
    /// the bound covers how far it moved. Two lines meeting at a corner keep their knot.
    #[test]
    fn a_joint_inside_a_smooth_curve_loses_its_knot_and_a_corner_keeps_it() {
        let k = Kernel::default();
        let pw = [
            CPoint::new(0.0, 0.0, 0.0, NOW),
            CPoint::new(1.0, 2.0, 0.5, NOW),
            CPoint::new(3.0, 3.0, -1.0, NOW),
            CPoint::new(4.0, 1.0, 2.0, NOW),
            CPoint::new(6.0, 0.0, 1.0, NOW),
        ];
        let u = [0.0, 0.0, 0.0, 0.0, 1.0, 2.5, 2.5, 2.5, 2.5];
        let whole = BSplineCurve::from_data(3, 4, 8, 3, &pw, &u).unwrap();
        let mut head = Curve::from(whole.clone_exact());
        let tail = head.create_by_split_curve(&k, 1.7).unwrap();
        let piece = |c: &Curve| match c.kind() {
            CurveKind::BSpline(b) => b.clone_exact(),
            _ => panic!("not a B-spline"),
        };
        let mut segments = [piece(&head), piece(&tail)];
        let (mut joined, breaks) =
            BSplineCurve::create_by_joining_with_breaks(&mut segments, Some(&[true, true]))
                .unwrap();
        let at = breaks[1];
        assert_eq!(at, 1.7);
        let (knots, mults) = joined.knots(None).unwrap();
        assert!(knots.iter().zip(&mults).any(|(&u, &m)| u == at && m == 3));
        let bound = remove_exact_joint_knot(&mut joined, at).unwrap();
        assert!(bound > 0.0 && bound < 1e-10, "{bound}");
        let (knots, mults) = joined.knots(None).unwrap();
        assert_eq!(knots, vec![0.0, 1.0, 2.5]);
        assert_eq!(mults, vec![4, 1, 4]);
        for j in 0..=25 {
            let t = 0.1 * f64::from(j);
            let a = whole.evaluate_point(t).unwrap();
            let b = joined.evaluate_point(t).unwrap();
            assert!(a.distance(b) <= bound, "{t}: {a:?} {b:?}");
        }

        let mut corner = [
            BSplineCurve::create_line_segment(
                3,
                Point3::new(0.0, 0.0, 0.0),
                Point3::new(1.0, 0.0, 0.0),
            )
            .unwrap(),
            BSplineCurve::create_line_segment(
                3,
                Point3::new(1.0, 0.0, 0.0),
                Point3::new(1.0, 1.0, 0.0),
            )
            .unwrap(),
        ];
        let (mut kinked, breaks) =
            BSplineCurve::create_by_joining_with_breaks(&mut corner, Some(&[true, true])).unwrap();
        let before = kinked.knots(None).unwrap();
        assert_eq!(
            remove_exact_joint_knot(&mut kinked, breaks[1]).unwrap(),
            0.0
        );
        assert_eq!(kinked.knots(None).unwrap(), before);
    }

    /// The cubic of the test above split at its knot `1` (multiplicity 1) and joined back:
    /// the joint has the knot at full multiplicity 3, of which the join added 2. Those two
    /// come out exactly, the third would move the curve, so it stays: the original knots
    /// and curve come back, within the bound of the 2 copies removed.
    #[test]
    fn a_cut_on_an_existing_knot_loses_only_the_copies_the_join_added() {
        let k = Kernel::default();
        let pw = [
            CPoint::new(0.0, 0.0, 0.0, NOW),
            CPoint::new(1.0, 2.0, 0.5, NOW),
            CPoint::new(3.0, 3.0, -1.0, NOW),
            CPoint::new(4.0, 1.0, 2.0, NOW),
            CPoint::new(6.0, 0.0, 1.0, NOW),
        ];
        let u = [0.0, 0.0, 0.0, 0.0, 1.0, 2.5, 2.5, 2.5, 2.5];
        let whole = BSplineCurve::from_data(3, 4, 8, 3, &pw, &u).unwrap();
        let mut head = Curve::from(whole.clone_exact());
        let tail = head.create_by_split_curve(&k, 1.0).unwrap();
        let piece = |c: &Curve| match c.kind() {
            CurveKind::BSpline(b) => b.clone_exact(),
            _ => panic!("not a B-spline"),
        };
        let mut segments = [piece(&head), piece(&tail)];
        let (mut joined, breaks) =
            BSplineCurve::create_by_joining_with_breaks(&mut segments, Some(&[true, true]))
                .unwrap();
        let at = breaks[1];
        assert_eq!(at, 1.0);
        let (knots, mults) = joined.knots(None).unwrap();
        assert_eq!(knots, vec![0.0, 1.0, 2.5]);
        assert_eq!(mults, vec![4, 3, 4]);
        let bound = remove_exact_joint_knot(&mut joined, at).unwrap();
        // two copies, each at most EFF_ZERO (1 + 6)
        assert!(
            bound > 0.0 && bound <= 2.0 * 7.0 * EFF_ZERO * (1.0 + 1e-12),
            "{bound}"
        );
        let (knots, mults) = joined.knots(None).unwrap();
        assert_eq!(knots, vec![0.0, 1.0, 2.5]);
        assert_eq!(mults, vec![4, 1, 4]);
        for j in 0..=25 {
            let t = 0.1 * f64::from(j);
            let a = whole.evaluate_point(t).unwrap();
            let b = joined.evaluate_point(t).unwrap();
            assert!(a.distance(b) <= bound, "{t}: {a:?} {b:?}");
        }
    }

    /// The certified removal keeps a removal only within its bound. A knot that is not
    /// removable exactly (the cubic's simple knot `1`), removed with a loose tolerance:
    /// the curve moves by what the certificate measures, which covers the curve's move at
    /// every sample and is within the removal's budget. The same knot with a tolerance
    /// below that move stays, and a rational curve is never changed.
    #[test]
    fn a_knot_removal_is_kept_only_within_its_certified_bound() {
        let pw = [
            CPoint::new(0.0, 0.0, 0.0, NOW),
            CPoint::new(1.0, 2.0, 0.5, NOW),
            CPoint::new(3.0, 3.0, -1.0, NOW),
            CPoint::new(4.0, 1.0, 2.0, NOW),
            CPoint::new(6.0, 0.0, 1.0, NOW),
        ];
        let u = [0.0, 0.0, 0.0, 0.0, 1.0, 2.5, 2.5, 2.5, 2.5];
        let whole = BSplineCurve::from_data(3, 4, 8, 3, &pw, &u).unwrap();
        let mut loose = whole.clone_exact();
        assert_eq!(loose.remove_knot_certified(1.0, 1, 10.0).unwrap(), 1);
        assert_eq!(loose.knots(None).unwrap().0, vec![0.0, 2.5]);
        let mut moved = 0.0_f64;
        for j in 0..=250 {
            let t = 0.01 * f64::from(j);
            let a = whole.evaluate_point(t).unwrap();
            moved = moved.max(a.distance(loose.evaluate_point(t).unwrap()));
        }
        assert!(moved > 0.1 && moved <= 10.0, "{moved}");
        // below the sampled move, no removal can be certified
        let mut tight = whole.clone_exact();
        assert_eq!(tight.remove_knot_certified(1.0, 1, 0.5 * moved).unwrap(), 0);
        assert_eq!(tight.knots(None).unwrap(), whole.knots(None).unwrap());
        // a rational curve keeps its knots whatever the tolerance
        let rpw = [
            CPoint::new(0.0, 0.0, 0.0, 1.0),
            CPoint::new(2.0, 4.0, 1.0, 2.0),
            CPoint::new(3.0, 3.0, -1.0, 1.0),
            CPoint::new(4.0, 1.0, 2.0, 1.0),
            CPoint::new(6.0, 0.0, 1.0, 1.0),
        ];
        let mut rational = BSplineCurve::from_data(3, 4, 8, 3, &rpw, &u).unwrap();
        assert_eq!(rational.remove_knot_certified(1.0, 1, 1e9).unwrap(), 0);
        assert_eq!(rational.knots(None).unwrap().0, vec![0.0, 1.0, 2.5]);
    }

    /// #17210: a saddle `z = x y` and the plane `z = 0` are tangent at the origin, where the
    /// two lines of their intersection, `x = 0` and `y = 0`, cross. Marched, each line comes
    /// out as two pieces that end there. The pieces of each line are joined into one curve
    /// (one of them given backwards), whose 3D and UV curves keep one parameter, and the two
    /// lines, which cross there, are not joined to each other. Pieces that meet where the
    /// surfaces cross are not joined.
    #[test]
    fn intersection_pieces_through_a_tangent_point_are_one_curve() {
        let k = Kernel::default();
        let p = Point3::new;
        // u, v over [0, 1]: x = 2u − 1, y = 2v − 1
        let saddle = Surface::from(
            BSplineSurface::create_bilinear_surface(
                p(-1.0, -1.0, 1.0),
                p(1.0, -1.0, -1.0),
                p(-1.0, 1.0, -1.0),
                p(1.0, 1.0, 1.0),
            )
            .unwrap(),
        );
        let plane = Surface::from(
            BSplineSurface::create_bilinear_surface(
                p(-1.0, -1.0, 0.0),
                p(1.0, -1.0, 0.0),
                p(-1.0, 1.0, 0.0),
                p(1.0, 1.0, 0.0),
            )
            .unwrap(),
        );
        let line = |dim: u64, a: Point3, b: Point3| {
            Curve::from(BSplineCurve::create_line_segment(dim, a, b).unwrap())
        };
        let uv = |x: f64, y: f64| p(0.5 * (x + 1.0), 0.5 * (y + 1.0), 0.0);
        let mut ssi = SurfaceIntersection::default();
        // y = 0 from x = −1 in, from x = 1 in (backwards), x = 0 from y = −1 in and out to 1
        for (a, b) in [
            ((-1.0, 0.0), (0.0, 0.0)),
            ((1.0, 0.0), (0.0, 0.0)),
            ((0.0, -1.0), (0.0, 0.0)),
            ((0.0, 0.0), (0.0, 1.0)),
        ] {
            ssi.curves_3d
                .push(line(3, p(a.0, a.1, 0.0), p(b.0, b.1, 0.0)));
            for list in [&mut ssi.surface1_uv_curves, &mut ssi.surface2_uv_curves] {
                list.push(Some(line(2, uv(a.0, a.1), uv(b.0, b.1))));
            }
            ssi.curve_types.push(TsectCurveType::default());
            ssi.deviations.push(0.0);
        }
        let tol = 1e-6;
        join_through_tangent_points(&k, &mut ssi, [&saddle, &plane], tol, 0.5_f64.to_radians())
            .unwrap();
        assert_eq!(ssi.curves_3d.len(), 2);
        let mut lines = Vec::new();
        for (i, c3) in ssi.curves_3d.iter().enumerate() {
            let ivl = c3.natural_interval();
            let ends = [ivl.min(), ivl.max()].map(|t| c3.evaluate_point(&k, t).unwrap());
            for j in 0..=8 {
                let t = ivl.evaluate(f64::from(j) / 8.0);
                let at = c3.evaluate_point(&k, t).unwrap();
                // on both surfaces, through each UV curve at the same parameter
                for (surface, uvs) in [
                    (&saddle, &ssi.surface1_uv_curves),
                    (&plane, &ssi.surface2_uv_curves),
                ] {
                    let w = uvs[i].as_ref().unwrap().evaluate_point(&k, t).unwrap();
                    let lifted = surface.evaluate_point(&k, Point2::new(w.x, w.y)).unwrap();
                    assert!(lifted.distance(at) < tol, "{lifted:?} {at:?}");
                }
            }
            lines.push(ends);
            // two collinear pieces join smoothly: the joint knot comes out of the 3D and
            // both UV curves (a single span is left), and the deviation, 0 for the
            // pieces, is the removal's bound, a few rounding units
            for c in [
                c3,
                ssi.surface1_uv_curves[i].as_ref().unwrap(),
                ssi.surface2_uv_curves[i].as_ref().unwrap(),
            ] {
                let CurveKind::BSpline(b) = c.kind() else {
                    panic!("not a B-spline");
                };
                assert_eq!(b.knots(None).unwrap().0.len(), 2, "{:?}", b.knots(None));
            }
            let d = ssi.deviations[i];
            assert!(
                d > 0.0 && d <= 3.0 * 2.0 * EFF_ZERO * (1.0 + 1e-12),
                "{d:e}"
            );
        }
        // each a whole line through the origin: y = 0 from end to end, and x = 0
        for ends in &lines {
            let [a, b] = ends;
            assert!((a.distance(*b) - 2.0).abs() < tol, "{ends:?}");
            assert!((*a + *b).length() < tol, "{ends:?}");
        }
        // the same pieces where the surfaces cross (the plane z = 0 against z = x): left
        let tilted = Surface::from(
            BSplineSurface::create_bilinear_surface(
                p(-1.0, -1.0, -1.0),
                p(1.0, -1.0, 1.0),
                p(-1.0, 1.0, -1.0),
                p(1.0, 1.0, 1.0),
            )
            .unwrap(),
        );
        let mut crossing = SurfaceIntersection::default();
        for (a, b) in [((0.0, -1.0), (0.0, 0.0)), ((0.0, 0.0), (0.0, 1.0))] {
            crossing
                .curves_3d
                .push(line(3, p(a.0, a.1, 0.0), p(b.0, b.1, 0.0)));
            for list in [
                &mut crossing.surface1_uv_curves,
                &mut crossing.surface2_uv_curves,
            ] {
                list.push(Some(line(2, uv(a.0, a.1), uv(b.0, b.1))));
            }
            crossing.curve_types.push(TsectCurveType::default());
            crossing.deviations.push(0.0);
        }
        join_through_tangent_points(
            &k,
            &mut crossing,
            [&tilted, &plane],
            tol,
            0.5_f64.to_radians(),
        )
        .unwrap();
        assert_eq!(crossing.curves_3d.len(), 2);
    }

    #[test]
    fn coaxial_cones_have_only_one_physical_meeting_circle() {
        use crate::primitive::api_primitives as ap;
        let k = Kernel::default();
        let cylinder =
            Surface::from(ap::create_cylinder_surface(&k, Point3::ZERO, 3.0, 4.0).unwrap());
        let cone = Surface::from(
            ap::create_cone_surface(&k, Point3::new(0.0, 0.0, 2.0), 3.0, 2.8, 2.0).unwrap(),
        );
        assert!(unique_cone_meeting(&k, &cylinder, &cone).unwrap());
        assert!(unique_cone_meeting(&k, &cone, &cylinder).unwrap());
        assert!(!unique_cone_meeting(&k, &cone, &cone).unwrap());
        // A tiny transverse shift is not exact coaxiality, even below body tolerance.
        let shifted = Surface::from(
            ap::create_cone_surface(&k, Point3::new(1e-12, 0.0, 2.0), 3.0, 2.8, 2.0).unwrap(),
        );
        assert!(!unique_cone_meeting(&k, &cylinder, &shifted).unwrap());
    }

    #[test]
    fn audit_483_tangent_gaps_preserve_errors_and_no_solution() {
        let k = Kernel::default();
        let error = SolidError::sm_err("injected tangent-gap service");
        for fail_evaluation in [false, true] {
            let mut calls = Vec::new();
            let result = tangent_gap_samples(
                &k,
                &mut calls,
                2,
                1e-6,
                |_, calls, _| {
                    calls.push("evaluate");
                    if fail_evaluation {
                        Err(error.clone())
                    } else {
                        Ok(Vec3::ZERO)
                    }
                },
                |_, calls, _| {
                    calls.push("closest");
                    Err(error.clone())
                },
            );
            // fork 4803d6d: a failed sample is skipped; ClosestPoint's status stays
            // dropped
            assert!(!result.unwrap());
            assert_eq!(
                calls,
                if fail_evaluation {
                    vec!["evaluate"; 3]
                } else {
                    ["evaluate", "closest"].repeat(3)
                }
            );
        }
        let mut samples = Vec::new();
        assert!(!tangent_gap_samples(
            &k,
            &mut samples,
            2,
            1e-6,
            |_, calls, t| {
                calls.push(t);
                Ok(Vec3::X * t)
            },
            |_, _, _| Ok(None)
        )
        .unwrap());
        assert_eq!(samples, vec![0.0, 0.5, 1.0]);
        assert!(tangent_gap_samples(
            &k,
            &mut (),
            2,
            1e-6,
            |_, (), _| Ok(Vec3::X),
            |_, (), _| Ok(Some(2e-6))
        )
        .unwrap());
    }

    /// fork 4803d6d (`SmOffsetGeometryCreation::HaveTangentGaps`), and the default
    /// kernel: a sample that cannot be evaluated shows no gap and is not measured.
    /// Upstream measured the unset point instead, and a closest point far from it read
    /// as a gap.
    #[test]
    fn tangent_gaps_skip_a_sample_that_cannot_be_evaluated() {
        let k = Kernel::default();
        let mut measured = Vec::new();
        let gap = tangent_gap_samples(
            &k,
            &mut measured,
            2,
            1e-6,
            |_, _, t| {
                if t == 0.5 {
                    Err(SolidError::sm_err("injected evaluation failure"))
                } else {
                    Ok(Vec3::X * t)
                }
            },
            |_, measured, p| {
                measured.push(p.x);
                Ok(Some(if p.x == UNDEF_DOUBLE { 1.0 } else { 0.0 }))
            },
        )
        .unwrap();
        assert!(!gap);
        assert_eq!(measured, vec![0.0, 1.0]);
    }

    /// A quadratic in the plane y = 0 over the plane z = 0, from x = -1 to 1 (t = 0 to 1):
    /// `z = e - k x^2 / 2` when `curved`, else the line `z = e x`.
    fn over_the_plane(e: f64, k: f64, curved: bool) -> Curve {
        use crate::nurbs::crv_basic::Curve as NlCurve;
        use crate::nurbs::math::CPoint;
        let (z0, z1, z2) = if curved {
            (e - k / 2.0, e + k / 2.0, e - k / 2.0)
        } else {
            (-e, 0.0, e)
        };
        let pw = vec![
            CPoint::new(-1.0, 0.0, z0, NOW),
            CPoint::new(0.0, 0.0, z1, NOW),
            CPoint::new(1.0, 0.0, z2, NOW),
        ];
        let nl = NlCurve::new(pw, 2, vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0]).unwrap();
        Curve::from(BSplineCurve::from_nurb(nl, 3, false))
    }

    /// The domain the crossing tests drop onto: the planes' parameters about the curves.
    fn about_the_curves() -> Extent2d {
        Extent2d::from_points(Point2::new(-10.0, -10.0), Point2::new(10.0, 10.0))
    }

    /// A curve that touches a surface, exact to the tolerance, meets it where its error
    /// lifts it: the curve of radius 3 lifted 1e-6 over the plane meets it 2.4e-3 from the
    /// touch, 0.05 degrees off it, and does not pass through it by more than the 1e-5
    /// tolerance. Lifted 1e-3, or a line 0.6 degrees off the plane, it does.
    #[test]
    fn a_curve_passes_through_a_surface_only_by_more_than_the_tolerance() {
        use crate::surface::plane::Plane;
        let k = Kernel::default();
        let plane = Surface::from(Plane::from_normal(Vec3::ZERO, Vec3::Z));
        let uv = Point2::new(0.0, 0.0);
        let domain = about_the_curves();
        let tol = 1e-5;
        let at = |e: f64| (1.0 + (6.0 * e).sqrt()) / 2.0;
        let touching = over_the_plane(1e-6, 1.0 / 3.0, true);
        assert!(touching.evaluate_point(&k, at(1e-6)).unwrap().z.abs() < 1e-15);
        assert!(!passes_through(&k, &touching, at(1e-6), &plane, &domain, uv, tol).unwrap());
        let lifted = over_the_plane(1e-3, 1.0 / 3.0, true);
        assert!(passes_through(&k, &lifted, at(1e-3), &plane, &domain, uv, tol).unwrap());
        let shallow = over_the_plane(det::tan(0.6_f64.to_radians()), 0.0, false);
        assert!(passes_through(&k, &shallow, 0.5, &plane, &domain, uv, tol).unwrap());
    }

    /// solidcraft#22787: a curve that dips exactly the tolerance under a surface touches it.
    /// The parabola `z = x^2 / 6 - 1e-5` meets the plane 7.7e-3 from its vertex; the jet's
    /// model reads its dip there as `1e-5 (1 + g1^2 / 2)`, past the tolerance by 3.3e-11, and
    /// called it a crossing. Measured at the model's deepest point, the vertex, the dip is
    /// 1e-5, a touch; 1.1e-5 deep, it crosses.
    #[test]
    fn a_curve_dipping_by_the_tolerance_touches_a_surface() {
        use crate::surface::plane::Plane;
        let k = Kernel::default();
        let plane = Surface::from(Plane::from_normal(Vec3::ZERO, Vec3::Z));
        let uv = Point2::new(0.0, 0.0);
        let domain = about_the_curves();
        let tol = 1e-5;
        let at = |e: f64| (1.0 + (6.0 * e).sqrt()) / 2.0;
        let dipping = over_the_plane(-tol, -1.0 / 3.0, true);
        assert!(dipping.evaluate_point(&k, at(tol)).unwrap().z.abs() < 1e-15);
        assert!(!passes_through(&k, &dipping, at(tol), &plane, &domain, uv, tol).unwrap());
        let deeper = over_the_plane(-1.1 * tol, -1.0 / 3.0, true);
        assert!(passes_through(&k, &deeper, at(1.1 * tol), &plane, &domain, uv, tol).unwrap());
    }

    /// solidcraft#16806: a curve that crosses a surface on a cubic passes through it. The cubic
    /// `z = 2e-3 x + 1.5e-2 x^2 - x^3 / 2` crosses the plane at 0 and again at -0.05 and 0.08,
    /// and runs on to opposite sides (0.51 over it at x = -1, 0.48 under it at x = 1). At 0 the
    /// jet's model puts a dip of `g1^2 / (2 g2)` = 6.7e-5 under the plane at x = -0.067, where
    /// the curve is 8.1e-5 over it: that point is in no dip, and read as a depth of zero it made
    /// the crossing a touch. Between the two the curve is 3.3e-5 under the plane (at -0.03),
    /// deeper than the tolerance: the first point measured, at -0.0375, is 2.8e-5 under it, and
    /// the crossing passes through.
    #[test]
    fn a_curve_crossing_on_a_cubic_passes_through_a_surface() {
        use crate::nurbs::crv_basic::Curve as NlCurve;
        use crate::nurbs::math::CPoint;
        use crate::surface::plane::Plane;
        let k = Kernel::default();
        let plane = Surface::from(Plane::from_normal(Vec3::ZERO, Vec3::Z));
        let domain = about_the_curves();
        let tol = 1e-5;
        let z = |x: f64| 2e-3 * x + 1.5e-2 * x * x - x * x * x / 2.0;
        let dz = |x: f64| 2e-3 + 3e-2 * x - 1.5 * x * x;
        // the cubic over x = -1 to 1 (t = 0 to 1) as one Bezier span
        let pw = vec![
            CPoint::new(-1.0, 0.0, z(-1.0), NOW),
            CPoint::new(-1.0 / 3.0, 0.0, z(-1.0) + dz(-1.0) * 2.0 / 3.0, NOW),
            CPoint::new(1.0 / 3.0, 0.0, z(1.0) - dz(1.0) * 2.0 / 3.0, NOW),
            CPoint::new(1.0, 0.0, z(1.0), NOW),
        ];
        let nl = NlCurve::new(pw, 3, vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0]).unwrap();
        let cubic = Curve::from(BSplineCurve::from_nurb(nl, 3, false));
        assert!(cubic.evaluate_point(&k, 0.5).unwrap().z.abs() < 1e-12);
        // the model's deepest point, s = -g1 / g2 = -0.067 from the crossing: over the plane
        let at_dip = cubic.evaluate_point(&k, 0.5 - 1.0 / 30.0).unwrap();
        assert!((at_dip.z - 8.1e-5).abs() < 1e-6, "{}", at_dip.z);
        // the first point measured, 9/16 of the way from the crossing to the model's: under it
        let witness = cubic.evaluate_point(&k, 0.5 - 0.5625 / 30.0).unwrap();
        assert!((witness.z + 2.75e-5).abs() < 1e-7, "{}", witness.z);
        let uv = Point2::new(0.0, 0.0);
        assert!(passes_through(&k, &cubic, 0.5, &plane, &domain, uv, tol).unwrap());
    }

    /// The half-width of the quartic dip below: `c` of `(p0 + p1 t + p2 t^2)^2 - c^2`.
    const QUARTIC_C: f64 = 1.0 / 512.0;

    /// The quartic `z = scale ((p0 + p1 t + p2 t^2)^2 - c^2)` with `c` = [`QUARTIC_C`],
    /// `x = (2 t - 1) / 8`, `t` from 0 to 1 (x from -1/8 to 1/8), and the parameter of its
    /// deepest point, where `p0 + p1 t + p2 t^2` is zero. It crosses the plane z = 0 at
    /// `t` = 1/2 with slope `scale / 512`, is under it only from x = -0.0049 to 0, at most
    /// `scale c^2` (3.8e-6 for a scale of 1), and as much again between 0.0083 and 0.0133, and
    /// ends 1.0 and 0.76 times `scale` over it. At the crossing the model puts a dip of
    /// `g1^2 / (2 g2)` at x = -1/16, where the curve is 0.07 times `scale` over the plane.
    fn quartic_dip(scale: f64) -> (Curve, f64) {
        use crate::nurbs::crv_basic::Curve as NlCurve;
        use crate::nurbs::math::CPoint;
        // x = (2 t - 1) / 8: the quartic is `(p0 + p1 t + p2 t^2)^2 - c^2` in t
        let (p0, p1, p2, c) = (-511.0 / 512.0, 3.875, -3.75, QUARTIC_C);
        let a = [
            p0 * p0 - c * c,
            2.0 * p0 * p1,
            p1 * p1 + 2.0 * p0 * p2,
            2.0 * p1 * p2,
            p2 * p2,
        ];
        // its Bezier ordinates over t = 0 to 1
        let z = [
            a[0],
            a[0] + a[1] / 4.0,
            a[0] + a[1] / 2.0 + a[2] / 6.0,
            a[0] + 3.0 * a[1] / 4.0 + a[2] / 2.0 + a[3] / 4.0,
            a[0] + a[1] + a[2] + a[3] + a[4],
        ];
        let pw = vec![
            CPoint::new(-0.125, 0.0, scale * z[0], NOW),
            CPoint::new(-0.0625, 0.0, scale * z[1], NOW),
            CPoint::new(0.0, 0.0, scale * z[2], NOW),
            CPoint::new(0.0625, 0.0, scale * z[3], NOW),
            CPoint::new(0.125, 0.0, scale * z[4], NOW),
        ];
        let knots = vec![0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0, 1.0];
        let nl = NlCurve::new(pw, 4, knots).unwrap();
        let t_low = (p1 - (p1 * p1 - 4.0 * p0 * p2).sqrt()) / (-2.0 * p2);
        (Curve::from(BSplineCurve::from_nurb(nl, 3, false)), t_low)
    }

    /// solidcraft#16806: a curve that comes back from under a surface within the tolerance
    /// touches it, wherever the jet's model puts its dip. The quartic of [`quartic_dip`] is
    /// under the plane by at most `c^2` = 3.8e-6, and over it 0.07 at x = -1/16, where the
    /// model puts its dip: no point measured between the crossing and that point is under the
    /// plane by more than the tolerance, and the crossing reads as a touch.
    #[test]
    fn a_curve_back_from_a_dip_within_the_tolerance_touches_a_surface() {
        use crate::surface::plane::Plane;
        let k = Kernel::default();
        let plane = Surface::from(Plane::from_normal(Vec3::ZERO, Vec3::Z));
        let domain = about_the_curves();
        let tol = 1e-5;
        let (quartic, t_low) = quartic_dip(1.0);
        assert!(quartic.evaluate_point(&k, 0.5).unwrap().z.abs() < 1e-12);
        // the model's deepest point, x = -1/16: over the plane
        let at_dip = quartic.evaluate_point(&k, 0.25).unwrap();
        assert!((at_dip.z - 0.0695).abs() < 1e-4, "{}", at_dip.z);
        // the deepest point of the dip
        let low = quartic.evaluate_point(&k, t_low).unwrap();
        assert!((low.x + 0.0029).abs() < 1e-4 && (low.z + QUARTIC_C * QUARTIC_C).abs() < 1e-12);
        let uv = Point2::new(0.0, 0.0);
        assert!(!passes_through(&k, &quartic, 0.5, &plane, &domain, uv, tol).unwrap());
    }

    /// solidcraft#16806: a dip back from the crossing is a crossing's depth by the tolerance
    /// as any other is: the quartic of [`quartic_dip`] scaled so that its dip is 0.99 and 1
    /// times the tolerance deep touches the plane, 1.1 times passes through it. The model's
    /// deepest point stays over the plane by more than the tolerance (0.18 to 0.20 at
    /// x = -1/16). The dip is measured in the fifth piece of the points (x from -0.0022 to
    /// -0.0039, its eight points 4.9e-4 apart, the nearest to the bottom 3e-5 from it and
    /// within 1e-9 of its depth), where a dip 10 % past the tolerance is seen by more than
    /// 8e-8 at every point near the bottom.
    #[test]
    fn a_dip_back_from_the_crossing_passes_through_only_by_more_than_the_tolerance() {
        use crate::surface::plane::Plane;
        let k = Kernel::default();
        let plane = Surface::from(Plane::from_normal(Vec3::ZERO, Vec3::Z));
        let domain = about_the_curves();
        let tol = 1e-5;
        let uv = Point2::new(0.0, 0.0);
        for (depth, through) in [(0.99 * tol, false), (tol, false), (1.1 * tol, true)] {
            let (quartic, t_low) = quartic_dip(depth / (QUARTIC_C * QUARTIC_C));
            let low = quartic.evaluate_point(&k, t_low).unwrap();
            assert!((low.z + depth).abs() < 1e-12, "{depth}: {}", low.z);
            let at_dip = quartic.evaluate_point(&k, 0.25).unwrap();
            assert!(at_dip.z > 1e3 * tol, "{depth}: {}", at_dip.z);
            assert_eq!(
                passes_through(&k, &quartic, 0.5, &plane, &domain, uv, tol).unwrap(),
                through,
                "a dip of {depth}"
            );
        }
    }

    /// solidcraft#16806: the points measured are fixed ones in each of the pieces of the
    /// stretch, not a search that a dip can step around. `h`, a Bernstein polynomial of degree
    /// 16, is the dip's height under the plane z = 0 of `C(u) = (-u / 15, 0, -h(u))`, from
    /// `u` = 0, where it crosses the plane, to 1. At the crossing the model puts the deepest
    /// point at `u` = 1 (the slope is 2.0e-3 and the curvature 0.03), where the curve is 1e-3
    /// over the plane: no dip. Between, `h` is more than the tolerance (1e-5) only from
    /// `u` = 0.63 to 0.83, 2.4e-5 at most (2.3e-5 at 0.75), and 8.2e-6 at most at the points
    /// 1/2, 1/4, ... a halving towards the crossing measures. The first piece's third point,
    /// `u` = 0.6875, is 1.7e-5 under the plane: the crossing passes through.
    #[test]
    fn a_curve_with_a_narrow_dip_far_from_its_crossing_passes_through_a_surface() {
        use crate::nurbs::crv_basic::Curve as NlCurve;
        use crate::nurbs::math::CPoint;
        use crate::surface::plane::Plane;
        let k = Kernel::default();
        let plane = Surface::from(Plane::from_normal(Vec3::ZERO, Vec3::Z));
        let domain = about_the_curves();
        let tol = 1e-5;
        let h = [
            0.0,
            8.333_333_333_333_334e-6,
            1.611_111_111_111_111e-5,
            4e-6,
            4e-6,
            4e-6,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
            4e-5,
            4e-5,
            4e-5,
            2e-4,
            -1e-3,
        ];
        // x = -u / 15: the control points of the Bezier curve are evenly spaced in x
        let pw = h
            .iter()
            .enumerate()
            .map(|(i, &h)| CPoint::new(-(i as f64) / 240.0, 0.0, -h, NOW))
            .collect::<Vec<_>>();
        let mut knots = vec![0.0; 17];
        knots.extend([1.0; 17]);
        let nl = NlCurve::new(pw, 16, knots).unwrap();
        let curve = Curve::from(BSplineCurve::from_nurb(nl, 3, false));
        assert!(curve.evaluate_point(&k, 0.0).unwrap().z.abs() < 1e-15);
        // the end, where the model puts the dip: over the plane
        let end = curve.evaluate_point(&k, 1.0).unwrap();
        assert!((end.z - 1e-3).abs() < 1e-12, "{}", end.z);
        // the dip: 2.3e-5 under the plane at u = 3/4, and 1.7e-5 at the first piece's third point
        let deep = curve.evaluate_point(&k, 0.75).unwrap();
        assert!((deep.z + 2.334e-5).abs() < 1e-8, "{}", deep.z);
        let witness = curve.evaluate_point(&k, 0.6875).unwrap();
        assert!((witness.z + 1.659e-5).abs() < 1e-8, "{}", witness.z);
        let uv = Point2::new(0.0, 0.0);
        assert!(passes_through(&k, &curve, 0.0, &plane, &domain, uv, tol).unwrap());
    }

    /// The points `dips_past` measures: eight in each piece of the stretch, from the far
    /// piece to the near one, the last at the piece's far end; those not measured are skipped;
    /// the pieces stop once the next one's far end is near the crossing; and the search
    /// stops when the kernel is cancelled.
    #[test]
    fn dips_past_measures_eight_points_in_each_piece() {
        use std::cell::{Cell, RefCell};
        let k = Kernel::default();
        // heights equal to the parameter, `shallow` up to 0.9: the seventh point of the first
        // piece (0.5 + 0.5 * 7 / 8 = 0.9375) is the first that is not
        let seen = RefCell::new(Vec::new());
        let height = |at: f64| {
            seen.borrow_mut().push(at);
            Ok(Some(at))
        };
        let found = dips_past(&k, 0.0, 1.0, |h| h <= 0.9, |_| Ok(false), height).unwrap();
        assert_eq!(found, Some(0.9375));
        assert_eq!(seen.take().len(), 7);
        // nothing deeper: three pieces (the next one's far end, 0.125, is near), 24 points
        let calls = Cell::new(0);
        let height = |_: f64| {
            calls.set(calls.get() + 1);
            Ok(Some(0.0))
        };
        let found = dips_past(&k, 0.0, 1.0, |_| true, |at| Ok(at <= 0.2), height).unwrap();
        assert_eq!(found, None);
        assert_eq!(calls.get(), 24);
        // never near: 52 pieces; points not measured are skipped
        let found = dips_past(&k, 0.0, 1.0, |_| false, |_| Ok(false), |_| Ok(None)).unwrap();
        assert_eq!(found, None);
        let mut k = Kernel::default();
        let token = crate::kernel::CancelToken::new();
        k.set_cancel_token(token.clone());
        token.cancel();
        let cancelled = dips_past(&k, 0.0, 1.0, |_| true, |_| Ok(false), |_| Ok(Some(0.0)));
        assert!(
            matches!(cancelled, Err(SolidError::Cancelled { .. })),
            "{cancelled:?}"
        );
    }

    /// The crossing test uses only the second-order jet. An implicit offset keeps
    /// its three-total-derivative limit, yet must classify the same plane's touch
    /// and shallow crossing (the unsupported request prevented #1818's rim mating).
    #[test]
    fn a_curve_passes_through_an_implicit_offset_using_only_second_order() {
        use crate::surface::offset_surface::OffsetSurface;
        use crate::surface::plane::Plane;

        let k = Kernel::default();
        let base = Surface::from(Plane::from_normal(Vec3::new(0.0, 0.0, -0.5), Vec3::Z));
        let surface = Surface::from(OffsetSurface::new(&k, 0.5, base, true, 0).unwrap());
        let uv = Point2::new(0.0, 0.0);
        assert!(surface.evaluate_point(&k, uv).unwrap().distance(Vec3::ZERO) < 1e-15);
        let e = surface
            .evaluate(&k, uv, 2, 2, EvaluateFlags::default())
            .unwrap_err();
        assert_eq!(e.upstream_status(), Some(SM_ERR));
        assert_eq!(
            e.operation(),
            "surface::offset_surface::OffsetSurface::evaluate"
        );

        let domain = about_the_curves();
        let tol = 1e-5;
        let at = |e: f64| (1.0 + (6.0 * e).sqrt()) / 2.0;
        let touching = over_the_plane(1e-6, 1.0 / 3.0, true);
        assert!(!passes_through(&k, &touching, at(1e-6), &surface, &domain, uv, tol).unwrap());
        let lifted = over_the_plane(1e-3, 1.0 / 3.0, true);
        assert!(passes_through(&k, &lifted, at(1e-3), &surface, &domain, uv, tol).unwrap());
        let shallow = over_the_plane(det::tan(0.6_f64.to_radians()), 0.0, false);
        assert!(passes_through(&k, &shallow, 0.5, &surface, &domain, uv, tol).unwrap());
    }

    #[test]
    fn creation_defaults() {
        let g = OffsetGeometryCreation::new(0.25, 1e-5);
        assert_eq!(g.offset_distance(), 0.25);
        assert_eq!(g.this_approx_tol_3d(), 1e-5);
        assert!((g.tangency_tol_degrees() - 2.0).abs() < 1e-12);
        assert!((g.tangency_tol_radians() - 2.0 * PI / 180.0).abs() < 1e-18);
        assert!(g.make_analytics());
        let mut g = g;
        g.set_make_analytics(false);
        assert!(!g.make_analytics());
    }

    #[test]
    fn local_operation_clears_analytics() {
        let l: LocalOperationGeometryCreation<H> =
            LocalOperationGeometryCreation::new(1.0, 1e-4, &[H(1), H(2)], &[H(10), H(20)]);
        assert!(!l.base.make_analytics());
        assert_eq!(l.faces, vec![H(1), H(2)]);
        assert_eq!(l.surfaces, vec![H(10), H(20)]);
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct H(u32);

    impl ClassObject for H {
        fn class_kind(&self) -> crate::intersect::point_class::ClassObjectKind {
            crate::intersect::point_class::ClassObjectKind::Other
        }
    }

    impl SolutionObject for H {
        fn kind(&self) -> crate::geom::solution_array::ObjectKind {
            crate::geom::solution_array::ObjectKind::Other
        }
    }

    #[test]
    fn ssi_data_reset() {
        let mut d: SsiData<H> = SsiData::default();
        d.curves_3d.push(H(1));
        d.deviations.push(0.5);
        d.reset();
        assert!(d.curves_3d.is_empty() && d.deviations.is_empty());
    }

    #[test]
    fn exact_collinear_line_and_unit_reparameterization_use_control_nets_not_samples() {
        use crate::curve::line::Line;
        use crate::nurbs::crv_basic::Curve as NlCurve;
        use crate::nurbs::math::CPoint;

        // 1. Exact `Line` and collinear 3D B-spline pass `exact_collinear_line`.
        let seg = Curve::from(Line::from_points(
            Point3::new(1.0, 2.0, 3.0),
            Point3::new(5.0, -2.0, 7.0),
            3,
        ));
        let (pt, dir, eps) = exact_collinear_line(&seg).expect("exact line");
        assert_eq!(eps, 0.0);
        assert!((pt - Point3::new(1.0, 2.0, 3.0)).length() < 1e-15);
        assert!(dir.length() > 1.0);

        let collinear_bs = Curve::from(BSplineCurve::from_nurb(
            NlCurve::new(
                vec![
                    CPoint::new(0.0, 0.0, 0.0, 1.0),
                    CPoint::new(2.0, 4.0, 6.0, 2.0), // Euclidean `(1, 2, 3)`
                    CPoint::new(3.0, 6.0, 9.0, 1.0), // Euclidean `(3, 6, 9)`
                ],
                2,
                vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            )
            .unwrap(),
            3,
            true,
        ));
        let (_, _, eps_bs) = exact_collinear_line(&collinear_bs).expect("collinear rational net");
        assert!(eps_bs <= 1e-11);

        // 2. A shallow quadratic arc of sagitta `5e-5` (strictly below `10 * tau_e = 1e-4`
        //    where `cv.is_line(k, 10, line_tol)` previously collapsed it into a straight chord!)
        //    is rejected by `exact_collinear_line` so its curved geometry is preserved, and its
        //    `[0, 1]` knot reparameterization passes `is_exact_unit_reparameterization`.
        let shallow_arc_bs = BSplineCurve::from_nurb(
            NlCurve::new(
                vec![
                    CPoint::new(0.0, 0.0, 0.0, NOW),
                    CPoint::new(2.5, 5e-5, 0.0, NOW),
                    CPoint::new(7.5, 5e-5, 0.0, NOW),
                    CPoint::new(10.0, 0.0, 0.0, NOW),
                ],
                2,
                vec![2.0, 2.0, 2.0, 5.5, 9.0, 9.0, 9.0],
            )
            .unwrap(),
            3,
            false,
        );
        assert!(exact_collinear_line(&Curve::from(shallow_arc_bs.clone())).is_none());
        let mut unit_bs = shallow_arc_bs.clone();
        unit_bs
            .edit_parameterization(&Extent1d::from_min_max(0.0, 1.0))
            .unwrap();
        assert!(is_exact_unit_reparameterization(&shallow_arc_bs, &unit_bs));

        // Perturbing an interior knot or control point invalidates the affine equivalence.
        let perturbed = BSplineCurve::from_nurb(
            NlCurve::new(
                vec![
                    CPoint::new(0.0, 0.0, 0.0, NOW),
                    CPoint::new(2.5, 5e-5, 0.0, NOW),
                    CPoint::new(7.5, 5e-5, 0.0, NOW),
                    CPoint::new(10.0, 0.0, 0.0, NOW),
                ],
                2,
                vec![0.0, 0.0, 0.0, 0.6, 1.0, 1.0, 1.0],
            )
            .unwrap(),
            3,
            false,
        );
        assert!(!is_exact_unit_reparameterization(
            &shallow_arc_bs,
            &perturbed
        ));
    }

    /// Three arcs on the coordinate planes about the origin as a vertex's bounding edges,
    /// for `VertexOffset`'s three-edge sphere cap.
    struct ArcCorner {
        curves: Vec<Curve>,
        surfaces: Vec<Surface>,
    }

    impl VertexOffsetBrep<usize> for ArcCorner {
        fn brep_tolerance(&self, _vertex: usize) -> Result<f64> {
            Ok(1e-6)
        }
        fn vertex_point(&self, _vertex: usize) -> Result<Point3> {
            Ok(Point3::new(0.0, 0.0, 0.0))
        }
        fn vertex_is_lamina(&self, _vertex: usize) -> Result<bool> {
            Ok(false)
        }
        fn edge_faces(&self, _edge: usize) -> Result<Vec<usize>> {
            Ok(Vec::new())
        }
        fn edge_is_seam_of_face_surface(
            &mut self,
            _k: &Kernel,
            _edge: usize,
            _face: usize,
        ) -> Result<bool> {
            Ok(false)
        }
        fn edge_curve(&self, edge: usize) -> Result<Option<usize>> {
            Ok(Some(edge))
        }
        fn edge_interval(&self, edge: usize) -> Result<Extent1d> {
            Ok(self.curve(edge)?.natural_interval())
        }
        fn curve(&self, curve: usize) -> Result<&Curve> {
            self.curves
                .get(curve)
                .ok_or(SolidError::invalid_input("test", "no such curve"))
        }
        fn insert_curve(&mut self, curve: Curve) -> Result<usize> {
            self.curves.push(curve);
            Ok(self.curves.len() - 1)
        }
        fn insert_surface(&mut self, surface: Surface) -> Result<usize> {
            self.surfaces.push(surface);
            Ok(self.surfaces.len() - 1)
        }
    }

    #[test]
    fn vertex_offset_keeps_the_sphere_error_as_its_cause() {
        let k = Kernel::default();
        let o = Point3::new(0.0, 0.0, 0.0);
        let arc = |a: [f64; 3], b: [f64; 3]| {
            Curve::from(
                BSplineCurve::create_arc_from_points(
                    o,
                    Point3::new(a[0], a[1], a[2]),
                    Point3::new(b[0], b[1], b[2]),
                    NurbCircleParam::Quadratic,
                )
                .unwrap(),
            )
        };
        // each arc's ends lie on the other arcs' planes, but the third has radius 2: no
        // sphere is made from them
        let curves = vec![
            arc([1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
            arc([0.0, 1.0, 0.0], [0.0, 0.0, 1.0]),
            arc([0.0, 0.0, 2.0], [2.0, 0.0, 0.0]),
        ];
        let built = BSplineSurface::create_sphere_from_arcs(&k, &curves, 1e-6)
            .map(|_| ())
            .unwrap_err();
        let mut brep = ArcCorner {
            curves,
            surfaces: Vec::new(),
        };
        let e = OffsetGeometryCreation::new(1.0, 1e-6)
            .vertex_offset_with_backend(&k, &mut brep, Some(0), &[0, 1, 2])
            .map(|_| ())
            .unwrap_err();
        assert_eq!(
            e.offset_failure(),
            Some(&OffsetFailure::VertexArcsNotOneSphere)
        );
        // the sphere's error decides the class, never a defect of its own
        assert_eq!(e.is_defect(), built.is_defect());
        assert_eq!(e.is_refusal(), built.is_refusal());
        assert_eq!(e.upstream_status(), Some(SM_ERR));
        assert_eq!(e.cause(), Some(&built));
    }

    /// A vertex's bounding arcs for [`a_vertex_of_four_arcs_gets_a_cap_trimmed_by_them`]:
    /// [`ArcCorner`] with the vertex a lamina one or not.
    struct RingCorner {
        corner: ArcCorner,
        lamina: bool,
    }

    impl VertexOffsetBrep<usize> for RingCorner {
        fn brep_tolerance(&self, vertex: usize) -> Result<f64> {
            self.corner.brep_tolerance(vertex)
        }
        fn vertex_point(&self, vertex: usize) -> Result<Point3> {
            self.corner.vertex_point(vertex)
        }
        fn vertex_is_lamina(&self, _vertex: usize) -> Result<bool> {
            Ok(self.lamina)
        }
        fn edge_faces(&self, edge: usize) -> Result<Vec<usize>> {
            self.corner.edge_faces(edge)
        }
        fn edge_is_seam_of_face_surface(
            &mut self,
            k: &Kernel,
            edge: usize,
            face: usize,
        ) -> Result<bool> {
            self.corner.edge_is_seam_of_face_surface(k, edge, face)
        }
        fn edge_curve(&self, edge: usize) -> Result<Option<usize>> {
            self.corner.edge_curve(edge)
        }
        fn edge_interval(&self, edge: usize) -> Result<Extent1d> {
            self.corner.edge_interval(edge)
        }
        fn curve(&self, curve: usize) -> Result<&Curve> {
            self.corner.curve(curve)
        }
        fn insert_curve(&mut self, curve: Curve) -> Result<usize> {
            self.corner.insert_curve(curve)
        }
        fn insert_surface(&mut self, surface: Surface) -> Result<usize> {
            self.corner.insert_surface(surface)
        }
    }

    /// #33152: a vertex bounded by four arcs of its ball (a square pyramid's apex) gets a
    /// cap trimmed by the four, as one bounded by three does: four trim curves in a loop,
    /// each starting where the one before ends. A lamina vertex with four arcs, a vertex
    /// with five, and one whose four edges are not all arcs of its ball (its centre, the
    /// offset's radius) keep the whole ball without trims, as before.
    #[test]
    fn a_vertex_of_four_arcs_gets_a_cap_trimmed_by_them() {
        let k = Kernel::default();
        let o = Point3::new(0.0, 0.0, 0.0);
        // four points of the unit ball about the vertex, on its circle z = 0.6 of radius
        // 0.8, counter-clockwise about +z; arc `i` runs from point `i` to the next (a fifth
        // arc is the first again: five bounding edges are not read as arcs)
        let ring = |n: usize| -> Vec<Curve> {
            let points = [
                Point3::new(0.8, 0.0, 0.6),
                Point3::new(0.0, 0.8, 0.6),
                Point3::new(-0.8, 0.0, 0.6),
                Point3::new(0.0, -0.8, 0.6),
            ];
            (0..n)
                .map(|i| {
                    Curve::from(
                        BSplineCurve::create_arc_from_points(
                            o,
                            points[i % 4],
                            points[(i + 1) % 4],
                            NurbCircleParam::Quadratic,
                        )
                        .unwrap(),
                    )
                })
                .collect()
        };
        let creator = OffsetGeometryCreation::new(1.0, 1e-6);
        let build = |n: usize, lamina: bool| {
            let mut brep = RingCorner {
                corner: ArcCorner {
                    curves: ring(n),
                    surfaces: Vec::new(),
                },
                lamina,
            };
            let edges: Vec<usize> = (0..n).collect();
            let made = creator
                .vertex_offset_with_backend(&k, &mut brep, Some(0), &edges)
                .unwrap();
            (brep, made)
        };

        let (brep, made) = build(4, false);
        assert!(made.surface.is_some());
        assert_eq!(made.trimming_curves.len(), 4);
        assert_eq!(made.orients.len(), 4);
        let runs: Vec<(Point3, Point3)> = made
            .trimming_curves
            .iter()
            .zip(&made.orients)
            .map(|(&c, &orient)| {
                let ends = brep.curve(c).unwrap().ends(&k).unwrap();
                if orient == OrientType::Same {
                    (ends.start, ends.end)
                } else {
                    (ends.end, ends.start)
                }
            })
            .collect();
        for (i, &(start, end)) in runs.iter().enumerate() {
            let next = runs[(i + 1) % 4].0;
            assert!(
                distance(end, next) < 1e-9,
                "trim {i} does not meet the next"
            );
            // counter-clockwise about +z, the way from the vertex out to the arcs
            assert!(start.x * end.y - start.y * end.x > 0.0, "trim {i}");
        }

        for (n, lamina) in [(4, true), (5, false)] {
            let (_, made) = build(n, lamina);
            assert!(made.surface.is_some(), "{n} {lamina}");
            assert!(made.trimming_curves.is_empty(), "{n} {lamina}");
            assert!(made.orients.is_empty(), "{n} {lamina}");
        }

        // four edges of which one is a line (a shell's), or arcs of another radius than the
        // offset's, are not four arcs of the vertex's ball: the whole ball, as before
        let mut with_a_line = ring(4);
        with_a_line[3] = Curve::from(Line::from_points(
            Point3::new(0.0, -0.8, 0.6),
            Point3::new(0.8, 0.0, 0.6),
            3,
        ));
        for (curves, distance) in [(with_a_line, 1.0), (ring(4), 2.0)] {
            let mut brep = RingCorner {
                corner: ArcCorner {
                    curves,
                    surfaces: Vec::new(),
                },
                lamina: false,
            };
            let made = OffsetGeometryCreation::new(distance, 1e-6)
                .vertex_offset_with_backend(&k, &mut brep, Some(0), &[0, 1, 2, 3])
                .unwrap();
            assert!(made.surface.is_some(), "{distance}");
            assert!(made.trimming_curves.is_empty(), "{distance}");
        }
    }

    /// No vertex is the caller's argument (`SM_ERR_NULL_POINTER`, as upstream's `NER`); a
    /// vertex whose three bounding curves are not all arcs (two arcs and a line: no shell
    /// either) gets no sphere (`SM_ERR`).
    #[test]
    fn vertex_offset_names_no_vertex_and_a_bounding_curve_that_is_no_arc() {
        use crate::curve::line::Line;
        let k = Kernel::default();
        let o = Point3::new(0.0, 0.0, 0.0);
        let arc = |a: Point3, b: Point3| {
            Curve::from(
                BSplineCurve::create_arc_from_points(o, a, b, NurbCircleParam::Quadratic).unwrap(),
            )
        };
        let (x, y, z) = (
            Point3::new(1.0, 0.0, 0.0),
            Point3::new(0.0, 1.0, 0.0),
            Point3::new(0.0, 0.0, 1.0),
        );
        let mut brep = ArcCorner {
            curves: vec![
                arc(x, y),
                arc(y, z),
                Curve::from(Line::from_points(z, x, 3)),
            ],
            surfaces: Vec::new(),
        };
        let creator = OffsetGeometryCreation::new(1.0, 1e-6);
        let e = creator
            .vertex_offset_with_backend(&k, &mut brep, None, &[0, 1, 2])
            .map(|_| ())
            .unwrap_err();
        assert_eq!(e.offset_failure(), Some(&OffsetFailure::VertexNotGiven));
        assert_eq!(e.upstream_status(), Some(SM_ERR_NULL_POINTER));
        assert_eq!(e.kind(), crate::error::ErrorKind::InvalidInput);
        let e = creator
            .vertex_offset_with_backend(&k, &mut brep, Some(0), &[0, 1, 2])
            .map(|_| ())
            .unwrap_err();
        assert_eq!(e.offset_failure(), Some(&OffsetFailure::VertexCurveNotArc));
        assert_eq!(e.upstream_status(), Some(SM_ERR));
        assert_eq!(e.operation(), OP_VERTEX);
    }

    /// A curve that stops (no tangent) where it meets a surface leaves the crossing
    /// undecided, with the unit vector's error as its cause (`SM_ERR`).
    #[test]
    fn a_crossing_of_a_curve_that_stops_is_undecided() {
        use crate::surface::plane::Plane;
        let k = Kernel::default();
        let plane = Surface::from(Plane::from_normal(Vec3::ZERO, Vec3::Z));
        let point = Curve::from(BSplineCurve::create_degenerate_curve(3, Point3::ZERO).unwrap());
        let domain = about_the_curves();
        let e = passes_through(
            &k,
            &point,
            0.5,
            &plane,
            &domain,
            Point2::new(0.0, 0.0),
            1e-5,
        )
        .unwrap_err();
        assert_eq!(e.offset_failure(), Some(&OffsetFailure::CrossingUndecided));
        assert_eq!(e.upstream_status(), Some(SM_ERR));
        assert!(e.cause().is_some(), "{e:?}");
    }

    /// The faces and surfaces of a local operation, over handles: the face use `fu` is on
    /// face `f`.
    struct LocalFaces {
        surfaces: Vec<Surface>,
    }

    impl FaceOffsetBrep<H> for LocalFaces {
        fn faceuse_orientation(&self, _faceuse: H) -> Result<OrientType> {
            Ok(OrientType::Same)
        }
        fn faceuse_face(&self, faceuse: H) -> Result<Option<H>> {
            Ok(Some(H(faceuse.0 + 100)))
        }
        fn face_surface(&self, _face: H) -> Result<Option<H>> {
            Ok(None)
        }
        fn surface(&self, surface: H) -> Result<&Surface> {
            self.surfaces
                .get(surface.0 as usize)
                .ok_or(SolidError::invalid_input("test", "no such surface"))
        }
        fn insert_surface(&mut self, surface: Surface) -> Result<H> {
            self.surfaces.push(surface);
            Ok(H(self.surfaces.len() as u32 - 1))
        }
        fn insert_curve(&mut self, _curve: Curve) -> Result<H> {
            Ok(H(0))
        }
    }

    /// A local operation's creator asked for the surface of a face it was not given: the
    /// caller's argument (`SM_ERR`); a listed face gets its listed surface.
    #[test]
    fn a_local_operation_refuses_a_face_it_was_not_given() {
        let mut brep = LocalFaces {
            surfaces: Vec::new(),
        };
        let creator =
            LocalOperationGeometryCreation::from_handles(1.0, 1e-6, vec![H(101)], vec![H(7)]);
        let (listed, _) = creator
            .faceuse_offset_with_backend(&mut brep, H(1))
            .unwrap();
        assert_eq!(listed, Some(H(7)));
        let e = creator
            .faceuse_offset_with_backend(&mut brep, H(2))
            .unwrap_err();
        assert_eq!(e.offset_failure(), Some(&OffsetFailure::LocalFaceNotListed));
        assert_eq!(e.upstream_status(), Some(SM_ERR));
        assert_eq!(e.kind(), crate::error::ErrorKind::StageFailed);
        assert!(e.is_defect(), "{e}");
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
