
    use super::*;
    use crate::nurbs::b_spline_curve::BSplineCurve;
    use crate::nurbs::b_spline_surface::BSplineSurface;
    use crate::nurbs::crv_basic::Curve as Nurb;
    use crate::nurbs::math::NOZ;
    use crate::nurbs::srf_basic::Surface as Net;

    /// `S(u, v) = (100000 + u, -200000 + v, 50000 + 100 (u^2 - 1) v (1 - v))` over
    /// `[0, 2] x [0, 1]`: on `u = 1` it is a straight line, and past it by `e` the middle of the
    /// line rises by `50 e` while its ends do not.
    fn arched() -> Surface {
        let z = [-100.0, -100.0, 300.0];
        let rows = z.iter().zip([0.0, 1.0, 2.0]).map(|(&z, u)| {
            let at = |v: f64, z: f64| CPoint::new(1e5 + u, -2e5 + v, 5e4 + z, NOW);
            vec![at(0.0, 0.0), at(0.5, 0.5 * z), at(1.0, 0.0)]
        });
        let ends = |t: f64| vec![0.0, 0.0, 0.0, t, t, t];
        let net = Net::new(rows.collect(), 2, 2, ends(2.0), ends(1.0)).unwrap();
        Surface::from(BSplineSurface::from_gw_nurb(&net))
    }

    fn line(from: [f64; 2], to: [f64; 2]) -> Curve {
        let points = [from, to].map(|p| CPoint::new(p[0], p[1], NOZ, NOW));
        let nurb = Nurb::new(points.to_vec(), 1, vec![0.0, 0.0, 1.0, 1.0]).unwrap();
        Curve::from(BSplineCurve::from_nurb(nurb, 2, false))
    }

    /// A trim along `u = 1 + 1e-10`, with the domain ending at 1: at its two control points the
    /// surface is 1e-10 from the side, and at the middle 5e-9. The bound is of the middle.
    #[test]
    fn the_shift_onto_a_domain_covers_a_trim_between_its_control_points() {
        let (k, s) = (Kernel::default(), arched());
        let domain = Extent2d::from_points(Point2::new(0.0, 0.0), Point2::new(1.0, 1.0));
        let at = |u: f64, v: f64| s.evaluate_point(&k, Point2::new(u, v)).unwrap();
        let e = 1e-10;
        let ends = (at(1.0 + e, 0.0) - at(1.0, 0.0)).length();
        assert!(ends < 1.5e-10, "{ends:e}");
        let past = line([1.0 + e, 0.0], [1.0 + e, 1.0]);
        let onto = trim_onto_domain(&k, &s, &past, &domain).unwrap().unwrap();
        assert_eq!(onto.past, [true, false]);
        assert!(onto.shift >= 5e-9 && onto.shift < 2.1e-8, "{onto:?}");
        // on the domain nothing moves
        let on = line([1.0, 0.0], [1.0, 1.0]);
        let onto = trim_onto_domain(&k, &s, &on, &domain).unwrap().unwrap();
        assert_eq!((onto.shift, onto.past), (0.0, [false; 2]));
        // past v = 1 the surface itself ends, so nothing is proved there
        let beyond = line([0.5, 0.9], [0.5, 1.0 + e]);
        assert_eq!(trim_onto_domain(&k, &s, &beyond, &domain).unwrap(), None);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
