
    use super::*;

    #[test]
    fn paired_mark_contexts_survive_a_failing_action() {
        {
            let mut first = Kernel::default();
            let mut second = Kernel::default();
            first.context.set_doing_boolean(true);
            let mut kernels = BooleanKernels {
                primary: &mut first,
                other: Some(&mut second),
            };
            let mut lock = kernels
                .mark_action(|contexts| MarkLock::new_pair(contexts, 0, 1))
                .unwrap();
            let marks = (lock.mark_type1(), lock.mark_type2());
            let before = (
                kernels.primary.context.current_mark(marks.0),
                kernels.other().context.current_mark(marks.1),
            );
            let result: Result<()> = kernels.mark_action(|contexts| {
                lock.new_mark(contexts)?;
                Err(SolidError::sm_err("test"))
            });
            assert!(result.is_err());
            assert!(kernels.primary.context.doing_boolean());
            assert!(!kernels.other().context.doing_boolean());
            assert_ne!(kernels.primary.context.current_mark(marks.0), before.0);
            assert_ne!(kernels.other().context.current_mark(marks.1), before.1);
            kernels
                .mark_action(|contexts| lock.release(contexts))
                .unwrap();
            assert!(!kernels.primary.context.is_mark_locked(marks.0));
            assert!(!kernels.other().context.is_mark_locked(marks.1));
        }
    }

    #[test]
    fn completion_reports_actual_consumption_before_late_cache_failure() {
        for operation in [BooleanOperation::Difference, BooleanOperation::PartialMerge] {
            for keep in [false, true] {
                for late in [0, 1, 2] {
                    let mut kernel = Kernel::default();
                    kernel.context.set_doing_boolean(true);
                    let mut kernels = BooleanKernels {
                        primary: &mut kernel,
                        other: None,
                    };
                    let mut primary = Some(Brep::new());
                    let mut other = Some(Brep::new());
                    let options = MergeOptions {
                        keep_other_brep: keep,
                        ..MergeOptions::default()
                    };
                    let mut called = false;
                    let result = finish_boolean(
                        &mut kernels,
                        &mut primary,
                        &mut other,
                        options,
                        operation,
                        |_| {
                            called = true;
                            match late {
                                0 => Ok(()),
                                1 => Err(SolidError::sm_err("test::cache")),
                                _ => Err(SolidError::unported(
                                    "topology::brep::p2::delete_stale_caches",
                                    "topology.brep_p2",
                                )),
                            }
                        },
                    );
                    assert!(called);
                    assert!(primary.is_some());
                    assert_eq!(
                        other.is_none(),
                        !keep && operation != BooleanOperation::PartialMerge
                    );
                    // DeleteStaleCaches' ordinary failure is passed on too (WR-658,
                    // tangency-labs/smlib e7ebc8d), before the boolean flag is cleared
                    assert_eq!(result.is_err(), late != 0);
                    assert_eq!(kernels.primary.context.doing_boolean(), late != 0);
                }
            }
        }
    }

    /// #17118: the bound on how far a cylinder or cone face strays from a plane covers the
    /// whole face, not only its boundary points. `on` gives points of the cone over a box of
    /// angles (radians from the x axis) and heights; `exact` is the largest distance from the
    /// plane over that box.
    #[test]
    fn a_cone_face_bound_covers_the_face_between_its_boundary_points() {
        let z = Vec3::new(0.0, 0.0, 1.0);
        let on = |r: f64, tan: f64, ts: &[f64], hs: &[f64]| -> Vec<Vec3> {
            let mut out = Vec::new();
            for &t in ts {
                for &h in hs {
                    let rh = r + tan * h;
                    out.push(Vec3::new(rh * det::cos(t), rh * det::sin(t), h));
                }
            }
            out
        };
        let x = Vec3::new(1.0, 0.0, 0.0);
        // a sliver of a cylinder of radius 5 beside the plane x = 5, tangent along y = 0
        let sliver = on(5.0, 0.0, &[0.0, 1e-3], &[0.0, 10.0]);
        let cylinder = (Vec3::new(0.0, 0.0, 0.0), z, 5.0, 0.0);
        let tangent = (Vec3::new(5.0, 0.0, 0.0), x);
        let exact = 5.0 * (1.0 - det::cos(1e-3_f64));
        let bound = cone_box_gap(cylinder, tangent, &sliver, 0.0).unwrap();
        assert!(bound >= exact && bound < exact + 1e-12, "{bound} {exact}");
        // the plane x = 4.99 cuts into the cylinder: the face's corners lie on it, but the
        // face's middle, at y = 0, lies 0.01 beyond it
        let t = det::acos(4.99_f64 / 5.0);
        let chord = on(5.0, 0.0, &[-t, t], &[0.0, 10.0]);
        let cutting = (Vec3::new(4.99, 0.0, 0.0), x);
        assert!(chord
            .iter()
            .all(|&p| (p - cutting.0).dot(cutting.1).abs() < 1e-12));
        let bound = cone_box_gap(cylinder, cutting, &chord, 0.0).unwrap();
        assert!(bound >= 0.01 - 1e-12, "{bound}");
        // the edges' tolerance widens the box
        let widened = cone_box_gap(cylinder, tangent, &sliver, 1e-5).unwrap();
        assert!(widened > exact, "{widened}");
        // a cone of radius 5 + h / 2 beside its tangent plane along y = 0
        let cone = (Vec3::new(0.0, 0.0, 0.0), z, 5.0, 0.5);
        let normal = Vec3::new(1.0, 0.0, -0.5) * (1.0 / 1.25_f64.sqrt());
        let sliver = on(5.0, 0.5, &[0.0, 1e-3], &[0.0, 4.0]);
        let exact = 7.0 * (1.0 - det::cos(1e-3_f64)) / 1.25_f64.sqrt();
        let bound = cone_box_gap(cone, (Vec3::new(5.0, 0.0, 0.0), normal), &sliver, 0.0).unwrap();
        assert!(bound >= exact && bound < exact + 1e-12, "{bound} {exact}");
        // a boundary that reaches a quarter turn from its mean direction is not bounded
        let wide = on(5.0, 0.0, &[-1.6, 0.0, 1.6], &[0.0, 10.0]);
        assert_eq!(cone_box_gap(cylinder, tangent, &wide, 0.0), None);
    }

    /// #17118: a face counts as a copy of part of its partner only when its boundary lies within
    /// the partner face's edges, not only on its plane. The partner here is the top face of a
    /// 10 mm cube; a strip whose points run 2 mm past its edge, still on its plane, is refused.
    #[test]
    fn a_tangent_patch_must_lie_within_its_partner_faces_edges() {
        use crate::math::Point3;
        use crate::primitive::api_primitives::create_box;
        let mut k = Kernel::default();
        let b = create_box(&mut k, Point3::new(0.0, 0.0, 0.0), 10.0, 10.0, 10.0).unwrap();
        let top = b
            .faces()
            .ids()
            .find(|&f| {
                crate::topology::face::p4::vertices(&b, f, None, false, None)
                    .unwrap()
                    .iter()
                    .all(|&v| (vertex::point(&b, v).unwrap().z - 10.0).abs() < 1e-9)
            })
            .unwrap();
        let tol = face::tolerance(&b, top).unwrap();
        let at = |x: f64, y: f64| Vec3::new(x, y, 10.0);
        // inside, on an edge and at a corner
        let within = [at(5.0, 5.0), at(10.0, 5.0), at(10.0, 10.0), at(1.0, 9.0)];
        assert!(points_in_face(&k, &b, top, &within, tol).unwrap());
        // the same strip running on past the edge at x = 10
        let past = [at(5.0, 5.0), at(10.0, 5.0), at(12.0, 5.0)];
        assert!(!points_in_face(&k, &b, top, &past, tol).unwrap());
    }

    /// #17118: a tangent patch waiting for its partner is revisited once a later patch
    /// classifies that partner. `P1` waits for `Q`; the next patch deletes `Q`, because its
    /// partner `P2` is kept; on the second pass `P1` is kept, as the copy of a deleted face.
    /// A single pass in list order would leave `P1` to the ray.
    #[test]
    fn a_tangent_patch_waiting_for_its_partner_is_resolved_on_a_later_pass() {
        let mut first = Kernel::default();
        let mut second = Kernel::default();
        first.context.set_doing_boolean(true);
        let mut kernels = BooleanKernels {
            primary: &mut first,
            other: Some(&mut second),
        };
        let mut lock = kernels
            .mark_action(|contexts| MarkLock::new_pair(contexts, 0, 1))
            .unwrap();
        kernels
            .mark_action(|contexts| lock.new_mark(contexts))
            .unwrap();
        let marks = (lock.mark_type1(), lock.mark_type2());
        let (p1, p2, q) = (
            FaceId::from_index(1),
            FaceId::from_index(2),
            FaceId::from_index(3),
        );
        let mut state = ManifoldState::default();
        state
            .primary_marks
            .mark(kernels.primary, Entity::Face(p2), marks.0);
        let mut faces = Faces {
            keep: vec![p2],
            tangent_patches: vec![
                TangentPatch {
                    reverse: false,
                    pf: p1,
                    of: q,
                    keep: Some(true),
                },
                TangentPatch {
                    reverse: true,
                    pf: p2,
                    of: q,
                    keep: Some(true),
                },
            ],
            ..Faces::default()
        };
        resolve_tangent_patches(&kernels, &mut state, &mut faces, marks);
        assert!(state
            .primary_marks
            .is_marked(kernels.primary, Entity::Face(p1), marks.0));
        assert!(state
            .other_marks
            .is_marked(kernels.other(), Entity::Face(q), marks.1));
        assert_eq!(faces.keep, [p2, p1]);
        assert_eq!(faces.other_delete, [q]);
        assert!(faces.delete.is_empty() && faces.other_keep.is_empty());
        assert!(faces.tangent_patches.is_empty());
        kernels
            .mark_action(|contexts| lock.release(contexts))
            .unwrap();
    }

    /// #21931: where the operation keeps no copy of coincident faces, a patch whose partner is
    /// kept stays (it bounds the film between them), one whose partner is deleted goes, and a
    /// patch of the other body that stays is recorded with its partner.
    #[test]
    fn a_tangent_patch_with_no_copy_kept_stays_beside_a_kept_partner_only() {
        let mut first = Kernel::default();
        let mut second = Kernel::default();
        first.context.set_doing_boolean(true);
        let mut kernels = BooleanKernels {
            primary: &mut first,
            other: Some(&mut second),
        };
        let mut lock = kernels
            .mark_action(|contexts| MarkLock::new_pair(contexts, 0, 1))
            .unwrap();
        kernels
            .mark_action(|contexts| lock.new_mark(contexts))
            .unwrap();
        let marks = (lock.mark_type1(), lock.mark_type2());
        let (kept, deleted, q1, q2) = (
            FaceId::from_index(1),
            FaceId::from_index(2),
            FaceId::from_index(3),
            FaceId::from_index(4),
        );
        let mut state = ManifoldState::default();
        let patch = |pf, of| TangentPatch {
            reverse: true,
            pf,
            of,
            keep: Some(false),
        };
        let mut faces = Faces {
            keep: vec![kept],
            delete: vec![deleted],
            tangent_patches: vec![patch(kept, q1), patch(deleted, q2)],
            ..Faces::default()
        };
        resolve_tangent_patches(&kernels, &mut state, &mut faces, marks);
        assert_eq!(faces.other_keep, [q1]);
        assert_eq!(faces.other_delete, [q2]);
        assert_eq!(faces.kept_patches, [(q1, kept)]);
        assert!(faces.tangent_patches.is_empty());
        kernels
            .mark_action(|contexts| lock.release(contexts))
            .unwrap();
    }

    #[test]
    fn slice_keeps_a_coincident_pair_on_the_sheet_same_side_only() {
        // issue #528: against a sheet (void on both sides) a coincident pair is either
        // non-solid or on opposite sides, which the difference rule always keeps
        for (same_side, non_solid) in [(false, false), (false, true), (true, false)] {
            let difference = Some(!same_side || non_solid);
            assert_eq!(
                coincident_keep(BooleanOperation::Difference, same_side, non_solid, None),
                difference
            );
            // a primary face not bounding material keeps the difference rule
            assert_eq!(
                coincident_keep(BooleanOperation::Slice, same_side, non_solid, None),
                difference
            );
            for slice_same in [Some(false), Some(true)] {
                assert_eq!(
                    coincident_keep(BooleanOperation::Slice, same_side, non_solid, slice_same),
                    slice_same
                );
                for operation in [
                    BooleanOperation::Union,
                    BooleanOperation::Intersection,
                    BooleanOperation::Difference,
                    BooleanOperation::ExclusiveOr,
                    BooleanOperation::Merge,
                    BooleanOperation::PartialMerge,
                    BooleanOperation::ExtractSeparate,
                ] {
                    assert_eq!(
                        coincident_keep(operation, same_side, non_solid, slice_same),
                        coincident_keep(operation, same_side, non_solid, None)
                    );
                }
            }
        }
    }

    #[test]
    fn classification_attributes_share_reference_identity_and_preserve_existing_tags() {
        let mut attributes = AttributeStore::new();
        let a = ObjectKey(11);
        let b = ObjectKey(12);
        let original = attributes
            .insert(Attribute::long(ids::BOOLEAN_SAVE, 7, Behavior::Reference))
            .unwrap();
        attributes.add_attribute(a, original).unwrap();
        label(&mut attributes, &[a, b], ids::BOOLEAN_SAVE).unwrap();
        assert_eq!(
            attributes.find_attribute(a, ids::BOOLEAN_SAVE),
            Some(original)
        );
        let added = attributes.find_attribute(b, ids::BOOLEAN_SAVE).unwrap();
        label(
            &mut attributes,
            &[ObjectKey(13), ObjectKey(14)],
            ids::BOOLEAN_DELETE,
        )
        .unwrap();
        assert_ne!(added, original);
        assert_eq!(
            attributes.find_attribute(ObjectKey(13), ids::BOOLEAN_DELETE),
            attributes.find_attribute(ObjectKey(14), ids::BOOLEAN_DELETE)
        );
    }

    /// The cup and lid of WR-265 (#388): a cube 100 hollowed to an open cup (walls and
    /// floor 10) joined with a lid over its top 10 closes the cavity 80 x 80 x 80. For
    /// either operand order, whether each shell of the one solid region is mated to the
    /// infinite region (the outer shell).
    fn cup_and_lid_outer_shells() -> Vec<Vec<bool>> {
        use crate::boolean::api_brep::boolean;
        use crate::math::Point3;
        use crate::primitive::api_primitives::create_box;
        let mut out = Vec::new();
        for lid_first in [false, true] {
            let mut k = Kernel::default();
            let cube = create_box(&mut k, Point3::new(0.0, 0.0, 0.0), 100.0, 100.0, 100.0).unwrap();
            let hollow =
                create_box(&mut k, Point3::new(10.0, 10.0, 10.0), 80.0, 80.0, 100.0).unwrap();
            let lid = create_box(&mut k, Point3::new(0.0, 0.0, 90.0), 100.0, 100.0, 10.0).unwrap();
            let cup = boolean(&mut k, cube, hollow, BooleanOperation::Difference)
                .unwrap()
                .result;
            let (a, b) = if lid_first { (lid, cup) } else { (cup, lid) };
            let r = boolean(&mut k, a, b, BooleanOperation::Union)
                .unwrap()
                .result;
            let infinite = r.infinite_region().unwrap();
            let solids: Vec<RegionId> = bp::regions(&r, None)
                .unwrap()
                .into_iter()
                .filter(|&g| r.region(g).unwrap().is_void() == 0)
                .collect();
            assert_eq!(solids.len(), 1, "lid first: {lid_first}");
            let shells = r.region(solids[0]).unwrap().shells.clone();
            out.push(
                shells
                    .iter()
                    .map(|&shell| {
                        let mated = r.shell(shell).unwrap().mated_shells(&mut k, &r).unwrap();
                        mated
                            .iter()
                            .all(|&m| r.shell(m).unwrap().region == Some(infinite))
                    })
                    .collect(),
            );
        }
        out
    }

    /// WR-619's per-leak check on a cube [0, 1]^3: its region `solid` and every face's use
    /// on each side. A leak names `solid` and the face uses that bounded it.
    fn cube_leak_parts() -> (Kernel, Brep, RegionId, Vec<FaceuseId>, Vec<FaceuseId>) {
        use crate::math::Point3;
        use crate::primitive::api_primitives::create_box;
        let mut k = Kernel::default();
        let b = create_box(&mut k, Point3::new(0.0, 0.0, 0.0), 1.0, 1.0, 1.0).unwrap();
        let infinite = b.infinite_region().unwrap();
        let solid = bp::regions(&b, None)
            .unwrap()
            .into_iter()
            .find(|&r| r != infinite)
            .unwrap();
        let (mut inside, mut outside) = (Vec::new(), Vec::new());
        for f in bp::faces(&b, None).unwrap() {
            let (fu1, fu2) = face::faceuses(&b, f).unwrap();
            for fu in [fu1.unwrap(), fu2.unwrap()] {
                match eu::faceuse_region(&b, fu).unwrap() {
                    Some(r) if r == solid => inside.push(fu),
                    Some(r) if r == infinite => outside.push(fu),
                    other => panic!("face use {fu:?} in region {other:?}"),
                }
            }
        }
        assert_eq!((inside.len(), outside.len()), (6, 6));
        (k, b, solid, inside, outside)
    }

    /// A leak whose remaining face uses lie in the solid region stays solid; one with a use
    /// in the infinite region, or in a region flagged void, does not.
    #[test]
    fn wr_619_leak_with_a_use_left_follows_that_use() {
        let (_k, mut b, solid, inside, outside) = cube_leak_parts();
        let face = bp::faces(&b, None).unwrap()[0];
        let leak = |bounding: Vec<FaceuseId>| SolidLeak {
            face,
            region: solid,
            bounding,
        };
        assert!(leak_stays_solid(&b, &leak(inside.clone())).unwrap());
        let mut mixed = inside.clone();
        mixed.push(outside[0]);
        assert!(!leak_stays_solid(&b, &leak(mixed)).unwrap());
        assert!(!leak_stays_solid(&b, &leak(outside)).unwrap());
        b.region_mut(solid).unwrap().set_is_void(1);
        assert!(!leak_stays_solid(&b, &leak(inside)).unwrap());
    }

    /// A leak with none of its face uses left falls back to the whole-body test: it stays
    /// solid exactly when the body still has a solid region (the check before per-leak
    /// tracking), so this branch refuses nothing that test did not refuse.
    #[test]
    fn wr_619_leak_with_no_use_left_falls_back_to_a_solid_region() {
        let (_k, mut b, solid, _inside, _outside) = cube_leak_parts();
        let face = bp::faces(&b, None).unwrap()[0];
        let unlocated = SolidLeak {
            face,
            region: solid,
            bounding: Vec::new(),
        };
        assert!(has_solid_region(&b).unwrap());
        assert!(leak_stays_solid(&b, &unlocated).unwrap());
        b.region_mut(solid).unwrap().set_is_void(1);
        assert!(!has_solid_region(&b).unwrap());
        assert!(!leak_stays_solid(&b, &unlocated).unwrap());
    }

    /// WR-265: the outer shell comes first, as `SmBrep::AssertValid` test 12 wants
    /// (SMLib's step 6 left the cavity's shell first).
    #[test]
    fn issue_388_union_sealing_a_void_puts_the_outer_shell_first() {
        assert_eq!(
            cup_and_lid_outer_shells(),
            [vec![true, false], vec![true, false]]
        );
    }

    #[test]
    fn retain_not_deleted_preserves_order_for_small_and_large_deleted_slices() {
        let base: Vec<u32> = (0..30).collect();

        let mut empty_case = base.clone();
        retain_not_deleted(&mut empty_case, &[]);
        assert_eq!(empty_case, base);

        let small_del = [2, 5, 11, 29];
        let mut small_case = base.clone();
        retain_not_deleted(&mut small_case, &small_del);
        let expected_small: Vec<u32> = base
            .iter()
            .copied()
            .filter(|x| !small_del.contains(x))
            .collect();
        assert_eq!(small_case, expected_small);

        let large_del = [0, 3, 4, 7, 9, 12, 15, 18, 21, 24, 27, 29];
        let mut large_case = base.clone();
        retain_not_deleted(&mut large_case, &large_del);
        let expected_large: Vec<u32> = base
            .iter()
            .copied()
            .filter(|x| !large_del.contains(x))
            .collect();
        assert_eq!(large_case, expected_large);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
