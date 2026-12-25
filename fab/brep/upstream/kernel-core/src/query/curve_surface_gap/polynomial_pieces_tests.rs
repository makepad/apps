
    use super::*;
    use crate::math::det;
    use crate::math::Point3;
    use crate::nurbs::b_spline_curve::KnotType;
    use crate::nurbs::b_spline_surface::{
        BSplineSurface, BSplineSurfaceForm, CanonicalSurfaceData,
    };
    use crate::nurbs::crv_basic::Curve as NurbCurve;
    use crate::nurbs::math::{CPoint, NOW};

    /// [`trim_distance_bound`] of `uv`'s image over `trim` from `curve` over `[0, 1]`.
    fn distance(
        k: &Kernel,
        curve: &BSplineCurve,
        uv: &BSplineCurve,
        s: &Surface,
        trim: [f64; 2],
        floor: f64,
        accept: f64,
    ) -> Result<Option<f64>> {
        trim_distance_bound(k, curve, [0.0, 1.0], uv, trim, s, floor, accept)
    }

    /// A stationary quotient's enclosure is as narrow as its own variation, not as wide as its
    /// denominator's: `x / w` with `x = w / 2` and `w = 1 + δ` is `1/2` everywhere, enclosed
    /// to rounding over `|δ| ≤ 0.1` (the plain quotient `range(x) / range(w)` is about `0.2`
    /// wide there); and `(1 + 2δ + δ²) / (1 + δ)`, which is `1 + δ`, is enclosed over the
    /// same range, every sampled value inside and the enclosure narrower than the plain
    /// quotient's.
    #[test]
    fn a_stationary_quotient_is_enclosed_by_its_own_variation() {
        let iv = |c: &[f64]| c.iter().map(|&x| Ivl::from(x)).collect::<Vec<_>>();
        let rho = 0.1;
        let w = iv(&[1.0, 1.0]);
        let half = quotient_range(&iv(&[0.5, 0.5]), &w, rho);
        assert!(half.lo <= 0.5 && 0.5 <= half.hi, "{half:?}");
        assert!(half.hi - half.lo < 1e-14, "{half:?}");
        let plain = range(&iv(&[0.5, 0.5]), rho) / range(&w, rho);
        assert!(plain.hi - plain.lo > 0.19, "{plain:?}");
        let line = quotient_range(&iv(&[1.0, 2.0, 1.0]), &w, rho);
        for j in 0..=1000 {
            let d = -rho + 2.0 * rho * f64::from(j) / 1000.0;
            assert!(line.lo <= 1.0 + d && 1.0 + d <= line.hi, "{d}: {line:?}");
        }
        // (centred: 1 + [-0.11, 0.11] / [0.9, 1.1], about 0.244 wide; plain: [0.79, 1.21] /
        // [0.9, 1.1], about 0.627)
        assert!(line.hi - line.lo < 0.245, "{line:?}");
    }

    /// The plane z = 0 over x, y in 0..1 as a bilinear net cut at 0.5 both ways (four cells).
    fn plane() -> Surface {
        let mut points = Vec::new();
        for i in 0..3 {
            for j in 0..3 {
                points.push(Point3::new(0.5 * f64::from(i), 0.5 * f64::from(j), 0.0));
            }
        }
        let net = BSplineSurface::create_canonical(&CanonicalSurfaceData {
            u_degree: 1,
            v_degree: 1,
            control_points: &points,
            form: BSplineSurfaceForm::Unspecified,
            u_multiplicities: &[2, 1, 2],
            v_multiplicities: &[2, 1, 2],
            u_knots: &[0.0, 0.5, 1.0],
            v_knots: &[0.0, 0.5, 1.0],
            knot_type: KnotType::Unspecified,
            weights: Some(&[1.0; 9]),
            uv_domain: None,
        })
        .unwrap();
        Surface::from(net)
    }

    /// Half the circle of radius 0.4 about `(cx, cy)` at height `z`, two rational quadratic
    /// quarters (knots 0, 0.5, 1).
    fn half_circle(cx: f64, cy: f64, z: f64) -> BSplineCurve {
        let w = std::f64::consts::FRAC_1_SQRT_2;
        let r = 0.4;
        let at = |x: f64, y: f64, w: f64| CPoint::new((cx + x) * w, (cy + y) * w, z * w, w);
        let c = NurbCurve::new(
            vec![
                at(r, 0.0, 1.0),
                at(r, r, w),
                at(0.0, r, 1.0),
                at(-r, r, w),
                at(-r, 0.0, 1.0),
            ],
            2,
            vec![0.0, 0.0, 0.0, 0.5, 0.5, 1.0, 1.0, 1.0],
        )
        .unwrap();
        BSplineCurve::from_nurb(c, 3, false)
    }

    /// An arc `lift` above its own UV arc on a four-cell plane (the arc crossing the cells'
    /// knot line inside its pieces): the gap is `lift` everywhere, and the bound is at least
    /// `lift` and above it by no more than the closing rule leaves (a piece closes once its
    /// bound is within a thousandth of its end values, `CLOSE_RELATIVE`). Held to a tolerance above it, the bound is at least
    /// `lift` and at most that tolerance.
    #[test]
    fn an_arc_over_its_uv_arc_is_bounded_by_its_height() {
        let k = Kernel::default();
        let s = plane();
        let lift = 3.0e-7;
        let curve = half_circle(0.45, 0.45, lift);
        let uv = half_circle(0.45, 0.45, 0.0);
        let g = distance(&k, &curve, &uv, &s, [0.0, 1.0], 1e-12, 0.0)
            .unwrap()
            .unwrap();
        assert!(g >= lift && g <= lift * (1.0 + 1.1e-3), "{g:e}");
        let g = distance(&k, &curve, &uv, &s, [0.0, 1.0], 1e-12, 1e-5)
            .unwrap()
            .unwrap();
        assert!(g >= lift && g <= 1e-5, "{g:e}");
    }

    /// An arc `lift` above its own UV arc where the UV arc touches the net's end `v = 1`
    /// tangentially at its top (centre `(cx, 0.6)`, radius 0.4). Every piece near the
    /// tangency has a UV box that, enclosed as the plain quotient, reaches past the end and
    /// takes the continuation's slack, so the pieces never close and the bisection budget
    /// runs out (no bound). With the centred form those boxes stay on the net, and the bound
    /// closes as it does away from the end: at least `lift`, within the closing rule's
    /// thousandth.
    #[test]
    fn an_arc_tangent_to_the_net_end_is_bounded_by_its_height() {
        let k = Kernel::default();
        let s = plane();
        let lift = 3.0e-7;
        for cx in [0.45, 0.5] {
            let curve = half_circle(cx, 0.6, lift);
            let uv = half_circle(cx, 0.6, 0.0);
            let g = distance(&k, &curve, &uv, &s, [0.0, 1.0], 1e-12, 0.0)
                .unwrap()
                .unwrap_or_else(|| panic!("{cx}: no bound"));
            assert!(g >= lift && g <= lift * (1.0 + 1.1e-3), "{cx}: {g:e}");
        }
    }

    /// A UV arc moved 1e-4 along u from its curve's shadow (the half circle of radius `r`):
    /// the image's distance from the arc at angle `θ` is `|sqrt(r² + 2 r d cos θ + d²) − r|`,
    /// at most `d` = 1e-4 (at both ends), and held to a tolerance of 1e-5 the bound still
    /// says it is over (at least 1e-4).
    #[test]
    fn a_trim_off_its_edge_is_bounded_above_the_tolerance() {
        let k = Kernel::default();
        let s = plane();
        let curve = half_circle(0.45, 0.45, 0.0);
        let uv = half_circle(0.45 + 1e-4, 0.45, 0.0);
        let g = distance(&k, &curve, &uv, &s, [0.0, 1.0], 1e-9, 1e-5)
            .unwrap()
            .unwrap();
        assert!(
            (1e-4 * (1.0 - 1e-12)..=1e-4 * (1.0 + 1e-3)).contains(&g),
            "{g:e}"
        );
        // (over a part of the trim as well: there the image of each end is off the arc
        // radially, by `| |P − c| − r |` in closed form, and the bound is at least that)
        let g = distance(&k, &curve, &uv, &s, [0.3, 0.7], 1e-9, 1e-5)
            .unwrap()
            .unwrap();
        for t in [0.3, 0.7] {
            let p = uv.evaluate_point(t).unwrap();
            let off = (det::hypot(p.x - 0.45, p.y - 0.45) - 0.4).abs();
            assert!(g >= off * (1.0 - 1e-9) && off > 1e-6, "{t}: {g:e} {off:e}");
        }
    }

    /// A line `lift` above its UV line across the four cells' knot lines (each cell bounded
    /// over the part of the piece the UV line spends in it), with the UV line also given as
    /// a rational line (weights 1 and 2, the same points at other parameters, so the curve
    /// is its image, rational the same way): at least `lift` and above it by no more than
    /// the closing rule leaves.
    #[test]
    fn a_line_across_knot_lines_is_bounded_by_its_height() {
        let k = Kernel::default();
        let s = plane();
        let lift = 2.0e-7;
        let line = |a: [f64; 4], b: [f64; 4]| {
            let c = NurbCurve::new(
                vec![
                    CPoint::new(a[0] * a[3], a[1] * a[3], a[2] * a[3], a[3]),
                    CPoint::new(b[0] * b[3], b[1] * b[3], b[2] * b[3], b[3]),
                ],
                1,
                vec![0.0, 0.0, 1.0, 1.0],
            )
            .unwrap();
            BSplineCurve::from_nurb(c, 3, false)
        };
        for w1 in [1.0, 2.0] {
            let curve = line([0.2, 0.3, lift, 1.0], [0.9, 0.8, lift, w1]);
            let uv = line([0.2, 0.3, 0.0, 1.0], [0.9, 0.8, 0.0, w1]);
            for accept in [0.0, 1e-5] {
                let g = distance(&k, &curve, &uv, &s, [0.0, 1.0], 1e-12, accept)
                    .unwrap()
                    .unwrap();
                let most = (lift * (1.0 + 1.1e-3)).max(accept);
                assert!(g >= lift && g <= most, "{w1} {accept:e}: {g:e}");
            }
        }
    }

    /// The ramp z = x over x, y in 0..1 as a bilinear net (one cell); a B-spline surface does
    /// not continue past its net, so a box past its end takes `NetSurface::partials`' slack.
    fn ramp() -> Surface {
        let mut points = Vec::new();
        for i in 0..2 {
            for j in 0..2 {
                let x = f64::from(i);
                points.push(Point3::new(x, f64::from(j), x));
            }
        }
        let net = BSplineSurface::create_canonical(&CanonicalSurfaceData {
            u_degree: 1,
            v_degree: 1,
            control_points: &points,
            form: BSplineSurfaceForm::Unspecified,
            u_multiplicities: &[2, 2],
            v_multiplicities: &[2, 2],
            u_knots: &[0.0, 1.0],
            v_knots: &[0.0, 1.0],
            knot_type: KnotType::Unspecified,
            weights: Some(&[1.0; 4]),
            uv_domain: None,
        })
        .unwrap();
        Surface::from(net)
    }

    /// A UV line running a little past the ramp's end u = 1 (a seam's parameters a ulp-scale
    /// out, within what `NetSurface::of`'s probe takes for the surface's own point), its
    /// curve 1e-6 above the ramp's line `(u, 0.5, u)`: the continued end cell and
    /// `NetSurface::partials`' slack enclose it, and the bound is at least the distance in
    /// closed form: the trim's start `(0.5, 0.5, 0.5)` is nearest the edge's start
    /// `(0.5, 0.5, 0.5 + 1e-6)` (its foot on the edge's line falls before the edge), `1e-6`
    /// away, and every later point is within that (`1e-6 / sqrt(2)` from the line where
    /// its foot is on the edge). A line far past the end is refused.
    #[test]
    fn a_trim_past_the_net_end_takes_the_slack() {
        let k = Kernel::default();
        let s = ramp();
        let line = |a: [f64; 3], b: [f64; 3]| {
            let c = NurbCurve::new(
                vec![
                    CPoint::new(a[0], a[1], a[2], NOW),
                    CPoint::new(b[0], b[1], b[2], NOW),
                ],
                1,
                vec![0.0, 0.0, 1.0, 1.0],
            )
            .unwrap();
            BSplineCurve::from_nurb(c, 3, false)
        };
        let end = 1.0 + 1e-10;
        let h = 1e-6;
        let truth = h;
        let curve = line([0.5, 0.5, 0.5 + h], [end, 0.5, end + h]);
        let uv = line([0.5, 0.5, 0.0], [end, 0.5, 0.0]);
        for accept in [0.0, 1e-5] {
            let g = distance(&k, &curve, &uv, &s, [0.0, 1.0], 1e-14, accept)
                .unwrap()
                .unwrap();
            assert!(g >= truth * (1.0 - 1e-9), "{accept:e}: {g:e} < {truth:e}");
            assert!(g <= truth * 1.01 || g <= accept, "{accept:e}: {g:e}");
        }
        let far = 1.1;
        let curve = line([0.5, 0.5, 0.5], [far, 0.5, far]);
        let uv = line([0.5, 0.5, 0.0], [far, 0.5, 0.0]);
        let g = distance(&k, &curve, &uv, &s, [0.0, 1.0], 1e-9, 1e-5).unwrap();
        assert_eq!(g, None);
    }

    /// A trim with another parameterisation than its edge (the same arc, its parameter run
    /// as `t²`, here a quadratic B-spline UV curve along the arc's line): far apart at equal
    /// parameters, on the edge geometrically. The same-parameter gap is large, the distance
    /// is bounded at the height it sits above the plane.
    #[test]
    fn a_trim_with_its_own_parameterisation_is_bounded_by_its_distance() {
        let k = Kernel::default();
        let s = plane();
        let lift = 1e-7;
        let at = |x: f64, y: f64, z: f64| CPoint::new(x, y, z, NOW);
        let c = NurbCurve::new(
            vec![at(0.2, 0.3, lift), at(0.9, 0.8, lift)],
            1,
            vec![0.0, 0.0, 1.0, 1.0],
        )
        .unwrap();
        let curve = BSplineCurve::from_nurb(c, 3, false);
        // W(s) = A + (B − A) s² (a quadratic Bezier with the middle point at A)
        let w = NurbCurve::new(
            vec![at(0.2, 0.3, 0.0), at(0.2, 0.3, 0.0), at(0.9, 0.8, 0.0)],
            2,
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        )
        .unwrap();
        let uv = BSplineCurve::from_nurb(w, 3, false);
        let same = {
            let p = uv.evaluate_point(0.5).unwrap();
            let c = curve.evaluate_point(0.5).unwrap();
            det::hypot(p.x - c.x, p.y - c.y)
        };
        assert!(same > 0.1, "{same:e}");
        for accept in [0.0, 1e-5] {
            let g = distance(&k, &curve, &uv, &s, [0.0, 1.0], 1e-12, accept)
                .unwrap()
                .unwrap();
            let most = (lift * (1.0 + 1.1e-3)).max(accept);
            assert!(g >= lift && g <= most, "{accept:e}: {g:e}");
        }
    }

    /// `shifted` re-centres a polynomial: `(x + 2)^2 = x^2 + 4 x + 4`.
    #[test]
    fn shifted_recentres_a_polynomial() {
        let c = shifted(&[zero(), zero(), Ivl::from(1.0)], 2.0);
        let got: Vec<f64> = c.iter().map(|x| x.mid()).collect();
        assert_eq!(got, vec![4.0, 4.0, 1.0]);
    }

    /// A curve with a corner inside the interval (a spike to 1e-3 between two points on the
    /// plane, the trim the straight line under it) is seen, whatever the tolerance it is
    /// held to.
    #[test]
    fn a_spike_between_knots_is_seen() {
        let k = Kernel::default();
        let s = plane();
        let at = |t: f64| CPoint::new(0.2 + 0.5 * t, 0.3 + 0.3 * t, 0.0, NOW);
        let mut spike = at(1.0 / 64.0);
        spike.z = 1e-3;
        let c = NurbCurve::new(
            vec![at(0.0), spike, at(1.0 / 32.0), at(1.0)],
            1,
            vec![0.0, 0.0, 1.0 / 64.0, 1.0 / 32.0, 1.0, 1.0],
        )
        .unwrap();
        let spiked = BSplineCurve::from_nurb(c, 3, false);
        let w = NurbCurve::new(vec![at(0.0), at(1.0)], 1, vec![0.0, 0.0, 1.0, 1.0]).unwrap();
        let uv = BSplineCurve::from_nurb(w, 3, false);
        let g = distance(&k, &spiked, &uv, &s, [0.0, 1.0], 1e-9, 1e-5)
            .unwrap()
            .unwrap();
        // the trim's point under the spike is off both of the spike's legs by `L h /
        // sqrt(L² + h²)` (`L` the leg's run on the plane, `h` its rise), in closed form
        let run = det::hypot(0.5_f64 / 64.0, 0.3 / 64.0);
        let off = run * 1e-3 / det::hypot(run, 1e-3);
        assert!(g >= off * (1.0 - 1e-9), "{g:e} {off:e}");
    }

    /// An empty, reversed, not finite or out-of-domain range encloses nothing; a cancelled
    /// kernel stops the bisection.
    #[test]
    fn a_range_it_cannot_take_encloses_nothing() {
        let k = Kernel::default();
        let s = plane();
        let curve = half_circle(0.45, 0.45, 0.0);
        let uv = half_circle(0.45, 0.45, 0.0);
        for range in [[0.5, 0.5], [0.7, 0.3], [f64::NAN, 1.0], [0.0, 1.5]] {
            let g = distance(&k, &curve, &uv, &s, range, 1e-9, 1e-5).unwrap();
            assert_eq!(g, None, "{range:?}");
            let g = trim_distance_bound(&k, &curve, range, &uv, [0.0, 1.0], &s, 1e-9, 1e-5);
            assert_eq!(g.unwrap(), None, "edge {range:?}");
        }
        let token = crate::kernel::CancelToken::default();
        token.cancel();
        let cancelled = Kernel {
            cancel: Some(token),
            ..Kernel::default()
        };
        let stopped = distance(&cancelled, &curve, &uv, &s, [0.0, 1.0], 1e-9, 1e-5);
        assert!(
            matches!(&stopped, Err(e) if e.is_cancelled()),
            "{stopped:?}"
        );
        // (a cancelled kernel stops the trim bound before any range it would refuse)
        for range in [[0.0, 1.0], [0.7, 0.3], [f64::NAN, 1.0]] {
            let stopped =
                trim_distance_bound(&cancelled, &curve, range, &uv, [0.0, 1.0], &s, 1e-9, 1e-5);
            assert!(
                matches!(&stopped, Err(e) if e.is_cancelled()),
                "{range:?} {stopped:?}"
            );
        }
    }

    #[test]
    fn poly_inline_and_heap_spill_match_reference_arithmetic() {
        // Inline (len <= 16): (1 + 2x)^2 = 1 + 4x + 4x^2; exact-zero skip stays tighter
        // than or equal to naive `zero() + a * b` while enclosing every exact value.
        let p = Poly::from_slice(&[Ivl::from(1.0), Ivl::from(2.0)]);
        assert!(matches!(p, Poly::Inline { len: 2, .. }));
        let sq = mul(&p, &p);
        let sq_fast = square_poly(&p);
        assert!(matches!(sq, Poly::Inline { len: 3, .. }));
        assert!(matches!(sq_fast, Poly::Inline { len: 3, .. }));
        assert_eq!(sq.len(), 3);
        assert_eq!(sq_fast.len(), 3);
        let want0 = zero() + Ivl::from(1.0) * Ivl::from(1.0);
        let want1 = zero() + Ivl::from(1.0) * Ivl::from(2.0) + Ivl::from(2.0) * Ivl::from(1.0);
        let want2 = zero() + Ivl::from(2.0) * Ivl::from(2.0);
        for (got, fast, want, exact) in [
            (sq[0], sq_fast[0], want0, 1.0),
            (sq[1], sq_fast[1], want1, 4.0),
            (sq[2], sq_fast[2], want2, 4.0),
        ] {
            assert!(got.lo <= exact && exact <= got.hi);
            assert!(want.lo <= got.lo && got.hi <= want.hi);
            assert!(fast.lo <= exact && exact <= fast.hi);
            assert!(want.lo <= fast.lo && fast.hi <= want.hi);
        }

        // Spill (> 16): multiply two 10-term polynomials -> 19-term Heap Poly.
        let a_vec: Vec<Ivl> = (1..=10).map(|i| Ivl::from(f64::from(i))).collect();
        let b_vec: Vec<Ivl> = (1..=10).map(|i| Ivl::from(f64::from(11 - i))).collect();
        let prod = mul(&a_vec, &b_vec);
        let a_sq = square_poly(&a_vec);
        assert!(matches!(prod, Poly::Heap(_)));
        assert!(matches!(a_sq, Poly::Heap(_)));
        assert_eq!(prod.len(), 19);
        assert_eq!(a_sq.len(), 19);
        for k in 0..19 {
            let mut exact_ab = 0.0_f64;
            let mut exact_aa = 0.0_f64;
            let mut want = zero();
            for i in 0..10 {
                if k >= i && k - i < 10 {
                    exact_ab += f64::from((i + 1) as i32 * (10 - (k - i) as i32));
                    exact_aa += f64::from((i + 1) as i32 * ((k - i) as i32 + 1));
                    want = want + a_vec[i] * b_vec[k - i];
                }
            }
            assert!(prod[k].lo <= exact_ab && exact_ab <= prod[k].hi);
            assert!(want.lo <= prod[k].lo && prod[k].hi <= want.hi);
            assert!(a_sq[k].lo <= exact_aa && exact_aa <= a_sq[k].hi);
        }

        // Inline -> Heap resize via add_scaled, plus exact 0 / +1 / -1 fast paths.
        let mut acc = Poly::from_slice(&[Ivl::from(5.0)]);
        assert!(matches!(acc, Poly::Inline { .. }));
        add_scaled(&mut acc, &prod, Ivl::from(2.0));
        assert!(matches!(acc, Poly::Heap(_)));
        assert_eq!(acc.len(), 19);
        assert_eq!(acc[0], Ivl::from(5.0) + prod[0] * Ivl::from(2.0));
        assert_eq!(acc[18], prod[18] * Ivl::from(2.0));

        // Clear & reuse preserves zero-len semantics, exact -1 negation, and exact 0 no-op.
        acc.clear();
        assert_eq!(acc.len(), 0);
        add_scaled(&mut acc, &[Ivl::from(3.0)], Ivl::from(0.0));
        assert_eq!(acc.len(), 0);
        add_scaled(&mut acc, &[Ivl::from(3.0)], Ivl::from(-1.0));
        assert_eq!(acc.len(), 1);
        assert_eq!(acc[0], Ivl::from(-3.0));
        add_scaled(&mut acc, &[Ivl::from(3.0)], Ivl::from(1.0));
        assert!(acc[0].lo <= 0.0 && 0.0 <= acc[0].hi);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
