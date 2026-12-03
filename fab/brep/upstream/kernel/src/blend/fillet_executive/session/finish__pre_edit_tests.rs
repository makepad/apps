
    use super::*;
    use crate::math::Point3;

    /// The tail of a fillet notifies every face of the target `PreEdit`, which resets its
    /// rectangular-trim flag to unsure. It seeded the session's records before each face, a
    /// walk over every entity of the target each time, so the tail cost faces × entities: on
    /// a part of a few thousand faces most of a fillet's time. The records are seeded once,
    /// and every face is still notified.
    #[test]
    fn the_pre_edit_tail_seeds_the_records_once_and_notifies_every_face() {
        let mut k = Kernel::default();
        let mut target =
            crate::primitive::api_primitives::create_box(&mut k, Point3::ZERO, 10.0, 20.0, 30.0)
                .unwrap();
        let faces = p1::faces(&target, None).unwrap();
        assert_eq!(faces.len(), 6);
        for &f in &faces {
            target.face_mut(f).unwrap().rectangular_trim = 1;
        }
        let mut session = FilletSession::new(&mut k, &mut target).unwrap();
        k.work_counters.reset();
        FinishAccess(&mut session.objects)
            .finish_pre_edit_faces(&mut k, FilletObject::Body(FilletBody::Target))
            .unwrap();
        assert_eq!(k.work_counters.target_record_seedings(), 1);
        for &f in &faces {
            assert_eq!(
                session.objects.target.face(f).unwrap().rectangular_trim,
                crate::topology::brep_data::UNSURE,
                "{f:?}"
            );
        }
        // Not the target: refused, as each face's notification refused it.
        assert!(FinishAccess(&mut session.objects)
            .finish_pre_edit_faces(&mut k, FilletObject::IntermediateBrep)
            .is_err());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
