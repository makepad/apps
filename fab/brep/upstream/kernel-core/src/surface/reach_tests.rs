
    use super::*;
    use crate::nurbs::math::{CPoint, NOW};
    use crate::nurbs::srf_basic::Surface as Net;

    fn k() -> Kernel {
        Kernel::default()
    }

    /// A bilinear (degree 1 × 1) patch through four corners: the first pair the row u = 0 (v
    /// running from the first corner to the second), the second pair the row u = 1.
    fn bilinear(c: [[f64; 3]; 4]) -> Surface {
        let p = |q: [f64; 3]| CPoint::new(q[0], q[1], q[2], NOW);
        let rows = vec![vec![p(c[0]), p(c[1])], vec![p(c[2]), p(c[3])]];
        let n = Net::new(
            rows,
            1,
            1,
            vec![0.0, 0.0, 1.0, 1.0],
            vec![0.0, 0.0, 1.0, 1.0],
        )
        .unwrap();
        Surface::from(BSplineSurface::from_gw_nurb(&n))
    }

    fn region(lo: [f64; 3], hi: [f64; 3]) -> Extent3d {
        Extent3d::from_bounds(lo[0], lo[1], lo[2], hi[0], hi[1], hi[2])
    }

    #[test]
    fn the_doubling_stops_where_the_rounding_passes_the_tolerance() {
        // 100 · 2^n · ε > 1e-6 first at n = 26 (2^25 = 3.4e7 < 1e-8 / ε = 4.5e7 < 2^26)
        assert_eq!(doublings(100.0, 1e-6), 26);
        assert_eq!(doublings(1.0, 0.0), 1);
        assert_eq!(doublings(f64::NAN, 1e-6), 1);
    }

    /// A flat strip on z = 0 (x 0…100, y 0…120) continued past its y sides into a region
    /// y −10…130 stays on its plane and its own box keeps its net: the far sides leave the
    /// region, and the pieces past it are the two strips.
    #[test]
    fn a_flat_strip_runs_on_in_its_plane_past_the_region() {
        let s = bilinear([
            [0.0, 0.0, 0.0],
            [0.0, 120.0, 0.0],
            [100.0, 0.0, 0.0],
            [100.0, 120.0, 0.0],
        ]);
        let kk = k();
        let c = continued_across(
            &kk,
            &s,
            &[BoxSide::VMin, BoxSide::VMax],
            &region([20.0, -10.0, -30.0], [30.0, 130.0, 30.0]),
            1e-6,
        )
        .unwrap()
        .unwrap();
        assert_eq!(c.source, 0.0);
        assert_eq!(c.pieces.len(), 2);
        assert!(c.reach[0].is_none() && c.reach[1].is_none());
        assert!(c.reach[2].is_some() && c.reach[3].is_some());
        let dom = c.surface.natural_uv_domain_with_nurb(&kk).unwrap();
        for v in [dom.v_min(), dom.v_max()] {
            let p = c.surface.evaluate_point(&kk, Point2::new(0.5, v)).unwrap();
            assert!(p.z.abs() <= 1e-9, "{p:?}");
            assert!(p.y < -10.0 || p.y > 130.0, "{p:?}");
        }
    }

    /// A flat trapezoid on y = 0 narrowing up, (−10, 0, 0) to (10, 0, 0) below and (−5, 0, 10)
    /// to (5, 0, 10) above, continued up past z = 10 into a region reaching z = 40: its
    /// rulings meet at (0, 0, 20), where its width is gone and its normal turns over. The
    /// middle ruling gets there first, 10 past the side (the outer ones √125 = 11.18).
    #[test]
    fn a_strip_whose_rulings_meet_inside_the_region_is_refused_for_folding() {
        let s = bilinear([
            [-10.0, 0.0, 0.0],
            [10.0, 0.0, 0.0],
            [-5.0, 0.0, 10.0],
            [5.0, 0.0, 10.0],
        ]);
        let kk = k();
        let r = continued_across(
            &kk,
            &s,
            &[BoxSide::UMax],
            &region([-30.0, -5.0, -5.0], [30.0, 5.0, 40.0]),
            1e-6,
        )
        .unwrap();
        match r {
            Err(NotContinued::Folds(d)) => assert!((d - 10.0).abs() <= 1e-6, "{d}"),
            other => panic!("{other:?}"),
        }
    }

    /// A strip that twists is not a fold. `S(u, v) = (u, (1 − u) v, u (v − 1)²)` over u −1…1,
    /// v 0…1 (straight in u: degree 1 by 2), its strip past u = 0 (`UMax` of u −1…0) looked
    /// along for folds out to u = 1. Its normal is `(−2uv(v − 1) − (1 − u)(v − 1)², −2u(v − 1),
    /// 1 − u)`, which vanishes only at (1, 1), √2 past the side on the ruling v = 1: there it
    /// folds. On every other ruling the normal turns past a right angle without vanishing
    /// (v = ½: at u = 17/19, its length 0.99 against 1.03 at the side; v = ⅜: 0.98 past the
    /// side, which a turn alone took for the fold). On v 0…⅞ alone nothing folds, and the
    /// strip is not proved regular from u = ½ (`span[0]`): on the middle ruling v = 7/16 that is
    /// ½ |(1, −v, (1 − v)²)| past the side.
    #[test]
    fn a_strip_that_only_twists_is_not_taken_for_a_fold() {
        let p = |x: f64, y: f64, z: f64| CPoint::new(x, y, z, NOW);
        // the controls in v of y = (1 − u) v and z = u (v − 1)² at u = −1 and u = 1
        let rows = vec![
            vec![p(-1.0, 0.0, -1.0), p(-1.0, 1.0, 0.0), p(-1.0, 2.0, 0.0)],
            vec![p(1.0, 0.0, 1.0), p(1.0, 0.0, 0.0), p(1.0, 0.0, 0.0)],
        ];
        let n = Net::new(
            rows,
            1,
            2,
            vec![-1.0, -1.0, 1.0, 1.0],
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        )
        .unwrap();
        let net = BSplineSurface::from_gw_nurb(&n);
        let s = Surface::from(net.clone());
        let kk = k();
        let source = Extent2d::from_bounds(-1.0, 0.0, 0.0, 1.0);
        let whole = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let on = |u: f64, v: f64| s.evaluate_point(&kk, Point2::new(u, v)).unwrap();
        assert!(on(0.5, 0.5).distance(Vec3::new(0.5, 0.25, 0.125)) <= 1e-12);
        assert!(on(-1.0, 1.0).distance(Vec3::new(-1.0, 2.0, 0.0)) <= 1e-12);
        match fold_on_rulings(&kk, &s, &net, &source, &whole, [0.5, 1.0], BoxSide::UMax).unwrap() {
            NotContinued::Folds(d) => assert!((d - 2.0_f64.sqrt()).abs() <= 1e-9, "{d}"),
            other => panic!("{other:?}"),
        }
        let twisting = Extent2d::from_bounds(0.0, 0.0, 1.0, 0.875);
        let v: f64 = 7.0 / 16.0;
        let w = 1.0 - v;
        let expected = 0.5 * (1.0 + v * v + w * w * w * w).sqrt();
        match fold_on_rulings(&kk, &s, &net, &source, &twisting, [0.5, 1.0], BoxSide::UMax).unwrap()
        {
            NotContinued::NotProvedRegular(d) => {
                assert!((d - expected).abs() <= 1e-9, "{d} vs {expected}");
            }
            other => panic!("{other:?}"),
        }
    }

    /// A strip that narrows to a point at its side (a row of one point) is left: it closes to
    /// a point there.
    #[test]
    fn a_side_that_closes_to_a_point_is_refused() {
        let s = bilinear([
            [-10.0, 0.0, 0.0],
            [10.0, 0.0, 0.0],
            [0.0, 0.0, 10.0],
            [0.0, 0.0, 10.0],
        ]);
        let kk = k();
        let r = continued_across(
            &kk,
            &s,
            &[BoxSide::UMax],
            &region([-30.0, -5.0, -5.0], [30.0, 5.0, 40.0]),
            1e-6,
        )
        .unwrap();
        assert_eq!(r.map(|c| c.reach), Err(NotContinued::ClosesToPoint));
    }

    /// The pieces not proved regular are told from the side by how near they begin, whatever
    /// order they were found in: past u = 1 (`UMax`) the nearest begins at 1.1 and the farthest
    /// ends at 2; before u = 0 (`UMin`) at −0.4 and −2.
    #[test]
    fn the_unproved_span_is_from_the_nearest_piece_to_the_farthest() {
        let piece = |u0: f64, u1: f64| Extent2d::from_bounds(u0, 0.0, u1, 1.0);
        assert_eq!(
            unproved_span(&[piece(1.5, 2.0), piece(1.1, 1.2)], BoxSide::UMax, 1.0),
            Some([1.1, 2.0])
        );
        assert_eq!(
            unproved_span(&[piece(-0.5, -0.4), piece(-2.0, -1.5)], BoxSide::UMin, 0.0),
            Some([-0.4, -2.0])
        );
        assert_eq!(unproved_span(&[], BoxSide::UMax, 1.0), None);
    }

    /// A rational net whose end weights differ in ratio (1 and 2 on its two columns) continued
    /// past u = 1 a short way, into a region up to y = 1.5: over the source's box the result is
    /// the source within the bound it says, and that bound is within a quarter of the
    /// tolerance.
    ///
    /// Why 1.5: the rulings leave (1, 1, v) along (0.5, 1, v(v − 1)/(1 + v)), all in the plane
    /// y − 1 = 2(x − 1). With a = y − 1 past the side, the ruling from v is
    /// z = v + a v(v − 1)/(1 + v), and neighbouring rulings meet where
    /// a = (1 + v)²/(1 − 2v − v²) (for v < √2 − 1 only), least at v = 0: a = 1, the point
    /// (1.5, 2, 0), √1.25 along the ruling. A region up to y = 2 has that fold on its corner and
    /// is refused for it, rightly. Up to y = 1.5 (a ≤ 0.5) the normal's length is at least
    /// (1 + v)(1 − a), half its length at the side, so the strip is regular wherever it meets
    /// the region.
    #[test]
    fn over_its_own_box_a_continued_rational_net_is_within_the_bound_it_says() {
        let p = |x: f64, y: f64, z: f64, w: f64| CPoint::new(x, y, z, w);
        let rows = vec![
            vec![p(0.0, 0.0, 0.0, 1.0), p(0.0, 0.0, 1.0, 1.0)],
            vec![p(0.5, 0.0, 0.0, 1.0), p(1.0, 0.0, 2.0, 2.0)],
            vec![p(1.0, 1.0, 0.0, 1.0), p(1.0, 1.0, 1.0, 1.0)],
        ];
        let n = Net::new(
            rows,
            2,
            1,
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            vec![0.0, 0.0, 1.0, 1.0],
        )
        .unwrap();
        let s = Surface::from(BSplineSurface::from_gw_nurb(&n));
        let kk = k();
        let tol = 1e-6;
        match continued_across(
            &kk,
            &s,
            &[BoxSide::UMax],
            &region([0.0, 0.0, 0.0], [1.5, 2.0, 1.0]),
            tol,
        )
        .unwrap()
        {
            Err(NotContinued::Folds(d)) => assert!((d - 1.25_f64.sqrt()).abs() <= 1e-6, "{d}"),
            other => panic!("{other:?}"),
        }
        let c = continued_across(
            &kk,
            &s,
            &[BoxSide::UMax],
            &region([0.0, 0.0, 0.0], [1.5, 1.5, 1.0]),
            tol,
        )
        .unwrap()
        .unwrap();
        assert!(c.source <= 0.25 * tol, "{}", c.source);
        assert!(c.reach[1].is_some());
        for u in [0.0, 0.25, 0.5, 0.75, 1.0] {
            for v in [0.0, 0.3, 0.5, 0.9, 1.0] {
                let uv = Point2::new(u, v);
                let was = s.evaluate_point(&kk, uv).unwrap();
                let now = c.surface.evaluate_point(&kk, uv).unwrap();
                assert!(was.distance(now) <= c.source, "{u} {v}: {was:?} {now:?}");
            }
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
