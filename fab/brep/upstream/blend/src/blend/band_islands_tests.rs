
    use super::{band_width, probe_step, radius_of_chord};

    /// A twentieth of the depth, clear of the far face's zone where that is too little, and
    /// never past the middle.
    #[test]
    fn a_shallow_islands_probe_stands_clear_of_its_far_face() {
        let zone = 0.01;
        for (depth, step) in [(4.0, 0.2), (0.2, 0.02), (0.1, 0.02), (0.03, 0.015)] {
            assert!((probe_step(depth, zone) - step).abs() < 1e-12, "{depth}");
        }
    }

    #[test]
    fn a_square_edges_band_is_its_radius_wide() {
        let w = band_width(3.0, std::f64::consts::FRAC_PI_2);
        assert!((w - 3.0).abs() < 1e-12, "{w}");
    }

    /// A chord across rails `d` from an edge, whose faces meet at `pi - wedge` inside the part, is
    /// `2 d cos(wedge / 2)` wide (the triangle's base): its round's band is `d` wide.
    #[test]
    fn a_chords_round_has_its_rails_at_the_chords_ends() {
        for degrees in [30.0_f64, 60.0, 90.0, 120.0, 150.0] {
            let wedge = degrees.to_radians();
            let d = 3.0;
            let chord = 2.0 * d * crate::math::det::cos(wedge / 2.0);
            let w = band_width(radius_of_chord(chord, wedge), wedge);
            assert!((w - d).abs() < 1e-12, "{degrees}: {w}");
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
