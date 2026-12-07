
    use super::*;
    use crate::nurbs::math::{CPoint, NOW};
    use crate::nurbs::srf_basic::Surface as NlSurface;

    fn plane_bss() -> BSplineSurface {
        let net = (0..2)
            .map(|i| {
                (0..2)
                    .map(|j| CPoint::new(f64::from(i), f64::from(j), 0.0, NOW))
                    .collect()
            })
            .collect();
        let s = NlSurface::new(
            net,
            1,
            1,
            vec![0.0, 0.0, 1.0, 1.0],
            vec![0.0, 0.0, 1.0, 1.0],
        )
        .expect("surface");
        BSplineSurface::from_nurb(s, false)
    }

    fn cache(driver: Option<SurfaceTessDriver>) -> TessSrfCache {
        TessSrfCache::new(
            ObjectKey(1),
            Surface::from(plane_bss()),
            None,
            driver,
            SurfaceCacheOptions {
                chord_height_tolerance: 0.01,
                ang_tol_rad: 0.3,
                ..SurfaceCacheOptions::default()
            },
        )
    }

    #[test]
    fn constructor_and_types() {
        let c = cache(Some(SurfaceTessDriver::default()));
        assert_eq!(c.type_code(), TYPE);
        assert_eq!(c.type_string(), "SmTessSrfCache_TYPE");
        assert!(c.is_kind_of(TYPE) && c.is_kind_of(trim::TYPE));
        assert!(!c.is_kind_of(SURFACE_TESS_DRIVER_TYPE));
        assert_eq!(c.face(), ObjectKey(1));
        assert!(c.ts_poly_brep().is_none());
        assert_eq!(c.base().options().min_side_length_ratio_uv, 0.001);
        assert!(c.base().point_test_enabled);
    }

    #[test]
    fn drivers() {
        let d = SurfaceTessDriver::default();
        assert_eq!(d.type_code(), SURFACE_TESS_DRIVER_TYPE);
        assert_eq!(d.options.ang_tol_deg, 25.0);
        assert_eq!(d.view_vector(), None);
        let v = SurfaceTessDriver::view_based(
            Vec3::new(0.0, 0.0, 1.0),
            ViewBasedTessDriverOptions::default(),
        );
        assert_eq!(v.type_code(), VIEW_BASED_TESS_DRIVER_TYPE);
        assert_eq!(v.options.ang_tol_deg, 20.0);
        assert_eq!(v.silhouette_angle_tolerance(), Some(5.0));
        assert_eq!(v.silhouette_chord_height(), Some(0.0));
    }

    #[test]
    fn attributes_copy() {
        let a = poly_to_euvu_attribute(9, Behavior::Copy);
        let c = a.make_copy();
        assert_eq!(c.attribute_id(), 9);
        assert_eq!(c.value(), a.value());
        assert_eq!(c.type_code(), a.type_code());
        let b = poly_edge_to_vertex_use_attribute(4, Behavior::Reference);
        assert_eq!(b.make_copy().behavior(), Behavior::Reference);
    }

    #[test]
    fn flat_plane_builds_one_node() {
        let k = Kernel::default();
        let mut c = cache(Some(SurfaceTessDriver::default()));
        c.build_tree(&k).unwrap();
        let tree = c.base().tree().unwrap();
        assert!(!tree.nodes().is_empty());
        // without poly B-rep the tree is built and the containment state restored
        assert_eq!(
            c.base().face_containment_done,
            crate::surface::surface_cache::p1::FaceContainment::NotDone
        );
    }

    #[test]
    fn implant_without_poly_brep_is_null_pointer() {
        let k = Kernel::default();
        let mut c = cache(Some(SurfaceTessDriver::default()));
        let e = c
            .implant_uv_segment(&k, PolyEdgeId::from_index(0))
            .unwrap_err();
        assert_eq!(e.query_failure(), Some(&QueryFailure::NoPolyBrep), "{e}");
        assert_eq!(e.sm_status(), Some(crate::error::SM_ERR_NULL_POINTER));
    }

    /// A poly B-rep without a face, handed in by the caller, is named at the tree build.
    #[test]
    fn a_poly_brep_without_a_face_is_the_callers_and_named() {
        let k = Kernel::default();
        let mut c = TessSrfCache::new(
            ObjectKey(1),
            Surface::from(plane_bss()),
            Some(PolyBrep::new(&k, 1e-6)),
            Some(SurfaceTessDriver::default()),
            SurfaceCacheOptions {
                chord_height_tolerance: 0.01,
                ang_tol_rad: 0.3,
                ..SurfaceCacheOptions::default()
            },
        );
        let e = c.build_tree(&k).unwrap_err();
        assert_eq!(
            e.query_failure(),
            Some(&QueryFailure::PolyBrepWithoutFace),
            "{e}"
        );
        assert_eq!(e.sm_status(), Some(crate::error::SM_ERR_NULL_POINTER));
        assert_eq!(e.kind(), crate::error::ErrorKind::InvalidInput);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
