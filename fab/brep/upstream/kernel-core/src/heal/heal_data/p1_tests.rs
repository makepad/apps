
    use super::*;
    use crate::intersect::point_class::{ClassObject, ClassObjectKind};
    use crate::topology::{Face, LoopId, ShellId};

    #[derive(Debug, Clone, Copy, PartialEq)]
    struct H;
    impl ClassObject for H {
        fn class_kind(&self) -> ClassObjectKind {
            ClassObjectKind::Loop
        }
    }
    impl LoopObject for H {
        fn from_loop(_l: LoopId) -> Self {
            Self
        }
    }

    fn ids() -> (Vec<VertexId>, Vec<EdgeId>, Vec<FaceId>) {
        (
            (0..3).map(VertexId::from_index).collect(),
            (0..2).map(EdgeId::from_index).collect(),
            (0..4).map(FaceId::from_index).collect(),
        )
    }

    #[test]
    fn reset_frees_targets_and_restores_the_fresh_state() {
        let (v, e, f) = ids();
        let mut h: HealData<H> = HealData::with_targets(&v, &e, &f);
        h.done_heal_op = HealerOpType::FixBadsheets;
        h.old_face_cnt = 2;
        h.max_edge_length = 3.0;
        h.non_degen_edge_cnt = 7;
        h.edge_len_3d_histogram[3] = 5;
        h.ran_region_test_closure_cnt = 4;
        h.new_faces_from_extra_loops.push(FaceId::from_index(1));
        h.x_cnt = 3;
        h.reset(false).unwrap();
        assert!(h.tgt_vertices.is_empty() && h.tgt_face_props.is_empty());
        assert_eq!(h.face_props.alive().count(), 0);
        assert_eq!(h.done_heal_op, HealerOpType::None);
        assert_eq!(h.old_face_cnt, 0);
        assert_eq!(h.max_edge_length, 0.0);
        assert_eq!(h.non_degen_min_edge_length, BIG_DOUBLE);
        assert_eq!(h.non_degen_edge_cnt, 0);
        assert!(h.edge_len_3d_histogram.iter().all(|&x| x == 0));
        assert_eq!(h.edge_len_3d_histogram.len(), EDGELEN_BUCKET_CNT);
        assert_eq!(h.ran_region_test_closure_cnt, 0);
        // kept without the flag, as are the voxel counts
        assert_eq!(h.new_faces_from_extra_loops.len(), 1);
        assert_eq!(h.x_cnt, 3);
        h.reset(true).unwrap();
        assert!(h.new_faces_from_extra_loops.is_empty());
    }

    #[test]
    fn move_to_not_yet_takes_props_off_the_targets() {
        let (v, e, f) = ids();
        let mut h: HealData<H> = HealData::with_targets(&v, &e, &f);
        let id = h.tgt_face_props[1];
        h.face_props.props_mut(id).unwrap().props.face = Some(FaceId::from_index(1));
        h.move_to_not_yet_problems(id).unwrap();
        assert_eq!(h.tgt_face_props.len(), 3);
        assert!(!h.tgt_face_props.contains(&id));
        assert_eq!(h.tgt_faces.len(), 3);
        assert_eq!(h.not_yet_face_props.prob_array, vec![id]);
        assert!(h
            .face_props
            .props(id)
            .unwrap()
            .props
            .bad_has_not_yet_prob
            .is_true());
        // the not-yet list owns it: freeing the targets frees it
        h.free_targets();
        assert!(h.face_props.get(id).is_none());
    }

    #[test]
    fn stage_steps_without_new_faces_do_nothing() {
        let (v, e, f) = ids();
        let k = Kernel::default();
        let mut b = Brep::default();
        let mut h: HealData<H> = HealData::with_targets(&v, &e, &f);
        h.old_face_cnt = 4;
        assert!(!h
            .cache_face_props_stage2(&k, &mut b, HealerOpType::CacheFaceprops2)
            .unwrap());
        assert!(!h
            .cache_face_props_stage3(&k, &mut b, HealerOpType::CacheFaceprops3)
            .unwrap());
        let mut b = Brep::default();
        h.make_uv_trim_curves(&k, &mut b, true, HealerOpType::MakeUvtrimcurves)
            .unwrap();
    }

    #[test]
    fn stage2_needs_the_face_set_by_the_gap_step() {
        let (v, e, f) = ids();
        let k = Kernel::default();
        let mut b = Brep::default();
        let mut h: HealData<H> = HealData::with_targets(&v, &e, &f);
        let r = h.cache_face_props_stage2(&k, &mut b, HealerOpType::CacheFaceprops2);
        assert!(matches!(r, Err(SolidError::InvalidInput { .. })));
        let r = h.cache_face_props_stage3(&k, &mut b, HealerOpType::CacheFaceprops3);
        assert!(matches!(r, Err(SolidError::InvalidInput { .. })));
    }

    #[test]
    fn make_uv_trim_curves_only_when_asked() {
        let (v, e, f) = ids();
        let k = Kernel::default();
        let mut b = Brep::default();
        let mut h: HealData<H> = HealData::with_targets(&v, &e, &f);
        h.make_uv_trim_curves(&k, &mut b, false, HealerOpType::MakeUvtrimcurves)
            .unwrap();
        for (i, &id) in h.tgt_face_props.clone().iter().enumerate() {
            h.face_props.props_mut(id).unwrap().props.face = Some(FaceId::from_index(i as u32));
        }
        // `CreateUVTrimCurves` is called for every target face; a dangling face id
        // propagates (only the SmStatus failures are ignored)
        let r = h.make_uv_trim_curves(&k, &mut b, true, HealerOpType::MakeUvtrimcurves);
        assert!(matches!(r, Err(SolidError::NotFound { .. })), "{r:?}");
    }

    #[test]
    fn heal_brep_and_api_entry_points() {
        let mut k = Kernel::default();
        let mut h: HealData<H> = HealData::new();
        h.heal_brep(
            &mut k,
            None,
            HealerOpType::All,
            HealBrepTargets::default(),
            false,
        )
        .unwrap();
        assert!(matches!(
            api_heal_brep(&mut k, None),
            Err(SolidError::InvalidInput { .. })
        ));
        // on a B-rep the whole-B-rep target lists are gathered (its one face) and the
        // heal sequence of heal_data_p3 runs past Fix_TolSizes (SmBrep::SetTolerance
        // raises the face's tolerance through SmFace::SetTolerance) past
        // Cache_DegenFaces (SmFace::GetEdges, topology.face_p4) and the SmLockBrepBox
        // (query.brep) up to stage 2 of the face properties, which refuses the face
        // without surface
        let mut b = Brep::default();
        let face = b
            .add_face_record(Face::new(ShellId::from_index(0)))
            .unwrap();
        // SmBrep::HealBrep ignores the healer's status; the fork passes it on (WR-658,
        // tangency-labs/smlib 60a8a51): here stage 2's refusal of a face without surface
        let r = api_heal_brep(&mut k, Some(&mut b));
        assert!(
            matches!(
                &r,
                Err(SolidError::InvalidInput {
                    operation: "heal::face_props::FaceProps::set_props_stage2",
                    reason,
                }) if *reason == "face without surface"
            ),
            "{r:?}"
        );
        let r = h.heal_brep(
            &mut k,
            Some(&mut b),
            HealerOpType::All,
            HealBrepTargets::default(),
            false,
        );
        assert!(matches!(r, Err(SolidError::InvalidInput { .. })));
        assert_eq!(b.face(face).unwrap().tolerance, 1e-5);
        assert_eq!(h.tgt_faces, vec![face]);
        let (v, e, f) = ids();
        let t = HealBrepTargets {
            vertices: Some(&v),
            edges: Some(&e),
            faces: Some(&f),
        };
        let r = h.heal_brep(&mut k, Some(&mut b), HealerOpType::All, t, false);
        // The sequence now runs: these synthetic target ids do not exist in b.
        assert!(matches!(r, Err(SolidError::NotFound { .. })));
        assert_eq!(h.done_heal_op, HealerOpType::None);
        // the targets were loaded before the heal sequence
        assert_eq!(h.tgt_faces, f);
        assert_eq!(h.tgt_face_props.len(), 4);
    }

    #[test]
    fn fix_bad_sheets_without_sheets_does_nothing() {
        let mut k = Kernel::default();
        let mut b = Brep::default();
        let mut h: HealData<H> = HealData::new();
        let mut marks = Marks::default();
        let mut lock = MarkLock::new(std::slice::from_mut(&mut k.context), 0, ALL_MARKS).unwrap();
        let mut state = crate::topology::brep::p2::RegionNotifyState::new(&b);
        h.fix_bad_sheets(
            &mut k,
            &mut b,
            &mut marks,
            &mut state.env(),
            &lock,
            HealerOpType::FixBadsheets,
        )
        .unwrap();
        lock.release(std::slice::from_mut(&mut k.context)).unwrap();
        // a B-rep without regions: upstream dereferences the null infinite region
        let r = h.fix_infinite_region(&mut k, &mut b, HealerOpType::FixInfiniteRegions);
        assert!(matches!(r, Err(SolidError::InvalidInput { .. })));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
