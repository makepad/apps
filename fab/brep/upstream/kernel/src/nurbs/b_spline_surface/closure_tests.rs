
    use super::*;
    use crate::math::det;
    use crate::nurbs::srf_basic::Surface as Nurb;

    fn cp(x: f64, y: f64, z: f64) -> CPoint {
        CPoint::new(x, y, z, NOW)
    }

    fn cpw(x: f64, y: f64, z: f64, w: f64) -> CPoint {
        CPoint::new(x * w, y * w, z * w, w)
    }

    fn surface(
        rows: Vec<Vec<CPoint>>,
        p: usize,
        q: usize,
        u: Vec<f64>,
        v: Vec<f64>,
    ) -> BSplineSurface {
        let nurb = Nurb::new(rows, p, q, u, v).expect("a valid net");
        BSplineSurface::from_nurb(nurb, false)
    }

    /// A bilinear-in-v, quadratic-in-u tube piece whose first and last u rows are `first`
    /// and `last`.
    fn tube(first: [Vec3; 2], last: [Vec3; 2]) -> BSplineSurface {
        let row = |a: Vec3, b: Vec3| vec![cp(a.x, a.y, a.z), cp(b.x, b.y, b.z)];
        surface(
            vec![
                row(first[0], first[1]),
                row(Vec3::new(5.0, 5.0, 0.0), Vec3::new(5.0, 5.0, 1.0)),
                row(last[0], last[1]),
            ],
            2,
            1,
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            vec![0.0, 0.0, 1.0, 1.0],
        )
    }

    #[test]
    fn equal_lines_bound_zero() {
        let a = [Vec3::new(1.0, 0.0, 0.0), Vec3::new(1.0, 0.0, 1.0)];
        let s = tube(a, a);
        assert_eq!(s.boundary_gap_bound(SurfParamType::U).unwrap(), Some(0.0));
    }

    #[test]
    fn equal_lines_of_weight_one_bound_zero() {
        // explicit weights of 1.0: the Euclidean points are exact and the ratios all 1,
        // so no rounding term is added
        let row = |z: f64| {
            vec![
                cpw(1.0, 0.0, z, 1.0),
                cpw(0.0, 1.0, z, 1.0),
                cpw(1.0, 0.0, z, 1.0),
            ]
        };
        let s = surface(
            vec![row(0.0), row(1.0)],
            1,
            1,
            vec![0.0, 0.0, 1.0, 1.0],
            vec![0.0, 0.0, 1.0, 2.0, 2.0],
        );
        assert_eq!(s.boundary_gap_bound(SurfParamType::V).unwrap(), Some(0.0));
        assert!(s.closes_within(SurfParamType::V, 0.0).unwrap());
    }

    #[test]
    fn the_bound_holds_the_gap_and_is_tight_for_a_translation() {
        let a = [Vec3::new(1.0, 0.0, 0.0), Vec3::new(1.0, 0.0, 1.0)];
        let d = Vec3::new(0.0, 3e-4, 0.0);
        let s = tube(a, [a[0] + d, a[1] + d]);
        let b = s.boundary_gap_bound(SurfParamType::U).unwrap().unwrap();
        // the boundary curves are the lines' segments: the gap is 3e-4 everywhere
        assert!((3e-4..=3e-4 * (1.0 + 1e-14)).contains(&b), "{b}");
    }

    #[test]
    fn proportional_weights_add_no_spread() {
        // a rational net whose last line is the first with every weight doubled: the
        // same curve
        let rows = vec![
            vec![cpw(1.0, 0.0, 0.0, 1.0), cpw(1.0, 0.0, 1.0, 0.5)],
            vec![cpw(5.0, 5.0, 0.0, 1.0), cpw(5.0, 5.0, 1.0, 1.0)],
            vec![cpw(1.0, 0.0, 0.0, 2.0), cpw(1.0, 0.0, 1.0, 1.0)],
        ];
        let s = surface(
            rows,
            2,
            1,
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            vec![0.0, 0.0, 1.0, 1.0],
        );
        let b = s.boundary_gap_bound(SurfParamType::U).unwrap().unwrap();
        // only the rounding of the Euclidean points and the ratio: a few u of the size
        assert!(b < 1e-14, "{b}");
    }

    #[test]
    fn unequal_weights_bound_the_rational_gap() {
        // equal points, unequal weight ratios: the curves differ between the ends
        let rows = vec![
            vec![cpw(0.0, 0.0, 0.0, 1.0), cpw(0.0, 0.0, 1.0, 1.0)],
            vec![cpw(5.0, 5.0, 0.0, 1.0), cpw(5.0, 5.0, 1.0, 1.0)],
            vec![cpw(0.0, 0.0, 0.0, 1.0), cpw(0.0, 0.0, 1.0, 3.0)],
        ];
        let s = surface(
            rows,
            2,
            1,
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            vec![0.0, 0.0, 1.0, 1.0],
        );
        let b = s.boundary_gap_bound(SurfParamType::U).unwrap().unwrap();
        // at v = 1/2 the first boundary is at z = 1/2 and the last at z = 3/4: a gap of
        // 1/4, under the bound (rho 1..3, reach 1: 2)
        assert!((0.25..=2.0 * (1.0 + 1e-14)).contains(&b), "{b}");
    }

    #[test]
    fn the_v_direction_reads_the_columns() {
        let s = tube(
            [Vec3::new(1.0, 0.0, 0.0), Vec3::new(1.0, 0.0, 0.0)],
            [Vec3::new(2.0, 0.0, 0.0), Vec3::new(2.0, 0.0, 0.0)],
        );
        // the first and last rows' ends agree; the middle row's are 1 apart
        let b = s.boundary_gap_bound(SurfParamType::V).unwrap().unwrap();
        assert!((1.0..=1.0 + 1e-14).contains(&b), "{b}");
    }

    #[test]
    fn an_unclamped_direction_certifies_nothing() {
        let rows = vec![
            vec![cp(0.0, 0.0, 0.0), cp(0.0, 0.0, 1.0)],
            vec![cp(1.0, 0.0, 0.0), cp(1.0, 0.0, 1.0)],
            vec![cp(0.0, 0.0, 0.0), cp(0.0, 0.0, 1.0)],
        ];
        let s = surface(
            rows,
            2,
            1,
            vec![0.0, 1.0, 2.0, 3.0, 4.0, 5.0],
            vec![0.0, 0.0, 1.0, 1.0],
        );
        assert_eq!(s.boundary_gap_bound(SurfParamType::U).unwrap(), None);
    }

    #[test]
    fn a_weight_not_positive_certifies_nothing() {
        let rows = vec![
            vec![cpw(0.0, 0.0, 0.0, 1.0), cpw(0.0, 0.0, 1.0, 1.0)],
            vec![cpw(5.0, 5.0, 0.0, -1.0), cpw(5.0, 5.0, 1.0, 1.0)],
            vec![cpw(0.0, 0.0, 0.0, 1.0), cpw(0.0, 0.0, 1.0, -2.0)],
        ];
        let s = surface(
            rows,
            2,
            1,
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            vec![0.0, 0.0, 1.0, 1.0],
        );
        assert_eq!(s.boundary_gap_bound(SurfParamType::U).unwrap(), None);
    }

    #[test]
    fn an_interior_weight_not_positive_certifies_nothing() {
        // positive, equal boundary weights; the middle line's weight is negative, so the
        // rational basis is not a convex combination and the join's control point moves
        // do not bound the surface's
        let rows = vec![
            vec![cpw(0.0, 0.0, 0.0, 1.0), cpw(0.0, 0.0, 1.0, 1.0)],
            vec![cpw(5.0, 5.0, 0.0, -1.0), cpw(5.0, 5.0, 1.0, 1.0)],
            vec![cpw(0.0, 0.0, 0.0, 1.0), cpw(0.0, 0.0, 1.0, 1.0)],
        ];
        let s = surface(
            rows,
            2,
            1,
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            vec![0.0, 0.0, 1.0, 1.0],
        );
        assert_eq!(s.boundary_gap_bound(SurfParamType::U).unwrap(), None);
        assert!(!s.closes_within(SurfParamType::U, 1.0).unwrap());
    }

    #[test]
    fn a_nan_refuses_in_an_unclamped_net_too() {
        let rows = vec![
            vec![cp(f64::NAN, 0.0, 0.0), cp(0.0, 0.0, 1.0)],
            vec![cp(1.0, 0.0, 0.0), cp(1.0, 0.0, 1.0)],
            vec![cp(0.0, 0.0, 0.0), cp(0.0, 0.0, 1.0)],
        ];
        let s = surface(
            rows,
            2,
            1,
            vec![0.0, 1.0, 2.0, 3.0, 4.0, 5.0],
            vec![0.0, 0.0, 1.0, 1.0],
        );
        assert!(s.boundary_gap_bound(SurfParamType::U).is_err());
    }

    #[test]
    fn a_gap_whose_length_underflows_is_not_zero() {
        // 2^-600 apart: the squares of the difference underflow to 0, so its computed
        // length is 0; the bound must still hold the gap
        let t = f64::from_bits(423_u64 << 52);
        assert_eq!(t, det::powi(2.0_f64, -600));
        let o = Vec3::new(0.0, 0.0, 0.0);
        let d = Vec3::new(t, 0.0, 0.0);
        let b = tube([o, o], [d, d])
            .boundary_gap_bound(SurfParamType::U)
            .unwrap()
            .unwrap();
        assert!(b >= t && b <= 4.0 * t, "{b}");
    }

    #[test]
    fn equal_homogeneous_lines_bound_zero_at_any_weight() {
        // weight 0.5 at 1e12: the Euclidean conversion rounds, but the two lines are the
        // same homogeneous points, so their curves are the same and the gap is exactly 0
        let row = |w: f64| vec![cpw(1e12, 0.0, 0.0, w), cpw(1e12, 0.0, 1.0, w)];
        let s = surface(
            vec![row(0.5), row(1.0), row(0.5)],
            2,
            1,
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            vec![0.0, 0.0, 1.0, 1.0],
        );
        assert_eq!(s.boundary_gap_bound(SurfParamType::U).unwrap(), Some(0.0));
        assert!(s.closes_within(SurfParamType::U, 0.0).unwrap());
    }

    #[test]
    fn subnormal_weight_ratios_certify_nothing() {
        // ratios 2^-1074 and 1.25 * 2^-1074 both round to the subnormal 2^-1074: the
        // computed spread would be 0 while the curves are 1/18 apart at the middle
        let big = det::powi(2.0_f64, 1022);
        let small = det::powi(2.0_f64, -52);
        let rows = vec![
            vec![cpw(0.0, 0.0, 0.0, big), cpw(1.0, 0.0, 0.0, big)],
            vec![cpw(0.0, 0.0, 0.0, small), cpw(1.0, 0.0, 0.0, 1.25 * small)],
        ];
        let s = surface(
            rows,
            1,
            1,
            vec![0.0, 0.0, 1.0, 1.0],
            vec![0.0, 0.0, 1.0, 1.0],
        );
        assert_eq!(s.boundary_gap_bound(SurfParamType::U).unwrap(), None);
    }

    #[test]
    fn a_subnormal_weight_certifies_nothing() {
        let tiny = f64::from_bits(1);
        let row = |w: f64| vec![cpw(0.0, 0.0, 0.0, w), cpw(1.0, 0.0, 0.0, w)];
        let s = surface(
            vec![row(1.0), row(tiny), row(1.0)],
            2,
            1,
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            vec![0.0, 0.0, 1.0, 1.0],
        );
        assert_eq!(s.boundary_gap_bound(SurfParamType::U).unwrap(), None);
    }

    #[test]
    fn a_weight_with_a_subnormal_reciprocal_certifies_nothing() {
        // 1 / 2^1023 is subnormal: the conversion's rounding is then absolute, not
        // relative to the coordinate, and the gap's relative allowance no longer covers it
        let huge = f64::from_bits(2046_u64 << 52);
        let row = |w: f64| vec![cpw(0.0, 0.0, 0.0, w), cpw(1.0, 0.0, 0.0, w)];
        let s = surface(
            vec![row(1.0), row(huge), row(1.0)],
            2,
            1,
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            vec![0.0, 0.0, 1.0, 1.0],
        );
        assert_eq!(s.boundary_gap_bound(SurfParamType::U).unwrap(), None);
    }

    #[test]
    fn a_nan_refuses() {
        let a = [Vec3::new(f64::NAN, 0.0, 0.0), Vec3::new(1.0, 0.0, 1.0)];
        let b = [Vec3::new(1.0, 0.0, 0.0), Vec3::new(1.0, 0.0, 1.0)];
        assert!(tube(a, b).boundary_gap_bound(SurfParamType::U).is_err());
    }

    #[test]
    fn an_unclamped_other_direction_certifies_nothing() {
        // U clamped, V not: on V's natural domain [0, 5] the end spans evaluate with
        // basis values that are negative (at v = 0: 4.5, -5.5, 2), so the U boundary
        // lines' differences (delta, -delta, delta) give a gap of 12 delta, past their
        // largest difference
        let d = 1e-3;
        let rows = vec![
            vec![cp(0.0, 0.0, 0.0), cp(0.0, 1.0, 0.0), cp(0.0, 2.0, 0.0)],
            vec![cp(d, 0.0, 0.0), cp(-d, 1.0, 0.0), cp(d, 2.0, 0.0)],
        ];
        let s = surface(
            rows,
            1,
            2,
            vec![0.0, 0.0, 1.0, 1.0],
            vec![0.0, 1.0, 2.0, 3.0, 4.0, 5.0],
        );
        assert_eq!(s.boundary_gap_bound(SurfParamType::U).unwrap(), None);
        assert!(!s.closes_within(SurfParamType::U, 1.0).unwrap());
    }

    #[test]
    fn end_knots_past_the_degree_certify_nothing() {
        // p + 2 equal knots at each end: S at the ends is the second and the
        // second-to-last row, not the net's first and last
        let rows = vec![
            vec![cp(0.0, 0.0, 0.0), cp(0.0, 0.0, 1.0)],
            vec![cp(1.0, 0.0, 0.0), cp(1.0, 0.0, 1.0)],
            vec![cp(2.0, 0.0, 0.0), cp(2.0, 0.0, 1.0)],
            vec![cp(0.0, 0.0, 0.0), cp(0.0, 0.0, 1.0)],
        ];
        let s = surface(
            rows,
            2,
            1,
            vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            vec![0.0, 0.0, 1.0, 1.0],
        );
        assert_eq!(s.boundary_gap_bound(SurfParamType::U).unwrap(), None);
    }

    #[test]
    fn an_overflowing_bound_certifies_nothing() {
        let a = [Vec3::new(1e308, 0.0, 0.0), Vec3::new(1.0, 0.0, 1.0)];
        let b = [Vec3::new(-1e308, 0.0, 0.0), Vec3::new(1.0, 0.0, 1.0)];
        let s = tube(a, b);
        assert_eq!(s.boundary_gap_bound(SurfParamType::U).unwrap(), None);
        assert!(!s.closes_within(SurfParamType::U, f64::MAX).unwrap());
    }

    #[test]
    fn closes_within_needs_the_gap_within_the_tolerance() {
        let a = [Vec3::new(1.0, 0.0, 0.0), Vec3::new(1.0, 0.0, 1.0)];
        let d = Vec3::new(0.0, 3e-4, 0.0);
        let s = tube(a, [a[0] + d, a[1] + d]);
        assert!(s.closes_within(SurfParamType::U, 1e-3).unwrap());
        assert!(!s.closes_within(SurfParamType::U, 1e-4).unwrap());
        assert!(!s.closes_within(SurfParamType::U, f64::NAN).unwrap());
    }

    #[test]
    fn closes_within_needs_equal_boundary_weights() {
        // the boundary curves are equal (proportional weights) and so are the
        // weights of the equal-weight net, but the join's homogeneous average of the
        // proportional pair reweights the joint line: only equal weights close
        let net = |last_w: f64| {
            surface(
                vec![
                    vec![cpw(1.0, 0.0, 0.0, 1.0), cpw(1.0, 0.0, 1.0, 0.5)],
                    vec![cpw(5.0, 5.0, 0.0, 1.0), cpw(5.0, 5.0, 1.0, 1.0)],
                    vec![cpw(1.0, 0.0, 0.0, last_w), cpw(1.0, 0.0, 1.0, 0.5 * last_w)],
                ],
                2,
                1,
                vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
                vec![0.0, 0.0, 1.0, 1.0],
            )
        };
        let proportional = net(2.0);
        assert!(
            proportional
                .boundary_gap_bound(SurfParamType::U)
                .unwrap()
                .unwrap()
                < 1e-14
        );
        assert!(!proportional.closes_within(SurfParamType::U, 1e-6).unwrap());
        assert!(net(1.0).closes_within(SurfParamType::U, 1e-6).unwrap());
    }

    #[test]
    fn full_revolutions_close_in_their_sweep() {
        use crate::geom::extent2d::Extent2d;
        use crate::kernel::Kernel;
        use crate::surface::sphere::{Sphere, SphereOptions};
        use crate::surface::torus::{Torus, TorusOptions};

        let k = Kernel::default();
        let (x, y) = (Vec3::new(1.0, 0.0, 0.0), Vec3::new(0.0, 1.0, 0.0));
        let mut sphere = Sphere::new(
            &k,
            Vec3::new(0.0, 0.0, -1.0),
            x,
            y,
            Extent2d::from_bounds(0.0, -60.0, 360.0, 60.0),
            0.5,
            SphereOptions::default(),
        )
        .unwrap();
        sphere.make_nurb(&k).unwrap();
        let net = sphere.base().base();
        assert!(net.closes_within(SurfParamType::U, 1e-9).unwrap());
        assert!(!net.closes_within(SurfParamType::V, 1e-9).unwrap());

        let mut torus = Torus::new(
            &k,
            Vec3::new(0.0, 0.0, 0.0),
            x,
            y,
            Extent2d::from_bounds(0.0, 0.0, 360.0, 360.0),
            3.0,
            1.0,
            TorusOptions::default(),
        )
        .unwrap();
        torus.make_nurb(&k).unwrap();
        let net = torus.base().base();
        assert!(net.closes_within(SurfParamType::U, 1e-9).unwrap());
        assert!(net.closes_within(SurfParamType::V, 1e-9).unwrap());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
