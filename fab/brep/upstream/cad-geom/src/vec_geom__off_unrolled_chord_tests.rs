
    use super::*;

    /// A helix is straight on the unrolled cylinder; a point 1e-4 rad off it on a cylinder of
    /// radius 150 lies about 0.015 mm off the line (less by the line's slant).
    #[test]
    fn a_helix_is_straight_and_a_point_off_it_is_measured_in_mm() {
        let helix: Vec<Vec2> = (0..=16)
            .map(|i| Vec2::new(10.0 + 9.0 * f64::from(i), 0.038 * f64::from(i)))
            .collect();
        assert!(off_unrolled_chord(&helix, 150.0).unwrap() < 1e-9);
        let mut bent = helix.clone();
        bent[8].y += 1e-4;
        let off = off_unrolled_chord(&bent, 150.0).unwrap();
        assert!(
            (off - 0.015 * 144.0 / det::hypot(144.0, 0.608 * 150.0)).abs() < 1e-6,
            "{off}"
        );
        assert!(off_unrolled_chord(&helix[..1], 150.0).is_none());
        assert!(off_unrolled_chord(&[helix[0], helix[0]], 150.0).is_none());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
