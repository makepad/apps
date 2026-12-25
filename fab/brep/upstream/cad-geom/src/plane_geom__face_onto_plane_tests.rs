
    use super::*;

    /// `p` turned by `angle` about the unit `axis` through `origin` (Rodrigues).
    fn turned(p: Vec3, origin: Vec3, axis: Vec3, angle: f64) -> Vec3 {
        let v = p - origin;
        let (s, c) = crate::det::sin_cos(angle);
        origin + v * c + axis.cross(v) * s + axis * (axis.dot(v) * (1.0 - c))
    }

    fn target(origin: Vec3, normal: Vec3) -> Plane {
        Plane::from_normal(origin, normal).expect("plane")
    }

    /// A parallel target, facing either way, is a plain offset along the face's normal.
    #[test]
    fn a_parallel_target_is_an_offset() {
        let at = Vec3::new(5.0, 5.0, 10.0);
        for n in [Vec3::Z, -Vec3::Z] {
            let t = target(Vec3::new(0.0, 0.0, 15.0), n);
            assert_eq!(
                face_onto_plane(at, Vec3::Z, &t),
                Some(FaceOntoPlane::Offset(5.0))
            );
        }
    }

    /// A target at 45°: the face turns a quarter of a half turn, whichever way the target's
    /// normal points, and three points of the face land on the target plane.
    #[test]
    fn a_tilted_target_turns_the_face_onto_it() {
        let at = Vec3::new(5.0, 5.0, 15.0);
        for n in [
            Vec3::new(1.0, 0.0, 1.0),
            Vec3::new(-1.0, 0.0, -1.0),
            Vec3::new(-1.0, 0.0, 1.0),
        ] {
            let t = target(Vec3::new(0.0, 0.0, 15.0), n);
            let Some(FaceOntoPlane::Turn {
                origin,
                axis,
                angle,
                translate,
            }) = face_onto_plane(at, Vec3::Z, &t)
            else {
                panic!("a turn for {n:?}");
            };
            assert!(
                (angle - std::f64::consts::FRAC_PI_4).abs() < 1e-12,
                "{angle}"
            );
            let moved_normal = turned(Vec3::Z, Vec3::ZERO, axis, angle);
            assert!(
                moved_normal.dot(Vec3::Z) > 0.0,
                "still faces up: {moved_normal:?}"
            );
            for p in [at, Vec3::new(0.0, 0.0, 15.0), Vec3::new(10.0, 10.0, 15.0)] {
                let q = turned(p, origin, axis, angle) + translate;
                assert!(t.height(q).abs() < 1e-9, "{p:?} lands at {q:?}");
            }
        }
    }

    /// A zero normal has no motion.
    #[test]
    fn a_zero_normal_has_no_motion() {
        let t = target(Vec3::ZERO, Vec3::Z);
        assert_eq!(face_onto_plane(Vec3::ZERO, Vec3::ZERO, &t), None);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
