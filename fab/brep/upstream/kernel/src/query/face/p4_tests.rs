
    use super::*;
    use crate::geom::extent2d::Extent2d;
    use crate::geom::vector2d::Vec2;
    use crate::math::{Point3, Vec3};
    use crate::surface::plane::Plane;
    use crate::surface::surface::Surface;
    use crate::topology::{Face, Faceuse, FaceuseId, Loop, Loopuse, LoopuseId, VertexuseId};

    /// A face with `kinds.len()` loops (`true`: a vertex loop) on a plane.
    fn face_with_loops(b: &mut Brep, kinds: &[bool], surface: bool) -> FaceId {
        let s = b.add_shell().unwrap();
        let dom = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let plane = Plane::new(
            Point3::new(0.0, 0.0, 0.0),
            Vec3::X,
            Vec3::Y,
            Vec2::new(1.0, 1.0),
            &dom,
        );
        let f = b
            .add_face_record(Face {
                surface: surface.then(|| Surface::from(plane)),
                faceuse: Some(FaceuseId::from_index(0)),
                uv_domain: dom,
                tolerance: 1e-6,
                ..Face::new(s)
            })
            .unwrap();
        b.add_faceuse_record(Faceuse {
            shell: Some(s),
            face: Some(f),
            mate: None,
            orientation: OrientType::Same,
            loopuses: (0..kinds.len() as u32).map(LoopuseId::from_index).collect(),
            ..Faceuse::default()
        })
        .unwrap();
        for (i, &vertex_loop) in kinds.iter().enumerate() {
            let i = i as u32;
            b.add_loopuse_record(Loopuse {
                faceuse: Some(FaceuseId::from_index(0)),
                loop_: Some(LoopId::from_index(i)),
                mate: None,
                start: if vertex_loop {
                    LoopuseStart::Vertexuse(Some(VertexuseId::from_index(i)))
                } else {
                    LoopuseStart::Edgeuse(None)
                },
                ..Loopuse::default()
            })
            .unwrap();
            b.add_loop_record(Loop {
                face: f,
                edges: Vec::new(),
                loopuse: Some(LoopuseId::from_index(i)),
            })
            .unwrap();
        }
        f
    }

    fn touch(l: u32, dir: CrvDirOnFaceType) -> TouchData<EntityRef> {
        TouchData {
            connected_to: Some(EntityRef::Loop(LoopId::from_index(l))),
            loop_dir: dir,
            loop_index: u64::from(l),
            param: 0.0,
            pt_classify_index: 0,
            pt_classify: None,
        }
    }

    /// Stage-2 props of a U-periodic face whose loops each cross the U seam once.
    fn seam_props(k: &Kernel, n: usize, done: Vec<TouchData<EntityRef>>) -> FaceProps<EntityRef> {
        let mut p: FaceProps<EntityRef> = FaceProps::for_face(FaceId::from_index(0), 0);
        p.prop_stage = PropStage::Stage3A;
        p.closed_u = Tri::True;
        p.closed_v = Tri::False;
        p.poles = 0;
        let mut lp = crate::heal::face_props::LoopProps::new();
        lp.seam_crossing_cnt_u = 1;
        lp.seam_winding_cnt_u = 1;
        lp.seam_crossing_cnt_v = 0;
        lp.seam_winding_cnt_v = 0;
        p.loop_props = vec![lp; n];
        let mut cc = CurveClassification::new(k);
        cc.set_size(k, 3).unwrap();
        p.crv_class_u = Some(cc);
        p.done_touch_list_u = done;
        p
    }

    fn run(
        b: &Brep,
        f: FaceId,
        props: &mut FaceProps<EntityRef>,
        loops: &mut Vec<LoopId>,
    ) -> (Result<()>, ClassifyLoopsOut) {
        let k = Kernel::default();
        let mut out = ClassifyLoopsOut::default();
        let mut scratch = CurveClassification::new(&k);
        let r = classify_loops(&k, b, f, loops, &mut out, &mut scratch, props);
        (r, out)
    }

    #[test]
    fn missing_seam_cylinder_pairs_bot_and_top_loops() {
        // the two circles of a cylinder face without seam edge (prog_test-style
        // MakeFaceWithCurves case; the C++ gives Bot/Top, Same/Opposite)
        let k = Kernel::default();
        let mut b = Brep::new();
        let f = face_with_loops(&mut b, &[false, false], true);
        let done = vec![
            touch(0, CrvDirOnFaceType::Out),
            touch(0, CrvDirOnFaceType::In),
            touch(1, CrvDirOnFaceType::In),
            touch(1, CrvDirOnFaceType::Out),
        ];
        let mut props = seam_props(&k, 2, done);
        let mut loops = Vec::new();
        let (r, out) = run(&b, f, &mut props, &mut loops);
        r.unwrap();
        assert_eq!(loops.len(), 2);
        assert_eq!(out.classifiable, HealNotYetFaceType::NoProbs);
        assert_eq!(out.start_type, CrvDirOnFaceType::None);
        assert_eq!(out.stop_type, CrvDirOnFaceType::None);
        assert_eq!(out.ordered_no_area_indices, vec![0, 1]);
        let io0 = out.classify_loop_ios[0];
        let io1 = out.classify_loop_ios[1];
        assert_eq!(
            (io0.orient, io0.area_loop, io0.containment),
            (OrientType::Same, Tri::False, ContainmentType::BotLoop)
        );
        assert_eq!(
            (io1.orient, io1.area_loop, io1.containment),
            (OrientType::Opposite, Tri::False, ContainmentType::TopLoop)
        );
        assert_eq!(io0.loopuse_type, LoopuseType::Edgeuse);
        let tree = out.looptree.unwrap();
        let root = tree.item(tree.root().unwrap()).unwrap();
        assert_eq!(root.loop_, Some(LoopId::from_index(0)));
        assert_eq!(root.partner_loop, Some(LoopId::from_index(1)));
        assert_eq!(root.classify_loop_io, Some(0));
        assert_eq!(root.partner_classify_loop_io, Some(1));
        assert_eq!(tree.len(), 1);
    }

    #[test]
    fn missing_seam_touch_past_the_target_loops_reads_the_zeroed_slack() {
        // Stage 3 classifies only the closed loops, while the seam touch list counts all
        // of the face's loops: the second loop's touches index past `rClassifyLoopIOs`.
        // Upstream reads and writes the zeroed record of the allocation there and pairs
        // the loops (chair.stp body 21 face 2: Bot/Top, NO_PROBS in the C++).
        let k = Kernel::default();
        let mut b = Brep::new();
        let f = face_with_loops(&mut b, &[false, false], true);
        let done = vec![
            touch(0, CrvDirOnFaceType::Out),
            touch(0, CrvDirOnFaceType::In),
            touch(1, CrvDirOnFaceType::In),
            touch(1, CrvDirOnFaceType::Out),
        ];
        let mut props = seam_props(&k, 2, done);
        let mut loops = vec![LoopId::from_index(0)];
        let (r, out) = run(&b, f, &mut props, &mut loops);
        r.unwrap();
        assert_eq!(out.classifiable, HealNotYetFaceType::NoProbs);
        assert_eq!(out.ordered_no_area_indices, vec![0]);
        assert_eq!(out.classify_loop_ios.len(), 1);
        let io0 = out.classify_loop_ios[0];
        assert_eq!(
            (io0.orient, io0.area_loop, io0.containment),
            (OrientType::Same, Tri::False, ContainmentType::BotLoop)
        );
        // record 1 is the first slot past the size, of the 16 SetSize allocates
        assert_eq!(out.classify_loop_io_slack.len(), 15);
        let io1 = out.classify_loop_io_slack[0];
        assert_eq!(
            (io1.loop_, io1.orient, io1.area_loop, io1.containment),
            (
                None,
                OrientType::Opposite,
                Tri::False,
                ContainmentType::TopLoop
            )
        );
        let tree = out.looptree.unwrap();
        let root = tree.item(tree.root().unwrap()).unwrap();
        assert_eq!(root.loop_, Some(LoopId::from_index(0)));
        assert_eq!(root.partner_loop, Some(LoopId::from_index(1)));
        assert_eq!(root.partner_classify_loop_io, Some(1));
        assert_eq!(tree.len(), 1);
    }

    #[test]
    fn classify_loop_io_records_keep_smtarray_allocation() {
        let z = ZEROED_CLASSIFY_LOOP_IO;
        let mut marked = z;
        marked.containment = ContainmentType::TopLoop;
        let (mut ios, mut slack) = (Vec::new(), Vec::new());
        // from nothing: 16 records, zeroed
        set_classify_loop_ios_size(&mut ios, &mut slack, 2);
        assert_eq!((ios.len(), slack.len()), (2, 14));
        assert_eq!(classify_loop_io(&ios, &slack, 15), Some(&z));
        assert_eq!(classify_loop_io(&ios, &slack, 16), None);
        // shrinking keeps the records past the new size in the allocation
        ios[1] = marked;
        set_classify_loop_ios_size(&mut ios, &mut slack, 1);
        assert_eq!((ios.len(), slack.len()), (1, 15));
        assert_eq!(classify_loop_io(&ios, &slack, 1), Some(&marked));
        // growing within the allocation zeroes the records it adds, not those past it
        slack[3] = marked;
        set_classify_loop_ios_size(&mut ios, &mut slack, 3);
        assert_eq!(ios, vec![z; 3]);
        assert_eq!(classify_loop_io(&ios, &slack, 4), Some(&marked));
        // growing past it allocates anew: the records copied, the rest zeroed
        ios[0] = marked;
        set_classify_loop_ios_size(&mut ios, &mut slack, 17);
        assert_eq!((ios.len(), slack.len()), (17, 15));
        assert_eq!(ios[0], marked);
        assert!(ios[1..].iter().chain(&slack).all(|io| *io == z));
        // size 0 frees it
        set_classify_loop_ios_size(&mut ios, &mut slack, 0);
        assert!(ios.is_empty() && slack.is_empty());
        assert_eq!(classify_loop_io(&ios, &slack, 0), None);
    }

    #[test]
    fn uv_containment_flips_seam_ends_against_their_inward_neighbours() {
        let raw = vec![
            touch(0, CrvDirOnFaceType::Seam),
            touch(0, CrvDirOnFaceType::In),
            touch(0, CrvDirOnFaceType::Out),
            touch(0, CrvDirOnFaceType::Seam),
        ];
        let done = uv_containment_touches(&raw).unwrap().unwrap();
        let dirs: Vec<_> = done.iter().map(|t| t.loop_dir).collect();
        assert_eq!(
            dirs,
            vec![
                CrvDirOnFaceType::Out,
                CrvDirOnFaceType::In,
                CrvDirOnFaceType::Out,
                CrvDirOnFaceType::In
            ]
        );
        // the raw list is the caller's to keep
        assert_eq!(raw[0].loop_dir, CrvDirOnFaceType::Seam);

        // a coincident inward neighbour establishes no outside state
        let raw = vec![
            touch(0, CrvDirOnFaceType::Seam),
            touch(0, CrvDirOnFaceType::On),
        ];
        assert!(uv_containment_touches(&raw).unwrap().is_none());
        assert!(uv_containment_touches::<EntityRef>(&[])
            .unwrap()
            .unwrap()
            .is_empty());
    }

    #[test]
    fn zero_crossings_is_a_problem_face() {
        let k = Kernel::default();
        let mut b = Brep::new();
        let f = face_with_loops(&mut b, &[false, false], true);
        let done = vec![
            touch(1, CrvDirOnFaceType::Out),
            touch(1, CrvDirOnFaceType::In),
        ];
        let mut props = seam_props(&k, 2, done);
        let mut loops = Vec::new();
        let (r, out) = run(&b, f, &mut props, &mut loops);
        r.unwrap();
        assert_eq!(out.classifiable, HealNotYetFaceType::NoClassifyZeroCrosscnt);
        assert_eq!(
            props.not_yet_face_type,
            HealNotYetFaceType::NoClassifyZeroCrosscnt
        );
        // records SetSize adds are zero bytes
        assert_eq!(out.classify_loop_ios, vec![ZEROED_CLASSIFY_LOOP_IO; 2]);
    }

    #[test]
    fn checks_face_and_surface() {
        let k = Kernel::default();
        let mut b = Brep::new();
        let f = face_with_loops(&mut b, &[false], false);
        let mut props = seam_props(&k, 1, Vec::new());
        let mut loops = Vec::new();
        let (r, _) = run(&b, f, &mut props, &mut loops);
        assert_eq!(r, Err(invalid(NO_SURFACE)));

        let mut b = Brep::new();
        let f = face_with_loops(&mut b, &[false], true);
        let mut loops = vec![LoopId::from_index(0)];
        let (r, _) = run(&b, FaceId::from_index(7), &mut props, &mut loops);
        assert!(r.is_err());
        let _ = f;
    }

    #[test]
    fn no_loops_is_sm_err() {
        let k = Kernel::default();
        let mut b = Brep::new();
        let f = face_with_loops(&mut b, &[], true);
        let mut props = seam_props(&k, 0, Vec::new());
        let mut loops = Vec::new();
        let mut out = ClassifyLoopsOut {
            ordered_no_area_indices: vec![9],
            ..ClassifyLoopsOut::default()
        };
        let mut scratch = CurveClassification::new(&k);
        let r = classify_loops(&k, &b, f, &mut loops, &mut out, &mut scratch, &mut props);
        assert_eq!(
            r,
            Err(SolidError::query(OP, QueryFailure::FaceWithoutLoops))
        );
        assert_eq!(
            r.as_ref().map_err(SolidError::upstream_status),
            Err(Some(crate::error::SM_ERR))
        );
        // the out-params keep the caller's values
        assert_eq!(out.ordered_no_area_indices, vec![9]);
    }

    #[test]
    fn loop_without_seam_crossing_needs_curve_handles() {
        // the bisector needs handles for its curves, which EntityRef cannot name
        let k = Kernel::default();
        let mut b = Brep::new();
        let f = face_with_loops(&mut b, &[false], true);
        let mut props = seam_props(&k, 1, Vec::new());
        props.loop_props[0].seam_crossing_cnt_u = 0;
        let mut loops = Vec::new();
        let (r, _) = run(&b, f, &mut props, &mut loops);
        assert!(matches!(
            r,
            Err(SolidError::InvalidInput { reason, .. }) if reason == qf3::NO_CURVE_HANDLES
        ));
    }

    #[test]
    fn odd_no_area_loop_pairs_with_pole_without_vertex() {
        // a sphere cap: one no-area loop and the pole without vertex at the curve start
        let k = Kernel::default();
        let mut b = Brep::new();
        let f = face_with_loops(&mut b, &[false], true);
        let done = vec![
            touch(0, CrvDirOnFaceType::Out),
            touch(0, CrvDirOnFaceType::In),
        ];
        let mut props = seam_props(&k, 1, done);
        props.poles = SS_VMIN | SS_VMAX;
        let mut loops = Vec::new();
        let (r, out) = run(&b, f, &mut props, &mut loops);
        r.unwrap();
        // the C++ gives start and stop SM_CD_POLE_NO_VERTEX, TopLoop, Same
        assert_eq!(out.start_type, CrvDirOnFaceType::PoleNoVertex);
        assert_eq!(out.stop_type, CrvDirOnFaceType::PoleNoVertex);
        let io = out.classify_loop_ios[0];
        assert_eq!(
            (io.orient, io.containment),
            (OrientType::Same, ContainmentType::TopLoop)
        );
        // the loop pairs with the pole on the stack; the extra iteration enters the
        // pole at the curve's end: the tree is that pole vertex
        assert_eq!(out.classifiable, HealNotYetFaceType::NoProbs);
        let tree = out.looptree.unwrap();
        assert_eq!(tree.len(), 1);
        let root = tree.item(tree.root().unwrap()).unwrap();
        assert!(root.pole_vertex);
        assert_eq!(root.loop_, None);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
