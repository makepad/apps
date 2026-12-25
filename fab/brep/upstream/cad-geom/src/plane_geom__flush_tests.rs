
    use super::*;

    #[test]
    fn oriented_face_matching_preserves_alignment_and_height_boundaries() {
        let plane = Plane {
            origin: Vec3::new(3.0, 5.0, 7.0),
            x: Vec3::X,
            y: Vec3::Y,
        };
        // In-plane displacement is irrelevant; the height bound is inclusive.
        assert!(plane.matches_oriented_face(Vec3::new(100.0, -20.0, 7.25), Vec3::Z, 0.5, 0.25));
        assert!(plane.matches_oriented_face(Vec3::new(100.0, -20.0, 6.75), Vec3::Z, 0.5, 0.25));
        assert!(!plane.matches_oriented_face(Vec3::new(3.0, 5.0, 7.5), Vec3::Z, 0.5, 0.25));
        assert!(!plane.matches_oriented_face(plane.origin, -Vec3::Z, 0.5, 0.25));
        // The alignment bound is strict, even at exact equality.
        assert!(!plane.matches_oriented_face(plane.origin, Vec3::Z, 1.0, 0.25));
        assert!(!plane.matches_oriented_face(plane.origin, Vec3::X, 0.0, 0.25));
    }

    const DOWN: Vec3 = Vec3::new(0.0, 0.0, -1.0);

    /// The square 0..10 × 0..10 at height `z`, by its corners, facing `normal`.
    fn square(z: f64, normal: Vec3) -> FlatOutline {
        let points = [(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 10.0)]
            .map(|(x, y)| Vec3::new(x, y, z))
            .to_vec();
        FlatOutline {
            normal,
            points,
            circles: Vec::new(),
        }
    }

    /// A disc of radius `r` about `(x, 0, z)`, facing `normal`: no points, one circle.
    fn disc(x: f64, z: f64, r: f64, normal: Vec3) -> FlatOutline {
        let centre = Vec3::new(x, 0.0, z);
        FlatOutline {
            normal,
            points: Vec::new(),
            circles: vec![(centre, centre + Vec3::new(0.0, r, 0.0))],
        }
    }

    /// A bottom face 1.5 above a top face it overlaps (moved on by 3 sideways): the gap is 1.5
    /// along the top face's normal; below the plane it is negative, and the move goes up.
    #[test]
    fn a_facing_overlapping_face_is_its_height_above_the_plane() {
        let top = square(10.0, Vec3::Z).flush_target().expect("target");
        let gap = flush_gap(&square(11.5, DOWN), Vec3::new(3.0, 0.0, 0.0), &top, 2e-4);
        assert_eq!(gap, Some((1.5, Vec3::Z)));
        assert_eq!(
            flush_gap(&square(9.0, DOWN), Vec3::ZERO, &top, 2e-4).map(|f| f.0),
            Some(-1.0)
        );
    }

    /// Facing the same way, tilted past the tolerance, side by side with no overlap, or with a
    /// zero normal: no snap.
    #[test]
    fn faces_that_do_not_face_or_overlap_do_not_snap() {
        let top = square(10.0, Vec3::Z).flush_target().expect("target");
        assert!(flush_gap(&square(12.0, Vec3::Z), Vec3::ZERO, &top, 2e-4).is_none());
        let tilted = square(12.0, Vec3::new(0.1, 0.0, -1.0));
        assert!(flush_gap(&tilted, Vec3::ZERO, &top, 2e-4).is_none());
        assert!(flush_gap(&square(12.0, DOWN), Vec3::new(20.0, 0.0, 0.0), &top, 2e-4).is_none());
        assert!(flush_gap(&square(12.0, Vec3::ZERO), Vec3::ZERO, &top, 2e-4).is_none());
        assert_eq!(FlatOutline::default().flush_target(), None);
    }

    /// Two discs, off centre from each other: a disc has no outline points, only its rim, so
    /// they meet as long as their rims overlap (6 apart with radii 5 and 4), and not when they
    /// are apart (12 apart).
    #[test]
    fn off_centre_discs_meet_by_their_rims() {
        let base = disc(0.0, 10.0, 5.0, Vec3::Z)
            .flush_target()
            .expect("target");
        assert_eq!(
            flush_gap(&disc(6.0, 10.5, 4.0, DOWN), Vec3::ZERO, &base, 2e-4),
            Some((0.5, Vec3::Z))
        );
        assert!(flush_gap(&disc(12.0, 10.5, 4.0, DOWN), Vec3::ZERO, &base, 2e-4).is_none());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
