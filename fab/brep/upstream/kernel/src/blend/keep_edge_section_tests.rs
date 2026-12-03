
    use super::*;

    #[test]
    fn a_square_wall_gives_the_closed_form_section() {
        // A square wall of height 1 on a floor, radius 2: c = sqrt(4 - 1) = sqrt(3).
        let s = round_section(1.0, 0.0, 1.0, 2.0).unwrap();
        assert!((s.c - 3f64.sqrt()).abs() < 1e-12);
        assert!((s.cx - 3f64.sqrt()).abs() < 1e-12);
        assert!((s.theta - det::atan2(3f64.sqrt(), 1.0)).abs() < 1e-12);
        assert!(arc_clears_wall(&s, 0.0, 1.0, 2.0, 1e-9));
        assert!(round_section(5.0, 0.0, 1.0, 2.0).is_none());
    }

    #[test]
    fn the_wall_is_concave_only_when_it_rises_off_the_floor() {
        let (f, nf) = ([1.0, 0.0, 0.0], [0.0, 0.0, 1.0]);
        assert_eq!(
            wall_frame(f, [0.0, 0.0, 1.0], nf, [1.0, 0.0, 0.0]),
            Some((0.0, 1.0))
        );
        assert_eq!(wall_frame(f, [0.0, 0.0, -1.0], nf, [1.0, 0.0, 0.0]), None);
    }

    #[test]
    fn ends_are_classified_by_their_normal() {
        let (nf, along) = ([0.0, 0.0, 1.0], [0.0, 1.0, 0.0]);
        assert_eq!(plane_end([0.0, 1.0, 0.0], nf, along), EndKind::Square);
        assert_eq!(plane_end([1.0, 0.0, 0.0], nf, along), EndKind::Upright);
        assert_eq!(plane_end([0.0, 0.6, 0.8], nf, along), EndKind::Tilted);
        assert!(cylinder_is_upright([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], nf));
        assert!(!cylinder_is_upright([1.0, 0.0, 0.0], [0.0, 0.0, 1.0], nf));
    }

    #[test]
    fn the_prism_span_widens_past_each_end() {
        let (a, b) = ([0.0; 3], [0.0, 10.0, 0.0]);
        let (f, nf, along) = ([1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, 1.0, 0.0]);
        // f x nf = -y, so the span runs from the far end back.
        let (lo, hi) = prism_span(a, b, f, nf, along, 2.0, 3.0);
        assert!((lo - -13.0).abs() < 1e-12 && (hi - 2.0).abs() < 1e-12);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
