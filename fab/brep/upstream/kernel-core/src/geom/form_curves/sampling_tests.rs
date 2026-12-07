
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn a_cubic_with_midpoint_on_the_chord_still_splits_to_resolve_both_lobes() {
        let knots = [0., 0., 0., 0., 1., 1., 1., 1.];
        let controls = [
            [0., 0., 0., 1.],
            [0., 10., 0., 1.],
            [1., -10., 0., 1.],
            [1., 0., 0., 1.],
        ];
        let path = chord_samples(3, &knots, &controls, [0., 1.], 0.001, 2048).unwrap();
        assert!(path.len() > 9);
        assert!(path.iter().any(|p| p.y > 2.5) && path.iter().any(|p| p.y < -2.5));
        assert!(chord_samples(3, &knots, &controls, [0., 1.], 0.001, 9).is_none());
    }

    #[test]
    fn rational_line_samples_respect_trim_and_direction() {
        let knots = [0., 0., 1., 1.];
        let controls = [[0., 0., 0., 1.], [2., 0., 0., 2.]];
        let path = chord_samples(1, &knots, &controls, [0.75, 0.25], 0.001, 9).unwrap();
        assert_eq!(path.len(), 9);
        assert!((path.first().unwrap().x - 6.0 / 7.0).abs() < 1e-14);
        assert!((path.last().unwrap().x - 0.4).abs() < 1e-14);
        assert!(path.windows(2).all(|p| matches!(p, [a, b] if a.x > b.x)));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
