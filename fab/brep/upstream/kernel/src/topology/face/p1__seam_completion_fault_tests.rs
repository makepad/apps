
    use super::seam_faults::{SeamFaults, FAULTS};
    use super::*;
    use crate::math::Point3;
    use crate::primitive::api_primitives::create_cylinder;
    use crate::surface::surface::SurfaceKind;

    fn wall_of_a_cylinder(k: &mut Kernel) -> (Brep, FaceId) {
        let b = create_cylinder(k, Point3::ZERO, 5.0, 3.0).unwrap();
        let wall = b
            .faces()
            .ids()
            .find(|&f| {
                b.face(f)
                    .unwrap()
                    .surface
                    .as_ref()
                    .is_some_and(|s| matches!(s.kind(), SurfaceKind::Cone(_)))
            })
            .unwrap();
        (b, wall)
    }

    /// #20575: the retained-seam attempt of the seam completion (the one made when deleting
    /// the marked seam would insert none) hands an error that is not the untranslatable-trim
    /// case to its caller, and the body is as it was. The error is injected after the attempt
    /// has edited the body ([`seam_faults`]); an attempt that turned every error into "leave
    /// the face as imported" would return `Ok(None)` here.
    #[test]
    fn the_retained_seam_attempt_returns_an_error_that_is_not_the_untranslatable_trim() {
        let mut k = Kernel::default();
        let (mut b, wall) = wall_of_a_cylinder(&mut k);
        let before = (b.faces().ids().count(), b.edgeuses().iter().count());
        FAULTS.set(SeamFaults {
            force_redundant: true,
            first_inserts_nothing: true,
            retained_cancelled: true,
        });
        let r = complete_imported_face_seams(&mut k, &mut b, wall);
        FAULTS.set(SeamFaults::default());
        assert!(matches!(r, Err(SolidError::Cancelled { .. })), "{r:?}");
        assert_eq!(
            (b.faces().ids().count(), b.edgeuses().iter().count()),
            before
        );
        // the seam is still there, used twice by the wall
        let seam_uses = |b: &Brep| {
            b.edges()
                .ids()
                .filter(|&e| {
                    let uses = crate::topology::edge::edgeuses(b, e, None, None).unwrap();
                    uses.len() > 1
                        && uses
                            .iter()
                            .all(|&eu| eu1::face(b, eu).unwrap() == Some(wall))
                })
                .count()
        };
        assert_eq!(seam_uses(&b), 1);
    }

    /// The same face reaches the retained-seam attempt and, with nothing injected into it,
    /// the attempt completes: the seam is kept and the face's pieces come back.
    #[test]
    fn the_retained_seam_attempt_keeps_the_seam_when_it_succeeds() {
        let mut k = Kernel::default();
        let (mut b, wall) = wall_of_a_cylinder(&mut k);
        FAULTS.set(SeamFaults {
            force_redundant: true,
            first_inserts_nothing: true,
            retained_cancelled: false,
        });
        let r = complete_imported_face_seams(&mut k, &mut b, wall);
        FAULTS.set(SeamFaults::default());
        assert_eq!(r.unwrap(), Some(vec![wall]));
    }

    /// #21218: when every internal seam of a single-face doubly-periodic body is marked for
    /// replacement, seam completion must not destroy the face and fail with `face 0 not found`.
    #[test]
    fn complete_imported_face_seams_on_a_torus_with_all_seams_redundant_keeps_the_face() {
        let mut k = Kernel::default();
        let mut b = crate::primitive::api_primitives::create_torus(&mut k, Point3::ZERO, 10.0, 3.0)
            .unwrap();
        let face = b.face_list()[0];
        FAULTS.set(SeamFaults {
            force_redundant: true,
            first_inserts_nothing: false,
            retained_cancelled: false,
        });
        let r = complete_imported_face_seams(&mut k, &mut b, face);
        FAULTS.set(SeamFaults::default());
        assert_eq!(r.unwrap(), Some(vec![face]));
        assert_eq!(b.face_list(), &[face]);
        assert!(b.face(face).is_ok());
        assert_eq!(b.edge_list().len(), 2);
        assert_eq!(
            crate::topology::face::p4::upward_edgeuses(&b, face, false, None)
                .unwrap()
                .len(),
            4
        );
        for e in b.edge_list().to_vec() {
            assert!(crate::topology::edge::is_manifold(&b, e).unwrap());
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
