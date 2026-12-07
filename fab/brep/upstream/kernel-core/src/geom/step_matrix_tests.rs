
    use super::*;

    #[test]
    fn an_identity_inverse_is_the_identity() {
        assert_eq!(inverse(&IDENTITY), Some(IDENTITY));
    }

    #[test]
    fn a_translation_inverse_moves_back() {
        let mut translation = IDENTITY;
        translation[3] = [2.0, -3.0, 0.5, 1.0];
        let inverse = inverse(&translation).expect("translation is regular");
        assert_eq!(concat(&translation, &inverse), IDENTITY);
    }

    #[test]
    fn an_omitted_frame_axis_is_z_and_omitted_x_is_chosen() {
        let frame = frame_matrix([1.0, 2.0, 3.0], None, None).expect("default frame");
        assert_eq!(frame[2], [0.0, 0.0, 1.0, 0.0]);
        assert_eq!(frame[3], [1.0, 2.0, 3.0, 1.0]);
        assert!(
            (frame[0][0] * frame[0][0] + frame[0][1] * frame[0][1] + frame[0][2] * frame[0][2]
                - 1.0)
                .abs()
                < 1e-12
        );
    }

    #[test]
    fn an_operator_applies_its_scales() {
        let matrix = operator_matrix(None, None, None, [0.0; 3], Some(2.0), Some(3.0), None)
            .expect("operator");
        assert_eq!(matrix[0], [2.0, 0.0, 0.0, 0.0]);
        assert_eq!(matrix[1], [0.0, 3.0, 0.0, 0.0]);
        assert_eq!(matrix[2], [0.0, 0.0, 2.0, 0.0]);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
