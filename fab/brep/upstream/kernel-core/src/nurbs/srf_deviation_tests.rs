
    use super::*;
    use crate::math::det;
    use crate::math::Vec3;
    use crate::nurbs::geom::Rectangle;
    use crate::nurbs::knots::{clamped_uniform, Side};

    /// A bicubic on a 5 x 4 net over [0, 1]², a gentle hill.
    fn hill() -> Surface {
        let net = (0..5)
            .map(|i| {
                (0..4)
                    .map(|j| {
                        let (x, y) = (f64::from(i) * 2.0, f64::from(j) * 3.0);
                        let z = f64::from((i * j) % 3) - 0.5 * f64::from(j);
                        CPoint::from_point(Vec3::new(x, y, z))
                    })
                    .collect()
            })
            .collect();
        Surface::new(
            net,
            3,
            3,
            clamped_uniform(5, 3).unwrap(),
            clamped_uniform(4, 3).unwrap(),
        )
        .unwrap()
    }

    #[test]
    fn a_surface_is_no_distance_from_itself_or_its_refinements() {
        let s = hill();
        let d = certified_distance(&s, &s).unwrap();
        assert!(d < 1e-12, "{d}");
        let more = insert_knots(&s, &[0.3, 0.7], Direction::U).unwrap();
        let higher = elevate_degree(&s, 2, Direction::V).unwrap();
        for other in [&more, &higher] {
            let d = certified_distance(&s, other).unwrap();
            assert!(d < 1e-12, "{d}");
            let d = certified_distance(other, &s).unwrap();
            assert!(d < 1e-12, "{d}");
        }
    }

    #[test]
    fn a_moved_control_point_is_bounded_by_its_move_and_holds_every_sampled_gap() {
        let s = hill();
        let mut m = s.clone();
        m.cpt_mut(2, 1).unwrap().z += 1.0;
        let d = certified_distance(&s, &m).unwrap();
        assert!(d <= 1.0 + 1e-12, "{d}");
        for i in 0..=40 {
            for j in 0..=40 {
                let (u, v) = (f64::from(i) / 40.0, f64::from(j) / 40.0);
                let p = s.eval(u, v, Side::Left, Side::Left).unwrap();
                let q = m.eval(u, v, Side::Left, Side::Left).unwrap();
                let gap2 =
                    det::powi(p.x - q.x, 2) + det::powi(p.y - q.y, 2) + det::powi(p.z - q.z, 2);
                assert!(gap2 <= d * d, "at ({u}, {v}): {gap2} past {d}²");
            }
        }
    }

    #[test]
    fn the_bound_follows_the_surfaces_size_not_their_place() {
        let mut far = hill();
        for i in 0..5 {
            for j in 0..4 {
                far.cpt_mut(i, j).unwrap().x += 1e9;
            }
        }
        let d = certified_distance(&far, &far).unwrap();
        assert!(d < 1e-9, "{d}");
    }

    #[test]
    fn surfaces_the_bound_does_not_take_are_refused() {
        let s = hill();
        let mut other = s.clone();
        other
            .reparam_to_interval(
                Rectangle {
                    ul: 0.0,
                    ur: 2.0,
                    vb: 0.0,
                    vt: 1.0,
                },
                Direction::U,
            )
            .unwrap();
        assert!(matches!(
            certified_distance(&s, &other),
            Err(SolidError::InvalidInput { .. })
        ));
        let mut rational = s.clone();
        rational.non_rat_to_rat();
        assert!(matches!(
            certified_distance(&s, &rational),
            Err(SolidError::InvalidInput { .. })
        ));
        let mut nan = s.clone();
        nan.cpt_mut(1, 1).unwrap().y = f64::NAN;
        assert!(matches!(
            certified_distance(&s, &nan),
            Err(SolidError::InvalidInput { .. })
        ));
    }

    /// solidcraft#32569's review: the patches' size is known before any is made, and it is
    /// the size the bound makes.
    #[test]
    fn the_patch_points_are_those_the_bound_cuts_a_surface_into() {
        let s = hill();
        let more = insert_knots(&s, &[0.3, 0.5, 0.5, 0.7], Direction::U).unwrap();
        let higher = elevate_degree(&more, 1, Direction::V).unwrap();
        let degrees = (3, 4);
        let (cut, _) = patches(&s, &higher, degrees, 1.0, &|| Ok(())).unwrap();
        let made: usize = cut
            .iter()
            .flatten()
            .map(|p| p.rows().map(<[CPoint]>::len).sum::<usize>())
            .sum();
        let counted = patch_points(
            [s.u_knots(), higher.u_knots()],
            [s.v_knots(), higher.v_knots()],
            degrees,
        );
        // u: the breakpoints 0.3, 0.5, 0.7 and the hill's 0.5 once, four patches of 4 points;
        // v: one patch of 5
        assert_eq!(counted, Some(4 * 4 * 5));
        assert_eq!(counted, Some(made));
    }

    /// solidcraft#32569's review: under a kernel the bound polls its cancel token.
    #[test]
    fn the_bound_under_a_cancelled_kernel_is_cancelled() {
        let mut k = Kernel::default();
        let token = crate::kernel::CancelToken::new();
        token.cancel();
        k.set_cancel_token(token);
        let s = hill();
        assert!(matches!(
            certified_distance_in(&k, &s, &s),
            Err(SolidError::Cancelled { .. })
        ));
        assert!(certified_distance_in(&Kernel::default(), &s, &s).is_ok());
    }

    /// solidcraft#32946's review: the cutting polls before any refinement, so a cancelled
    /// kernel stops it at the first poll, before a knot is inserted; and the knots a surface
    /// lacks are found in one pass over both vectors, the same knots as a scan of each.
    #[test]
    fn the_cutting_polls_before_it_refines() {
        let s = hill();
        let other = insert_knots(&s, &[0.3, 0.6, 0.6], Direction::U).unwrap();
        let mut k = Kernel::default();
        let token = crate::kernel::CancelToken::new();
        token.cancel();
        k.set_cancel_token(token);
        let calls = core::cell::Cell::new(0_usize);
        let poll = || {
            calls.set(calls.get() + 1);
            k.check_cancelled(OP)
        };
        assert!(matches!(
            patches(&s, &other, (3, 3), 1.0, &poll),
            Err(SolidError::Cancelled { .. })
        ));
        assert_eq!(calls.get(), 1);
        let scan = |knots: &[f64], other: &[f64]| {
            let (lo, hi) = (knots[0], knots[knots.len() - 1]);
            let mut out: Vec<f64> = Vec::new();
            for &u in other {
                if u > lo && u < hi && !knots.contains(&u) && out.last() != Some(&u) {
                    out.push(u);
                }
            }
            out
        };
        let a = [0.0, 0.0, 0.1, 0.3, 0.3, 0.5, 0.9, 1.0, 1.0];
        let b = [0.0, 0.0, 0.2, 0.3, 0.4, 0.4, 0.5, 0.7, 0.9, 0.95, 1.0, 1.0];
        assert_eq!(missing(&a, &b), scan(&a, &b));
        assert_eq!(missing(&b, &a), scan(&b, &a));
        assert_eq!(missing(&a, &b), vec![0.2, 0.4, 0.7, 0.95]);
        assert!(missing(&a, &a).is_empty());
    }

    /// `s` with every control point given weight `w` (its homogeneous point `w P`): the same
    /// surface, rational.
    fn weighted_all(s: &Surface, w: f64) -> Surface {
        let net = s
            .rows()
            .map(|row| {
                row.iter()
                    .map(|c| CPoint::new(c.x * w, c.y * w, c.z * w, w))
                    .collect()
            })
            .collect();
        Surface::new(
            net,
            s.p(),
            s.q(),
            s.u_knots().to_vec(),
            s.v_knots().to_vec(),
        )
        .unwrap()
    }

    /// `s`'s Euclidean control points without their weights: the polynomial surface on the same
    /// points and knots.
    fn unweighted_net(s: &Surface) -> Surface {
        let net = s
            .rows()
            .map(|row| {
                row.iter()
                    .map(|c| CPoint::new(c.x / c.w, c.y / c.w, c.z / c.w, NOW))
                    .collect()
            })
            .collect();
        Surface::new(
            net,
            s.p(),
            s.q(),
            s.u_knots().to_vec(),
            s.v_knots().to_vec(),
        )
        .unwrap()
    }

    /// A quarter of a cylinder of radius `rho` about z: the exact quarter circle in u (degree 2,
    /// points (ρ, 0), (ρ, ρ), (0, ρ) with weights 1, √2/2, 1; The NURBS Book §7.3) carried straight
    /// up 2 in v (degree 1).
    fn quarter_cylinder(rho: f64) -> Surface {
        let h = std::f64::consts::FRAC_1_SQRT_2;
        let arc = [(rho, 0.0, 1.0), (rho, rho, h), (0.0, rho, 1.0)];
        let net = arc
            .iter()
            .map(|&(x, y, w)| {
                (0..2)
                    .map(|j| CPoint::new(x * w, y * w, 2.0 * f64::from(j) * w, w))
                    .collect()
            })
            .collect();
        Surface::new(
            net,
            2,
            1,
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            vec![0.0, 0.0, 1.0, 1.0],
        )
        .unwrap()
    }

    /// The largest distance between `a` and `b` at an `n` by `n` grid of parameters over the unit
    /// square (both on it), each evaluated on its own.
    fn sampled_gap(a: &Surface, b: &Surface, n: u32) -> f64 {
        let mut most = 0.0_f64;
        for i in 0..=n {
            for j in 0..=n {
                let (u, v) = (f64::from(i) / f64::from(n), f64::from(j) / f64::from(n));
                let p = a.eval(u, v, Side::Left, Side::Left).unwrap();
                let q = b.eval(u, v, Side::Left, Side::Left).unwrap();
                most = most.max((p - q).length());
            }
        }
        most
    }

    /// solidcraft#34063: a rational surface whose weights are all one number is its unweighted
    /// net, `Σ N N 2 P / Σ N N 2 = Σ N N P`: the bound is the rounding it counts, nothing more.
    /// The hill's moved homogeneous net is at most 2 · 9 = 18 a coordinate (weights 2), so the
    /// cutting's error (`γ_36 · 2 · 18` = 1.4e-13 a coordinate, `I = 2` insertions) and the move's
    /// (`γ_1` of at most 18) carried through the product with the weights (twice that again)
    /// and its own rounding (`product_rounding` of degrees (6, 6), `γ_80` of about 18 · 2) come to
    /// about 2e-12 over the least weight 2: below 1e-11.
    #[test]
    fn a_rational_surface_of_equal_weights_is_no_distance_from_its_net() {
        let s = hill();
        let r = weighted_all(&s, 2.0);
        for want in [0.0, f64::INFINITY] {
            let d = certified_rational_distance(&r, &s, want).unwrap();
            assert!(d < 1e-11, "{d}");
        }
    }

    /// solidcraft#34063: the quarter cylinder of radius 10 against the polynomial surface on its
    /// own points (a parabola carried up). Halfway round, the circle is at ρ (1/√2, 1/√2) and the
    /// parabola at ρ (3/4, 3/4) (the Bernstein weights 1/4, 1/2, 1/4 on both, the circle's divided
    /// by 1/2 + √2/4), so they are `(3√2/4 − 1) ρ` apart there: the bound is at least that and
    /// every gap sampled on a 200 × 200 grid. Unrefined it is the whole patch's hull; refined until
    /// within `want = 0` (every piece quartered to the deepest) it is no larger, and within a tenth
    /// of the largest sampled gap, the hull closing on the gap as the pieces shrink.
    #[test]
    fn a_quarter_cylinder_is_bounded_from_its_parabola_and_refined_towards_the_gap() {
        let rho = 10.0;
        let r = quarter_cylinder(rho);
        let p = unweighted_net(&r);
        let halfway = (3.0 * std::f64::consts::SQRT_2 / 4.0 - 1.0) * rho;
        let sampled = sampled_gap(&r, &p, 200);
        assert!(sampled >= halfway - 1e-12, "{sampled} {halfway}");
        let whole = certified_rational_distance(&r, &p, f64::INFINITY).unwrap();
        let refined = certified_rational_distance(&r, &p, 0.0).unwrap();
        for d in [whole, refined] {
            assert!(d >= sampled && d >= halfway, "{d} {sampled} {halfway}");
        }
        assert!(refined <= whole, "{refined} {whole}");
        assert!(refined <= 1.1 * sampled, "{refined} {sampled}");
    }

    /// solidcraft#34063: weights far apart (an interior weight of 1e4, which pulls the patch onto
    /// its control point, and one of 1e-6, which pushes it away) still give a finite bound at
    /// least every sampled gap from the unweighted net.
    #[test]
    fn far_apart_weights_are_bounded_soundly() {
        for w in [1e4, 1e-6] {
            let s = hill();
            let mut r = weighted_all(&s, 1.0);
            let c = r.cpt_mut(2, 1).unwrap();
            *c = CPoint::new(c.x * w, c.y * w, c.z * w, w);
            for want in [0.0, 0.01, f64::INFINITY] {
                let d = certified_rational_distance(&r, &s, want).unwrap();
                let sampled = sampled_gap(&r, &s, 60);
                assert!(
                    d.is_finite() && d >= sampled,
                    "w {w}, want {want}: {d} {sampled}"
                );
            }
        }
    }

    /// solidcraft#34063: weights that are not positive or not finite, a first surface that is
    /// not rational, a second that is, other domains and a want that is not a bound are refused.
    #[test]
    fn what_the_rational_bound_does_not_take_is_refused() {
        let s = hill();
        let r = weighted_all(&s, 1.0);
        for bad in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            let mut x = r.clone();
            x.cpt_mut(1, 1).unwrap().w = bad;
            assert!(
                matches!(
                    certified_rational_distance(&x, &s, 0.0),
                    Err(SolidError::InvalidInput { .. })
                ),
                "weight {bad}"
            );
        }
        let refused = |r: &Surface, p: &Surface, want: f64| {
            matches!(
                certified_rational_distance(r, p, want),
                Err(SolidError::InvalidInput { .. })
            )
        };
        assert!(refused(&s, &s, 0.0), "not rational");
        assert!(refused(&r, &r, 0.0), "the second rational");
        assert!(refused(&r, &s, -1.0) && refused(&r, &s, f64::NAN), "a want");
        let mut other = s.clone();
        other
            .reparam_to_interval(
                Rectangle {
                    ul: 0.0,
                    ur: 2.0,
                    vb: 0.0,
                    vt: 1.0,
                },
                Direction::U,
            )
            .unwrap();
        assert!(refused(&r, &other, 0.0), "another domain");
    }

    /// solidcraft#34063's review: a quarter cylinder in the subnormal range (radius 1e-310) is
    /// bounded soundly: at least its gap at the middle, `(3√2/4 − 1) ρ` (as for any radius), the
    /// absolute rounding there counted.
    #[test]
    fn a_subnormal_surface_is_bounded_soundly() {
        let rho = 1e-310;
        let r = quarter_cylinder(rho);
        let p = unweighted_net(&r);
        let middle = (3.0 * std::f64::consts::SQRT_2 / 4.0 - 1.0) * rho;
        for want in [0.0, f64::INFINITY] {
            let d = certified_rational_distance(&r, &p, want).unwrap();
            assert!(d >= middle, "{d} {middle}");
        }
    }

    /// solidcraft#34063's review: the move into the frame is rounded in the frame, so a surface
    /// far from the origin carries no rounding of where it is. The hill moved 1e9 along x (every
    /// coordinate still exact, its points 2 apart) at weight 1 is its own net, bounded by the
    /// rounding of its size alone, as at the origin (below 1e-11, as
    /// `a_rational_surface_of_equal_weights_is_no_distance_from_its_net` derives), where a move
    /// rounded at `γ_2 (|x| + |c|)` would leave 4.4e-7.
    #[test]
    fn a_far_surface_carries_no_rounding_of_its_place() {
        let s = hill();
        let net = s
            .rows()
            .map(|row| {
                row.iter()
                    .map(|c| CPoint::new(c.x + 1e9, c.y, c.z, NOW))
                    .collect()
            })
            .collect();
        let far = Surface::new(
            net,
            s.p(),
            s.q(),
            s.u_knots().to_vec(),
            s.v_knots().to_vec(),
        )
        .unwrap();
        let d = certified_rational_distance(&weighted_all(&far, 1.0), &far, 0.0).unwrap();
        assert!(d < 1e-11, "{d}");
    }

    /// solidcraft#34063's review: a product past the floating range is refused, never read as a
    /// weight. A bilinear patch weighted 1e308 at u = 0 and 9e307 at u = 1, its Euclidean points
    /// those of the polynomial patch `(0.01 u, v, 0)`, is `x = 0.009 u / (1 - 0.1 u)`, apart from
    /// it by `0.01 u - 0.009 u / (1 - 0.1 u)`, at most 2.6334e-4 (at `u = (1 - √0.9) / 0.1`).
    /// Raising the weights adds them past `f64::MAX`: the bound refuses (overflow) or, if it
    /// answers, is at least that gap.
    #[test]
    fn weights_past_the_floating_range_are_refused_not_read() {
        let knots = vec![0.0, 0.0, 1.0, 1.0];
        let rational = |w: [f64; 2]| {
            (0..2)
                .map(|i| {
                    let x = [0.0, 0.01][i];
                    (0..2)
                        .map(|j| {
                            let y = f64::from(u8::try_from(j).unwrap());
                            CPoint::new(x * w[i], y * w[i], 0.0, w[i])
                        })
                        .collect()
                })
                .collect()
        };
        let r = Surface::new(rational([1e308, 9e307]), 1, 1, knots.clone(), knots.clone()).unwrap();
        let p = unweighted_net(&r);
        for want in [0.0, 1e-6, f64::INFINITY] {
            match certified_rational_distance(&r, &p, want) {
                Ok(d) => assert!(d >= 2.6334e-4, "{d}"),
                Err(e) => assert_eq!(
                    e.query_failure(),
                    Some(&QueryFailure::BoundOverflows),
                    "{e:?}"
                ),
            }
        }
    }

    /// solidcraft#34063: the bound is taken in the rational surface's own frame, so a patch far
    /// from the origin is bounded as tightly as one at it.
    #[test]
    fn the_rational_bound_follows_the_size_not_the_place() {
        let r = quarter_cylinder(10.0);
        let p = unweighted_net(&r);
        let near = certified_rational_distance(&r, &p, f64::INFINITY).unwrap();
        let shift = |s: &Surface| {
            let net = s
                .rows()
                .map(|row| {
                    row.iter()
                        .map(|c| {
                            let w = if c.w == NOW { 1.0 } else { c.w };
                            CPoint::new(c.x + 1e6 * w, c.y, c.z, c.w)
                        })
                        .collect()
                })
                .collect();
            Surface::new(
                net,
                s.p(),
                s.q(),
                s.u_knots().to_vec(),
                s.v_knots().to_vec(),
            )
            .unwrap()
        };
        let far = certified_rational_distance(&shift(&r), &shift(&p), f64::INFINITY).unwrap();
        assert!((far - near).abs() <= 1e-6 * near, "{far} {near}");
    }

    /// solidcraft#34063's review: a piece with a bound of its own keeps it when a quarter's
    /// weights cannot be proved positive. A piece whose weights run from 1 to 1e-300 along u
    /// (linear) has a hull bound (each point over a positive weight), but the quarter at the
    /// light end carries a quartering error of about 1e-16, above its least weight: unproved.
    /// The piece's own bound stands, rather than a refusal.
    #[test]
    fn a_quarter_without_a_bound_leaves_its_piece_s() {
        let n = [0, 1, 2].map(|_| Bounded::exact(Bernstein2::new(1, 0, vec![1.0, 1.0]).unwrap()));
        let w = Bounded::exact(Bernstein2::new(1, 0, vec![1.0, 1e-300]).unwrap());
        let own = hull_bound(&n, &w).unwrap().unwrap();
        let mut splits = RATIONAL_SPLITS;
        let got = piece_bound(&n, &w, 0.0, 0, &mut splits, &|| Ok(())).unwrap();
        assert_eq!(got, own);
        assert!(splits < RATIONAL_SPLITS, "it was quartered");
    }

    /// solidcraft#34063: under a cancelled kernel the rational bound is cancelled.
    #[test]
    fn the_rational_bound_under_a_cancelled_kernel_is_cancelled() {
        let mut k = Kernel::default();
        let token = crate::kernel::CancelToken::new();
        token.cancel();
        k.set_cancel_token(token);
        let r = quarter_cylinder(10.0);
        let p = unweighted_net(&r);
        assert!(matches!(
            certified_rational_distance_in(&k, &r, &p, 0.0),
            Err(SolidError::Cancelled { .. })
        ));
        assert!(certified_rational_distance_in(&Kernel::default(), &r, &p, 0.0).is_ok());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
