
    use super::*;
    use crate::boolean::api_brep::boolean_difference;
    use crate::math::Point3;
    use crate::primitive::api_primitives::create_box;

    #[test]
    fn cancellation_status_enclosing_shell_boxes_do_not_become_missing_candidates() {
        let mut k = Kernel::default();
        let outer = create_box(&mut k, Point3::ZERO, 10.0, 10.0, 10.0).unwrap();
        let inner = create_box(&mut k, Point3::new(2.0, 2.0, 2.0), 2.0, 2.0, 2.0).unwrap();
        let original = boolean_difference(&mut k, outer, inner).unwrap();
        for error in [
            SolidError::cancelled("shell-box"),
            SolidError::unported("shell-box", "unit"),
            SolidError::FaceTrimsUnavailable {
                operation: "shell-box",
                entity: crate::error::EntityRef::Face(crate::topology::FaceId::from_index(0)),
            },
        ] {
            let mut b = original.clone_standing_for_self().unwrap();
            let mut reached = 0;
            let result = put_enclosing_shells_first_with_bbox(&mut k, &mut b, |_, _, _| {
                reached += 1;
                Err(error.clone())
            });
            assert_eq!(reached, 1, "the hollow box must reach a closed-shell box");
            assert_eq!(result, Err(error));
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
