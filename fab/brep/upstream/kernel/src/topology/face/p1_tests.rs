
    use super::*;
    use crate::geom::attribute::ObjectKey;
    use crate::intersect::point_class::{ClassObject, ClassObjectKind};
    use crate::surface::plane::Plane;
    use crate::topology::{Faceuse, FaceuseId};

    #[derive(Debug, Clone, Copy, PartialEq)]
    struct H(LoopId);

    impl ClassObject for H {
        fn class_kind(&self) -> ClassObjectKind {
            ClassObjectKind::Loop
        }
    }

    impl LoopObject for H {
        fn from_loop(l: LoopId) -> Self {
            Self(l)
        }
    }

    fn me(f: FaceId) -> ObjectRef {
        ObjectRef {
            type_code: fp2::TYPE,
            key: ObjectKey(1 + u64::from(f.index())),
        }
    }

    fn key_of(e: EntityRef) -> ObjectRef {
        match e {
            EntityRef::Face(f) => me(f),
            _ => ObjectRef {
                type_code: 0,
                key: ObjectKey(0),
            },
        }
    }

    fn bare_face() -> (Brep, FaceId) {
        let mut b = Brep::new();
        let s = b.add_shell().unwrap();
        let f = b.add_face(s).unwrap();
        (b, f)
    }

    fn plane_face() -> (Brep, FaceId) {
        let (mut b, f) = bare_face();
        let mut p = Surface::from(Plane::from_normal(Vec3::ZERO, Vec3::Z));
        p.set_owner(Some(me(f)));
        b.face_mut(f).unwrap().surface = Some(p);
        (b, f)
    }

    #[test]
    fn plan_type_codes() {
        assert_eq!(FixSeamPlanType::Unknown as u8, 0);
        assert_eq!(FixSeamPlanType::NoChanges as u8, 1);
        assert_eq!(FixSeamPlanType::SplitFace as u8, 4);
        assert_eq!(FixSeamPlanType::default(), FixSeamPlanType::Unknown);
    }

    #[test]
    fn imported_trim_periods_keep_both_sides_of_the_cut_and_request_crossing_splits() {
        use crate::primitive::api_primitives::create_cylinder;

        let mut k = Kernel::default();
        let b = create_cylinder(&mut k, Vec3::ZERO, 5.0, 3.0).unwrap();
        let (face, domain) = b
            .faces()
            .iter()
            .find_map(|(f, _)| {
                let s = surface_deref(&b, f).ok()?;
                let d = s.natural_uv_domain_with_nurb(&k).ok()?;
                s.is_closed(&k, &d, SurfParamType::U, None, false)
                    .ok()?
                    .0
                    .then_some((f, d))
            })
            .unwrap();
        let (u, v) = (domain.u_interval(), domain.v_interval());
        let line = |a, z, c, w| {
            Curve::from(Line::from_points(
                Point3::new(a, z, 0.0),
                Point3::new(c, w, 0.0),
                2,
            ))
        };
        for at in [u.min(), u.max()] {
            let trim = line(at, v.min(), at, v.max());
            assert_eq!(
                imported_trim_shift(&k, &b, face, &trim).unwrap(),
                Some(Vec3::ZERO)
            );
        }
        let trim = line(
            u.max() - 0.1 * u.length(),
            v.min(),
            u.max() + 0.1 * u.length(),
            v.max(),
        );
        assert_eq!(imported_trim_shift(&k, &b, face, &trim).unwrap(), None);
        for periods in [-2.0, 1.0, 3.0] {
            let shift = periods * u.length();
            let trim = line(
                u.min() + 0.2 * u.length() + shift,
                v.min(),
                u.min() + 0.8 * u.length() + shift,
                v.max(),
            );
            assert_eq!(
                imported_trim_shift(&k, &b, face, &trim).unwrap(),
                Some(Vec3::new(-shift, 0.0, 0.0))
            );
        }
    }

    #[test]
    fn uv_domain_without_surface_keeps_the_face_domain() {
        let (mut b, f) = bare_face();
        let d = Extent2d::from_bounds(0.0, 1.0, 2.0, 3.0);
        fp2::set_uv_domain(&mut b, f, &d).unwrap();
        let k = Kernel::default();
        let r = calculate_uv_domain_from_uv_trim_curves(&k, &mut b, f, true, true, true).unwrap();
        assert_eq!(r.domain, d);
        assert_eq!(r.max_uv_loop_gap, 0.0);
        assert_eq!(r.second_max_uv_loop_gap, 0.0);
        // with a surface the UV trim curves are made first (topology.face_p3)
        let (mut b, f) = plane_face();
        calculate_uv_domain_from_uv_trim_curves(&k, &mut b, f, true, false, false).unwrap();
    }

    #[test]
    fn rectangular_trim_needs_one_loop() {
        let (mut b, f) = plane_face();
        let k = Kernel::default();
        let r = find_if_rectangular_trim(&k, &mut b, f, &key_of).unwrap();
        assert!(!r.rectangular && !r.natural);
        assert_eq!(r.uv_domain, Extent2d::new());
    }

    fn is_null_pointer(e: &SolidError) -> bool {
        e.upstream_status() == Some(SM_ERR_NULL_POINTER)
    }

    /// `plane_face` with the pair of face uses (no loops) the edits walk.
    fn plane_face_with_faceuses() -> (Brep, FaceId, FaceuseId, FaceuseId) {
        let (mut b, f) = plane_face();
        let top = b
            .add_faceuse_record(Faceuse {
                face: Some(f),
                mate: Some(FaceuseId::from_index(1)),
                orientation: OrientType::Same,
                ..Faceuse::default()
            })
            .unwrap();
        let bot = b
            .add_faceuse_record(Faceuse {
                face: Some(f),
                mate: Some(top),
                orientation: OrientType::Opposite,
                ..Faceuse::default()
            })
            .unwrap();
        fp2::set_faceuse(&mut b, f, Some(top)).unwrap();
        (b, f, top, bot)
    }

    /// With `SmFace::Notify` ported (`topology.face_p3`) the edits no longer stop at the
    /// notification: the pre-edit notification runs (it resets the cached rectangular
    /// trim), then each edit does what the C++ does until it reaches the next unported
    /// callee (`GetUpwardEdgeuses` of the post-edit notification, `GetBrep`) or the
    /// `NER` on a face without face use.
    #[test]
    fn edits_run_notify_then_the_edit() {
        let k = Kernel::default();

        // no face use: the pre-edit notification ran, then `NER(pFU)`
        let (mut b, f) = plane_face();
        b.face_mut(f).unwrap().rectangular_trim = 1;
        assert!(is_null_pointer(
            &flip_face_orientation(&mut b, f).unwrap_err()
        ));
        assert_eq!(b.face(f).unwrap().rectangular_trim, fp2::UNSURE);
        b.face_mut(f).unwrap().rectangular_trim = 1;
        assert!(is_null_pointer(
            &remove_uv_trim_curves(&mut b, f).unwrap_err()
        ));
        assert_eq!(b.face(f).unwrap().rectangular_trim, fp2::UNSURE);

        // with face uses and no loops: RemoveUVTrimCurves has nothing to delete and
        // (as upstream) no post-edit notification
        let (mut b, f, _, _) = plane_face_with_faceuses();
        remove_uv_trim_curves(&mut b, f).unwrap();

        // FlipFaceOrientation swaps the face uses, then its post-edit notification runs
        // through `GetUpwardEdgeuses`
        let (mut b, f, top, bot) = plane_face_with_faceuses();
        flip_face_orientation(&mut b, f).unwrap();
        assert_eq!(fp2::upward_faceuse(&b, f).unwrap(), Some(bot));
        assert_eq!(b.faceuse(top).unwrap().orientation, OrientType::Opposite);
        assert_eq!(b.faceuse(bot).unwrap().orientation, OrientType::Same);

        // SetSurface: the change-geometry notification (null data) runs through
        // `GetUpwardEdgeuses`, then the surface and its natural domain are stored and the
        // old surface is dropped (`bDeleteCurrFace`) or handed back
        let (mut b, f, _, _) = plane_face_with_faceuses();
        let s = Surface::from(Plane::from_normal(Vec3::ZERO, Vec3::X));
        let domain = s.natural_uv_domain_with_nurb(&k).unwrap();
        assert!(set_surface(&k, &mut b, f, me(f), s, true)
            .unwrap()
            .is_none());
        let face = b.face(f).unwrap();
        assert_eq!(face.uv_domain, domain);
        assert_eq!(face.surface.as_ref().unwrap().owner(), Some(me(f)));
        let s = Surface::from(Plane::from_normal(Vec3::ZERO, Vec3::Y));
        assert!(set_surface(&k, &mut b, f, me(f), s, false)
            .unwrap()
            .is_some());

        // a lazy analytic (no NURB yet) gives the face the domain of the NURB it makes,
        // as `GetNaturalUVDomain` does upstream, not its NURB-less base's empty one
        let lazy = Surface::from(crate::surface::cone::Cone::new_bounded(
            Point3::new(0.0, 0.0, 0.0),
            Vec3::X,
            Vec3::Y,
            2.0,
            1.0,
            0.0,
            270.0,
            3.0,
            false,
            false,
            false,
        ));
        assert!(lazy.natural_uv_domain_if_built().is_degenerate(0.0));
        let domain = lazy.natural_uv_domain_with_nurb(&k).unwrap();
        assert!(!domain.is_degenerate(0.0));
        set_surface(&k, &mut b, f, me(f), lazy, true).unwrap();
        assert_eq!(b.face(f).unwrap().uv_domain, domain);

        // SwapUV starts at `GetBrep()->GetContext()`: null without a B-rep
        let (mut b, f) = plane_face();
        let e = swap_uv(&k, &mut b, f).unwrap_err();
        assert!(matches!(e, SolidError::InvalidInput { .. }));

        // the destructor notifies DESTRUCTION (no hierarchy to inform), clears the
        // face use and drops the surface the face owns
        let (mut b, f, _, _) = plane_face_with_faceuses();
        destroy(&mut b, f, me(f)).unwrap();
        let face = b.face(f).unwrap();
        assert!(face.faceuse.is_none() && face.surface.is_none());
    }

    #[test]
    fn contextual_uv_removal_preserves_actual_notify_payload_and_null_prefix() {
        use crate::geom::attribute::{ids, Attribute, AttributeStore, Behavior};
        use crate::geom::context::Context;
        use crate::topology::brep::p3::{notify_serial, topology_ref};
        use crate::topology::edge::notification_test_support as callbacks;
        use crate::topology::topology::Topology;
        for mode in 0..3 {
            let mut k = Kernel::default();
            let (mut b, f) = if mode == 0 {
                plane_face()
            } else {
                let (b, f, _, _) = plane_face_with_faceuses();
                (b, f)
            };
            let serial = notify_serial(&mut k.context, &mut b).unwrap();
            let actual_key = |entity| topology_ref(serial, entity);
            let this = actual_key(EntityRef::Face(f));
            let events = callbacks::install(&mut k.context);
            let mut records = crate::topology::topology::NotifyRecords::new();
            let mut metadata = Topology::new();
            metadata.set_user_index1(42);
            records.insert(this.key, metadata);
            let mut attributes = AttributeStore::new();
            let marker = attributes
                .insert(Attribute::new(
                    ids::ALL_FILLET_EDGES,
                    Behavior::StandaloneReference,
                ))
                .unwrap();
            attributes.add_attribute(this.key, marker).unwrap();
            b.face_mut(f).unwrap().rectangular_trim = 1;
            let result = Context::with_notification_context(&mut k, |k, context| {
                let mut env = crate::topology::edge::NotifyEnv {
                    records: &mut records,
                    attributes: &mut attributes,
                    context: Some(context),
                    key_of: &actual_key,
                };
                if mode == 2 {
                    shrink_geometry_with_notifications(k, &mut b, f, &mut env)
                } else {
                    remove_uv_trim_curves_with_notifications(&mut b, f, &mut env)
                }
            })
            .unwrap();
            if mode == 0 {
                assert!(is_null_pointer(&result.unwrap_err()));
            } else {
                result.unwrap();
            }
            assert_eq!(b.face(f).unwrap().rectangular_trim, fp2::UNSURE);
            assert_eq!(attributes.users(marker).unwrap(), vec![this.key]);
            assert_eq!(records.get(&this.key).unwrap().user_index1(), 42);
            let observed = events.lock().unwrap();
            assert_eq!(observed.len(), 2);
            for (event, callback) in observed.iter().zip(["user", "system"]) {
                assert_eq!(event.callback, callback);
                assert_eq!(event.operation, NotifyOperation::PreEdit);
                assert_eq!(event.caller, this);
                assert_eq!(event.data, [Some(this), None, None]);
            }
            drop(observed);
            callbacks::assert_installed(&k.context, &events);
        }
    }

    #[test]
    fn shrink_skips_faces_without_owned_surface() {
        let (mut b, f) = bare_face();
        let k = Kernel::default();
        shrink_geometry(&k, &mut b, f, &key_of).unwrap();
        b.face_mut(f).unwrap().surface =
            Some(Surface::from(Plane::from_normal(Vec3::ZERO, Vec3::Z)));
        shrink_geometry(&k, &mut b, f, &key_of).unwrap();
        // A face with its own surface is shrunk. This one has no face use, so removing
        // its UV trim curves fails, and the fork passes that status on
        // (`SER( this->RemoveUVTrimCurves() )`, tangency-labs/smlib 6997962) where
        // upstream drops it and reports success.
        let (mut b, f) = plane_face();
        let e = shrink_geometry(&k, &mut b, f, &key_of).unwrap_err();
        assert_eq!(e.operation(), OP, "{e}");
        assert!(
            e.to_string().contains("the face has no upward face use"),
            "{e}"
        );
        assert!(e.is_defect(), "{e}");
        assert_eq!(e.upstream_status(), Some(SM_ERR_NULL_POINTER), "{e}");
    }

    #[test]
    fn seams_quiet_and_non_periodic() {
        let (mut b, f) = plane_face();
        let mut k = Kernel::default();
        let mut cu = CurveClassification::<H>::new(&k);
        let mut cv = CurveClassification::<H>::new(&k);
        let mut p = SeamProblem {
            crossed: SurfParamType::Neither,
            missing: SurfParamType::Neither,
            near_miss: SurfParamType::Neither,
        };
        let r = move_seam(
            &mut k,
            &mut b,
            f,
            me(f),
            &mut cu,
            &mut cv,
            p,
            MoveSeamOptions::default(),
            None,
            &|_| None,
        )
        .unwrap();
        assert_eq!(r.u, FixSeamPlanType::NoChanges);
        assert_eq!(r.v, FixSeamPlanType::NoChanges);
        // a plane is periodic in neither direction
        p.crossed = SurfParamType::Both;
        let s = split_at_seam(&mut k, &mut b, f, &mut cu, &mut cv, p, None, &|_| None).unwrap();
        assert_eq!(s, SeamSplit::default());
        // face properties saying no missing seam end the split early
        let mut props = FaceProps::<H>::new();
        props.bad_missing_seam_dir = SurfParamType::Neither;
        let s = split_at_seam(
            &mut k,
            &mut b,
            f,
            &mut cu,
            &mut cv,
            p,
            Some(&props),
            &|_| None,
        )
        .unwrap();
        assert_eq!(s, SeamSplit::default());
        // a problem reported by the face properties walks the face's loop uses: a plane
        // face has nothing to move
        props.bad_crossed_seam_dir = SurfParamType::U;
        let e = move_seam(
            &mut k,
            &mut b,
            f,
            me(f),
            &mut cu,
            &mut cv,
            p,
            MoveSeamOptions::default(),
            Some(&props),
            &|_| None,
        );
        let r = e.unwrap();
        assert_eq!(r.u, FixSeamPlanType::NoChanges);
        assert_eq!(r.v, FixSeamPlanType::NoChanges);
        assert_eq!(r.split, SeamSplit::default());
    }

    /// A handle that names the B-rep's topology too, as the `BrepSeamObjects` handles
    /// `HasSeamProblem` classifies seam ends with.
    #[derive(Debug, Clone, Copy, PartialEq)]
    enum T {
        Loop(LoopId),
        Topo(EntityRef),
    }

    impl ClassObject for T {
        fn class_kind(&self) -> ClassObjectKind {
            match self {
                Self::Loop(_) => ClassObjectKind::Loop,
                Self::Topo(e) => e.class_kind(),
            }
        }
    }

    impl LoopObject for T {
        fn from_loop(l: LoopId) -> Self {
            Self::Loop(l)
        }

        fn as_loop(&self) -> Option<LoopId> {
            match self {
                Self::Loop(l) => Some(*l),
                Self::Topo(e) => e.as_loop(),
            }
        }

        fn as_vertex(&self) -> Option<VertexId> {
            match self {
                Self::Topo(EntityRef::Vertex(v)) => Some(*v),
                _ => None,
            }
        }

        fn from_topology(t: EntityRef) -> Option<Self> {
            Some(Self::Topo(t))
        }

        fn as_topology(&self) -> Option<EntityRef> {
            match self {
                Self::Topo(t) => Some(*t),
                Self::Loop(l) => Some(EntityRef::Loop(*l)),
            }
        }
    }

    /// A seam whose classification starts at an existing vertex (a vertex loop on the seam,
    /// a corner): the vertex is named by the B-rep's own handle and the caller's `resolve`
    /// knows nothing, as for every caller but the healer. Clearing the suspect UV trims
    /// before the merge must still find the vertex (upstream: `GetVertexObject`) instead of
    /// failing `InvalidInput` ("unresolved vertex").
    #[test]
    fn split_at_seam_resolves_seam_vertices_by_their_own_handles() {
        let (mut b, f) = plane_face();
        let v = b.add_vertex(Point3::new(0.0, 0.0, 0.0)).unwrap();
        let mut k = Kernel::default();
        let mut cu = CurveClassification::<T>::new(&k);
        cu.set_size(&k, 1).unwrap();
        cu.at_mut(0)
            .unwrap()
            .start
            .set_class_object(PointClassType::Vertex, Some(T::Topo(EntityRef::Vertex(v))));
        let mut cv = CurveClassification::<T>::new(&k);
        let r = split_at_seam_merges(
            &mut k,
            &mut b,
            None,
            f,
            &mut cu,
            &mut cv,
            None,
            &|_| None,
            0,
            (true, false),
            false,
            (true, true),
        );
        // (the plane has no seam curve, so the merge after it may still fail; not on the
        // seam's vertex)
        let unresolved = matches!(
            &r,
            Err(SolidError::InvalidInput { reason, .. }) if reason.contains("unresolved vertex")
        );
        assert!(!unresolved, "{r:?}");
    }

    #[test]
    fn split_at_seam_depth_is_bounded() {
        let (mut b, f) = plane_face();
        let mut k = Kernel::default();
        let mut cu = CurveClassification::<H>::new(&k);
        let mut cv = CurveClassification::<H>::new(&k);
        let p = SeamProblem {
            crossed: SurfParamType::Both,
            missing: SurfParamType::Both,
            near_miss: SurfParamType::Neither,
        };
        let e = split_at_seam_depth(
            &mut k,
            &mut b,
            None,
            f,
            &mut cu,
            &mut cv,
            p,
            None,
            &|_| None,
            (true, true),
            MAX_SPLIT_AT_SEAM_DEPTH + 1,
        );
        assert!(matches!(e, Err(SolidError::InvalidInput { .. })));
    }

    /// #21491: `move_seam`'s final split merges only across a
    /// direction its net closes in; a problem the samples or props report in another
    /// direction leaves the face as it is.
    #[test]
    fn split_at_seam_merges_only_across_a_direction_that_closes() {
        use crate::primitive::api_primitives::create_cylinder;

        let run = |closes: (bool, bool)| {
            let mut k = Kernel::default();
            let mut b = create_cylinder(&mut k, Vec3::ZERO, 5.0, 3.0).unwrap();
            let f = b
                .faces()
                .iter()
                .find_map(|(f, _)| {
                    let s = surface_deref(&b, f).ok()?;
                    let d = s.natural_uv_domain_with_nurb(&k).ok()?;
                    s.is_closed(&k, &d, SurfParamType::U, None, false)
                        .ok()?
                        .0
                        .then_some(f)
                })
                .unwrap();
            let mut cu = CurveClassification::<H>::new(&k);
            let mut cv = CurveClassification::<H>::new(&k);
            let p = SeamProblem {
                crossed: SurfParamType::U,
                missing: SurfParamType::U,
                near_miss: SurfParamType::Neither,
            };
            let r = split_at_seam_depth(
                &mut k,
                &mut b,
                None,
                f,
                &mut cu,
                &mut cv,
                p,
                None,
                &|_| None,
                closes,
                0,
            );
            (r, b.faces().len(), b.edges().len())
        };
        // the cylinder's three faces and three edges, untouched
        let (masked, faces, edges) = run((false, true));
        assert_eq!(masked.unwrap(), SeamSplit::default());
        assert_eq!((faces, edges), (3, 3));
        // unmasked, the same call goes on into the merge (which, with no classification
        // handles here, refuses): the mask is what stops it
        let (merged, _, _) = run((true, true));
        assert!(merged.is_err());
    }

    #[test]
    fn oriented_boundary_of_a_face_without_loops() {
        let (mut b, f) = plane_face();
        let k = Kernel::default();
        // no face use: upstream dereferences null
        assert!(create_oriented_trim_boundary(&k, &mut b, f, true, true, None, &key_of).is_err());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
