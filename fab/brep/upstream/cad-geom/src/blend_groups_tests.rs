
    use super::*;

    fn cube(x: f64, y: f64, z: f64, size: f64) -> Aabb3 {
        Aabb3 {
            min: Vec3::new(x, y, z),
            max: Vec3::new(x + size, y + size, z + size),
        }
    }

    /// The plate's top, unchanged, and two copies' rounds (two faces each), each about its own
    /// pick: kept apart. The same two copies' faces meeting (the second copy's round grown into
    /// the first's): not kept.
    #[test]
    fn blends_about_their_own_picks_are_apart_and_meeting_ones_are_not() {
        let tol = 1e-6;
        let top = Aabb3 {
            min: Vec3::new(0.0, 0.0, 10.0),
            max: Vec3::new(60.0, 20.0, 10.0),
        };
        let old = [top];
        let copies = vec![
            vec![Vec3::new(11.0, 10.0, 10.0)],
            vec![Vec3::new(23.0, 10.0, 10.0)],
        ];
        let apart = [
            top,
            cube(10.0, 9.0, 9.0, 2.0),
            cube(10.5, 9.5, 9.0, 1.0),
            cube(22.0, 9.0, 9.0, 2.0),
        ];
        assert!(blends_kept_apart(&old, &apart, &copies, tol));
        let meeting = [
            top,
            cube(10.0, 9.0, 9.0, 2.0),
            cube(11.5, 9.0, 9.0, 11.0),
            cube(22.0, 9.0, 9.0, 2.0),
        ];
        assert!(!blends_kept_apart(&old, &meeting, &copies, tol));
    }

    /// A face whose box moved by less than the tolerance is one the blends left alone; moved by
    /// more, it is a change, and one near no copy's picks keeps the one-by-one path.
    #[test]
    fn a_box_within_the_tolerance_is_unchanged_and_an_unexplained_change_is_not_kept() {
        let tol = 1e-6;
        let wall = cube(100.0, 0.0, 0.0, 5.0);
        let copies = vec![vec![Vec3::new(1.0, 1.0, 1.0)]];
        let round = cube(0.0, 0.0, 0.0, 2.0);
        let nudged = cube(100.0 + 0.5e-6, 0.0, 0.0, 5.0);
        assert!(blends_kept_apart(&[wall], &[nudged, round], &copies, tol));
        let moved = cube(100.1, 0.0, 0.0, 5.0);
        assert!(!blends_kept_apart(&[wall], &[moved, round], &copies, tol));
    }

    /// No face changed (nothing to judge) is kept; a change with no copies is not.
    #[test]
    fn nothing_changed_is_kept() {
        let wall = cube(0.0, 0.0, 0.0, 5.0);
        assert!(blends_kept_apart(&[wall], &[wall], &[], 1e-6));
        assert!(!blends_kept_apart(&[], &[wall], &[], 1e-6));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
