
    //! Closed forms of the one operator (#15140): `x² − 2` has its root √2 bracketed;
    //! over `[2, 3]` its operator lies wholly below the box, so the box holds no root; a
    //! singular Jacobian has no inverse, and Newton refuses it.
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)] // test

    use super::*;
    use crate::blend::fillet_section::interval::round_down;

    /// `x² − 2` at a point box.
    fn value(x: [Ivl; 1]) -> [Ivl; 1] {
        [x[0] * x[0] - Ivl::from(2.0)]
    }

    /// Its derivative `2x` over a box, as columns.
    fn jacobian(x: [Ivl; 1]) -> [[Ivl; 1]; 1] {
        [[Ivl::from(2.0) * x[0]]]
    }

    #[test]
    fn the_root_of_x_squared_minus_two_is_proved_in_a_box_about_root_two() {
        let mid = core::f64::consts::SQRT_2;
        let c = [[1.0 / (2.0 * mid)]];
        let f = |x| -> Result<Option<[Ivl; 1]>> { Ok(Some(value(x))) };
        let j = |x| -> Result<Option<[[Ivl; 1]; 1]>> { Ok(Some(jacobian(x))) };
        let b = krawczyk([mid], c, &f, &j).unwrap().unwrap()[0];
        // the box holds √2 (its square brackets 2) and is no wider than the first box
        assert!(b.lo * b.lo < 2.0 && 2.0 < b.hi * b.hi, "{b:?}");
        assert!(b.hi - b.lo < 1e-10, "{b:?}");
    }

    #[test]
    fn a_box_whose_operator_lies_outside_it_holds_no_root() {
        // over X = [2, 3] about 2.5, with y = 1 / (2 · 2.5): C = 1 − y [4, 6] = [−0.2, 0.2],
        // q = 0.2, and K = 2.5 − y · 4.25 + C · [−0.5, 0.5] = [1.55, 1.75], below X
        let (mid, y) = ([2.5], [[0.2]]);
        let x = [Ivl::new(2.0, 3.0)];
        let (c, q) = contraction(&y, &jacobian(x));
        // the closed forms, to the operations' outward rounding
        let near = |a: f64, b: f64| (a - b).abs() < 1e-12;
        assert!(near(c[0][0].lo, -0.2) && near(c[0][0].hi, 0.2), "{c:?}");
        assert!(near(q, 0.2), "{q}");
        let g = value([Ivl::from(2.5)]);
        let k = k_operator(&mid, &y, &g, &c, &x)[0];
        assert!(near(k.lo, 1.55) && near(k.hi, 1.75), "{k:?}");
        // K misses X: by Krawczyk's theorem every root in X lies in K ∩ X, which is empty
        assert!(k.hi < x[0].lo);
    }

    #[test]
    fn a_singular_jacobian_has_no_inverse_and_newton_refuses_it() {
        assert_eq!(inverse_of_columns2(&[[1.0, 2.0], [2.0, 4.0]]), None);
        assert_eq!(
            inverse_of_columns3(&[[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [1.0, 1.0, 0.0]]),
            None
        );
        // F(x, y) = (x + y − 1, 2x + 2y − 2): its Jacobian's columns are dependent everywhere
        let at = |p: [f64; 2]| -> Result<Linearised<2>> {
            Ok(Some((
                [p[0] + p[1] - 1.0, 2.0 * p[0] + 2.0 * p[1] - 2.0],
                [[1.0, 2.0], [1.0, 2.0]],
            )))
        };
        assert_eq!(newton([0.0, 0.0], &at, &inverse_of_columns2).unwrap(), None);
    }

    /// Two unknowns on scales 1000 apart (#13692): a turn's parameter `u`, moving the
    /// system 1000 per unit, beside a length `p`, moving it 1 per unit. Over a box whose
    /// Jacobian is `[[1000 ± 1.5, -1], [±1.5, -1]]` (`Y` its middle's inverse), `C = I - Y
    /// J` is `[[±0.003, 0], [±1.5, 0]]`: its plain row sums are 1.5, which proves nothing,
    /// while in the norm scaled by the columns (`d = (1/1000, 1)`) they are 0.003 and
    /// 0.0015. The radii of `x = b + C x` in that norm hold the exact solution for every
    /// `C` and `b` in their intervals (a grid of corners and middles).
    #[test]
    fn a_contraction_over_unknowns_of_different_scales_is_taken_in_their_own() {
        let jac = [
            [Ivl::new(998.5, 1001.5), Ivl::from(-1.0)],
            [Ivl::new(-1.5, 1.5), Ivl::from(-1.0)],
        ];
        let jm = jac.map(|row| row.map(Ivl::mid));
        let y = [[1.0e-3, -1.0e-3], [0.0, -1.0]];
        let (_, plain) = contraction(&y, &jac);
        assert!(plain >= 1.5, "{plain}");
        let (c, q, scales) = contraction_in(&y, &jac, &jm);
        let d = scales.unwrap();
        assert_eq!(d, [1.0e-3, 1.0]);
        assert!(q < 0.0031, "{q}");
        // where the plain row sums contract, they are kept, bit for bit
        let narrow = [
            [Ivl::new(999.9, 1000.1), Ivl::from(-1.0)],
            [Ivl::new(-0.1, 0.1), Ivl::from(-1.0)],
        ];
        let (c0, q0) = contraction(&y, &narrow);
        assert_eq!(contraction_in(&y, &narrow, &jm), (c0, q0, None));
        // x = b + C x: x0 = b0 / (1 - c00), x1 = b1 + c10 x0, within the radii
        let b_mag = [1.0e-4, 0.5];
        let gap = round_down(1.0 - q);
        let r = radii_in(&b_mag, gap, Some(&d));
        let plain_r = radii_in(&b_mag, round_down(1.0 - q0), None);
        assert_eq!(plain_r[0], plain_r[1]);
        let at = |iv: Ivl, t: f64| iv.lo + (iv.hi - iv.lo) * t;
        let ts = [0.0, 0.25, 0.5, 0.75, 1.0];
        for &t00 in &ts {
            for &t10 in &ts {
                for &tb0 in &ts {
                    for &tb1 in &ts {
                        let (c00, c10) = (at(c[0][0], t00), at(c[1][0], t10));
                        let b0 = b_mag[0] * (2.0 * tb0 - 1.0);
                        let b1 = b_mag[1] * (2.0 * tb1 - 1.0);
                        let x0 = b0 / (1.0 - c00);
                        let x1 = b1 + c10 * x0;
                        assert!(x0.abs() <= r[0] && x1.abs() <= r[1], "{x0} {x1} {r:?}");
                    }
                }
            }
        }
        // the scale-blind radius of the turn's unknown is a thousand times the scaled one
        assert!(r[0] < 1.0e-3 * plain_r[0] * 1.01, "{r:?} {plain_r:?}");
    }

    /// [`radii_in`] bounds nothing from a gap that is not positive or a NaN input: a
    /// negative gap would give negative radii, and the maximum drops a NaN magnitude.
    #[test]
    fn radii_from_a_gap_not_positive_or_a_nan_are_infinite() {
        let inf = [f64::INFINITY; 2];
        assert_eq!(radii_in(&[1.0, 1.0], -1.0, None), inf);
        assert_eq!(radii_in(&[1.0, 1.0], 0.0, None), inf);
        assert_eq!(radii_in(&[1.0, 1.0], f64::NAN, None), inf);
        assert_eq!(radii_in(&[1.0, f64::NAN], 1.0, None), inf);
        assert_eq!(radii_in(&[1.0, 1.0], 0.5, Some(&[1.0, f64::NAN])), inf);
        let r = radii_in(&[1.0, 1.0], 0.5, Some(&[1.0, 1.0]));
        assert!(
            r.iter().all(|&x| (2.0..2.0 + 1.0e-12).contains(&x)),
            "{r:?}"
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
