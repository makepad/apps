
    use super::*;
    use crate::eval::Frame;
    use std::f64::consts::{FRAC_1_SQRT_2, SQRT_2};

    /// A chain turning a corner on the cylinder of radius 2 about z, degree 2 with its joint at
    /// the knot 1 (held twice): the quarter circle z = 0 from (2, 0, 0) to (0, 2, 0) (weights 1,
    /// w = √2/2, 1), then the ruling from there up to (0, 2, 3) at a constant speed.
    fn corner_on_a_cylinder() -> (Vec<f64>, Vec<[f64; 4]>) {
        let w = FRAC_1_SQRT_2;
        let knots = vec![0.0, 0.0, 0.0, 1.0, 1.0, 2.0, 2.0, 2.0];
        (
            knots,
            vec![
                [2.0, 0.0, 0.0, 1.0],
                [2.0 * w, 2.0 * w, 0.0, w],
                [0.0, 2.0, 0.0, 1.0],
                [0.0, 2.0, 1.5, 1.0],
                [0.0, 2.0, 3.0, 1.0],
            ],
        )
    }

    /// At a joint the edge turns: from the left it is the piece before, from the right the piece
    /// after, each exactly (to rounding), nothing read a little way off the joint.
    #[test]
    fn a_chain_is_read_from_each_side_of_its_joint() {
        let (knots, points) = corner_on_a_cylinder();
        let s2 = SQRT_2;
        // The quarter circle at its end t = 1, from the left. Its weight W = 1 there, W' = 2 − 2w
        // = 2 − √2, W'' = 4 − 4w = 2W'. C' = 2w (P₂ − P₁) = (−2√2, 0, 0): speed √2 r = 2√2 round
        // z. C'' = ((2√2 − 2) r, −2r, 0) = (4√2 − 4, −4, 0): |C'|²/r = 4 towards the axis, and the
        // speed falling. C''' = −3W'(C'' + 2C') = 12(2 − √2)(1, 1, 0) = (7.0294, 7.0294, 0). Read
        // 1e-12 short of the joint instead, C' is off by 1e-12 C'' (4e-12 in y): past 1e-13.
        let third = Vec3::new(1.0, 1.0, 0.0) * (12.0 * (2.0 - s2));
        let want = [
            Vec3::new(0.0, 2.0, 0.0),
            Vec3::new(-2.0 * s2, 0.0, 0.0),
            Vec3::new(4.0 * s2 - 4.0, -4.0, 0.0),
            third,
        ];
        let left = curve_derivs(&knots, &points, 1.0, Side::Left).unwrap();
        for (k, (got, want)) in left.into_iter().zip(want).enumerate() {
            assert!(
                (got - want).len() < 1e-13,
                "from the left, derivative {k}: {got:?} vs {want:?}"
            );
        }
        // The ruling at its start, from the right: z = 3(t − 1), so C' = (0, 0, 3),
        // C'' = C''' = 0.
        let want = [
            Vec3::new(0.0, 2.0, 0.0),
            Vec3::new(0.0, 0.0, 3.0),
            Vec3::ZERO,
            Vec3::ZERO,
        ];
        let right = curve_derivs(&knots, &points, 1.0, Side::Right).unwrap();
        for (k, (got, want)) in right.into_iter().zip(want).enumerate() {
            assert!(
                (got - want).len() < 1e-13,
                "from the right, derivative {k}: {got:?} vs {want:?}"
            );
        }
    }

    /// The pcurve of that chain folded onto its cylinder (no form: u the angle, v the height)
    /// turns at the joint as the edge does, from each side.
    #[test]
    fn a_folded_pcurve_turns_with_its_edge_at_a_joint() {
        let (knots, homogeneous) = corner_on_a_cylinder();
        let frame = Frame {
            origin: [0.0; 3],
            x_axis: [1.0, 0.0, 0.0],
            y_axis: [0.0, 1.0, 0.0],
        };
        let cylinder = Surface::Cylinder { frame, radius: 2.0 };
        let edge = Curve::RationalSpline { knots, homogeneous };
        let Some(Curve2::Spline { knots, points }) =
            folded_pcurve(&cylinder, None, &edge, [0.0, 2.0])
        else {
            panic!("no folded pcurve")
        };
        // The pcurve from each side of t = 1, where its Hermite pieces meet (a knot it holds 7
        // times), its points as (u, v, 0) with weight 1.
        let h: Vec<[f64; 4]> = points.iter().map(|p| [p[0], p[1], 0.0, 1.0]).collect();
        let (left, right) = (
            curve_derivs(&knots, &h, 1.0, Side::Left).unwrap(),
            curve_derivs(&knots, &h, 1.0, Side::Right).unwrap(),
        );
        // The angle θ = arg(C − o) in the xy plane: θ' = Im(C'/w₀),
        // θ'' = Im(C''/w₀) − Im((C'/w₀)²), w₀ = 2i at the joint. The quarter circle's end:
        // C'/w₀ = −2√2/2i = √2 i, so θ' = √2; C''/w₀ = (4√2 − 4 − 4i)/2i = −2 − (2√2 − 2) i and
        // (√2 i)² = −2, so θ'' = 2 − 2√2; v' = v'' = 0 (z = 0). The ruling's start:
        // θ' = θ'' = 0, v' = 3, v'' = 0. Both at (π/2, 0).
        let s2 = SQRT_2;
        let corner = Vec3::new(FRAC_PI_2, 0.0, 0.0);
        // Each derivative comes back from control points holding it times the piece's length h
        // (the quarter circle lifts within FOLD_TOL on 4 pieces, h = 1/4), so a rounding of a
        // point (2e-16 of π/2) comes back times 7/h in the first and 42/h² in the second: within
        // 1e-12 and 1e-10.
        let quarter = [
            corner,
            Vec3::new(s2, 0.0, 0.0),
            Vec3::new(2.0 - 2.0 * s2, 0.0, 0.0),
        ];
        let ruling = [corner, Vec3::new(0.0, 3.0, 0.0), Vec3::ZERO];
        for (side, got, want) in [("left", left, quarter), ("right", right, ruling)] {
            for (k, (tol, want)) in [1e-12, 1e-12, 1e-10].into_iter().zip(want).enumerate() {
                assert!(
                    (got[k] - want).len() < tol,
                    "from the {side}, derivative {k}: {:?} vs {want:?}",
                    got[k]
                );
            }
        }
    }

    /// An edge that starts and ends on the line a bend starts at, a quarter of its form, and goes
    /// `δ` of a turn's radians into the bend between (a hole in the flat that only just crosses the
    /// line), has its pcurve whichever side of the line rounding puts its ends. The angle is θ(t) =
    /// 4δt(1 − t), on the cylinder of radius r = 2 about z, rising 1 along it: x = r(1 − θ²/2) and
    /// y = r(θ − θ³/6), polynomials of degree 4 and 6, off the cylinder by at most
    /// r(θ⁴/24 + θ⁵/120) < 1.4e-8 at δ = 0.02.
    #[test]
    fn an_edge_that_starts_and_ends_on_a_quarter_has_its_pcurve() {
        let frame = Frame {
            origin: [0.0; 3],
            x_axis: [1.0, 0.0, 0.0],
            y_axis: [0.0, 1.0, 0.0],
        };
        let cylinder = Surface::Cylinder { frame, radius: 2.0 };
        let (form, _) =
            super::super::form::surface(&cylinder, [[0.0, FRAC_PI_2], [0.0, 1.0]]).unwrap();
        let (r, d) = (2.0, 4.0 * 0.02);
        // The powers of t: θ = d(t − t²), θ² = d²(t² − 2t³ + t⁴), θ³ = d³(t³ − 3t⁴ + 3t⁵ − t⁶).
        let (d2, d3) = (r * d * d / 2.0, r * d * d * d / 6.0);
        let x = [r, 0.0, -d2, 2.0 * d2, -d2, 0.0, 0.0];
        let y = [0.0, r * d, -r * d, -d3, 3.0 * d3, -3.0 * d3, d3];
        let choose =
            |n: usize, k: usize| (0..k).fold(1.0, |c, i| c * (n - i) as f64 / (i + 1) as f64);
        let bezier = |a: [f64; 7], i: usize| {
            (0..=i)
                .map(|k| choose(i, k) / choose(6, k) * a[k])
                .sum::<f64>()
        };
        for off in [0.0, 1e-16, -1e-16] {
            let points = (0..=6)
                .map(|i| [bezier(x, i), bezier(y, i) + off, i as f64 / 6.0])
                .collect();
            let knots = [[0.0; 7], [1.0; 7]].concat();
            let edge = Curve::Spline { knots, points };
            let pcurve = folded_pcurve(&cylinder, Some(&form), &edge, [0.0, 1.0]);
            let Some(Curve2::Spline { points, .. }) = pcurve else {
                panic!("no pcurve with the ends {off} off the quarter")
            };
            // Between its ends it lies in the first quarter, whose parameter runs from 0 to 1.
            assert!(
                points.iter().all(|p| (-1e-9..0.1).contains(&p[0])),
                "{points:?}"
            );
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
