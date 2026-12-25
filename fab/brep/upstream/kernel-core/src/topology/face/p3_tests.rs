
    use crate::curve::curve::Curve;
    use crate::error::EntityRef;
    use crate::geom::attribute::AttributeStore;
    use crate::geom::context::{Context, NotifyCallback};
    use crate::geom::object::{NotifyOperation, ObjectRef};
    use crate::kernel::Kernel;
    use crate::math::det;
    use crate::primitive::api_curves::{create_arc, create_line_segment};
    use crate::primitive::api_trim_ops::create_planar_faces;
    use crate::topology::edge::NotifyEnv;
    use crate::topology::loopuse::notify_ref;
    use crate::topology::topology::NotifyRecords;
    use std::cell::Cell;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::Arc;

    thread_local! {
        /// Walks over a face's edge uses for its notifications ([`super::notify`]).
        pub(super) static EDGE_USE_WALKS: Cell<u64> = const { Cell::new(0) };
        /// Vertex uses a face's notifications pass the notice to ([`super::notify_loops`]).
        pub(crate) static VERTEX_USE_NOTICES: Cell<u64> = const { Cell::new(0) };
        /// 3D walks of a face loop run ([`super::loop_orientation_3d`]).
        pub(super) static LOOP_WALKS: Cell<u64> = const { Cell::new(0) };
    }

    /// A face loop's 3D walk met again with the same content takes the answer the walk gave
    /// before, without walking: a blend's candidate results, each refused and built again,
    /// carried the same corner patch, walked again at seconds a time. With the memos off (the
    /// check's verify mode) it walks every time, to the same answer.
    #[test]
    fn a_loop_walked_before_is_not_walked_again() {
        let n = 12;
        let point = |i: usize| {
            let t = core::f64::consts::TAU * i as f64 / n as f64;
            crate::math::Vec3::new(30.0 * det::cos(t), 30.0 * det::sin(t), 0.0)
        };
        let curves: Vec<Curve> = (0..n)
            .map(|i| Curve::from(create_line_segment(point(i), point(i + 1)).unwrap()))
            .collect();
        let mut k = Kernel::default();
        let b = create_planar_faces(&mut k, &curves).unwrap();
        let face = b.faces().ids().next().unwrap();
        let outer = b.face(face).unwrap().loops[0];
        let walks = || LOOP_WALKS.with(Cell::get);
        let before = walks();
        let first = super::compute_loop_orientation_3d(&k, &b, face, outer, None).unwrap();
        let second = super::compute_loop_orientation_3d(&k, &b, face, outer, None).unwrap();
        assert_eq!(first, second);
        assert_eq!(walks() - before, 1, "the second is the memo's");
        // A copy of the body, built anew: the same content, the same answer, no walk.
        let copy = create_planar_faces(&mut k, &curves).unwrap();
        let copy_face = copy.faces().ids().next().unwrap();
        let copy_outer = copy.face(copy_face).unwrap().loops[0];
        assert_eq!(
            super::compute_loop_orientation_3d(&k, &copy, copy_face, copy_outer, None).unwrap(),
            first
        );
        assert_eq!(walks() - before, 1);
        // The verify mode walks each time.
        k.memoize_curve_caches = false;
        let off = walks();
        assert_eq!(
            super::compute_loop_orientation_3d(&k, &b, face, outer, None).unwrap(),
            first
        );
        assert_eq!(
            super::compute_loop_orientation_3d(&k, &b, face, outer, None).unwrap(),
            first
        );
        assert_eq!(walks() - off, 2);
    }

    /// The B-rep's tolerance is in the walk's key: it sets the floor of the planar shortcut
    /// inside the walk, so a loop of arcs on a plane that the shortcut settles at one B-rep
    /// tolerance and hands to the sampled walk at another is walked again under the other, not
    /// given the first's kept answer.
    #[test]
    fn a_loop_under_another_brep_tolerance_is_walked_again() {
        let half = |from: f64, to: f64| {
            Curve::from(create_arc(crate::math::Point3::ZERO, 30.0, from, to).unwrap())
        };
        let curves = [half(0.0, 180.0), half(180.0, 360.0)];
        let mut k = Kernel::default();
        let mut b = create_planar_faces(&mut k, &curves).unwrap();
        let face = b.faces().ids().next().unwrap();
        let outer = b.face(face).unwrap().loops[0];
        let (lu, _) = super::lu1::loop_loopuses(&b, outer).unwrap();
        let edgeuses = super::lu1::edgeuses(&b, lu, None, None).unwrap();
        let fine = b.tolerance();
        // a floor (2 tol L, L about 190 mm) well past the disc's area (about 2,830 mm²)
        let coarse = 100.0;
        assert!(super::planar_loop_orientation(&k, &b, face, &edgeuses)
            .unwrap()
            .is_some());
        let fine_key = super::loop_walk_key(&k, &b, face, &edgeuses).unwrap();
        b.set_tolerance(coarse);
        assert!(super::planar_loop_orientation(&k, &b, face, &edgeuses)
            .unwrap()
            .is_none());
        assert_ne!(
            super::loop_walk_key(&k, &b, face, &edgeuses).unwrap(),
            fine_key
        );
        b.set_tolerance(fine);
        let walks = || LOOP_WALKS.with(Cell::get);
        let before = walks();
        let at_fine = super::compute_loop_orientation_3d(&k, &b, face, outer, None).unwrap();
        assert_eq!(walks() - before, 1);
        b.set_tolerance(coarse);
        let at_coarse = super::compute_loop_orientation_3d(&k, &b, face, outer, None).unwrap();
        assert_eq!(walks() - before, 2, "not the fine tolerance's kept answer");
        assert_eq!(at_coarse, at_fine);
        // each tolerance's answer is kept under its own key
        b.set_tolerance(fine);
        assert_eq!(
            super::compute_loop_orientation_3d(&k, &b, face, outer, None).unwrap(),
            at_fine
        );
        assert_eq!(walks() - before, 2);
    }

    /// The 3D walk of a loop through a singular point of its surface, the apex of a cone
    /// sector: asked
    /// again, it is the memo's answer, without walking; the verify mode walks again, to the
    /// same answer. (The primitive's UV trims join up at the apex, so
    /// [`super::compute_loop_orientation`] takes the UV path there; the walk is asked for
    /// directly, as the check's 3D request does.)
    #[test]
    fn a_loop_through_a_cone_apex_is_walked_once() {
        let mut k = Kernel::default();
        // a quarter of the cone: the walk of a whole cone's loop ends on another periodic
        // copy of its start, which is Unknown
        let b = crate::primitive::api_primitives::create_partial_cone(
            &mut k,
            crate::math::Point3::ZERO,
            20.0,
            0.0,
            30.0,
            0.0,
            90.0,
        )
        .unwrap();
        let face = b
            .faces()
            .ids()
            .find(|&f| {
                b.face(f)
                    .ok()
                    .and_then(|fc| fc.surface.as_ref())
                    .is_some_and(|s| {
                        matches!(s.kind(), crate::surface::surface::SurfaceKind::Cone(_))
                    })
            })
            .unwrap();
        let apex_loop = b.face(face).unwrap().loops[0];
        let walks = || LOOP_WALKS.with(Cell::get);
        let before = walks();
        let first = super::compute_loop_orientation_3d(&k, &b, face, apex_loop, None).unwrap();
        assert_ne!(first, super::OrientType::Unknown);
        assert_eq!(walks() - before, 1);
        assert_eq!(
            super::compute_loop_orientation_3d(&k, &b, face, apex_loop, None).unwrap(),
            first
        );
        assert_eq!(walks() - before, 1, "the second is the memo's");
        k.memoize_curve_caches = false;
        assert_eq!(
            super::compute_loop_orientation_3d(&k, &b, face, apex_loop, None).unwrap(),
            first
        );
        assert_eq!(walks() - before, 2, "the verify mode walks");
    }

    #[derive(Debug)]
    struct Listener(Arc<AtomicU64>);
    impl NotifyCallback for Listener {
        fn execute(
            &mut self,
            _: NotifyOperation,
            _: ObjectRef,
            _: Option<ObjectRef>,
            _: Option<ObjectRef>,
            _: Option<ObjectRef>,
        ) -> crate::Result<()> {
            self.0.fetch_add(1, Ordering::Relaxed);
            Ok(())
        }
    }

    /// A face's edit notification walks the face's edge uses only for someone to hear
    /// it (#14329). An edge use's `PostEdit` changes nothing of it and no record or
    /// attribute; only a notify callback sees it. Each edge added to a face notifies the
    /// face, so building the cap of an outline of N lines walked O(N²) edge uses. Other
    /// operations, which clear the edge uses' UV trims and gaps, still walk them.
    #[test]
    fn an_unheard_face_edit_does_not_walk_the_edge_uses() {
        let n = 24;
        let point = |i: usize| {
            let t = core::f64::consts::TAU * i as f64 / n as f64;
            crate::math::Vec3::new(30.0 * det::cos(t), 30.0 * det::sin(t), 0.0)
        };
        let curves: Vec<Curve> = (0..n)
            .map(|i| Curve::from(create_line_segment(point(i), point(i + 1)).unwrap()))
            .collect();
        let mut k = Kernel::default();
        let mut b = create_planar_faces(&mut k, &curves).unwrap();
        let face = b.faces().ids().next().unwrap();
        let key_of = |e: EntityRef| notify_ref(e);
        let heard = Arc::new(AtomicU64::new(0));
        let mut notify = |operation, context: Option<&mut Context>| {
            let mut records = NotifyRecords::new();
            let mut attributes = AttributeStore::default();
            let mut env = NotifyEnv {
                records: &mut records,
                attributes: &mut attributes,
                context,
                key_of: &key_of,
            };
            EDGE_USE_WALKS.with(|w| w.set(0));
            super::notify(&mut b, face, &mut env, None, operation, [None; 3]).unwrap();
            EDGE_USE_WALKS.with(Cell::get)
        };
        let mut quiet = Context::default();
        let mut listened = Context::default();
        listened.set_user_notify_callback(Some(Box::new(Listener(heard.clone()))));
        assert_eq!(notify(NotifyOperation::PostEdit, None), 0);
        assert_eq!(notify(NotifyOperation::PostEdit, Some(&mut quiet)), 0);
        assert_eq!(notify(NotifyOperation::PostEdit, Some(&mut listened)), 1);
        // the face, each of its edge uses and each of its vertex uses
        assert!(heard.load(Ordering::Relaxed) > 2 * n as u64);
        assert_eq!(notify(NotifyOperation::ChangeGeometry, Some(&mut quiet)), 1);
    }

    /// A loop taken off a face and put back passes the edit's notice to its own vertex
    /// uses only, however many loops the face holds (#12063). Each move passed it to
    /// every vertex use of both faces: a cut that moves every hole of a face with N holes
    /// onto the new face visited O(N²) vertex uses.
    #[test]
    fn a_moved_loop_notifies_its_own_vertex_uses_only() {
        let notices = |n: usize| {
            let line = |a: (f64, f64), b: (f64, f64)| {
                Curve::from(
                    create_line_segment(
                        crate::math::Vec3::new(a.0, a.1, 0.0),
                        crate::math::Vec3::new(b.0, b.1, 0.0),
                    )
                    .unwrap(),
                )
            };
            let square = |x: f64, y: f64, w: f64| {
                let c = [(x, y), (x + w, y), (x + w, y + w), (x, y + w), (x, y)];
                c.windows(2).map(|s| line(s[0], s[1])).collect::<Vec<_>>()
            };
            let w = 10.0 * (n + 1) as f64;
            let mut curves = square(0.0, 0.0, w);
            for i in 0..n {
                curves.extend(square(10.0 * (i + 1) as f64 - 2.0, w / 2.0 - 2.0, 4.0));
            }
            let mut k = Kernel::default();
            let mut b = create_planar_faces(&mut k, &curves).unwrap();
            let face = b.faces().ids().next().unwrap();
            let loops = crate::topology::face::p2::loops(&b, face, false, None).unwrap();
            assert_eq!(loops.len(), n + 1);
            let hole = loops[n];
            VERTEX_USE_NOTICES.with(|v| v.set(0));
            crate::topology::face::p1::remove_loop(&mut b, face, hole).unwrap();
            crate::topology::face::p1::insert_loop(&mut b, face, hole).unwrap();
            VERTEX_USE_NOTICES.with(Cell::get)
        };
        // the hole's four corners, once, as it goes back on
        assert_eq!([2, 16].map(notices), [4, 4]);
    }

    #[test]
    fn certified_low_degree_orientation_handles_rational_quadratics_and_fallbacks() {
        use super::{certified_low_degree_orientation, uv_loop_orientation_refs, OrientType};
        use crate::nurbs::b_spline_curve::BSplineCurve;
        use crate::nurbs::crv_basic::Curve as RawNurbs;
        use crate::nurbs::math::{CPoint, NOZ};

        let make_curve = |deg: usize, knots: Vec<f64>, cpts: Vec<CPoint>| -> Curve {
            let mut bs = BSplineCurve::new(2);
            bs.nurb = Some(RawNurbs::new(cpts, deg, knots).unwrap());
            Curve::from(bs)
        };
        let hp = |x: f64, y: f64, w: f64| CPoint::new(x * w, y * w, NOZ, w);

        // 1. Standard 4-span rational quadratic circle (radius 3, centered at (5, -2)):
        let w = std::f64::consts::FRAC_1_SQRT_2;
        let (cx, cy, r) = (5.0, -2.0, 3.0);
        let circle = make_curve(
            2,
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 2.0, 2.0, 3.0, 3.0, 4.0, 4.0, 4.0],
            vec![
                hp(cx + r, cy, 1.0),
                hp(cx + r, cy + r, w),
                hp(cx, cy + r, 1.0),
                hp(cx - r, cy + r, w),
                hp(cx - r, cy, 1.0),
                hp(cx - r, cy - r, w),
                hp(cx, cy - r, 1.0),
                hp(cx + r, cy - r, w),
                hp(cx + r, cy, 1.0),
            ],
        );
        let k = Kernel::default();
        assert_eq!(
            certified_low_degree_orientation(&[&circle], &[true]),
            Some(OrientType::Same)
        );
        assert_eq!(
            certified_low_degree_orientation(&[&circle], &[false]),
            Some(OrientType::Opposite)
        );
        assert_eq!(
            uv_loop_orientation_refs(&k, &[&circle], &[true]).unwrap(),
            OrientType::Same
        );
        assert_eq!(
            uv_loop_orientation_refs(&k, &[&circle], &[false]).unwrap(),
            OrientType::Opposite
        );

        // 2. Mixed degree-1 line segments + concave degree-2 arc inside a CCW rectangle.
        let line = |a: (f64, f64), b: (f64, f64)| {
            make_curve(
                1,
                vec![0.0, 0.0, 1.0, 1.0],
                vec![
                    CPoint::new(a.0, a.1, NOZ, 1.0),
                    CPoint::new(b.0, b.1, NOZ, 1.0),
                ],
            )
        };
        let concave_arc = make_curve(
            2,
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            vec![hp(4.0, 0.0, 1.0), hp(3.5, 2.0, 0.8), hp(4.0, 4.0, 1.0)],
        );
        let bot = line((0.0, 0.0), (4.0, 0.0));
        let top = line((4.0, 4.0), (0.0, 4.0));
        let left = line((0.0, 4.0), (0.0, 0.0));
        assert_eq!(
            certified_low_degree_orientation(
                &[&bot, &concave_arc, &top, &left],
                &[true, true, true, true]
            ),
            Some(OrientType::Same)
        );
        assert_eq!(
            certified_low_degree_orientation(
                &[&left, &top, &concave_arc, &bot],
                &[false, false, false, false]
            ),
            Some(OrientType::Opposite)
        );

        // 3. Thin crescent whose lobe-bound enclosure straddles 0 -> returns None and
        //    falls back cleanly to exact `loop_area_sign`.
        let outer_arc = make_curve(
            2,
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            vec![hp(0.0, 0.0, 1.0), hp(1.0, 2.0, 1.0), hp(2.0, 0.0, 1.0)],
        );
        let inner_arc = make_curve(
            2,
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            vec![hp(2.0, 0.0, 1.0), hp(1.0, 1.8, 1.0), hp(0.0, 0.0, 1.0)],
        );
        assert_eq!(
            certified_low_degree_orientation(&[&outer_arc, &inner_arc], &[true, true]),
            None
        );
        assert_eq!(
            uv_loop_orientation_refs(&k, &[&outer_arc, &inner_arc], &[true, true]).unwrap(),
            OrientType::Opposite
        );

        // 4. Non-positive weight -> must reject and fall back (never falsely certify).
        let bad_weight = make_curve(
            2,
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            vec![
                CPoint::new(0.0, 0.0, NOZ, 1.0),
                CPoint::new(1.0, 1.0, NOZ, -0.5),
                CPoint::new(2.0, 0.0, NOZ, 1.0),
            ],
        );
        assert_eq!(
            certified_low_degree_orientation(&[&bad_weight], &[true]),
            None
        );

        // 5. Non-multiplicity-2 interior knot (C1 quadratic B-spline, not piecewise Bezier)
        //    -> must reject and fall back.
        let c1_quad = make_curve(
            2,
            vec![0.0, 0.0, 0.0, 0.5, 1.0, 1.0, 1.0],
            vec![
                hp(0.0, 0.0, 1.0),
                hp(1.0, 0.0, 1.0),
                hp(1.0, 1.0, 1.0),
                hp(0.0, 0.0, 1.0),
            ],
        );
        assert_eq!(certified_low_degree_orientation(&[&c1_quad], &[true]), None);

        // 6. Mixed NOW and explicit finite weight -> must reject so `euclid_ivl` stays
        //    consistent with `nurb.is_rational()`.
        let mixed_weight = make_curve(
            2,
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            vec![
                CPoint::new(0.0, 0.0, NOZ, crate::nurbs::math::NOW),
                CPoint::new(1.0, 1.0, NOZ, 1.0),
                CPoint::new(2.0, 0.0, NOZ, crate::nurbs::math::NOW),
            ],
        );
        assert_eq!(
            certified_low_degree_orientation(&[&mixed_weight], &[true]),
            None
        );
    }

    #[test]
    fn compute_loop_orientation_rejects_cached_trim_with_drop_failed_status() {
        use super::{
            compute_loop_orientation, create_uv_trim_curves, face2, lu1, OrientType, Point3,
        };
        use crate::nurbs::b_spline_curve::BSplineCurve;
        use crate::nurbs::crv_basic::Curve as RawNurbs;
        use crate::nurbs::math::{CPoint, NOW, NOZ};
        use crate::primitive::api_curves::create_line_segment;
        use crate::primitive::api_trim_ops::create_planar_faces;
        use crate::surface::surface::p2::DropCurveFail;

        let mut k = Kernel::default();
        let pts = [
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(10.0, 0.0, 0.0),
            Point3::new(10.0, 10.0, 0.0),
            Point3::new(0.0, 10.0, 0.0),
            Point3::new(0.0, 0.0, 0.0),
        ];
        let curves: Vec<Curve> = pts
            .windows(2)
            .map(|w| Curve::from(create_line_segment(w[0], w[1]).unwrap()))
            .collect();
        let mut b = create_planar_faces(&mut k, &curves).unwrap();
        let f = b.face_list()[0];
        let l = face2::loops(&b, f, false, None).unwrap()[0];
        create_uv_trim_curves(&k, &mut b, f, false, None).unwrap();

        // Replace every cached UV trim with a reversed (CW) 2D line segment so the UV path
        // would return Opposite, while the 3D loop is CCW (Same). Then attach a DropFailed
        // record to the first edgeuse: compute_loop_orientation must check
        // existing_uv_trim_curve's status, reject the failed cached trim, and fall back to
        // the 3D walk (Same).
        let (lu1, _) = lu1::loop_loopuses(&b, l).unwrap();
        let eus = lu1::edgeuses(&b, lu1, None, None).unwrap();
        let rev_uv = [
            (0.0, 0.0),
            (0.0, 10.0),
            (10.0, 10.0),
            (10.0, 0.0),
            (0.0, 0.0),
        ];
        for (&eu, w) in eus.iter().zip(rev_uv.windows(2)) {
            let mut bs = BSplineCurve::new(2);
            bs.nurb = Some(
                RawNurbs::new(
                    vec![
                        CPoint::new(w[0].0, w[0].1, NOZ, NOW),
                        CPoint::new(w[1].0, w[1].1, NOZ, NOW),
                    ],
                    1,
                    vec![0.0, 0.0, 1.0, 1.0],
                )
                .unwrap(),
            );
            b.edgeuse_mut(eu).unwrap().uv_trim_curve = Some(Curve::from(bs));
            b.edgeuse_mut(eu).unwrap().orientation = OrientType::Same;
        }
        // Without drop_curve_fail, the reversed UV trims produce Opposite.
        let mut b_ok = b.clone_standing_for_self().unwrap();
        assert_eq!(
            compute_loop_orientation(&k, &mut b_ok, f, l, None, false).unwrap(),
            OrientType::Opposite
        );

        // With drop_curve_fail present alongside the cached trim, status is DropFailed so
        // compute_loop_orientation must reject the UV path and match the 3D walk.
        b.edgeuse_mut(eus[0]).unwrap().drop_curve_fail = Some(Box::new(DropCurveFail::default()));
        let mut b_3d = b.clone_standing_for_self().unwrap();
        let orient_3d = compute_loop_orientation(&k, &mut b_3d, f, l, None, true).unwrap();
        let orient_default = compute_loop_orientation(&k, &mut b, f, l, None, false).unwrap();
        assert_eq!(orient_default, orient_3d);
        assert_eq!(orient_default, OrientType::Same);
    }

    #[test]
    fn make_vertex_loop_and_unheard_notify_loops_are_local_reset_gaps_and_notify_listeners() {
        let make_plate = |n: usize| {
            let line = |a: (f64, f64), b: (f64, f64)| {
                Curve::from(
                    create_line_segment(
                        crate::math::Vec3::new(a.0, a.1, 0.0),
                        crate::math::Vec3::new(b.0, b.1, 0.0),
                    )
                    .unwrap(),
                )
            };
            let square = |x: f64, y: f64, w: f64| {
                let c = [(x, y), (x + w, y), (x + w, y + w), (x, y + w), (x, y)];
                c.windows(2).map(|s| line(s[0], s[1])).collect::<Vec<_>>()
            };
            let w = 10.0 * (n + 1) as f64;
            let mut curves = square(0.0, 0.0, w);
            for i in 0..n {
                curves.extend(square(10.0 * (i + 1) as f64 - 2.0, w / 2.0 - 2.0, 4.0));
            }
            let mut k = Kernel::default();
            let b = create_planar_faces(&mut k, &curves).unwrap();
            let face = b.faces().ids().next().unwrap();
            (b, face)
        };

        // 1. Unheard `make_vertex_loop` notifies only the new loop's single vertexuse,
        //    independent of how many existing loops the face already holds.
        let unheard_notices = |n: usize| {
            let (mut b, face) = make_plate(n);
            let key_of = |e: EntityRef| notify_ref(e);
            let mut records = NotifyRecords::new();
            let mut attributes = AttributeStore::default();
            let mut quiet = Context::default();
            let mut env = NotifyEnv {
                records: &mut records,
                attributes: &mut attributes,
                context: Some(&mut quiet),
                key_of: &key_of,
            };
            EDGE_USE_WALKS.with(|w| w.set(0));
            VERTEX_USE_NOTICES.with(|v| v.set(0));
            crate::topology::brep::p9::make_vertex_loop(
                &mut b,
                face,
                crate::math::Point3::new(1.0, 1.0, 0.0),
                super::OrientType::Same,
                &mut env,
            )
            .unwrap();
            assert_eq!(EDGE_USE_WALKS.with(Cell::get), 0);
            VERTEX_USE_NOTICES.with(Cell::get)
        };
        assert_eq!([2, 16].map(unheard_notices), [1, 1]);

        // 2. When a listener is installed, `make_vertex_loop` keeps full face notification.
        let (mut b, face) = make_plate(6);
        let key_of = |e: EntityRef| notify_ref(e);
        let heard = Arc::new(AtomicU64::new(0));
        let mut records = NotifyRecords::new();
        let mut attributes = AttributeStore::default();
        let mut listened = Context::default();
        listened.set_user_notify_callback(Some(Box::new(Listener(heard.clone()))));
        let mut env = NotifyEnv {
            records: &mut records,
            attributes: &mut attributes,
            context: Some(&mut listened),
            key_of: &key_of,
        };
        EDGE_USE_WALKS.with(|w| w.set(0));
        VERTEX_USE_NOTICES.with(|v| v.set(0));
        crate::topology::brep::p9::make_vertex_loop(
            &mut b,
            face,
            crate::math::Point3::new(1.0, 1.0, 0.0),
            super::OrientType::Same,
            &mut env,
        )
        .unwrap();
        assert_eq!(EDGE_USE_WALKS.with(Cell::get), 1);
        // 1 outer loop (4 vus) + 6 holes (24 vus) + 1 new vertex loop (1 vu) = 29 vertex uses.
        assert_eq!(VERTEX_USE_NOTICES.with(Cell::get), 29);
        assert!(heard.load(Ordering::Relaxed) > 29);

        // 3. Unheard `notify_loops(PostEdit)` resets initialized gaps on selected loops only,
        //    then resets all loops when `loops == None`, and preserves dangling NotFound errors.
        let (mut b, face) = make_plate(2);
        let loops = crate::topology::face::p2::loops(&b, face, false, None).unwrap();
        let vus_a = super::upward_vertexuses(&b, face, Some(&[loops[1]])).unwrap();
        let vus_b = super::upward_vertexuses(&b, face, Some(&[loops[2]])).unwrap();
        for &vu in vus_a.iter().chain(vus_b.iter()) {
            let r = b.vertexuse_mut(vu).unwrap();
            r.vertex_edge_gap.vertexuse = Some(vu);
            r.vertex_edge_gap.gap_3d = 0.25;
            r.vertex_face_gap.vertexuse = Some(vu);
            r.vertex_face_gap.gap_3d = 0.5;
            assert!(r.vertex_edge_gap.is_init());
            assert!(r.vertex_face_gap.is_init());
        }
        let mut records = NotifyRecords::new();
        let mut attributes = AttributeStore::default();
        let mut env = NotifyEnv {
            records: &mut records,
            attributes: &mut attributes,
            context: None,
            key_of: &key_of,
        };
        super::notify_loops(
            &mut b,
            face,
            &mut env,
            None,
            NotifyOperation::PostEdit,
            [None; 3],
            Some(&[loops[1]]),
        )
        .unwrap();
        for &vu in &vus_a {
            let r = b.vertexuse(vu).unwrap();
            assert!(!r.vertex_edge_gap.is_init());
            assert!(!r.vertex_face_gap.is_init());
        }
        for &vu in &vus_b {
            let r = b.vertexuse(vu).unwrap();
            assert!(r.vertex_edge_gap.is_init());
            assert!(r.vertex_face_gap.is_init());
        }
        super::notify_loops(
            &mut b,
            face,
            &mut env,
            None,
            NotifyOperation::PostEdit,
            [None; 3],
            None,
        )
        .unwrap();
        for &vu in &vus_b {
            let r = b.vertexuse(vu).unwrap();
            assert!(!r.vertex_edge_gap.is_init());
            assert!(!r.vertex_face_gap.is_init());
        }

        // Dangling vertexuse referenced by an edgeuse still surfaces NotFound.
        let eus = super::upward_edgeuses(&b, face, Some(&[loops[1]])).unwrap();
        b.edgeuse_mut(eus[0]).unwrap().vertexuse =
            Some(crate::topology::VertexuseId::from_index(99_999));
        let err = super::notify_loops(
            &mut b,
            face,
            &mut env,
            None,
            NotifyOperation::PostEdit,
            [None; 3],
            Some(&[loops[1]]),
        )
        .unwrap_err();
        assert!(matches!(err, crate::error::SolidError::NotFound { .. }));

        // 4. MetadataRelay and open_candidate (`pending_notifications`) both count as active
        //    observers even when local user/sys notify callbacks are `None`.
        let (mut b_relay, face_relay) = make_plate(4);
        let mut k = Kernel::default();
        let work = crate::geom::context::ProofWork::new(64_000);
        let relay = crate::geom::context::MetadataRelay::new(work.clone()).unwrap();
        EDGE_USE_WALKS.with(|w| w.set(0));
        VERTEX_USE_NOTICES.with(|v| v.set(0));
        Context::with_metadata_relay(&mut k, Some(relay.clone()), |k| {
            assert!(k.context.user_notify_callback().is_none());
            assert!(k.context.sys_notify_callback().is_none());
            let mut records = NotifyRecords::new();
            let mut attributes = AttributeStore::default();
            let mut env = NotifyEnv {
                records: &mut records,
                attributes: &mut attributes,
                context: Some(&mut k.context),
                key_of: &key_of,
            };
            crate::topology::brep::p9::make_vertex_loop(
                &mut b_relay,
                face_relay,
                crate::math::Point3::new(1.0, 1.0, 0.0),
                super::OrientType::Same,
                &mut env,
            )?;
            Ok(())
        })
        .unwrap();
        assert_eq!(EDGE_USE_WALKS.with(Cell::get), 1);
        // 1 outer loop (4 vus) + 4 holes (16 vus) + 1 new vertex loop (1 vu) = 21 vertex uses.
        assert_eq!(VERTEX_USE_NOTICES.with(Cell::get), 21);
        let relayed = Arc::new(AtomicU64::new(0));
        let mut dest = Context::default();
        dest.set_proof_work(Some(work));
        dest.set_user_notify_callback(Some(Box::new(Listener(relayed.clone()))));
        relay.drain_into(&mut dest);
        assert!(relayed.load(Ordering::Relaxed) > 21);

        // Candidate scope (`open_candidate`) buffers notifications before a callback is bound.
        let (mut b_cand, face_cand) = make_plate(2);
        let mut pending_ctx = Context::default();
        let scope = pending_ctx.open_candidate();
        EDGE_USE_WALKS.with(|w| w.set(0));
        VERTEX_USE_NOTICES.with(|v| v.set(0));
        {
            let mut records = NotifyRecords::new();
            let mut attributes = AttributeStore::default();
            let mut env = NotifyEnv {
                records: &mut records,
                attributes: &mut attributes,
                context: Some(&mut pending_ctx),
                key_of: &key_of,
            };
            super::notify_loops(
                &mut b_cand,
                face_cand,
                &mut env,
                None,
                NotifyOperation::PostEdit,
                [None; 3],
                None,
            )
            .unwrap();
        }
        assert_eq!(EDGE_USE_WALKS.with(Cell::get), 1);
        assert_eq!(VERTEX_USE_NOTICES.with(Cell::get), 12);
        let deferred = Arc::new(AtomicU64::new(0));
        pending_ctx.set_user_notify_callback(Some(Box::new(Listener(deferred.clone()))));
        pending_ctx.close_candidate(scope, true);
        assert!(deferred.load(Ordering::Relaxed) > 12);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
