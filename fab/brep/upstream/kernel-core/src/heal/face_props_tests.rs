
    use super::*;
    use crate::intersect::point_class::ClassObjectKind;
    use crate::topology::Brep;

    #[derive(Debug, Clone, Copy, PartialEq)]
    enum H {
        Loop(LoopId),
    }

    impl ClassObject for H {
        fn class_kind(&self) -> ClassObjectKind {
            ClassObjectKind::Loop
        }
    }

    impl LoopObject for H {
        fn from_loop(l: LoopId) -> Self {
            Self::Loop(l)
        }

        fn as_loop(&self) -> Option<LoopId> {
            let Self::Loop(l) = self;
            Some(*l)
        }

        fn as_vertex(&self) -> Option<VertexId> {
            None
        }
    }

    fn lid(i: u32) -> LoopId {
        LoopId::from_index(i)
    }

    #[test]
    fn reset_stages() {
        let mut p: FaceProps<H> = FaceProps::for_face(FaceId::from_index(3), 7);
        assert_eq!(p.prop_stage, PropStage::Stage0);
        assert_eq!(p.face_index, 7);
        assert_eq!(p.pole_points.len(), 4);
        p.prop_stage = PropStage::Stage3;
        p.face = Some(FaceId::from_index(1));
        p.outer_loop_cnt = 1;
        p.reset(PropStage::Stage3);
        assert_eq!(p.prop_stage, PropStage::Stage2);
        assert_eq!(p.face, Some(FaceId::from_index(1)));
        assert_eq!(p.outer_loop_cnt, UNDEF_ULONG);
        p.reset(PropStage::Stage2);
        assert_eq!(p.prop_stage, PropStage::Gaps);
        p.reset(PropStage::Gaps);
        assert_eq!(p.prop_stage, PropStage::Stage0);
        assert_eq!(p.face, None);
    }

    #[test]
    fn stage3_reset_keeps_the_crossing_repair_result_and_stage2_clears_it() {
        let mut p: FaceProps<H> = FaceProps::new();
        p.prop_stage = PropStage::Stage3;
        p.been_through_split_edges_at_seam = TriedLinkType::NoFix;
        p.been_through_split_faces_at_seam = TriedLinkType::NoFix;
        p.bad_crossed_pole = Tri::True;
        p.crossed_pole_edge = Some(EdgeId::from_index(2));
        p.crossed_pole_parameter = 0.5;
        p.reset(PropStage::Stage3);
        assert_eq!(p.been_through_split_edges_at_seam, TriedLinkType::NoFix);
        assert_eq!(p.been_through_split_faces_at_seam, TriedLinkType::None);
        assert_eq!(p.bad_crossed_pole, Tri::True);
        p.reset(PropStage::Stage2);
        assert_eq!(p.been_through_split_edges_at_seam, TriedLinkType::None);
        assert_eq!(
            (
                p.bad_crossed_pole,
                p.crossed_pole_edge,
                p.crossed_pole_parameter
            ),
            (Tri::False, None, 0.0)
        );
    }

    #[test]
    fn a_crossed_pole_is_a_stage2_problem() {
        let mut p: FaceProps<H> = FaceProps::new();
        p.prop_stage = PropStage::Stage2;
        p.sheet = MixedLinkType::NoProp;
        p.poles_link = MixedLinkType::Okay;
        p.bad_flat_corners = 0;
        assert!(!p.has_problems(2));
        p.bad_crossed_pole = Tri::True;
        assert!(p.has_problems(2));
        assert!(!p.has_problems(1));
    }

    #[test]
    fn has_problems_by_stage() {
        let mut p: FaceProps<H> = FaceProps::new();
        assert!(!p.has_problems(7));
        p.prop_stage = PropStage::Gaps;
        p.bad_small_zone_tol_3d = Tri::True;
        assert!(p.has_problems(1));
        assert!(!p.has_problems(6));
        p.prop_stage = PropStage::Stage3;
        p.bad_small_zone_tol_3d = Tri::False;
        // the unset outer loop count is a problem
        assert!(p.has_problems(4));
        p.outer_loop_cnt = 1;
        p.bad_orient_loop_cnt = 0;
        p.bad_no_area_loop_cnt = 0;
        p.bad_nested_loop_cnt = 0;
        p.bad_closed_3d_loop_cnt = 0;
        p.bad_closed_ptr_loop_cnt = 0;
        p.bad_missing_poles = 0;
        p.bad_outer_loop_order = Tri::False;
        p.bad_unpaired_no_area_loop = Tri::False;
        // the flat corner mask is unset (SM_UNDEF_ULONG) but only read from stage 2
        assert!(!p.has_problems(4));
        p.not_yet_face_type = HealNotYetFaceType::NoClassifyOddCrosscnt;
        assert!(p.has_problems(4));
    }

    #[test]
    fn pole_points() {
        let mut p: FaceProps<H> = FaceProps::new();
        p.zone_tol_3d = 1e-3;
        p.poles = SS_VMAX;
        p.pole_points = vec![
            Vec3::UNDEF,
            Vec3::UNDEF,
            Vec3::UNDEF,
            Vec3::new(1.0, 2.0, 3.0),
        ];
        assert!(p.is_point3d_on_pole(Vec3::new(1.0, 2.0, 3.0005)));
        assert!(!p.is_point3d_on_pole(Vec3::new(1.0, 2.0, 3.01)));
        p.poles = SS_NONE;
        assert!(!p.is_point3d_on_pole(Vec3::new(1.0, 2.0, 3.0)));
    }

    #[test]
    fn has_props_stages() {
        let f = Some(FaceId::from_index(0));
        let mut p: FaceProps<H> = FaceProps::new();
        p.face = f;
        p.prop_stage = PropStage::Gaps;
        assert!(p.has_props(PropStage::Gaps, None));
        assert!(!p.has_props(PropStage::Stage2, f));
        p.prop_stage = PropStage::Stage2;
        assert!(p.has_props(PropStage::Stage2, f));
        assert!(!p.has_props(PropStage::Stage2, None));
        assert!(!p.has_props(PropStage::Stage3, f));
        assert!(p.has_props(PropStage::Stage0, f));
    }

    #[test]
    fn stage3_reconciliation_copies_reclassified_trims_back() {
        let mut k = Kernel::default();
        let mut b =
            crate::primitive::api_primitives::create_cylinder(&mut k, Vec3::ZERO, 5.0, 20.0)
                .unwrap();
        // The planar pyramid no longer needs to materialize trims; the
        // cylindrical face exercises lazy UV trim creation. Start with no
        // cached trims, even if a future primitive constructor creates them.
        let edgeuses: Vec<_> = b.edgeuses().iter().map(|(id, _)| id).collect();
        for id in edgeuses {
            b.edgeuse_mut(id).unwrap().uv_trim_curve = None;
        }
        let faces: Vec<_> = b.faces().iter().map(|(id, _)| id).collect();

        // Find a genuine face classification that prepares a missing trim.
        // Keep that first classification on a snapshot, as the read-only
        // query does. Seed a stale wire verdict to exercise reconciliation
        // after a loop becomes eligible for classification.
        for face in faces {
            // Use the real healer handle, which can represent temporary bisector
            // and trim curves. EntityRef cannot name those curves.
            let mut props: FaceProps<crate::topology::brep::p1::HealLoopHandle> =
                FaceProps::for_face(face, 0);
            let mut cache = CurveOnClassifyCache::default();
            if props
                .set_props_stage3_cached(&k, &b, face, 0, HealerOpType::All, &mut cache)
                .is_err()
            {
                continue;
            }
            let new_trims: Vec<_> = cache
                .snapshot(&b)
                .edgeuses()
                .iter()
                .filter_map(|(id, eu)| {
                    (eu.uv_trim_curve.is_some() && b.edgeuse(id).unwrap().uv_trim_curve.is_none())
                        .then_some(id)
                })
                .collect();
            if new_trims.is_empty() {
                continue;
            }
            let lp = props
                .loop_props
                .iter_mut()
                .find(|lp| lp.loopuse_type != LoopuseType::Vertexuse)
                .unwrap();
            let id = lp.loop_.unwrap();
            assert!(loop_is_closed_3d(&k, &b, id).unwrap());
            lp.closed_3d = Tri::False;
            lp.closed_ptrs = Tri::False;
            lp.good_closed = Tri::True;
            lp.containment = ContainmentType::WireLoop;

            props
                .finish_stage3_after_copyback(&k, &mut b, face, 0, HealerOpType::All)
                .unwrap();
            assert_eq!(props.prop_stage, PropStage::Stage3);
            assert_eq!(props.bad_loop_problems, Tri::from(props.has_problems(4)));
            assert!(props
                .loop_props
                .iter()
                .any(|lp| lp.loop_ == Some(id) && lp.closed_3d == Tri::True));
            assert!(new_trims
                .iter()
                .all(|&eu| b.edgeuse(eu).unwrap().uv_trim_curve.is_some()));
            return;
        }
        panic!("cylinder has no classifiable face that prepares a missing UV trim");
    }

    #[test]
    fn issue_521_stage3_propagates_classification_failure() {
        let k = Kernel::default();
        let (b, f) = plane_without_loops();
        let mut p: FaceProps<H> = FaceProps::for_face(f, 0);
        p.set_props_stage2(&k, &b, f, 0, HealerOpType::All).unwrap();
        let expected = crate::query::face::p4::classify_loops(
            &k,
            &b,
            f,
            &mut Vec::new(),
            &mut ClassifyLoopsOut::default(),
            &mut CurveClassification::new(&k),
            &mut p,
        )
        .unwrap_err();
        assert_eq!(
            p.set_props_stage3(&k, &b, f, 0, HealerOpType::All),
            Err(expected)
        );
        assert!(!p.has_props_stage3(Some(f)));
    }

    #[test]
    fn issue_521_stage3_failure_does_not_certify_cached_properties() {
        for cached in [false, true] {
            let k = Kernel::default();
            let (mut b, f) = plane_without_loops();
            let mut p: FaceProps<H> = FaceProps::for_face(f, 0);
            p.set_props_stage2(&k, &b, f, 0, HealerOpType::All).unwrap();
            b.faceuse_mut(crate::topology::FaceuseId::from_index(0))
                .unwrap()
                .loopuses
                .push(crate::topology::LoopuseId::from_index(99));
            let mut cache = CurveOnClassifyCache::default();
            let mut run = |props: &mut FaceProps<H>| {
                if cached {
                    props.set_props_stage3_cached(&k, &b, f, 0, HealerOpType::All, &mut cache)
                } else {
                    props.set_props_stage3(&k, &b, f, 0, HealerOpType::All)
                }
            };
            let first = run(&mut p).unwrap_err();
            assert_eq!(run(&mut p), Err(first));
            assert_eq!(p.prop_stage, PropStage::Stage2);
        }
    }

    fn plane_without_loops() -> (Brep, FaceId) {
        use crate::topology::{Face, Faceuse, FaceuseId, Shell};
        let mut b = Brep::new();
        let s = b.add_shell_record(Shell::default()).unwrap();
        let f = b
            .add_face_record(Face {
                surface: Some(crate::surface::surface::Surface::from(
                    crate::surface::plane::Plane::from_normal(Vec3::ZERO, Vec3::Z),
                )),
                faceuse: Some(FaceuseId::from_index(0)),
                ..Face::new(s)
            })
            .unwrap();
        b.shell_mut(s).unwrap().faces.push(f);
        for (i, orientation) in [OrientType::Same, OrientType::Opposite]
            .into_iter()
            .enumerate()
        {
            b.add_faceuse_record(Faceuse {
                shell: Some(s),
                face: Some(f),
                mate: Some(FaceuseId::from_index(1 - i as u32)),
                orientation,
                ..Faceuse::default()
            })
            .unwrap();
        }
        (b, f)
    }

    #[test]
    fn early_stage_statuses() {
        let k = Kernel::default();
        let b = Brep::new();
        let f = FaceId::from_index(0);
        let mut p: FaceProps<H> = FaceProps::new();
        // before Fix_TolSizes: SM_ERR, nothing is touched
        let named = |e: &SolidError| {
            e.upstream_status() == Some(1001)
                && e.heal_failure() == Some(&HealFailure::HealStepNotRun)
                && e.kind() == crate::error::ErrorKind::InvalidInput
        };
        let e = p.set_props_stage2(&k, &b, f, 0, HealerOpType::None);
        assert!(matches!(e, Err(ref e) if named(e)), "{e:?}");
        assert_eq!(p.prop_stage, PropStage::Stage0);
        let e = p.set_props_stage3(&k, &b, f, 0, HealerOpType::FixTolsizes);
        assert!(matches!(e, Err(ref e) if named(e)), "{e:?}");
    }

    #[test]
    fn loop_props_has_problems() {
        let mut lp = LoopProps::for_loop(lid(0));
        // the unset seam crossing counts (SM_UNDEF_ULONG) are problems
        assert!(lp.has_problems());
        lp.seam_crossing_cnt_u = 0;
        lp.seam_crossing_cnt_v = 0;
        assert!(!lp.has_problems());
        lp.seam_crossing_cnt_u = 1;
        assert!(lp.has_problems());
        lp.seam_crossing_cnt_u = 0;
        lp.containment = ContainmentType::NestedLoopOdd;
        assert!(lp.has_problems());
    }

    fn sample_tree() -> (Looptree, [ItemId; 5]) {
        // root(L0) -> sibling L1; root child L2 (sibling L3); L3 child L4
        let mut t = Looptree::new();
        let r = t.push(LooptreeItem::with_loop(Some(lid(0)), None, None));
        let s = t.push(LooptreeItem::with_loop(Some(lid(1)), None, None));
        let c = t.push(LooptreeItem::with_loop(Some(lid(2)), None, None));
        let c2 = t.push(LooptreeItem::with_partner(
            Some(lid(3)),
            None,
            None,
            Some(lid(5)),
            None,
            None,
        ));
        let g = t.push(LooptreeItem::with_loop(Some(lid(4)), None, None));
        t.add_sibling(r, s).unwrap();
        t.add_child(r, c2).unwrap();
        t.add_child(r, c).unwrap(); // c is now first child, c2 its sibling
        t.add_child(c2, g).unwrap();
        (t, [r, s, c, c2, g])
    }

    #[test]
    fn looptree_find_item() {
        let (t, [r, s, c, c2, g]) = sample_tree();
        let root = t.root().unwrap();
        assert_eq!(root, r);
        let f = |l: u32| t.find_item(root, Some(lid(l))).unwrap();
        assert_eq!(
            f(0),
            Some(FoundItem {
                item: r,
                parent: None
            })
        );
        assert_eq!(
            f(1),
            Some(FoundItem {
                item: s,
                parent: None
            })
        );
        assert_eq!(
            f(2),
            Some(FoundItem {
                item: c,
                parent: Some(r)
            })
        );
        assert_eq!(
            f(3),
            Some(FoundItem {
                item: c2,
                parent: Some(r)
            })
        );
        // a partner loop finds its pair item
        assert_eq!(f(5).map(|x| x.item), Some(c2));
        assert_eq!(
            f(4),
            Some(FoundItem {
                item: g,
                parent: Some(c2)
            })
        );
        assert_eq!(f(9), None);
        assert!(t.item(c2).unwrap().is_no_area_pair());
        assert!(!t.item(c).unwrap().is_no_area_pair());
    }

    #[test]
    fn looptree_pole_vertex() {
        let mut t = Looptree::new();
        // (an item without partner loop also matches a pole search: NULL == NULL upstream)
        let mut root = LooptreeItem::with_loop(Some(lid(0)), None, None);
        root.partner_loop = Some(lid(5));
        let r = t.push(root);
        let mut pole = LooptreeItem::with_loop(None, None, None);
        assert!(pole.pole_vertex);
        let p = t.push(pole);
        t.add_child(r, p).unwrap();
        assert_eq!(t.find_item(r, None).unwrap().map(|x| x.item), Some(p));
        pole.reset_no_recursion();
        assert!(!pole.pole_vertex);
        let mut item = LooptreeItem::with_loop(Some(lid(0)), None, None);
        item.add_partner(None, None, None);
        assert!(item.partner_pole_vertex && item.is_no_area_pair());
    }

    #[test]
    fn looptree_cycle_is_an_error() {
        let mut t = Looptree::new();
        let a = t.push(LooptreeItem::with_loop(Some(lid(0)), None, None));
        t.item_mut(a).unwrap().sibling = Some(a);
        assert!(t.find_item(a, Some(lid(9))).is_err());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
