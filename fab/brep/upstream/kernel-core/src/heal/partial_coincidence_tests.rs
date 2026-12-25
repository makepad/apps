
    use super::{
        bounded_curve_distance_within, cut_one_trim_pole_piece, midline_curve,
        midline_curve_with_blend,
    };
    use crate::curve::curve::Curve;
    use crate::curve::line::Line;
    use crate::kernel::Kernel;
    use crate::math::{Point3, Vec3};
    use crate::nurbs::b_spline_curve::BSplineCurve;
    use crate::nurbs::crv_basic::Curve as Nurbs;
    use crate::nurbs::math::{CPoint, NOW};
    use crate::surface::plane::Plane;
    use crate::surface::surface::Surface;

    fn cubic_through(pts: [[f64; 3]; 4]) -> Curve {
        let cpts: Vec<CPoint> = pts
            .iter()
            .map(|&[x, y, z]| CPoint { x, y, z, w: NOW })
            .collect();
        let knots = vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0];
        let nurb = Nurbs::new(cpts, 3, knots).expect("cubic nurb");
        Curve::from(BSplineCurve::from_nurb(nurb, 3, false))
    }

    #[test]
    fn bounded_curve_distance_handles_different_parameterizations_and_refuses_far_curves() {
        let k = Kernel::default();
        let line = Curve::from(
            Line::create_line_segment(
                3,
                Point3::new(0.0, 0.0, 0.0),
                Point3::new(10.0, 0.0, 0.0),
                None,
            )
            .expect("line"),
        );
        let livl = line.natural_interval();
        // Same straight segment on `y = 1e-4` with non-uniform reversed x-speed so uniform
        // parameter pairing fails and `certified_piecewise_curve_distance` must align them.
        let bowed = cubic_through([
            [10.0, 1.0e-4, 0.0],
            [8.0, 1.0e-4, 0.0],
            [2.0, 1.0e-4, 0.0],
            [0.0, 1.0e-4, 0.0],
        ]);
        let d = bounded_curve_distance_within(
            &k,
            &line,
            [livl.min(), livl.max()],
            &bowed,
            [1.0, 0.0],
            2e-3,
        )
        .expect("ok")
        .expect("within tol");
        // Naive uniform pairing gives ~0.94 mm due to [0, 2, 8, 10] speed mismatch; piecewise
        // alignment proves the curves stay within the 2e-3 tolerance.
        assert!((5e-5..=2e-3).contains(&d), "unexpected bound {d}");

        let far = cubic_through([
            [10.0, 0.0, 0.0],
            [6.6, 5.0e-3, 0.0],
            [3.3, 5.0e-3, 0.0],
            [0.0, 0.0, 0.0],
        ]);
        let too_far = bounded_curve_distance_within(
            &k,
            &line,
            [livl.min(), livl.max()],
            &far,
            [1.0, 0.0],
            2e-3,
        )
        .expect("ok");
        assert!(
            too_far.is_none_or(|b| b > 2e-3),
            "expected refusal, got {too_far:?}"
        );
    }

    /// A short arc of radius 5 and its chord, the two sides of a thin flat face (#36322), and
    /// the arc's rise over the chord, `5 (1 - cos h)` for the half angle `h`: their largest gap.
    /// `tan(h / 2)` is 1/100, so `cos h` is 9999/10001 and `sin h` is 200/10001.
    fn arc_and_chord() -> (Curve, Curve, f64) {
        let (cos, sin) = (9999.0 / 10001.0, 200.0 / 10001.0);
        let (x, y) = (5.0 * cos, 5.0 * sin);
        // The arc's rational Bezier form: the middle control point where the end tangents
        // meet, at 5 / cos h, weighted by cos h (stored multiplied by it).
        let cpts = [(x, -y, 1.0), (5.0, 0.0, cos), (x, y, 1.0)]
            .map(|(x, y, w)| CPoint { x, y, z: 0.0, w })
            .to_vec();
        let nurb = Nurbs::new(cpts, 2, vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0]).expect("arc nurb");
        let arc = Curve::from(BSplineCurve::from_nurb(nurb, 3, true));
        let (start, end) = (Point3::new(x, -y, 0.0), Point3::new(x, y, 0.0));
        let chord = Curve::from(Line::create_line_segment(3, start, end, None).expect("chord"));
        (arc, chord, 10.0 / 10001.0)
    }

    /// An arc and its chord are proved farther apart than any tolerance under the arc's rise,
    /// in either order and direction, and never than one over it.
    #[test]
    fn two_curves_are_proved_apart_only_under_their_true_gap() {
        let (arc, chord, rise) = arc_and_chord();
        let iv = chord.natural_interval();
        for along in [[iv.min(), iv.max()], [iv.max(), iv.min()]] {
            for (share, apart) in [(0.01, true), (0.9, true), (1.001, false), (10.0, false)] {
                let tol = share * rise;
                let ab =
                    super::bounds::proved_apart(&arc, [0.0, 1.0], &chord, along, tol).expect("ok");
                let ba =
                    super::bounds::proved_apart(&chord, along, &arc, [0.0, 1.0], tol).expect("ok");
                assert_eq!((ab, ba), (apart, apart), "{share} of the rise, {along:?}");
            }
            let nan = super::bounds::proved_apart(&arc, [0.0, 1.0], &chord, along, f64::NAN);
            assert!(!nan.expect("ok"), "nothing is proved against a NaN");
        }
    }

    /// The two sides of a thin face whose gap is over the tolerance are refused by the proof
    /// that they lie apart, with no bound of how far (#36322: finding that bound for every such
    /// face of a body was nearly the whole repair). Within the tolerance they are still bounded.
    #[test]
    fn the_sides_of_a_thin_face_wider_than_the_tolerance_get_no_bound() {
        let k = Kernel::default();
        let (arc, chord, rise) = arc_and_chord();
        let iv = chord.natural_interval();
        let distance = |tol: f64| {
            let along = [iv.min(), iv.max()];
            bounded_curve_distance_within(&k, &arc, [0.0, 1.0], &chord, along, tol).expect("ok")
        };
        assert_eq!(distance(1e-5), None);
        let bound = distance(2.0 * rise).expect("a bound within the tolerance");
        assert!(
            (rise * (1.0 - 1e-9)..=2.0 * rise).contains(&bound),
            "{bound} against a rise of {rise}"
        );
    }

    /// A repair stopped while the two sides of a thin face are proved apart says that it was
    /// stopped, not that the face was refused.
    #[test]
    fn a_stop_while_two_sides_are_proved_apart_is_not_a_refusal() {
        let (arc, chord, _) = arc_and_chord();
        let iv = chord.natural_interval();
        let token = crate::kernel::CancelToken::new();
        let mut k = Kernel::default();
        k.set_cancel_token(token.clone());
        let distance = |k: &Kernel| {
            let along = [iv.min(), iv.max()];
            bounded_curve_distance_within(k, &arc, [0.0, 1.0], &chord, along, 1e-5)
        };
        assert_eq!(distance(&k).expect("ok"), None);
        token.cancel();
        let stopped = distance(&k);
        assert!(
            matches!(stopped, Err(crate::SolidError::Cancelled { .. })),
            "{stopped:?}"
        );
    }

    #[test]
    fn midline_curve_pins_endpoints_and_halves_separation() {
        let k = Kernel::default();
        let t1 = 10.0 / 3.0;
        let t2 = 20.0 / 3.0;
        let a = cubic_through([
            [0.0, 0.0, 0.0],
            [t1, 2.0e-4, 0.0],
            [t2, 2.0e-4, 0.0],
            [10.0, 0.0, 0.0],
        ]);
        let b = cubic_through([
            [10.0, 0.0, 0.0],
            [t2, 0.0, 0.0],
            [t1, 0.0, 0.0],
            [0.0, 0.0, 0.0],
        ]);
        let p0 = Point3::new(0.0, 0.0, 0.0);
        let p1 = Point3::new(10.0, 0.0, 0.0);
        let mid = midline_curve(&k, &a, [0.0, 1.0], &b, [1.0, 0.0], p0, p1)
            .expect("ok")
            .expect("midline");
        let iv = mid.natural_interval();
        assert!(mid.evaluate_point(&k, iv.min()).expect("s").distance(p0) < 1e-12);
        assert!(mid.evaluate_point(&k, iv.max()).expect("e").distance(p1) < 1e-12);
        let da =
            bounded_curve_distance_within(&k, &mid, [iv.min(), iv.max()], &a, [0.0, 1.0], 2e-4)
                .expect("ok");
        let db =
            bounded_curve_distance_within(&k, &mid, [iv.min(), iv.max()], &b, [1.0, 0.0], 2e-4)
                .expect("ok");
        assert!(da.is_some_and(|d| d <= 1.5e-4), "da={da:?}");
        assert!(db.is_some_and(|d| d <= 1.5e-4), "db={db:?}");
        let mid_pt = mid
            .evaluate_point(&k, 0.5 * (iv.min() + iv.max()))
            .expect("mid");
        let a_pt = a.evaluate_point(&k, 0.5).expect("a_mid");
        assert!(
            mid_pt.distance(a_pt) <= 8.0e-5,
            "mid_pt={mid_pt:?} a_pt={a_pt:?}"
        );
    }

    #[test]
    fn cut_one_trim_pole_piece_removes_degenerate_end_spans_preserving_domain() {
        let k = Kernel::default();
        let plane = Surface::from(Plane::from_normal(
            Point3::new(0.0, 0.0, 0.0),
            Vec3::new(0.0, 0.0, 1.0),
        ));
        // Quadratic 2D NURBS on [3.99999995, 5.0] with a tiny leading span before multiplicity-2
        // knot `4.0` whose control points collapse within 5e-8 mm.
        let cpts = vec![
            CPoint {
                x: 0.5 - 5.0e-8,
                y: 0.0,
                z: 0.0,
                w: 0.99999995,
            },
            CPoint {
                x: 0.5 - 2.5e-8,
                y: 0.0,
                z: 0.0,
                w: 0.99999998,
            },
            CPoint {
                x: 0.5,
                y: 0.0,
                z: 0.0,
                w: 1.0,
            },
            CPoint {
                x: 1.0,
                y: 0.5,
                z: 0.0,
                w: 1.0,
            },
            CPoint {
                x: 1.5,
                y: 0.0,
                z: 0.0,
                w: 1.0,
            },
        ];
        let u0 = 3.99999995;
        let knots = vec![u0, u0, u0, 4.0, 4.0, 5.0, 5.0, 5.0];
        let bs = BSplineCurve::from_nurb(Nurbs::new(cpts, 2, knots).expect("nurb"), 2, true);
        assert!(bs.has_internal_pole(&k, 1e-6).expect("pole check"));

        let (cut_curve, bound) = cut_one_trim_pole_piece(&k, &plane, &bs, 2e-6)
            .expect("ok")
            .expect("cut leading pole span");
        assert!(bound <= 1e-6, "bound={bound}");
        let cut_bs = super::b_spline_of(&cut_curve).expect("bspline");
        assert!(!cut_bs.has_internal_pole(&k, 1e-6).expect("no pole"));
        let cut_nurb = cut_bs.nurb_ref().expect("nurb");
        assert_eq!(cut_nurb.knots().first().copied(), Some(u0));
        assert_eq!(cut_nurb.knots().last().copied(), Some(5.0));
    }

    fn cpt(x: f64, y: f64, w: f64) -> CPoint {
        CPoint {
            x: x * w,
            y: y * w,
            z: 0.0,
            w,
        }
    }

    fn xy_plane() -> Surface {
        Surface::from(Plane::from_normal(
            Point3::new(0.0, 0.0, 0.0),
            Vec3::new(0.0, 0.0, 1.0),
        ))
    }

    /// The mirror of the leading-span case: a tiny trailing span, whose terminal knot run
    /// starts at the first copy of the clamped end, is cut too.
    #[test]
    fn cut_one_trim_pole_piece_removes_degenerate_trailing_span() {
        let k = Kernel::default();
        let cpts = vec![
            cpt(1.5, 0.0, 1.0),
            cpt(1.0, 0.5, 1.0),
            cpt(0.5, 0.0, 1.0),
            cpt(0.5 - 2.5e-8, 0.0, 0.99999998),
            cpt(0.5 - 5.0e-8, 0.0, 0.99999995),
        ];
        let u1 = 4.00000005;
        let knots = vec![3.0, 3.0, 3.0, 4.0, 4.0, u1, u1, u1];
        let bs = BSplineCurve::from_nurb(Nurbs::new(cpts, 2, knots).expect("nurb"), 2, true);
        assert!(bs.has_internal_pole(&k, 1e-6).expect("pole check"));

        let (cut_curve, bound) = cut_one_trim_pole_piece(&k, &xy_plane(), &bs, 2e-6)
            .expect("ok")
            .expect("cut trailing pole span");
        assert!(bound <= 1e-6, "bound={bound}");
        let cut_bs = super::b_spline_of(&cut_curve).expect("bspline");
        assert!(!cut_bs.has_internal_pole(&k, 1e-6).expect("no pole"));
        let cut_nurb = cut_bs.nurb_ref().expect("nurb");
        assert_eq!(cut_nurb.knots().first().copied(), Some(3.0));
        assert_eq!(cut_nurb.knots().last().copied(), Some(u1));
    }

    /// Cutting an interior rational span keeps the span after it as it was: the join takes the
    /// removed span's first point (weight 1) where the span after started with weight 100.
    #[test]
    fn cut_one_trim_pole_piece_keeps_the_retained_rational_span() {
        let k = Kernel::default();
        let eps = 1e-3;
        let cpts = vec![
            cpt(-1.0, 0.0, 1.0),
            cpt(-1.0, 1.0, 1.0),
            cpt(0.0, 0.0, 1.0),
            cpt(0.0, 0.0, 1.0),
            cpt(0.0, 0.0, 100.0),
            cpt(0.0, 1.0, 1.0),
            cpt(1.0, 0.0, 1.0),
        ];
        let knots = vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0 + eps, 1.0 + eps, 2.0, 2.0, 2.0];
        let bs = BSplineCurve::from_nurb(Nurbs::new(cpts, 2, knots).expect("nurb"), 2, true);
        let before = Curve::from(bs.clone());

        let (cut_curve, bound) = cut_one_trim_pole_piece(&k, &xy_plane(), &bs, 2e-6)
            .expect("ok")
            .expect("cut interior pole span");
        assert!(bound <= 1e-6, "bound={bound}");
        // The span after the cut, `[1 + eps, 2]`, sits at `[1, 2 - eps]` before the knots are
        // stretched back onto `[0, 2]`.
        let map = |t: f64| (t - eps) / (2.0 - eps) * 2.0;
        for i in 0..=10 {
            let t = 1.0 + eps + (1.0 - eps) * f64::from(i) / 10.0;
            let old = before.evaluate_point(&k, t).expect("old");
            let new = cut_curve.evaluate_point(&k, map(t)).expect("new");
            assert!(old.distance(new) <= 1e-9, "t={t}: {old:?} -> {new:?}");
        }
    }

    /// The rational interior cut on a planar trim stored as 2D (`z = NOZ`, as planar trims
    /// are): the rescaled points keep the `NOZ` marker, so the trim's storage stays uniform.
    #[test]
    fn cut_one_trim_pole_piece_keeps_2d_storage_when_rescaling() {
        use crate::nurbs::math::NOZ;
        let k = Kernel::default();
        let eps = 1e-3;
        let uv = |x: f64, y: f64, w: f64| CPoint {
            x: x * w,
            y: y * w,
            z: NOZ,
            w,
        };
        let cpts = vec![
            uv(-1.0, 0.0, 1.0),
            uv(-1.0, 1.0, 1.0),
            uv(0.0, 0.0, 1.0),
            uv(0.0, 0.0, 1.0),
            uv(0.0, 0.0, 100.0),
            uv(0.0, 1.0, 1.0),
            uv(1.0, 0.0, 1.0),
        ];
        let knots = vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0 + eps, 1.0 + eps, 2.0, 2.0, 2.0];
        let bs = BSplineCurve::from_nurb(Nurbs::new(cpts, 2, knots).expect("nurb"), 2, true);
        let before = Curve::from(bs.clone());
        let (cut_curve, _) = cut_one_trim_pole_piece(&k, &xy_plane(), &bs, 2e-6)
            .expect("ok")
            .expect("cut interior pole span");
        let cut_bs = super::b_spline_of(&cut_curve).expect("bspline");
        let cut_nurb = cut_bs.nurb_ref().expect("nurb");
        assert!(
            cut_nurb.cpts().iter().all(|q| q.z == NOZ),
            "mixed storage: {:?}",
            cut_nurb.cpts()
        );
        let map = |t: f64| (t - eps) / (2.0 - eps) * 2.0;
        for i in 0..=10 {
            let t = 1.0 + eps + (1.0 - eps) * f64::from(i) / 10.0;
            let old = before.evaluate_point(&k, t).expect("old");
            let new = cut_curve.evaluate_point(&k, map(t)).expect("new");
            assert!(old.distance(new) <= 1e-9, "t={t}: {old:?} -> {new:?}");
        }
    }

    /// A cut keeps the trim's image but shifts the parameters after it. A trim that holds
    /// still for the first tenth of its edge's parameter, then runs to `x = 1`, paired with an
    /// edge of the same parameterization: cutting the still span would put `x = 0.1` where the
    /// edge is at `x = 0`, so it is refused. A span of `1e-9` shifts the pairing by no more
    /// than that, so that cut is installed.
    #[test]
    fn plan_trim_pole_cuts_keeps_the_trim_paired_with_its_edge() {
        use crate::nurbs::math::NOZ;
        let k = Kernel::default();
        // (u, v) -> (u, v, 0), so a trim and its edge share coordinates
        let plane = Surface::from(
            Plane::create_canonical(&crate::geom::axis2_placement::Axis2Placement::IDENTITY)
                .expect("plane"),
        );
        let limits = super::PoleCutLimits {
            pole_tol: 2e-6,
            max_move: 1e-5,
            edge_gap: 1e-5,
        };
        for (still, expect_cut) in [(0.1, false), (1e-9, true)] {
            let knots = vec![0.0, 0.0, still, 1.0, 1.0];
            let trim = BSplineCurve::from_nurb(
                Nurbs::new(
                    [(0.0, 0.0), (0.0, 0.0), (1.0, 0.0)]
                        .iter()
                        .map(|&(x, y)| CPoint {
                            x,
                            y,
                            z: NOZ,
                            w: NOW,
                        })
                        .collect(),
                    1,
                    knots.clone(),
                )
                .expect("trim"),
                2,
                false,
            );
            let edge = Curve::from(BSplineCurve::from_nurb(
                Nurbs::new(
                    [0.0, 0.0, 1.0]
                        .iter()
                        .map(|&x| CPoint {
                            x,
                            y: 0.0,
                            z: 0.0,
                            w: NOW,
                        })
                        .collect(),
                    1,
                    knots,
                )
                .expect("edge"),
                3,
                false,
            ));
            let planned = super::plan_trim_pole_cuts(&k, &plane, &trim, &edge, [0.0, 1.0], limits)
                .expect("ok");
            assert_eq!(planned.is_some(), expect_cut, "still span {still}");
        }
    }

    /// A refused candidate's observer calls are dropped, a kept one's are delivered, and the
    /// notification records come back as they were.
    #[test]
    fn a_refused_candidate_notifies_no_observer() {
        use crate::geom::attribute::AttributeStore;
        use crate::geom::attribute::ObjectKey;
        use crate::geom::context::Context;
        use crate::geom::object::{notify, NotifyOperation, ObjectRef};
        use crate::topology::edge::notification_test_support as callbacks;
        use crate::topology::edge::NotifyEnv;
        use crate::topology::topology::NotifyRecords;
        use crate::topology::Brep;

        let mut k = Kernel::default();
        let mut b = Brep::new();
        let mut context = Context::default();
        let events = callbacks::install(&mut context);
        let mut records = NotifyRecords::new();
        let mut attributes = AttributeStore::default();
        let key_of = |_: crate::error::EntityRef| ObjectRef {
            type_code: crate::topology::edge::TYPE,
            key: ObjectKey(7),
        };
        let mut env = NotifyEnv {
            records: &mut records,
            attributes: &mut attributes,
            context: Some(&mut context),
            key_of: &key_of,
        };
        let edge_ref = key_of(crate::error::EntityRef::Edge(crate::EdgeId::from_index(0)));
        let refused =
            super::try_with_rollback_env(&mut k, &mut b, &mut env, 0.0, 0.0, &[], |_, _, env| {
                notify(
                    env.context.as_deref_mut(),
                    NotifyOperation::Destruction,
                    edge_ref,
                    None,
                    None,
                    None,
                );
                Ok(false)
            })
            .expect("ok");
        assert!(!refused);
        assert_eq!(
            events.lock().unwrap().len(),
            0,
            "a refused candidate reached observers"
        );
        // A kept candidate's calls are delivered when its scope closes.
        let scope = context.open_candidate();
        notify(
            Some(&mut context),
            NotifyOperation::Destruction,
            edge_ref,
            None,
            None,
            None,
        );
        assert_eq!(
            events.lock().unwrap().len(),
            0,
            "delivered before the candidate was kept"
        );
        context.close_candidate(scope, true);
        assert!(
            !events.lock().unwrap().is_empty(),
            "a kept candidate's calls were dropped"
        );
    }

    /// A candidate that unwinds is refused like one that fails: its observer calls are dropped,
    /// the records come back, and the context delivers again once the panic is caught.
    #[test]
    fn an_unwinding_candidate_leaves_the_context_delivering() {
        use crate::geom::attribute::AttributeStore;
        use crate::geom::attribute::ObjectKey;
        use crate::geom::context::Context;
        use crate::geom::object::{notify, NotifyOperation, ObjectRef};
        use crate::topology::edge::notification_test_support as callbacks;
        use crate::topology::edge::NotifyEnv;
        use crate::topology::topology::NotifyRecords;
        use crate::topology::Brep;
        use std::panic::{catch_unwind, AssertUnwindSafe};

        let mut k = Kernel::default();
        let mut b = Brep::new();
        let mut context = Context::default();
        let events = callbacks::install(&mut context);
        let mut records = NotifyRecords::new();
        let mut attributes = AttributeStore::default();
        let key_of = |_: crate::error::EntityRef| ObjectRef {
            type_code: crate::topology::edge::TYPE,
            key: ObjectKey(7),
        };
        let edge_ref = key_of(crate::error::EntityRef::Edge(crate::EdgeId::from_index(0)));
        {
            let mut env = NotifyEnv {
                records: &mut records,
                attributes: &mut attributes,
                context: Some(&mut context),
                key_of: &key_of,
            };
            let caught = catch_unwind(AssertUnwindSafe(|| {
                super::try_with_rollback_env(
                    &mut k,
                    &mut b,
                    &mut env,
                    0.0,
                    0.0,
                    &[],
                    |_, _, env| {
                        notify(
                            env.context.as_deref_mut(),
                            NotifyOperation::Destruction,
                            edge_ref,
                            None,
                            None,
                            None,
                        );
                        panic!("candidate unwinds");
                    },
                )
            }));
            assert!(caught.is_err());
        }
        assert_eq!(
            events.lock().unwrap().len(),
            0,
            "an unwound candidate reached observers"
        );
        // No scope is left open: the next call goes straight to the observers.
        notify(
            Some(&mut context),
            NotifyOperation::Destruction,
            edge_ref,
            None,
            None,
            None,
        );
        assert!(
            !events.lock().unwrap().is_empty(),
            "the context still holds calls back after the unwind"
        );
    }

    /// A degree-1 span from one side of a closed surface's seam to the other has coincident
    /// control-point images but wraps round the surface: it is not cut.
    #[test]
    fn cut_one_trim_pole_piece_refuses_a_span_that_wraps_round_the_surface() {
        use crate::nurbs::b_spline_surface::BSplineSurface;
        use crate::nurbs::srf_basic::Surface as NurbSurface;
        let k = Kernel::default();
        // Closed in u: the columns at u = 0 and u = 1 are the same points.
        let net = [(0.0, 0.0), (1.0, 2.0), (0.0, 0.0)]
            .iter()
            .map(|&(x, y)| {
                (0..2)
                    .map(|j| CPoint::new(x, y, f64::from(j), 1.0))
                    .collect()
            })
            .collect();
        let nurb = NurbSurface::new(
            net,
            2,
            1,
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            vec![0.0, 0.0, 1.0, 1.0],
        )
        .expect("surface");
        let surface = Surface::from(BSplineSurface::from_nurb(nurb, false));
        let cpts = [(0.5, 0.0), (0.0, 0.5), (1.0, 0.5), (0.5, 1.0)]
            .iter()
            .map(|&(x, y)| CPoint {
                x,
                y,
                z: 0.0,
                w: NOW,
            })
            .collect();
        let knots = vec![0.0, 0.0, 1.0, 2.0, 3.0, 3.0];
        let bs = BSplineCurve::from_nurb(Nurbs::new(cpts, 1, knots).expect("nurb"), 2, false);
        let cut = cut_one_trim_pole_piece(&k, &surface, &bs, 2e-6).expect("ok");
        assert!(cut.is_none(), "a wrapping span was cut: {cut:?}");
    }

    #[test]
    fn midline_curve_with_blend_reaches_geometric_midpoint_on_quadratic_arc() {
        let k = Kernel::default();
        let line = Curve::from(
            Line::create_line_segment(
                3,
                Point3::new(0.0, 0.0, 0.0),
                Point3::new(10.0, 0.0, 0.0),
                None,
            )
            .expect("line"),
        );
        let arc_nurb = Nurbs::new(
            vec![
                CPoint {
                    x: 0.0,
                    y: 0.0,
                    z: 0.0,
                    w: NOW,
                },
                CPoint {
                    x: 5.0,
                    y: 6.0e-3,
                    z: 0.0,
                    w: NOW,
                },
                CPoint {
                    x: 10.0,
                    y: 0.0,
                    z: 0.0,
                    w: NOW,
                },
            ],
            2,
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        )
        .expect("arc");
        let arc = Curve::from(BSplineCurve::from_nurb(arc_nurb, 3, false));
        let livl = line.natural_interval();
        let mid = midline_curve_with_blend(
            &k,
            &line,
            [livl.min(), livl.max()],
            &arc,
            [0.0, 1.0],
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(10.0, 0.0, 0.0),
            1.0,
        )
        .expect("ok")
        .expect("mid");
        let m_ivl = mid.natural_interval();
        let m_mid = mid
            .evaluate_point(&k, 0.5 * (m_ivl.min() + m_ivl.max()))
            .expect("eval");
        assert!((m_mid.y - 1.5e-3).abs() < 1e-6, "m_mid={m_mid:?}");
    }

    /// A pin 1e-3 by 1e-3 across and 10 long, whose four top corners have a tolerance of 2e-3:
    /// every two corners across a top diagonal are within tolerance of each other, so each two
    /// edges in a row round the top are a pinched-vertex candidate. Merging the corners moves
    /// the edges that meet them 5e-4 off their faces, past half their own tolerance, so the
    /// candidate's certification refuses each of its three targets. Returns the pin and its top.
    fn pin_with_wide_top_corners(
        k: &mut Kernel,
    ) -> (crate::topology::Brep, crate::topology::FaceId) {
        use crate::primitive::api_primitives::create_box;
        use crate::topology::{brep::p1, vertex};

        let mut b = create_box(k, Point3::ZERO, 1e-3, 1e-3, 10.0).unwrap();
        for v in b.vertex_list().to_vec() {
            if vertex::point(&b, v).unwrap().z > 5.0 {
                b.vertex_mut(v).unwrap().tolerance = 2e-3;
            }
        }
        let top = p1::faces(&b, None)
            .unwrap()
            .into_iter()
            .find(|&f| {
                crate::topology::face::p4::vertices(&b, f, None, false, None)
                    .unwrap()
                    .iter()
                    .all(|&v| vertex::point(&b, v).unwrap().z > 5.0)
            })
            .unwrap();
        (b, top)
    }

    /// A pinched-vertex candidate that its certification refuses costs no copy of the body
    /// (#32995): with one copy of the whole body per target, the heal of a body with many such
    /// candidates grew with the candidates times the body's size.
    #[test]
    fn a_pinched_vertex_candidate_refused_by_its_certification_copies_no_body() {
        use crate::geom::attribute::AttributeStore;
        use crate::geom::attribute::ObjectKey;
        use crate::geom::object::ObjectRef;
        use crate::topology::edge::NotifyEnv;
        use crate::topology::edgeuse::p1 as eu1;
        use crate::topology::face::p2 as face2;
        use crate::topology::loopuse as lu1;
        use crate::topology::topology::NotifyRecords;
        use crate::topology::{edge, vertex, vertexuse};

        let mut k = Kernel::default();
        let (mut b, top) = pin_with_wide_top_corners(&mut k);
        let edges_before = b.edge_list().len();
        let mut records = NotifyRecords::new();
        let mut attributes = AttributeStore::default();
        let key_of = |_: crate::error::EntityRef| ObjectRef {
            type_code: edge::TYPE,
            key: ObjectKey(7),
        };
        let mut env = NotifyEnv {
            records: &mut records,
            attributes: &mut attributes,
            context: None,
            key_of: &key_of,
        };
        let loops = face2::loops(&b, top, false, None).unwrap();
        let (lu0, Some(_)) = lu1::loop_loopuses(&b, loops[0]).unwrap() else {
            panic!("the top's loop has its two uses");
        };
        let eus = lu1::edgeuses(&b, lu0, None, None).unwrap();
        assert_eq!(eus.len(), 4);
        k.work_counters.reset();
        for i in 0..eus.len() {
            let (eu_a, eu_b) = (eus[i], eus[(i + 1) % eus.len()]);
            // a candidate: the corners across the top's diagonal, within tolerance, no edge between
            let start = |eu| vertexuse::vertex(&b, eu1::vertexuse(&b, eu).unwrap().unwrap());
            let va = start(eu_a).unwrap().unwrap();
            let vb = start(eus[(i + 2) % eus.len()]).unwrap().unwrap();
            let gap = super::bounds::points(
                vertex::point(&b, va).unwrap(),
                vertex::point(&b, vb).unwrap(),
            )
            .unwrap();
            assert!(gap < 2e-3 && !super::has_edge_between(&b, va, vb).unwrap());
            let folded = super::try_vertex_close_merge_and_fold(
                &mut k,
                &mut b,
                &mut env,
                top,
                loops[0],
                eu_a,
                eu_b,
                &mut super::RefusedReends::default(),
            )
            .unwrap();
            assert!(folded.is_none(), "pair {i} was healed: {folded:?}");
        }
        assert_eq!(k.work_counters.heal_candidate_snapshots(), 0);
        assert_eq!(k.work_counters.heal_candidate_checks(), 0);
        assert_eq!(b.edge_list().len(), edges_before);
        assert!(b
            .edge_list()
            .iter()
            .all(|&e| edge::tolerance(&b, e).unwrap() < 1e-3));
    }

    /// The checks of the body as it was before a candidate edit are made only for an edit that
    /// its rollback guard keeps up to them (#32995): one refused by the edit itself costs
    /// none, one kept costs them once, and both leave the body as they should.
    #[test]
    fn a_refused_candidate_edit_checks_nothing_of_the_body_before_it() {
        let mut k = Kernel::default();
        let (mut b, top) = pin_with_wide_top_corners(&mut k);
        let faces = crate::topology::brep::p1::faces(&b, None).unwrap();
        let moved = b.vertex_list()[0];
        let at = crate::topology::vertex::point(&b, moved).unwrap();
        k.work_counters.reset();
        let kept = super::try_with_rollback(&mut k, &mut b, 0.0, 0.0, &faces, |_, b| {
            b.vertex_mut(moved)?.point = Point3::new(at.x + 1.0, at.y, at.z);
            Ok(false)
        })
        .unwrap();
        assert!(!kept);
        assert_eq!(crate::topology::vertex::point(&b, moved).unwrap(), at);
        assert_eq!(k.work_counters.heal_candidate_snapshots(), 1);
        assert_eq!(k.work_counters.heal_candidate_checks(), 0);

        let kept =
            super::try_with_rollback(&mut k, &mut b, 0.0, 0.0, &[top], |_, _| Ok(true)).unwrap();
        assert!(kept, "an edit that changes nothing is kept");
        assert_eq!(k.work_counters.heal_candidate_checks(), 1);
    }

    /// A notifying environment over fresh records, for a candidate edit made in a test.
    fn with_env<R>(f: impl FnOnce(&mut crate::topology::edge::NotifyEnv<'_>) -> R) -> R {
        use crate::geom::attribute::{AttributeStore, ObjectKey};
        use crate::geom::object::ObjectRef;
        use crate::topology::topology::NotifyRecords;

        let mut records = NotifyRecords::new();
        let mut attributes = AttributeStore::default();
        let key_of = |_: crate::error::EntityRef| ObjectRef {
            type_code: crate::topology::edge::TYPE,
            key: ObjectKey(7),
        };
        let mut env = crate::topology::edge::NotifyEnv {
            records: &mut records,
            attributes: &mut attributes,
            context: None,
            key_of: &key_of,
        };
        f(&mut env)
    }

    /// The edge uses in order round the first loop of `face`, from its first use.
    fn loop_edgeuses(
        b: &crate::topology::Brep,
        face: crate::topology::FaceId,
    ) -> (crate::topology::LoopId, Vec<crate::topology::EdgeuseId>) {
        use crate::topology::face::p2 as face2;
        use crate::topology::loopuse as lu1;

        let loops = face2::loops(b, face, false, None).unwrap();
        let (lu0, _) = lu1::loop_loopuses(b, loops[0]).unwrap();
        (loops[0], lu1::edgeuses(b, lu0, None, None).unwrap())
    }

    /// A pinched pair refused on the body as it is is refused again unasked from the loop of
    /// the other face its edges bound, with the same vertices and targets, until the body is
    /// written (#32995): half the certifications of a heal of a ring of such pairs repeated one.
    #[test]
    fn a_refused_pinched_pair_is_not_certified_again_until_the_body_changes() {
        use crate::topology::vertex;

        let mut k = Kernel::default();
        let (mut b, top) = pin_with_wide_top_corners(&mut k);
        let (loop_id, eus) = loop_edgeuses(&b, top);
        let mut refused = super::RefusedReends::default();
        with_env(|env| {
            let folded = super::try_vertex_close_merge_and_fold(
                &mut k,
                &mut b,
                env,
                top,
                loop_id,
                eus[0],
                eus[1],
                &mut refused,
            )
            .unwrap();
            assert!(folded.is_none(), "{folded:?}");
        });
        // Its three targets, each refused by its certification, are remembered.
        assert_eq!(refused.refused.len(), 3);
        let noted: Vec<super::ReendKey> = refused.refused.iter().cloned().collect();
        for key in &noted {
            assert!(refused.was_refused(&b, key));
            // the edges skipped are a set: the other order is the same re-end
            let (v_keep, v_drop, p, skip) = key.clone();
            let mut other = skip.clone();
            other.reverse();
            let p = Point3::new(
                f64::from_bits(p[0]),
                f64::from_bits(p[1]),
                f64::from_bits(p[2]),
            );
            assert!(refused.was_refused(&b, &super::RefusedReends::key(v_keep, v_drop, p, &other)));
        }
        // Any write to the body forgets them, even one that changes nothing.
        let v = b.vertex_list()[0];
        let tol = vertex::tolerance(&b, v).unwrap();
        b.vertex_mut(v).unwrap().tolerance = tol;
        assert!(noted.iter().all(|key| !refused.was_refused(&b, key)));
        assert!(refused.refused.is_empty());
    }

    /// A split hairpin that its certification refuses costs no copy of the body (#32995), as a
    /// refused pinched pair costs none. A triangular prism 10 long whose triangle's apex stands
    /// 1e-3 over its long side, with the apex's tolerance 2e-3: at each of the triangle's sharp
    /// corners, its long side and the short side to the apex are a split-hairpin candidate,
    /// refused by its certification. Before, each candidate took a copy of the whole body.
    #[test]
    fn a_split_hairpin_refused_by_its_certification_copies_no_body() {
        use crate::primitive::api_primitives::create_wedge;
        use crate::topology::{brep::p1, edge, vertex};

        let mut k = Kernel::default();
        let mut b = create_wedge(
            &mut k,
            Point3::ZERO,
            [10.0, 1e-3, 10.0],
            [4.0, 4.0],
            [0.0, 10.0],
        )
        .unwrap();
        for v in b.vertex_list().to_vec() {
            if vertex::point(&b, v).unwrap().y > 5e-4 {
                b.vertex_mut(v).unwrap().tolerance = 2e-3;
            }
        }
        let edges_before = b.edge_list().len();
        let triangles: Vec<_> = p1::faces(&b, None)
            .unwrap()
            .into_iter()
            .filter(|&f| loop_edgeuses(&b, f).1.len() == 3)
            .collect();
        assert_eq!(triangles.len(), 2);
        k.work_counters.reset();
        let mut candidates = 0;
        for f in triangles {
            let (loop_id, eus) = loop_edgeuses(&b, f);
            for i in 0..eus.len() {
                let (eu_a, eu_b) = (eus[i], eus[(i + 1) % eus.len()]);
                candidates +=
                    super::coincident_edges::split_hairpin_sides(&b, f, loop_id, eu_a, eu_b)
                        .unwrap()
                        .len();
                let split = with_env(|env| {
                    super::try_split_hairpin(&mut k, &mut b, env, f, loop_id, eu_a, eu_b).unwrap()
                });
                assert!(
                    split.is_none(),
                    "face {f:?}, pair {i} was healed: {split:?}"
                );
            }
        }
        assert!(candidates > 0);
        assert_eq!(k.work_counters.heal_candidate_snapshots(), 0);
        assert_eq!(b.edge_list().len(), edges_before);
        assert!(b
            .edge_list()
            .iter()
            .all(|&e| edge::tolerance(&b, e).unwrap() < 1e-3));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
