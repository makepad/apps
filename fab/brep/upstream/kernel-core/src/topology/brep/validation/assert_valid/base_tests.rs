
    use super::*;
    use crate::math::Vec3;
    use crate::Kernel;

    #[test]
    fn flat_index_handles_valid_duplicate_owner_and_out_of_range() {
        let mut k = Kernel::default();
        let mut b = crate::primitive::api_primitives::create_box(&mut k, Vec3::ZERO, 4.0, 4.0, 4.0)
            .unwrap();
        let idx = Index::new(&b);
        for &f in b.face_list() {
            assert!(idx.contains(&b, Owner::FaceList, EntityRef::Face(f)));
        }
        for (s, sh) in b.shells().iter() {
            if let ShellMembers::Faceuses(fus) = &sh.members {
                for &fu in fus {
                    assert!(idx.contains(
                        &b,
                        Owner::Entity(EntityRef::Shell(s)),
                        EntityRef::Faceuse(fu)
                    ));
                }
            }
        }
        // Corrupt case: add a second shell sharing an existing faceuse (exercises Overflow)
        // and check that both owners match while an unrelated shell does not.
        let (first_s, first_fu) = b
            .shells()
            .iter()
            .find_map(|(s, sh)| match &sh.members {
                ShellMembers::Faceuses(fus) => fus.first().copied().map(|fu| (s, fu)),
                _ => None,
            })
            .unwrap();
        let extra_s = b
            .add_shell_record(crate::topology::Shell {
                members: ShellMembers::Faceuses(vec![first_fu]),
                ..crate::topology::Shell::default()
            })
            .unwrap();
        let third_s = b
            .add_shell_record(crate::topology::Shell::default())
            .unwrap();
        let corrupt = Index::new(&b);
        assert!(corrupt.contains(
            &b,
            Owner::Entity(EntityRef::Shell(first_s)),
            EntityRef::Faceuse(first_fu)
        ));
        assert!(corrupt.contains(
            &b,
            Owner::Entity(EntityRef::Shell(extra_s)),
            EntityRef::Faceuse(first_fu)
        ));
        assert!(!corrupt.contains(
            &b,
            Owner::Entity(EntityRef::Shell(third_s)),
            EntityRef::Faceuse(first_fu)
        ));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
