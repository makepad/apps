
    use super::*;
    use crate::geom::attribute::{AttributeStore, ObjectKey};
    use crate::geom::object::ObjectRef;
    use crate::math::Point3;
    use crate::primitive::api_primitives::create_box;

    fn test_key(entity: EntityRef) -> ObjectRef {
        let key = match entity {
            EntityRef::Face(f) => u64::from(f.index()) + 1,
            _ => 0,
        };
        ObjectRef {
            type_code: 0,
            key: ObjectKey(key),
        }
    }

    #[test]
    fn winding_refuses_untagged_face_with_typed_error() {
        let mut k = Kernel::default();
        let b = create_box(&mut k, Point3::ZERO, 10.0, 10.0, 10.0).unwrap();
        let faces = bp1::faces(&b, None).unwrap();
        let infinite = b.infinite_region().unwrap();

        // Tag all faces except the last one.
        let mut attrs = AttributeStore::default();
        for &f in &faces[..faces.len() - 1] {
            let (Some(fu_a), Some(fu_b)) = face_p2::faceuses(&b, f).unwrap() else {
                panic!("box face must have two faceuses");
            };
            let sh_a = b.faceuse(fu_a).unwrap().shell.unwrap();
            let r_a = b.shell(sh_a).unwrap().region.unwrap();
            let void_fu = if r_a == infinite { fu_a } else { fu_b };
            let orient = b.faceuse(void_fu).unwrap().orientation;
            let val = if orient == OrientType::Same { 1 } else { -1 };
            let h = attrs
                .insert(Attribute::long(
                    ids::OFFSET_VOID_ORIENT,
                    val,
                    Behavior::Copy,
                ))
                .unwrap();
            attrs
                .add_attribute(test_key(EntityRef::Face(f)).key, h)
                .unwrap();
        }
        let untagged = *faces.last().unwrap();
        let err = material_regions_by_winding_in(&b, &attrs, &test_key).unwrap_err();
        assert_eq!(
            err.offset_failure(),
            Some(&OffsetFailure::BreakthroughWindingUnresolved {
                face: Some(untagged),
            }),
            "untagged face must refuse with BreakthroughWindingUnresolved naming the face, got {err:?}"
        );

        // Once the last face is also tagged, winding resolves the unique finite region.
        let (Some(fu_a), Some(fu_b)) = face_p2::faceuses(&b, untagged).unwrap() else {
            panic!("box face must have two faceuses");
        };
        let sh_a = b.faceuse(fu_a).unwrap().shell.unwrap();
        let r_a = b.shell(sh_a).unwrap().region.unwrap();
        let void_fu = if r_a == infinite { fu_a } else { fu_b };
        let orient = b.faceuse(void_fu).unwrap().orientation;
        let val = if orient == OrientType::Same { 1 } else { -1 };
        let h = attrs
            .insert(Attribute::long(
                ids::OFFSET_VOID_ORIENT,
                val,
                Behavior::Copy,
            ))
            .unwrap();
        attrs
            .add_attribute(test_key(EntityRef::Face(untagged)).key, h)
            .unwrap();
        let kept = material_regions_by_winding_in(&b, &attrs, &test_key).unwrap();
        let finite: Vec<RegionId> = bp1::regions(&b, None)
            .unwrap()
            .into_iter()
            .filter(|&r| r != infinite)
            .collect();
        assert_eq!(kept, finite);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
