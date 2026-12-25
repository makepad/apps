
    use super::{square_to_their_translation, translates};

    fn row(points: &[[f64; 3]], w: &[f64]) -> Vec<[f64; 4]> {
        points
            .iter()
            .zip(w)
            .map(|(p, &w)| [p[0] * w, p[1] * w, p[2] * w, w])
            .collect()
    }

    #[test]
    fn rows_moved_by_one_vector_are_translates() {
        let a = row(
            &[[0.0, 0.0, 0.0], [1.0, 0.5, 0.0], [2.0, 2.0, 0.25]],
            &[1.0, 1.0, 1.0],
        );
        let b = row(
            &[[0.0, 0.0, 3.0], [1.0, 0.5, 3.0], [2.0, 2.0, 3.25]],
            &[1.0, 1.0, 1.0],
        );
        let c = row(
            &[[0.5, -1.0, 6.0], [1.5, -0.5, 6.0], [2.5, 1.0, 6.25]],
            &[1.0, 1.0, 1.0],
        );
        assert!(translates(&[a, b, c]));
    }

    #[test]
    fn rows_whose_differences_round_are_still_translates() {
        // two lines up z, at (0.1, 0.7) and (0.3, 0.2): 0.3 - 0.1 and 0.2 - 0.7 round, but each
        // point of the second is the first's moved by the same vector
        let a = row(&[[0.1, 0.7, 0.0], [0.1, 0.7, 30.0]], &[1.0; 2]);
        let b = row(&[[0.3, 0.2, 0.0], [0.3, 0.2, 30.0]], &[1.0; 2]);
        assert!(translates(&[a, b]));
    }

    #[test]
    fn rational_rows_with_one_weight_row_moved_are_translates() {
        let w = [1.0, 0.5, 1.0];
        let a = row(&[[2.0, 0.0, 0.0], [2.0, 2.0, 0.0], [0.0, 2.0, 0.0]], &w);
        let b = row(&[[2.0, 0.0, 4.0], [2.0, 2.0, 4.0], [0.0, 2.0, 4.0]], &w);
        assert!(translates(&[a, b]));
    }

    #[test]
    fn rows_weighted_as_one_are_translates() {
        // the second row's homogeneous points are the moved first's times 2
        let p = [[2.0, 0.0, 0.0], [2.0, 2.0, 0.0], [0.0, 2.0, 0.0]];
        let a = row(&p, &[1.0, 0.5, 1.0]);
        let b = row(&p.map(|q| [q[0], q[1], 4.0]), &[2.0, 1.0, 2.0]);
        assert!(translates(&[a, b]));
    }

    #[test]
    fn rows_moved_square_to_their_legs_are_square() {
        // a quarter circle in z = 0, moved up z: square; moved up z and along x: at a slant
        let w = [1.0, 0.5, 1.0];
        let p = [[2.0, 0.0, 0.0], [2.0, 2.0, 0.0], [0.0, 2.0, 0.0]];
        let a = row(&p, &w);
        let up = row(&p.map(|q| [q[0], q[1], 4.0]), &w);
        assert!(square_to_their_translation(&[a.clone(), up]));
        let slant = row(&p.map(|q| [q[0] + 1.0, q[1], 4.0]), &w);
        assert!(translates(&[a.clone(), slant.clone()]));
        assert!(!square_to_their_translation(&[a, slant]));
    }

    #[test]
    fn rows_with_other_weights_are_not_translates() {
        let p = [[2.0, 0.0, 0.0], [2.0, 2.0, 0.0], [0.0, 2.0, 0.0]];
        let a = row(&p, &[1.0, 0.5, 1.0]);
        let b = row(&p.map(|q| [q[0], q[1], 4.0]), &[1.0, 0.75, 1.0]);
        assert!(!translates(&[a, b]));
    }

    #[test]
    fn a_point_one_ulp_off_is_not_a_translate() {
        let a = row(
            &[[0.0, 0.0, 0.0], [1.0, 0.5, 0.0], [2.0, 2.0, 0.25]],
            &[1.0; 3],
        );
        let mut b = row(
            &[[0.0, 0.0, 3.0], [1.0, 0.5, 3.0], [2.0, 2.0, 3.25]],
            &[1.0; 3],
        );
        b[1][1] = f64::from_bits(b[1][1].to_bits() + 1);
        assert!(!translates(&[a, b]));
    }

    #[test]
    fn rows_that_turn_are_not_translates() {
        let a = row(&[[1.0, 0.0, 0.0], [1.0, 0.0, 1.0]], &[1.0; 2]);
        let b = row(&[[0.0, 1.0, 0.0], [0.0, 1.0, 2.0]], &[1.0; 2]);
        assert!(!translates(&[a, b]));
    }

    #[test]
    fn rows_of_other_lengths_are_not_translates() {
        let a = row(&[[0.0, 0.0, 0.0], [1.0, 0.0, 0.0]], &[1.0; 2]);
        let b = row(
            &[[0.0, 0.0, 1.0], [1.0, 0.0, 1.0], [2.0, 0.0, 1.0]],
            &[1.0; 3],
        );
        assert!(!translates(&[a, b]));
        assert!(!translates(&[]));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
