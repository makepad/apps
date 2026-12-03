
    use super::*;
    use crate::geom::assert_array::labels::FACE_TYPE;
    use crate::geom::attribute::ObjectKey;
    use crate::surface::offset_surface::OffsetSurface;
    use crate::topology::{Brep, Face, FaceId};

    fn face_ref(key: u64) -> ObjectRef {
        ObjectRef {
            type_code: FACE_TYPE,
            key: ObjectKey(key),
        }
    }

    fn plane() -> Surface {
        Surface::from(Plane::from_normal(Point3::ZERO, Vec3::Z))
    }

    /// A B-rep with one face of tolerance `tol` holding `surface`.
    fn brep_with(surface: Surface, tol: f64) -> (Brep, FaceId) {
        let mut b = Brep::new();
        let shell = b.add_shell().unwrap();
        let f = b
            .add_face_record(Face {
                surface: Some(surface),
                tolerance: tol,
                ..Face::new(shell)
            })
            .unwrap();
        (b, f)
    }

    fn surface_of(b: &Brep, f: FaceId) -> &Surface {
        b.face(f).unwrap().surface.as_ref().unwrap()
    }

    #[test]
    fn add_face_record_caches_the_face_tolerance() {
        let mut s = plane();
        s.set_owner(Some(face_ref(1)));
        assert!(s.owner_zone_tol_3d().is_none());
        assert!(s.face_zone_tol_3d().unwrap_err().is_unported());
        let (b, f) = brep_with(s, 0.25);
        let s = surface_of(&b, f);
        assert_eq!(s.owner_zone_tol_3d(), Some(0.25));
        assert_eq!(s.face_zone_tol_3d().unwrap(), Some(0.25));
        let k = Kernel::default();
        assert_eq!(
            crate::surface::surface::p1::zone_tol_3d(&k, s).unwrap(),
            0.25
        );
    }

    #[test]
    fn unowned_surface_records_nothing() {
        let (b, f) = brep_with(plane(), 0.25);
        let s = surface_of(&b, f);
        assert_eq!(s.owner_zone_tol_3d(), None);
        assert_eq!(s.face_zone_tol_3d().unwrap(), None);
    }

    #[test]
    fn owner_changes_drop_the_cache() {
        let mut s = plane();
        s.set_owner(Some(face_ref(1)));
        let (mut b, f) = brep_with(s, 0.25);
        let s = b.face_mut(f).unwrap().surface.as_mut().unwrap();
        // the same owner keeps it
        s.set_owner(Some(face_ref(1)));
        assert_eq!(s.owner_zone_tol_3d(), Some(0.25));
        // another face drops it
        s.set_owner(Some(face_ref(2)));
        assert_eq!(s.owner_zone_tol_3d(), None);
        assert!(s.face_zone_tol_3d().unwrap_err().is_unported());
        // and so does no owner, also when the face comes back
        b.sync_face_surface_tolerance(f).unwrap();
        let s = b.face_mut(f).unwrap().surface.as_mut().unwrap();
        assert_eq!(s.owner_zone_tol_3d(), Some(0.25));
        s.set_owner(None);
        assert_eq!(s.owner_zone_tol_3d(), None);
        s.set_owner(Some(face_ref(2)));
        assert_eq!(s.owner_zone_tol_3d(), None);
    }

    #[test]
    fn direct_owner_writes_cannot_leak_the_cache() {
        let mut s = plane();
        s.set_owner(Some(face_ref(1)));
        s.set_owner_zone_tol_3d(Some(0.5));
        *s.owner_mut() = Some(face_ref(2));
        assert_eq!(s.owner_zone_tol_3d(), None);
        *s.owner_mut() = None;
        assert_eq!(s.owner_zone_tol_3d(), None);
    }

    #[test]
    fn evaluation_copy_keeps_and_clone_resets() {
        let mut s = plane();
        s.set_owner(Some(face_ref(1)));
        s.set_owner_zone_tol_3d(Some(0.5));
        let e = s.clone_for_evaluation().unwrap();
        assert_eq!(e.owner_zone_tol_3d(), Some(0.5));
        let c = s.clone();
        assert_eq!(c.owner(), None);
        assert_eq!(c.owner_zone_tol_3d(), None);
        let kept = s.clone_keeping_owner();
        assert_eq!(kept.owner_zone_tol_3d(), Some(0.5));
    }

    #[test]
    fn owned_offset_base_reaches_the_cache() {
        let k = Kernel::default();
        let mut off = Surface::from(OffsetSurface::new(&k, 1.0, plane(), true, 0).unwrap());
        off.set_owner(Some(face_ref(1)));
        let base = |s: &Surface| match s.kind() {
            SurfaceKind::OffsetSurface(o) => o.base_surface().owner_zone_tol_3d(),
            _ => panic!("not an offset"),
        };
        assert_eq!(base(&off), None);
        off.set_owner_zone_tol_3d(Some(0.125));
        assert_eq!(off.owner_zone_tol_3d(), Some(0.125));
        assert_eq!(base(&off), Some(0.125));
        off.set_owner(None);
        assert_eq!(base(&off), None);
    }

    /// The offset paths #307 rewires through the exact snapshot helpers: an owned base
    /// keeps the cached face tolerance in an evaluation copy, and a shared base (the same
    /// object upstream) keeps its own face's tolerance in `OffsetSurface::copy`.
    #[test]
    fn offset_snapshots_keep_the_cache() {
        let k = Kernel::default();
        let base = |s: &Surface| match s.kind() {
            SurfaceKind::OffsetSurface(o) => o.base_surface().owner_zone_tol_3d(),
            _ => panic!("not an offset"),
        };
        let mut owned = Surface::from(OffsetSurface::new(&k, 1.0, plane(), true, 0).unwrap());
        owned.set_owner(Some(face_ref(1)));
        owned.set_owner_zone_tol_3d(Some(0.125));
        let e = owned.clone_for_evaluation().unwrap();
        assert_eq!(e.owner_zone_tol_3d(), Some(0.125));
        assert_eq!(base(&e), Some(0.125));

        let mut shared_base = plane();
        shared_base.set_owner(Some(face_ref(2)));
        shared_base.set_owner_zone_tol_3d(Some(0.75));
        let shared = OffsetSurface::new(&k, 1.0, shared_base, false, 0).unwrap();
        let c = shared.copy(&k).unwrap();
        assert_eq!(c.base_surface().owner_zone_tol_3d(), Some(0.75));
        let e = Surface::from(shared).clone_for_evaluation().unwrap();
        assert_eq!(base(&e), Some(0.75));
    }

    #[test]
    fn face_set_tolerance_updates_the_cache() {
        let mut s = plane();
        s.set_owner(Some(face_ref(1)));
        let (mut b, f) = brep_with(s, 0.25);
        crate::topology::face::p3::set_tolerance(&mut b, f, 0.5, true, false).unwrap();
        assert_eq!(surface_of(&b, f).owner_zone_tol_3d(), Some(0.5));
        // only if larger: unchanged
        crate::topology::face::p3::set_tolerance(&mut b, f, 0.1, true, false).unwrap();
        assert_eq!(surface_of(&b, f).owner_zone_tol_3d(), Some(0.5));
        crate::topology::face::p3::set_tolerance(&mut b, f, 0.1, false, false).unwrap();
        assert_eq!(surface_of(&b, f).owner_zone_tol_3d(), Some(0.1));
    }

    #[test]
    fn rescue_surface_owner_restores_the_cache() {
        let mut s = plane();
        s.set_owner(Some(face_ref(1)));
        s.set_owner_zone_tol_3d(Some(0.5));
        let rescue = crate::topology::face::p2::RescueSurfaceOwner::new(&s);
        s.set_owner(None);
        assert_eq!(s.owner_zone_tol_3d(), None);
        rescue.restore(&mut s);
        assert_eq!(s.owner_zone_tol_3d(), Some(0.5));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
