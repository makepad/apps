
    use std::cell::Cell;

    use super::*;

    const DOWN: Vec3 = Vec3 {
        x: 0.0,
        y: 0.0,
        z: -1.0,
    };

    fn above() -> Vec3 {
        Vec3::new(0.0, 0.0, 100.0)
    }

    /// A 28.5 mm panel in front of a body whose slack is 66 mm (#37946): its back is hidden by a
    /// flat face, whichever way the plane faces, and counts as on a face not known to be flat.
    #[test]
    fn a_flat_cover_hides_what_is_within_the_slack_behind_it() {
        let back = Vec3::new(0.0, 0.0, -28.5);
        for normal in [Vec3::Z, DOWN] {
            let flat = Cover::new(above(), DOWN, 100.0, || {
                Plane::from_normal(Vec3::ZERO, normal)
            });
            assert!(flat.hides(back, 66.0), "{normal:?}");
            assert!(flat.hides(Vec3::new(0.0, 0.0, -70.0), 66.0), "{normal:?}");
            assert!(!flat.hides(Vec3::new(3.0, 0.0, 0.0), 66.0), "{normal:?}");
            assert!(!flat.hides(Vec3::new(0.0, 0.0, 5.0), 66.0), "{normal:?}");
        }
        let curved = Cover::new(above(), DOWN, 100.0, || None);
        assert!(!curved.hides(back, 66.0));
        assert!(curved.hides(Vec3::new(0.0, 0.0, -70.0), 66.0));
    }

    /// A face seen steeply: its far edge lies 3 mm deeper than the point the ray meets, and is
    /// not hidden, while a point as deep but under the face is.
    #[test]
    fn a_point_on_the_plane_of_a_sloped_cover_is_not_hidden() {
        // Falls 1 for every 1 along x, so z = −x on it.
        let sloped = Cover::new(above(), DOWN, 100.0, || {
            Plane::from_normal(Vec3::ZERO, Vec3::new(1.0, 0.0, 1.0))
        });
        assert!(!sloped.hides(Vec3::new(3.0, 0.0, -3.0), 10.0));
        assert!(sloped.hides(Vec3::new(0.0, 0.0, -3.0), 10.0));
    }

    /// The plane can be slow to find, so it is asked once, and only for a point it decides.
    #[test]
    fn the_plane_is_asked_once_and_only_within_the_slack() {
        let asked = Cell::new(0);
        let cover = Cover::new(above(), DOWN, 100.0, || {
            asked.set(asked.get() + 1);
            Plane::from_normal(Vec3::ZERO, Vec3::Z)
        });
        assert!(!cover.hides(Vec3::new(0.0, 0.0, 1.0), 2.0));
        assert!(cover.hides(Vec3::new(0.0, 0.0, -9.0), 2.0));
        assert_eq!(asked.get(), 0);
        assert!(cover.hides(Vec3::new(0.0, 0.0, -1.0), 2.0));
        assert!(cover.hides(Vec3::new(1.0, 0.0, -1.0), 2.0));
        assert_eq!(asked.get(), 1);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
