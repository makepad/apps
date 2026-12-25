
    use super::*;
    use crate::primitive::api_primitives::{create_box, create_cylinder};

    #[test]
    fn a_failed_crossing_patch_copy_names_its_face_and_preserves_the_merge_error() {
        let mut k = Kernel::default();
        let mut patch = create_box(&mut k, Point3::ZERO, 20.0, 20.0, 20.0).unwrap();
        let face = bp1::faces(&patch, None).unwrap()[0];
        patch.face_mut(face).unwrap().surface = None;
        let mut target = new_brep(&mut k).unwrap();
        let error = apply_patch_faces(&mut k, &mut patch, &mut target, true).unwrap_err();
        assert_eq!(
            limit_of(&error),
            Some(DefeatureFailure::PatchFaceNotCopied { face })
        );
        assert!(matches!(
            error.cause(),
            Some(SolidError::InvalidInput {
                operation: "boolean::merge::p2::make_faceuse",
                reason: "face without surface",
            })
        ));
        assert!(error.is_defect());
        assert_eq!(error.sm_status(), Some(SM_ERR));
    }

    #[test]
    fn a_split_patch_face_does_not_hide_a_missing_neighbour() {
        let mut k = Kernel::default();
        let target = create_box(&mut k, Point3::ZERO, 1.0, 2.0, 3.0).unwrap();
        let faces = bp1::faces(&target, None).unwrap();
        let sources = [faces[4], faces[5]];
        let split = vec![(sources[0], faces[0]), (sources[0], faces[1])];
        let error = copied_patch_faces(&target, &sources, split.clone()).unwrap_err();
        assert_eq!(
            limit_of(&error),
            Some(DefeatureFailure::PatchFaceNotCopied { face: sources[1] })
        );
        let mut complete = split;
        complete.push((sources[1], faces[2]));
        assert_eq!(
            copied_patch_faces(&target, &sources, complete.clone()).unwrap(),
            faces[..3]
        );
        complete[1].1 = FaceId::from_index(99);
        let error = copied_patch_faces(&target, &sources, complete).unwrap_err();
        assert_eq!(
            limit_of(&error),
            Some(DefeatureFailure::PatchFaceNotCopied { face: sources[0] })
        );
    }

    fn shares_vertex(b: &Brep, a: EdgeId, z: EdgeId) -> bool {
        let (a0, a1) = edge_vertices(b, a).unwrap();
        let (z0, z1) = edge_vertices(b, z).unwrap();
        a0 == z0 || a0 == z1 || a1 == z0 || a1 == z1
    }

    #[test]
    fn fix_edge_chain_list_orders_a_shuffled_face_loop() {
        let mut k = Kernel::default();
        let b = create_box(&mut k, Point3::ZERO, 1.0, 2.0, 3.0).unwrap();
        let face = *bp1::faces(&b, None).unwrap().first().unwrap();
        let mut edges = face_edges(&b, face, false).unwrap();
        assert_eq!(edges.len(), 4);
        edges.swap(1, 2);
        let mut starts = Vec::new();
        fix_edge_chain_list(&b, &mut edges, &mut starts).unwrap();
        assert_eq!(edges.len(), 4);
        assert_eq!(starts, vec![0]);
        for w in edges.windows(2) {
            assert!(shares_vertex(&b, w[0], w[1]));
        }
    }

    /// A closed edge (one vertex at both ends) is a chain of its own; `GetVertices` must
    /// give both end vertices, not the unique list (which made one chain of every edge).
    #[test]
    fn fix_edge_chain_list_closed_edges_are_separate_chains() {
        let mut k = Kernel::default();
        let b = create_cylinder(&mut k, Point3::ZERO, 1.0, 2.0).unwrap();
        let closed: Vec<EdgeId> = bp1::edges(&b, None)
            .unwrap()
            .into_iter()
            .filter(|&e| {
                let (s, t) = edge_vertices(&b, e).unwrap();
                s == t
            })
            .collect();
        assert_eq!(closed.len(), 2);
        let mut edges = closed.clone();
        let mut starts = Vec::new();
        fix_edge_chain_list(&b, &mut edges, &mut starts).unwrap();
        assert_eq!(edges, closed);
        assert_eq!(starts, vec![0, 1]);
    }

    /// `fix_edge_chain_list` as it was before #35835, walking a list of the unused edges.
    fn fix_edge_chain_list_by_list(
        b: &Brep,
        edges: &mut Vec<EdgeId>,
        chain_start: &mut Vec<usize>,
    ) -> Result<()> {
        let Some(&first) = edges.first() else {
            chain_start.clear();
            return Ok(());
        };
        let figure8 = |vertex| SolidError::blend(OP, BlendFailure::LoopEdgesBranch { vertex });
        let common = |unused: &[EdgeId], local: &[EdgeId]| -> Vec<EdgeId> {
            local
                .iter()
                .copied()
                .filter(|e| unused.contains(e))
                .collect()
        };
        let mut chain_start_count = 0usize;
        let mut unused = edges.clone();
        let mut e = first;
        let (start_vertex, mut v) = edge_vertices(b, e)?;
        edges.clear();
        chain_start.clear();
        chain_start.push(0);
        let local = vertex::edges(b, start_vertex, None)?;
        if common(&unused, &local).len() > 2 {
            return Err(figure8(start_vertex));
        }
        while !unused.is_empty() {
            chain_start_count += 1;
            let mut local = vertex::edges(b, v, None)?;
            let id = local.iter().position(|&x| x == e).unwrap_or(0);
            if id < local.len() {
                local.remove(id);
            }
            let connected = common(&unused, &local);
            if connected.len() > 1 {
                return Err(figure8(v));
            }
            let id = unused.iter().position(|&x| x == e).unwrap_or(0);
            if id < unused.len() {
                unused.remove(id);
            }
            edges.push(e);
            if let [next] = connected.as_slice() {
                e = *next;
                v = edge::other_vertex(b, e, Some(v))?.unwrap();
                continue;
            }
            if let Some(&first) = unused.first() {
                e = first;
                let (sv, nv) = edge_vertices(b, e)?;
                v = nv;
                chain_start.push(chain_start_count);
                let local = vertex::edges(b, sv, None)?;
                if common(&unused, &local).len() > 2 {
                    return Err(figure8(sv));
                }
            }
        }
        Ok(())
    }

    /// The edge sets tracked by id give the same chains, chain starts and refusals as the
    /// list they replace (#35835): two face loops of a box, shuffled, with repeated ids,
    /// and every edge of the box (three meet at each corner, a figure 8).
    #[test]
    fn fix_edge_chain_list_matches_the_list_it_replaces() {
        let mut k = Kernel::default();
        let b = create_box(&mut k, Point3::ZERO, 1.0, 2.0, 3.0).unwrap();
        let faces = bp1::faces(&b, None).unwrap();
        let loops: Vec<Vec<EdgeId>> = faces
            .iter()
            .map(|&f| face_edges(&b, f, false).unwrap())
            .collect();
        // Two faces that share no edge.
        let other = loops[1..]
            .iter()
            .find(|l| l.iter().all(|e| !loops[0].contains(e)))
            .unwrap();
        let two: Vec<EdgeId> = loops[0].iter().chain(other).copied().collect();
        let mut cases = vec![
            loops[0].clone(),
            two.clone(),
            bp1::edges(&b, None).unwrap(),
            vec![two[0], two[0]],
            vec![two[0], two[1], two[0], two[5], two[1]],
            vec![two[2], two[6], two[2], two[4], two[0], two[6]],
        ];
        // Deterministic shuffles of the two loops.
        for step in [3usize, 5, 7] {
            let n = two.len();
            cases.push((0..n).map(|i| two[(i * step) % n]).collect());
        }
        // The refusals differ only in the line that made them.
        let shown = |result: Result<()>| {
            let text = format!("{result:?}");
            text.split(", origin:")
                .next()
                .unwrap_or_default()
                .to_owned()
        };
        for case in cases {
            let (mut new, mut new_starts) = (case.clone(), vec![9]);
            let (mut old, mut old_starts) = (case.clone(), vec![9]);
            let new_result = fix_edge_chain_list(&b, &mut new, &mut new_starts);
            let old_result = fix_edge_chain_list_by_list(&b, &mut old, &mut old_starts);
            assert_eq!(shown(new_result), shown(old_result), "{case:?}");
            assert_eq!(new, old, "{case:?}");
            assert_eq!(new_starts, old_starts, "{case:?}");
        }
    }

    #[test]
    fn fix_edge_chain_list_empty() {
        let mut k = Kernel::default();
        let b = create_box(&mut k, Point3::ZERO, 1.0, 1.0, 1.0).unwrap();
        let mut edges = Vec::new();
        let mut starts = vec![3];
        fix_edge_chain_list(&b, &mut edges, &mut starts).unwrap();
        assert!(starts.is_empty());
    }

    #[test]
    fn edge_number_in_brep_is_the_get_edges_index() {
        let mut k = Kernel::default();
        let b = create_box(&mut k, Point3::ZERO, 1.0, 1.0, 1.0).unwrap();
        for (i, e) in bp1::edges(&b, None).unwrap().into_iter().enumerate() {
            assert_eq!(edge_number_in_brep(&b, e).unwrap(), i);
        }
    }

    /// `PartitionFeature`'s `CopyFaces` notifies `SM_NO_COPY` on each copied face and edge
    /// (`SmMerge::MakeFaceuse`), so copy-behaviour attributes reach the feature B-rep and
    /// temporary ones do not; the base keeps its other objects' attributes.
    /// `ApplyPatches`' `CopyFaces` into a B-rep that already has faces: the new face gets
    /// its source face's attributes only (here none), not those of a destination face
    /// (upstream: `MakeFaceuse`'s surface copy carries the source surface's own
    /// attributes; in the B-reps' stores a surface goes by its owner face's name).
    #[test]
    fn patch_copy_into_a_populated_brep_takes_no_destination_attributes() {
        use crate::geom::attribute::{Attribute, Behavior};
        let mut k = Kernel::default();
        let mut dest = create_box(&mut k, Point3::ZERO, 1.0, 1.0, 1.0).unwrap();
        let dest_faces = bp1::faces(&dest, None).unwrap();
        for &f in &dest_faces {
            dest.add_attribute(EntityRef::Face(f), Attribute::new(30001, Behavior::Copy))
                .unwrap();
        }
        let mut src = create_box(&mut k, Point3::new(10.0, 0.0, 0.0), 1.0, 1.0, 1.0).unwrap();
        let src_face = bp1::faces(&src, None).unwrap()[0];
        let (made, _) =
            copy_faces_carrying(&mut k, &mut src, &[src_face], &mut dest, true).unwrap();
        assert!(!made.is_empty(), "the face is copied");
        for &f in &made {
            assert!(
                dest.find_attribute(EntityRef::Face(f), 30001).is_none(),
                "a new face took a destination face's attribute"
            );
        }
        for &f in &dest_faces {
            assert!(dest.find_attribute(EntityRef::Face(f), 30001).is_some());
        }
    }

    #[test]
    fn defeature_carries_attributes_as_their_behaviours_say() {
        use crate::geom::attribute::{Attribute, Behavior};
        // a plate's through hole, whose wall comes off with its patch built (a box face
        // has none: WR-656 refuses it)
        let mut k = Kernel::default();
        let plate = create_box(&mut k, Point3::ZERO, 40.0, 30.0, 5.0).unwrap();
        let drill = create_cylinder(&mut k, Point3::new(20.0, 15.0, -1.0), 5.0, 7.0).unwrap();
        let mut b = crate::boolean::api_brep::boolean_difference(&mut k, plate, drill).unwrap();
        let faces = bp1::faces(&b, None).unwrap();
        let f0 = faces[6];
        let wall = face_edges(&b, f0, false).unwrap();
        let e0 = wall[0];
        // a face away from the hole (a patch extends the faces round it, and copies them)
        let other = *faces
            .iter()
            .find(|&&f| {
                f != f0
                    && face_edges(&b, f, false)
                        .unwrap()
                        .iter()
                        .all(|e| !wall.contains(e))
            })
            .unwrap();
        b.add_attribute(EntityRef::Face(f0), Attribute::new(20001, Behavior::Copy))
            .unwrap();
        b.add_attribute(EntityRef::Edge(e0), Attribute::new(20002, Behavior::Copy))
            .unwrap();
        b.add_attribute(
            EntityRef::Face(other),
            Attribute::new(20003, Behavior::Copy),
        )
        .unwrap();
        b.add_attribute(EntityRef::Face(f0), Attribute::new(20004, Behavior::Temp))
            .unwrap();
        let fbrep = {
            let mut ex = FeatureExecutive::new(&mut k, &mut b).unwrap();
            ex.add_feature(
                &mut k,
                &[f0],
                RebuildBrepType::ExtendSurface,
                RebuildBrepType::FromOtherBrep,
            )
            .unwrap()
            .unwrap();
            ex.do_defeature(&mut k).unwrap();
            ex.into_feature_breps()
                .into_iter()
                .next()
                .flatten()
                .unwrap()
        };
        let has = |br: &Brep, id: u64, face: bool| {
            if face {
                bp1::faces(br, None)
                    .unwrap()
                    .into_iter()
                    .any(|f| br.find_attribute(EntityRef::Face(f), id).is_some())
            } else {
                bp1::edges(br, None)
                    .unwrap()
                    .into_iter()
                    .any(|e| br.find_attribute(EntityRef::Edge(e), id).is_some())
            }
        };
        assert!(
            has(&fbrep, 20001, true),
            "copy face attribute on the feature"
        );
        assert!(
            has(&fbrep, 20002, false),
            "copy edge attribute on the feature"
        );
        assert!(!has(&fbrep, 20004, true), "temporary attribute not copied");
        assert!(!has(&fbrep, 20003, true), "other faces stay in the base");
        assert!(b.find_attribute(EntityRef::Face(other), 20003).is_some());
    }

    /// #13790: defeaturing no faces builds no feature, a check of the caller's input that
    /// keeps the `SM_ERR_ASSERT_FAILURE` status of the bare `Upstream` it replaced.
    #[test]
    fn no_feature_built_is_an_input_check_with_its_status() {
        let mut k = Kernel::default();
        let mut b = create_box(&mut k, Point3::ZERO, 1.0, 1.0, 1.0).unwrap();
        let e = defeature_and_rebuild(
            &mut k,
            &mut b,
            &[],
            RebuildBrepType::ExtendSurface,
            RebuildBrepType::FromOtherBrep,
        )
        .unwrap_err();
        assert_eq!(e.blend_failure(), Some(&BlendFailure::NoFeatureMade));
        assert_eq!(e.kind(), crate::error::ErrorKind::InvalidInput);
        assert_eq!(e.sm_status(), Some(SM_ERR_ASSERT_FAILURE));
        assert_eq!(e.upstream_status(), e.sm_status());
        assert_eq!(e.operation(), OP);
        assert_eq!(e.entity(), None);
    }

    #[test]
    fn add_feature_without_faces_makes_none() {
        let mut k = Kernel::default();
        let mut b = create_box(&mut k, Point3::ZERO, 1.0, 1.0, 1.0).unwrap();
        let mut ex = FeatureExecutive::new(&mut k, &mut b).unwrap();
        let made = ex
            .add_feature(
                &mut k,
                &[],
                RebuildBrepType::ExtendSurface,
                RebuildBrepType::FromOtherBrep,
            )
            .unwrap();
        assert!(made.is_none());
        assert!(ex.features().is_empty());
    }

    /// #13790: a typed `SM_ERR` at an edge that replaced the open-base refusal's `Upstream`
    /// is the same refusal.
    #[test]
    fn open_base_refusal_reads_the_status_of_a_typed_failure() {
        use crate::error::replaced_upstream_samples::{native_failures, replaced_upstream};
        use crate::topology::EdgeId;
        let edge = Some(EntityRef::Edge(EdgeId::from_index(5)));
        let upstream = SolidError::Upstream {
            operation: OP,
            code: SM_ERR,
            entity: edge,
        };
        assert!(is_open_base_refusal(&upstream));
        for typed in replaced_upstream(OP, SM_ERR, edge) {
            assert!(is_open_base_refusal(&typed), "{typed:?}");
        }
        for other in replaced_upstream(OP, SM_ERR, None)
            .into_iter()
            .chain(replaced_upstream(OP, 1006, edge))
            .chain(native_failures(OP, SM_ERR))
        {
            assert!(!is_open_base_refusal(&other), "{other:?}");
        }
    }

    /// The refusal of a kept feature whose base patch failed without a limit keeps that
    /// failure as its cause, and is still the open-base refusal.
    #[test]
    fn a_kept_feature_refusal_keeps_its_patch_failure() {
        use crate::topology::{EdgeId, FaceId};
        let at = Some(EntityRef::Edge(EdgeId::from_index(5)));
        let patch = SolidError::blend(
            OP,
            BlendFailure::FaceWithoutSurface {
                face: FaceId::from_index(3),
            },
        );
        let refusal = kept_feature_refusal(at, Some(patch.clone()));
        assert!(is_open_base_refusal(&refusal), "{refusal:?}");
        assert_eq!(
            refusal.blend_failure(),
            Some(&BlendFailure::KeptFeatureLeavesBaseOpen)
        );
        assert_eq!(refusal.cause(), Some(&patch));
        assert_eq!(kept_feature_refusal(at, None).cause(), None);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
