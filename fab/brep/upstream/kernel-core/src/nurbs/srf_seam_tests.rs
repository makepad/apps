
    use super::*;
    use crate::math::Vec3;
    use crate::nurbs::math::CPoint;

    /// A polynomial surface through the rows of points `rows` (each along v) on the knots `u`
    /// and `v`, its degrees from the counts.
    fn surface(rows: &[Vec<[f64; 3]>], u: &[f64], v: &[f64]) -> Surface {
        let net: Vec<Vec<CPoint>> = rows
            .iter()
            .map(|r| {
                r.iter()
                    .map(|c| CPoint::from_point(Vec3::new(c[0], c[1], c[2])))
                    .collect()
            })
            .collect();
        let p = u.len() - rows.len() - 1;
        let q = v.len() - rows[0].len() - 1;
        Surface::new(net, p, q, u.to_vec(), v.to_vec()).unwrap()
    }

    /// The seam row: four points along x at y = 0, a cubic on `knots`.
    fn seam_row() -> Vec<[f64; 3]> {
        vec![
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.5],
            [2.0, 0.0, -0.5],
            [3.0, 0.0, 0.0],
        ]
    }

    const CUBIC: [f64; 8] = [0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0];
    const LINEAR: [f64; 4] = [0.0, 0.0, 1.0, 1.0];

    /// A ruled panel from the seam row (its `u = 0` side) to the seam row moved by `dy` in y,
    /// on the knots `v` along the seam.
    fn panel(dy: f64, v: &[f64]) -> Surface {
        let far: Vec<[f64; 3]> = seam_row().iter().map(|p| [p[0], dy, p[2]]).collect();
        surface(&[seam_row(), far], &LINEAR, v)
    }

    #[test]
    fn two_panels_on_one_row_pair_each_point_with_itself() {
        let a = panel(1.0, &CUBIC);
        let b = panel(-1.0, &CUBIC);
        let seam = seam_twins(&a, Boundary::Left, &b, Boundary::Left, 1e-9).unwrap();
        let want: Vec<(Index, Index)> = (0..4).map(|j| ((0, j), (0, j))).collect();
        assert_eq!(seam, Seam::Tied(want));
    }

    /// `b`'s row runs the other way, on knots scaled to `[2, 7]`: still one curve, the pairs
    /// reversed.
    #[test]
    fn a_row_running_the_other_way_on_scaled_knots_pairs_reversed() {
        let a = panel(1.0, &CUBIC);
        let reversed: Vec<[f64; 3]> = seam_row().into_iter().rev().collect();
        let far: Vec<[f64; 3]> = reversed.iter().map(|p| [p[0], -1.0, p[2]]).collect();
        let knots = [2.0, 2.0, 2.0, 2.0, 7.0, 7.0, 7.0, 7.0];
        // b's seam is its v = vmax side: its rows run in u
        let b = surface(
            &(0..4)
                .map(|j| vec![far[j], reversed[j]])
                .collect::<Vec<_>>(),
            &knots,
            &LINEAR,
        );
        let seam = seam_twins(&a, Boundary::Left, &b, Boundary::Top, 1e-9).unwrap();
        let want: Vec<(Index, Index)> = (0..4).map(|j| ((0, j), (3 - j, 1))).collect();
        assert_eq!(seam, Seam::Tied(want));
    }

    #[test]
    fn rows_of_other_knots_or_degrees_or_apart_are_named() {
        let a = panel(1.0, &CUBIC);
        // the same points on a quadratic with an inner knot: four points, other knots
        let b = panel(-1.0, &[0.0, 0.0, 0.0, 0.5, 1.0, 1.0, 1.0]);
        assert_eq!(
            seam_twins(&a, Boundary::Left, &b, Boundary::Left, 1e-9).unwrap(),
            Seam::Mismatched(SeamMismatch::Degree { a: 3, b: 2 })
        );
        // a cubic on five points (a knot inserted): another count
        let five = vec![
            [0.0, 0.0, 0.0],
            [0.5, 0.0, 0.25],
            [1.5, 0.0, 0.0],
            [2.5, 0.0, -0.25],
            [3.0, 0.0, 0.0],
        ];
        let far: Vec<[f64; 3]> = five.iter().map(|p| [p[0], -1.0, p[2]]).collect();
        let knots5 = [0.0, 0.0, 0.0, 0.0, 0.5, 1.0, 1.0, 1.0, 1.0];
        let b = surface(&[five.clone(), far.clone()], &LINEAR, &knots5);
        assert_eq!(
            seam_twins(&a, Boundary::Left, &b, Boundary::Left, 1e-9).unwrap(),
            Seam::Mismatched(SeamMismatch::KnotCount { a: 8, b: 9 })
        );
        // five points each, the inner knot at 0.5 and at 0.4
        let a5 = surface(&[five.clone(), far.clone()], &LINEAR, &knots5);
        let b5 = surface(
            &[five.clone(), far],
            &LINEAR,
            &[0.0, 0.0, 0.0, 0.0, 0.4, 1.0, 1.0, 1.0, 1.0],
        );
        assert_eq!(
            seam_twins(&a5, Boundary::Left, &b5, Boundary::Left, 1e-9).unwrap(),
            Seam::Mismatched(SeamMismatch::Knots { index: 4 })
        );
        // the third point lifted by 0.1
        let mut lifted = seam_row();
        lifted[2][2] += 0.1;
        let b = surface(&[lifted, seam_row()], &LINEAR, &CUBIC);
        match seam_twins(&a, Boundary::Left, &b, Boundary::Left, 1e-3).unwrap() {
            Seam::Mismatched(SeamMismatch::Points { index: 2, gap }) => {
                assert!((gap - 0.1).abs() < 1e-12, "{gap}");
            }
            other => panic!("{other:?}"),
        }
        assert!(seam_twins(&a, Boundary::Left, &b, Boundary::Left, f64::NAN).is_err());
    }

    /// A panel's knots across the seam not clamped at its seam side (a linear on `[0, 1, 2, 3]`):
    /// its boundary row is not its boundary curve, named for whichever side it is.
    #[test]
    fn a_row_whose_knots_across_are_not_clamped_is_named() {
        let clamped = panel(1.0, &CUBIC);
        let far: Vec<[f64; 3]> = seam_row().iter().map(|p| [p[0], -1.0, p[2]]).collect();
        let unclamped = surface(&[seam_row(), far], &[0.0, 1.0, 2.0, 3.0], &CUBIC);
        assert_eq!(
            seam_twins(&unclamped, Boundary::Left, &clamped, Boundary::Left, 1e-9).unwrap(),
            Seam::Mismatched(SeamMismatch::Unclamped { a: true })
        );
        assert_eq!(
            seam_twins(&clamped, Boundary::Left, &unclamped, Boundary::Left, 1e-9).unwrap(),
            Seam::Mismatched(SeamMismatch::Unclamped { a: false })
        );
    }

    /// A rational panel: the seam row (its `u = 0` side) with the weights `w`, the far row
    /// (moved by `dy` in y) with weight 1.
    fn weighted_panel(dy: f64, w: [f64; 4]) -> Surface {
        let at = |c: [f64; 3], w: f64| CPoint::weighted(Vec3::new(c[0], c[1], c[2]), w);
        let seam: Vec<CPoint> = seam_row()
            .into_iter()
            .zip(w)
            .map(|(c, w)| at(c, w))
            .collect();
        let far: Vec<CPoint> = seam_row()
            .into_iter()
            .map(|c| at([c[0], dy, c[2]], 1.0))
            .collect();
        Surface::new(vec![seam, far], 1, 3, LINEAR.to_vec(), CUBIC.to_vec()).unwrap()
    }

    /// Rows of one rational curve: weights that are one common factor apart pair (the same
    /// curve), weights that are not are named at the first point where they part.
    #[test]
    fn rational_rows_pair_up_to_one_weight_factor() {
        let a = weighted_panel(1.0, [1.0, 2.0, 2.0, 1.0]);
        let thrice = weighted_panel(-1.0, [3.0, 6.0, 6.0, 3.0]);
        let want: Vec<(Index, Index)> = (0..4).map(|j| ((0, j), (0, j))).collect();
        assert_eq!(
            seam_twins(&a, Boundary::Left, &thrice, Boundary::Left, 1e-9).unwrap(),
            Seam::Tied(want)
        );
        let other = weighted_panel(-1.0, [1.0, 2.0, 3.0, 1.0]);
        assert_eq!(
            seam_twins(&a, Boundary::Left, &other, Boundary::Left, 1e-9).unwrap(),
            Seam::Mismatched(SeamMismatch::Weights { index: 2 })
        );
    }

    /// A closed seam row (its first point its last), a linear round a unit square on knots
    /// symmetric about their middle: `b`'s row running the same way pairs each point with
    /// itself, and running the other way pairs reversed, decided by the first two points
    /// (the ends alone pair both ways).
    #[test]
    fn a_closed_row_pairs_the_way_it_runs() {
        let square = vec![
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [1.0, 1.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 0.0, 0.0],
        ];
        let knots = [0.0, 0.0, 0.25, 0.5, 0.75, 1.0, 1.0];
        let lifted = |r: &[[f64; 3]], dz: f64| -> Vec<[f64; 3]> {
            r.iter().map(|p| [p[0], p[1], dz]).collect()
        };
        let a = surface(&[square.clone(), lifted(&square, 1.0)], &LINEAR, &knots);
        let same = surface(&[square.clone(), lifted(&square, -1.0)], &LINEAR, &knots);
        let want: Vec<(Index, Index)> = (0..5).map(|j| ((0, j), (0, j))).collect();
        assert_eq!(
            seam_twins(&a, Boundary::Left, &same, Boundary::Left, 1e-9).unwrap(),
            Seam::Tied(want)
        );
        let back: Vec<[f64; 3]> = square.iter().rev().copied().collect();
        let other_way = surface(&[back.clone(), lifted(&back, -1.0)], &LINEAR, &knots);
        let want: Vec<(Index, Index)> = (0..5).map(|j| ((0, j), (0, 4 - j))).collect();
        assert_eq!(
            seam_twins(&a, Boundary::Left, &other_way, Boundary::Left, 1e-9).unwrap(),
            Seam::Tied(want)
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
