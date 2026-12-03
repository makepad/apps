
    use super::*;
    use crate::error::query::QueryFailure;

    /// A face of the caller's body without a surface is the caller's input, named, with
    /// upstream's null-pointer status.
    #[test]
    fn a_face_without_a_surface_is_refused_by_name() {
        let k = Kernel::default();
        let mut b = Brep::new();
        let f = crate::query::face::p2::tests::square(&mut b);
        b.face_mut(f).unwrap().surface = None;
        let e = face_surface_feet(&k, &b, f, &[Point3::new(0.0, 0.0, 0.0)]).unwrap_err();
        assert_eq!(
            e.query_failure(),
            Some(&QueryFailure::FaceWithoutSurface),
            "{e}"
        );
        assert_eq!(e.sm_status(), Some(crate::error::SM_ERR_NULL_POINTER));
        assert_eq!(e.kind(), crate::error::ErrorKind::InvalidInput);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
