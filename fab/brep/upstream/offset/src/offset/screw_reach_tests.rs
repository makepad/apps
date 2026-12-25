
    use super::*;

    #[test]
    fn sections_on_a_tilted_axis_keep_their_common_meridian() {
        let origin = Vec3::new(0.0, -1.7537542377575964e-15, 153.5840812163513);
        let axis = Vec3::new(0.0, -1.1418854244972904e-17, 1.0);
        let first = [
            Vec3::new(0.0, 10.125, 154.75),
            Vec3::new(0.0, 8.646835306586812, 153.8965812163513),
        ];
        let second = [
            Vec3::new(0.0, 8.646835306586812, 153.2715812163513),
            Vec3::new(0.0, 10.125, 152.4181624327026),
        ];
        let (radial, [unit, _]) =
            screw_meridian(origin, axis, &[first[0], first[1], second[0], second[1]]).unwrap();
        assert_eq!(radial, axis.cross(Vec3::X));
        let orthogonality = dot(boxed(axis.to_array()), unit);
        assert!(orthogonality.lo <= 0.0 && orthogonality.hi >= 0.0);

        let [a, b] = second;
        let outside = Vec3::new(1.0e-18, b.y, b.z);
        assert!(screw_meridian(origin, axis, &[first[0], first[1], a, outside]).is_none());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
