
    use super::*;
    use crate::eval::{Curve, Frame};
    use std::f64::consts::{FRAC_PI_2, TAU};

    fn close(a: Vec3, b: Vec3, tol: f64) -> bool {
        a.dist(b) <= tol
    }

    /// Where a curve turns back seen along a direction: a circle of radius 20 about the origin
    /// in z = 0, seen along y, turns at x = ±20 (t = 0 and π), and on [-π/2, 3π/2] both are
    /// inside; on [0, 2π] only π is (the ends are not turns). The rational quadratic quarter
    /// from (2, 0) to (0, 2) runs along y only at its start, which is no turn inside it, and
    /// along (-1, 1) at its middle, (√2, √2), where it turns. A line never turns; a direction of
    /// no length gives nothing.
    #[test]
    fn a_curve_turns_back_where_it_runs_along_the_direction() {
        let circle = CurveEval::new(&Curve::Circle {
            frame: Frame {
                origin: [0.; 3],
                x_axis: [1., 0., 0.],
                y_axis: [0., 1., 0.],
            },
            radius: 20.,
        })
        .unwrap();
        let y = Vec3::new(0., 3., 0.);
        let pi = std::f64::consts::PI;
        let turns = folds_along(&circle, [-FRAC_PI_2, 3. * FRAC_PI_2], y).unwrap();
        assert_eq!(turns.len(), 2, "{turns:?}");
        assert!(
            turns[0].abs() < 1e-12 && (turns[1] - pi).abs() < 1e-12,
            "{turns:?}"
        );
        let turns = folds_along(&circle, [0., TAU], y).unwrap();
        assert_eq!(turns.len(), 1, "{turns:?}");
        assert!((turns[0] - pi).abs() < 1e-12, "{turns:?}");
        // Seen along z, square to its plane, it never runs along the direction.
        assert!(folds_along(&circle, [0., TAU], Vec3::new(0., 0., 1.))
            .unwrap()
            .is_empty());
        assert!(folds_along(&circle, [0., TAU], Vec3::ZERO)
            .unwrap()
            .is_empty());

        let w = std::f64::consts::FRAC_1_SQRT_2;
        let quarter = CurveEval::new(&Curve::RationalSpline {
            knots: vec![0., 0., 0., 1., 1., 1.],
            homogeneous: vec![[2., 0., 0., 1.], [2. * w, 2. * w, 0., w], [0., 2., 0., 1.]],
        })
        .unwrap();
        assert!(folds_along(&quarter, [0., 1.], y).unwrap().is_empty());
        let turns = folds_along(&quarter, [0., 1.], Vec3::new(-1., 1., 0.)).unwrap();
        assert_eq!(turns.len(), 1, "{turns:?}");
        let p = quarter.point(turns[0]).unwrap();
        assert!(
            close(
                p,
                Vec3::new(std::f64::consts::SQRT_2, std::f64::consts::SQRT_2, 0.),
                1e-9
            ),
            "{p:?}"
        );

        let line = CurveEval::new(&Curve::Line {
            start: [0.; 3],
            end: [1., 2., 3.],
        })
        .unwrap();
        assert!(folds_along(&line, [0., 1.], Vec3::new(1., 0., 0.))
            .unwrap()
            .is_empty());
    }

    /// Two turns closer than any sampling would part: the cubic
    /// `x = s · 4 (t³/3 - (p+q) t²/2 + p q t)`, `y = t` on `[0, 1]`, with `p = 513/1024` and
    /// `q = 515/1024`, seen along y. Its part across is `x' = s · 4 (t - p)(t - q)`, which
    /// reverses at `p` and at `q`, both between `128/256` and `129/256`. Both are found, each to
    /// rounding: at full size (`s = 1`), and scaled by `s = 1e-7`, where the part across is far
    /// smaller than the part along y but still turns.
    #[test]
    fn two_turns_between_close_parameters_are_both_found() {
        let (p, q) = (513. / 1024., 515. / 1024.);
        for s in [1., 1e-7] {
            // The power form a0 + a1 t + a2 t² + a3 t³ of x, and its Bernstein coefficients.
            let (a1, a2, a3) = (s * 4. * p * q, -s * 2. * (p + q), s * 4. / 3.);
            let x = [0., a1 / 3., (2. * a1 + a2) / 3., a1 + a2 + a3];
            let cubic = CurveEval::new(&Curve::RationalSpline {
                knots: vec![0., 0., 0., 0., 1., 1., 1., 1.],
                homogeneous: vec![
                    [x[0], 0., 0., 1.],
                    [x[1], 1. / 3., 0., 1.],
                    [x[2], 2. / 3., 0., 1.],
                    [x[3], 1., 0., 1.],
                ],
            })
            .unwrap();
            let turns = folds_along(&cubic, [0., 1.], Vec3::new(0., 1., 0.)).unwrap();
            assert_eq!(turns.len(), 2, "s = {s}: {turns:?}");
            assert!(
                (turns[0] - p).abs() < 1e-12 && (turns[1] - q).abs() < 1e-12,
                "s = {s}: {turns:?}"
            );
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
