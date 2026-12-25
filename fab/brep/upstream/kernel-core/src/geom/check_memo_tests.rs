
    use super::*;
    use crate::math::Vec3;

    #[test]
    fn flat_parts_and_stars_match_uncached_digests_bit_for_bit() {
        let mut k = Kernel::default();
        let box_b =
            crate::primitive::api_primitives::create_box(&mut k, Vec3::ZERO, 10.0, 10.0, 10.0)
                .unwrap();
        let cyl_b = crate::primitive::api_primitives::create_cylinder(
            &mut k,
            Vec3::new(5.0, 5.0, -2.0),
            2.0,
            14.0,
        )
        .unwrap();
        let box_b2 =
            crate::primitive::api_primitives::create_box(&mut k, Vec3::ZERO, 10.0, 10.0, 10.0)
                .unwrap();
        let cyl_b2 = crate::primitive::api_primitives::create_cylinder(
            &mut k,
            Vec3::new(5.0, 5.0, -2.0),
            2.0,
            14.0,
        )
        .unwrap();
        let mut drilled =
            crate::boolean::api_brep::boolean_difference(&mut k, box_b2, cyl_b2).unwrap();
        let sphere_b =
            crate::primitive::api_primitives::create_sphere(&mut k, Vec3::ZERO, 5.0).unwrap();

        let base_salt = salt(&k, false).unwrap();
        for body in [&box_b, &cyl_b, &sphere_b, &drilled] {
            let bsalt = body_salt(body, base_salt);
            let cached = Parts::of(body);
            let uncached = Parts::default();
            let mut scratch1 = Vec::new();
            let mut scratch2 = Vec::new();
            for &f in body.face_list() {
                let d1 = face_digest_with(body, f, bsalt, &cached, &mut scratch1).unwrap();
                let d2 = face_digest_with(body, f, bsalt, &uncached, &mut scratch2).unwrap();
                assert_eq!(d1.geometry, d2.geometry, "face geometry digest mismatch");
                assert_eq!(
                    d1.tolerances, d2.tolerances,
                    "face tolerances digest mismatch"
                );
            }
            for &e in body.edge_list() {
                assert_eq!(
                    edge_digest(body, e, bsalt, &cached),
                    edge_digest(body, e, bsalt, &uncached),
                    "edge digest mismatch"
                );
            }
            let mut r1 = Ring::default();
            let mut r2 = Ring::default();
            for &v in body.vertex_list() {
                assert_eq!(
                    vertex_digest_with(body, v, bsalt, &cached, &mut r1),
                    vertex_digest_with(body, v, bsalt, &uncached, &mut r2),
                    "vertex digest mismatch"
                );
            }
        }

        // Verify begin/end/clean queries and clean_faces_before_check round-trip cleanly.
        let s1 = Stars::of(&drilled, base_salt, 2, |_| true);
        let expected_counts = [
            drilled.face_list().len(),
            drilled.edge_list().len(),
            drilled.vertex_list().len(),
        ];
        begin(&k, s1);
        assert_eq!(k.check_memo.borrow().last_clean(), [0, 0, 0]);
        end(&k, true, None);

        let before = clean_faces_before_check(&k, &drilled, drilled.face_list(), 2, false);
        assert_eq!(before.len(), expected_counts[0]);

        let s2 = Stars::of(&drilled, base_salt, 2, |_| true);
        begin(&k, s2);
        assert_eq!(k.check_memo.borrow().last_clean(), expected_counts);
        for &f in drilled.face_list() {
            assert!(face_clean(&k, f));
            assert!(face_tolerances_clean(&k, f));
            for &l in &drilled.face(f).unwrap().loops {
                assert!(loop_clean(&k, l));
            }
        }
        for &e in drilled.edge_list() {
            assert!(edge_clean(&k, e));
        }
        for &v in drilled.vertex_list() {
            assert!(vertex_clean(&k, v));
        }
        end(&k, true, None);
        let _ = &mut drilled;
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
