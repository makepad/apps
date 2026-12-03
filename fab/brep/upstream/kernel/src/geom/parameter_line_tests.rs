
    use super::*;

    #[test]
    fn diagonal_and_isoparametric_lines_have_the_analytic_controls_and_exact_work_debits() {
        let knots = [vec![0., 0., 1., 1.], vec![0., 0., 1., 1.]];
        let controls = [
            [0., 0., 0., 1.],
            [1., 0., 1., 1.],
            [0., 1., 1., 1.],
            [1., 1., 2., 1.],
        ];
        let mut work = 48;
        let (curve_knots, diagonal) = extract(
            [1, 1],
            &knots,
            [2, 2],
            &controls,
            [0., 0.],
            [1., 1.],
            &mut work,
            |h| *h,
        )
        .unwrap();
        assert_eq!(work, 0);
        assert_eq!(curve_knots, [0., 0., 0., 1., 1., 1.]);
        assert_eq!(
            diagonal,
            [[0., 0., 0., 1.], [0.5, 0.5, 1., 1.], [1., 1., 2., 1.]]
        );
        let (_, reverse) = extract(
            [1, 1],
            &knots,
            [2, 2],
            &controls,
            [1., 1.],
            [0., 0.],
            &mut 48,
            |h| *h,
        )
        .unwrap();
        assert_eq!(reverse, diagonal.into_iter().rev().collect::<Vec<_>>());
        let mut work = 32;
        let (curve_knots, iso) = extract(
            [1, 1],
            &knots,
            [2, 2],
            &controls,
            [0., 0.25],
            [1., 0.25],
            &mut work,
            |h| *h,
        )
        .unwrap();
        assert_eq!(work, 0);
        assert_eq!(curve_knots, [0., 0., 1., 1.]);
        assert_eq!(iso, [[0., 0.25, 0.25, 1.], [1., 0.25, 1.25, 1.]]);
    }

    #[test]
    fn rejects_hostile_dimensions_and_exhausted_work_before_extracting_controls() {
        let knots = [vec![0., 0., 1., 1.], vec![0., 0., 1., 1.]];
        let controls = [[0., 0., 0., 1.]; 4];
        let mut unlimited = usize::MAX;
        assert!(matches!(
            extract(
                [1, 1],
                &knots,
                [usize::MAX, 2],
                &controls,
                [0., 0.],
                [1., 1.],
                &mut unlimited,
                |h| *h
            ),
            Err(Error::Invalid(_))
        ));
        let mut work = 1;
        assert_eq!(
            extract(
                [1, 1],
                &knots,
                [2, 2],
                &controls,
                [0., 0.],
                [1., 1.],
                &mut work,
                |h| *h
            ),
            Err(Error::TooLarge(
                "parameter-line extraction exceeded its shared work budget".into()
            ))
        );
        assert_eq!(work, 1);
        assert!(extract(
            [1, 1],
            &knots,
            [2, 2],
            &controls,
            [0., 0.],
            [0., 0.],
            &mut unlimited,
            |h| *h
        )
        .is_err());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
