
    use super::*;
    use crate::math::Vec3;

    #[test]
    fn support_joins_keep_a_level_admissible_for_the_whole_class() {
        let frame = Frame {
            axes: [Vec3::X, Vec3::Y, Vec3::Z].map(|axis| super::super::Axis::new(axis).unwrap()),
        };
        let mut faces = [(0, 0.0), (1, 0.75), (2, 1.5), (3, 3.0)].map(|(i, level)| Support {
            face: FaceId::from_index(i),
            axis: 0,
            level,
            allowed: frame.level_window(0, Ivl::from(level), 1.0).unwrap(),
            parent: usize::try_from(i).unwrap(),
        });
        assert_eq!(link(&mut faces, 1, 2), Some(true));
        assert_eq!(link(&mut faces, 0, 1), Some(true));
        let allowed = faces[0].allowed;
        assert!(allowed.lo > 0.0 && allowed.lo < 0.75 && 0.75 < allowed.hi);
        assert!(allowed.hi <= 1.0);
        assert_eq!(link(&mut faces, 1, 3), Some(false));
        assert_eq!(faces[0].allowed, allowed);
        assert_eq!(representative(&faces, 2), Some(0));
        assert_eq!(representative(&faces, 3), Some(3));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
