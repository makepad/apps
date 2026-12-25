
    use super::*;
    use crate::math::det;

    /// A plane curve's derivatives at `t`, by its closed form: the cubic-by-quartic
    /// `(t + t^3 / 3, t^2 / 2 - t^4 / 5)` scaled by `c`, with every derivative up to the fourth.
    fn curve(t: f64, c: f64) -> [Vec3; 5] {
        let p = |x: f64, y: f64| Vec3::new(x * c, y * c, 0.0);
        [
            p(
                t + det::powi(t, 3) / 3.0,
                t * t / 2.0 - det::powi(t, 4) / 5.0,
            ),
            p(1.0 + t * t, t - 0.8 * det::powi(t, 3)),
            p(2.0 * t, 1.0 - 2.4 * t * t),
            p(2.0, -4.8 * t),
            p(0.0, -4.8),
        ]
    }

    /// The jet of a curve is that of its reparametrisation: decomposing the derivatives of
    /// `C(phi(t))` for a polynomial `phi` gives the same tangent and curvature derivatives as
    /// `C`'s own, and recomposing gives the derivatives back, to every order up to the fourth.
    #[test]
    fn a_jet_is_the_reparametrisations_and_recomposes_its_derivatives() {
        // phi(t) = 0.3 + 2 t + 0.7 t^2 - 0.4 t^3 + 0.25 t^4 at t = 0.2
        let t: f64 = 0.2;
        let phi = [
            0.3 + 2.0 * t + 0.7 * t * t - 0.4 * det::powi(t, 3) + 0.25 * det::powi(t, 4),
            2.0 + 1.4 * t - 1.2 * t * t + det::powi(t, 3),
            1.4 - 2.4 * t + 3.0 * t * t,
            -2.4 + 6.0 * t,
            6.0,
        ];
        let c = curve(phi[0], 1.5);
        // Faa di Bruno for the composition up to the fourth order
        let [_, p1, p2, p3, p4] = phi;
        let composed = [
            c[0],
            c[1] * p1,
            c[2] * (p1 * p1) + c[1] * p2,
            c[3] * det::powi(p1, 3) + c[2] * (3.0 * p1 * p2) + c[1] * p3,
            c[4] * det::powi(p1, 4)
                + c[3] * (6.0 * p1 * p1 * p2)
                + c[2] * (3.0 * p2 * p2 + 4.0 * p1 * p3)
                + c[1] * p4,
        ];
        let (own, _) = decompose(&c).unwrap();
        let (re, speeds) = decompose(&composed).unwrap();
        assert!(
            (own.tangent - re.tangent).length() <= 1e-14,
            "{own:?} against {re:?}"
        );
        for (a, b) in own.kappa.iter().zip(&re.kappa) {
            assert!(
                (a - b).abs() <= 1e-11 * (1.0 + a.abs()),
                "{own:?} against {re:?}"
            );
        }
        for order in 1..=JET_ORDER {
            let back = recompose(composed[0], &re, &speeds, order);
            assert_eq!(back.len(), order + 1);
            for (a, b) in back.iter().zip(&composed) {
                assert!(
                    (*a - *b).length() <= 1e-11 * (1.0 + b.length()),
                    "order {order}: {a:?} against {b:?}"
                );
            }
        }
    }

    /// The two sides of a joint where a curve is only reparametrised (one curve, two speeds)
    /// rebuilt on one jet keep their own derivatives: what they hold is theirs.
    #[test]
    fn one_jet_keeps_each_sides_derivatives_where_they_share_one_curve() {
        let c = curve(0.4, 1.0);
        let scaled = |k: f64| -> Vec<Vec3> {
            c.iter()
                .enumerate()
                .map(|(r, &x)| x * det::powi(k, r as i32))
                .collect()
        };
        let (before, after) = (scaled(0.5), scaled(2.0));
        for order in 1..=JET_ORDER {
            let [b, a] = one_jet(&before, &after, order).unwrap();
            for (side, held) in [(&before, &b), (&after, &a)] {
                for (x, y) in held.iter().zip(side.iter()) {
                    assert!(
                        (*x - *y).length() <= 1e-12 * (1.0 + y.length()),
                        "order {order}: {x:?} against {y:?}"
                    );
                }
            }
        }
        // turned back on each other: no joint
        let back: Vec<Vec3> = c
            .iter()
            .enumerate()
            .map(|(r, &x)| if r % 2 == 1 { -x } else { x })
            .collect();
        assert!(one_jet(&before, &back, 1).is_err());
    }

    /// The held control points give the B-spline the derivatives asked for, on both sides of a
    /// knot of full multiplicity, for degrees 3 to 5 and with simple knots beside it: measured
    /// on the spline built from them.
    #[test]
    fn held_points_give_the_spline_its_one_sided_derivatives() {
        use crate::nurbs::crv_basic::Curve;
        use crate::nurbs::knots::Side;
        use crate::nurbs::math::CPoint;
        for q in 3..=5 {
            // 0 (q+1 times), 0.2, 0.35, joint 0.5 (q times), 0.7, 0.9, 1 (q+1 times)
            let mut u = vec![0.0; q + 1];
            u.extend([0.2, 0.35]);
            let first = u.len();
            u.extend(vec![0.5; q]);
            u.extend([0.7, 0.9]);
            u.extend(vec![1.0; q + 1]);
            let n = u.len() - q - 1;
            let i = first - 1;
            let order = (q - 1).min(JET_ORDER);
            // two curves meeting at one point (C0): each side's derivatives its own
            let before = curve(0.1, 2.0);
            let mut after = curve(-0.3, 0.7);
            after[0] = before[0];
            let pb = held_before(&u, q, first, &before[..=order]).unwrap();
            let pa = held_after(&u, q, first, &after[..=order]).unwrap();
            let mut pts = vec![Vec3::new(9.0, 9.0, 0.0); n];
            for (r, p) in pb.iter().enumerate() {
                pts[i - r] = *p;
            }
            for (r, p) in pa.iter().enumerate() {
                pts[i + r] = *p;
            }
            let cpts: Vec<CPoint> = pts
                .iter()
                .map(|p| CPoint::new(p.x, p.y, p.z, 1.0))
                .collect();
            let crv = Curve::new(cpts, q, u.clone()).unwrap();
            // NLib's Right reads the knot in the span ending at it, Left in the one starting at it
            for (side, want) in [(Side::Right, &before), (Side::Left, &after)] {
                let got = crv.derivs(0.5, side, order).unwrap();
                for r in 1..=order {
                    assert!(
                        (got[r] - want[r]).length() <= 1e-9 * (1.0 + want[r].length()),
                        "degree {q}, {side:?}, order {r}: {:?} against {:?}",
                        got[r],
                        want[r]
                    );
                }
            }
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
