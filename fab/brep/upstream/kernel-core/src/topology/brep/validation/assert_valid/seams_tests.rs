
    use super::*;
    use crate::math::Vec3;
    use crate::primitive::api_primitives::create_box;
    use crate::topology::{vertex, vertexuse};

    #[test]
    fn vertex_face_gap_is_not_the_ideal_corner_displacement() {
        let mut k = Kernel::default();
        let mut b = create_box(&mut k, Vec3::ZERO, 1.0, 2.0, 3.0).unwrap();
        let v = b
            .vertex_list()
            .iter()
            .copied()
            .find(|&v| b.vertex(v).unwrap().point == Vec3::ZERO)
            .unwrap();
        // Prepare trim caches before changing the recorded vertex point.
        vertex::corner::is_on_face_corner(&k, &mut b, v).unwrap();
        let offset = 1.3e-5;
        let radius = 2.1e-5;
        b.vertex_mut(v).unwrap().point = Vec3::new(offset, offset, offset);
        b.vertex_mut(v).unwrap().tolerance = radius;
        for vu in vertex::vertexuses(&b, v).unwrap() {
            vertexuse::init_vertex_face_gap(&mut b, vu).unwrap();
        }
        let (_, corner) = vertex::corner::is_on_face_corner(&k, &mut b, v).unwrap();
        assert!(corner.found_point);
        assert!(corner.best_point.distance(b.vertex(v).unwrap().point) > radius);
        // The ideal intersection is outside the ball, but (1e-5, 1e-5, 1e-5)
        // is inside it and inside all three face bands. Report actual face gaps;
        // the independent whole-body tolerance checks retain their own bounds.
        let band = b.tolerance();
        let witness = Vec3::new(band, band, band);
        assert!(witness.distance(b.vertex(v).unwrap().point) < radius);
        assert!(corner.best_point.distance(Vec3::ZERO) < 1e-12);
        let (passed, gap) = assert_test_vertex1(&mut k, &mut b, v).unwrap();
        assert!(passed, "face gap {gap}");
        assert!((gap - offset).abs() < 1e-12, "face gap {gap}");
        assert_eq!(b.vertex(v).unwrap().tolerance, radius);
    }

    #[test]
    fn certified_vertex1_checks_each_vertexuse_own_cached_gap() {
        let mut k = Kernel::default();
        let mut b = create_box(&mut k, Vec3::ZERO, 10.0, 10.0, 10.0).unwrap();
        let v = b.vertex_list()[0];
        let vus = vertex::vertexuses(&b, v).unwrap();
        let vu_bad = vus[0];
        let f_shared = b
            .faceuse(vertexuse::faceuse(&b, vu_bad).unwrap().unwrap())
            .unwrap()
            .face
            .unwrap();
        let vu_good = vus
            .iter()
            .copied()
            .find(|&vu| {
                vu != vu_bad
                    && vertexuse::faceuse(&b, vu)
                        .unwrap()
                        .and_then(|fu| b.faceuse(fu).unwrap().face)
                        == Some(f_shared)
            })
            .unwrap();
        // Both vu_bad (visited first) and vu_good lie on (v, f_shared). Certify vu_good
        // valid, then seed vu_bad with a bad cached face gap: assert_test_vertex1_certified
        // must inspect vu_bad's own cached gap (never skipping via vu_good's certificate)
        // and match assert_test_vertex1 bit-for-bit.
        let mut net_gaps = super::super::NetGapCache::default();
        let tol = vertex1_tolerance(&k, &b, v).unwrap();
        assert!(super::super::brep::try_certify_vertex_face_gap(
            &k,
            &b,
            f_shared,
            v,
            vu_good,
            None,
            tol,
            &mut net_gaps
        )
        .unwrap()
        .is_some());
        b.vertexuse_mut(vu_bad).unwrap().vertex_face_gap.vertexuse = Some(vu_bad);
        b.vertexuse_mut(vu_bad).unwrap().vertex_face_gap.gap_3d = tol * 100.0;
        let mut b_ref = b.clone_standing_for_self().unwrap();
        let (cert_ok, cert_gap) =
            assert_test_vertex1_certified(&mut k, &mut b, v, &mut net_gaps).unwrap();
        let (ref_ok, ref_gap) = assert_test_vertex1(&mut k, &mut b_ref, v).unwrap();
        assert!(!cert_ok);
        assert_eq!(cert_ok, ref_ok);
        assert_eq!(cert_gap.to_bits(), ref_gap.to_bits());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
