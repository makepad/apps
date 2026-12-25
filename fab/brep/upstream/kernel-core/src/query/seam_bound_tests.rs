
    use super::*;
    use crate::math::Point3;
    use crate::nurbs::b_spline_surface::BSplineSurface;
    use crate::nurbs::math::{CPoint, NOW};
    use crate::nurbs::srf_basic::Surface as NurbSurface;

    /// The surface `z = y (a + b u^2)` over `u` in `[0, 1]` (`x = u`) and `y` in `[-1, 1]`:
    /// degree 2 in `u`, 1 in `v`, exact (the Bezier coefficients of `a + b u^2` are `a, a,
    /// a + b`). Along the x-axis its normal leans from `+z` by `atan(a + b x^2)`.
    fn leaning(a: f64, b: f64) -> Surface {
        let f = [a, a, a + b];
        let net: Vec<Vec<CPoint>> = (0..3)
            .map(|i| {
                [-1.0, 1.0]
                    .iter()
                    .map(|&y| CPoint::new(0.5 * i as f64, y, y * f[i], NOW))
                    .collect()
            })
            .collect();
        let s = NurbSurface::new(
            net,
            2,
            1,
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            vec![0.0, 0.0, 1.0, 1.0],
        )
        .unwrap();
        Surface::from(BSplineSurface::from_nurb(s, false))
    }

    fn x_axis() -> BSplineCurve {
        BSplineCurve::create_line_segment(3, Point3::new(0.0, 0.0, 0.0), Point3::new(1.0, 0.0, 0.0))
            .unwrap()
    }

    /// [`seam_normal_angle_within`](crate::query::continuity::seam_normal_angle_within) answers
    /// as the full reading is compared with its limit: a plane and a surface leaning by
    /// `atan(a + b x^2)` along the x-axis read `atan(a + b)` at `x = 1`; at or above that limit
    /// the reading is the full one bit for bit, below it (even by a hair, the largest station
    /// being the last one read) none, and below `atan(a)` it gives up at the first station.
    #[test]
    fn a_seam_reading_within_a_limit_is_the_full_reading_or_none() {
        use crate::query::continuity::{seam_normal_angle, seam_normal_angle_within};
        let k = Kernel::default();
        let (a, b) = (1.0e-3_f64, 2.0e-3_f64);
        let (flat, lean) = (leaning(0.0, 0.0), leaning(a, b));
        let curve = crate::curve::curve::Curve::from(x_axis());
        let ivl = Extent1d::from_min_max(0.0, 1.0);
        let sides = [(&flat, 1.0), (&lean, 1.0)];
        let full = seam_normal_angle(&k, &curve, ivl, sides).unwrap().unwrap();
        assert!((full - det::atan(a + b)).abs() < 1e-9, "{full:e}");
        for limit in [f64::INFINITY, 1.0, full] {
            let within = seam_normal_angle_within(&k, &curve, ivl, sides, limit).unwrap();
            assert_eq!(within.map(f64::to_bits), Some(full.to_bits()), "{limit:e}");
        }
        for limit in [full * (1.0 - 1e-9), det::atan(a) * 0.5, 0.0, f64::NAN] {
            let within = seam_normal_angle_within(&k, &curve, ivl, sides, limit).unwrap();
            assert_eq!(within, None, "{limit:e}");
        }
    }

    /// Two planes through the x-axis at a known angle: the enclosure holds it, tight (both
    /// planes are flat, so no piece adds anything past the stations' rounding).
    #[test]
    fn two_planes_enclose_their_angle() {
        let k = Kernel::default();
        let alpha = det::atan(1.0e-3_f64);
        let (flat, tilted) = (leaning(0.0, 0.0), leaning(1.0e-3, 0.0));
        let e = seam_angle_enclosure(
            &k,
            &x_axis(),
            Extent1d::from_min_max(0.0, 1.0),
            [&flat, &tilted],
            alpha + 1.0e-12,
        )
        .unwrap()
        .unwrap();
        assert!(
            e.lower <= alpha && alpha <= e.upper,
            "{e:?} against {alpha:e}"
        );
        assert!(e.upper - e.lower < 1.0e-9, "{e:?}");
    }

    /// A plane and a surface whose normal leans by `atan(a + b x^2)` along the x-axis: the
    /// largest angle, `atan(a + b)` at `x = 1`, is enclosed, the upper bound within the
    /// requested `below` of it; and the bound holds the stations' angles between them.
    #[test]
    fn a_leaning_surface_encloses_its_largest_angle() {
        let k = Kernel::default();
        let (a, b) = (1.0e-3_f64, 2.0e-3_f64);
        let most = det::atan(a + b);
        let (flat, lean) = (leaning(0.0, 0.0), leaning(a, b));
        let below = most + 1.0e-7;
        let e = seam_angle_enclosure(
            &k,
            &x_axis(),
            Extent1d::from_min_max(0.0, 1.0),
            [&flat, &lean],
            below,
        )
        .unwrap()
        .unwrap();
        assert!(e.lower <= most && most <= e.upper, "{e:?} against {most:e}");
        assert!(e.upper <= below, "{e:?} against {below:e}");
        // over half the curve the largest angle is at x = 1/2
        let half = det::atan(a + 0.25 * b);
        let e = seam_angle_enclosure(
            &k,
            &x_axis(),
            Extent1d::from_min_max(0.0, 0.5),
            [&lean, &flat],
            half + 1.0e-7,
        )
        .unwrap()
        .unwrap();
        assert!(
            e.lower <= half && half <= e.upper && e.upper < most,
            "{e:?}"
        );
    }

    /// Two surfaces whose normals turn together along the x-axis, `atan(b x^2)` and
    /// `atan(e + b x^2)` from `+z` (`b = 0.5`, `e = 1e-3`): the angle between them is at
    /// most `atan(e)`. Fact 2's cones turn by about `b` times a piece's length on each side,
    /// so a piece of 1/64 of the seam has no cone bound within the limit (pieces of 1/256
    /// are still at 5e-3, five times it); fact 4's turns cancel, so the whole seam is proved
    /// within it with at most 256 piece bounds (pieces of 1/64 or longer).
    #[test]
    fn surfaces_turning_together_are_proved_in_long_pieces() {
        let k = Kernel::default();
        let (b, e) = (0.5_f64, 1.0e-3_f64);
        let (one, two) = (leaning(0.0, b), leaning(e, b));
        let limit = det::atan(e) * 1.2;
        let interval = Extent1d::from_min_max(0.0, 1.0);
        assert!(seam_angle_within(
            &k,
            &x_axis(),
            interval,
            [&one, &two],
            limit,
            16 * WITHIN_PIECES
        )
        .unwrap());
        let (cn, sides) = prepare(&k, &x_axis(), interval, [&one, &two])
            .unwrap()
            .unwrap();
        let (a, z) = (0.5, 0.5 + 1.0 / 64.0);
        let cone = cone_piece_upper(&cn, &sides, a, z).unwrap().unwrap();
        let along = seam_piece_upper(&cn, &sides, a, z).unwrap().unwrap();
        assert!(
            cone > limit && along <= limit,
            "{cone:e} {along:e} {limit:e}"
        );
        // and nothing below the angle is proved: the seam reaches atan(e) at x = 0
        assert!(!seam_angle_within(
            &k,
            &x_axis(),
            interval,
            [&one, &two],
            det::atan(e) * (1.0 - 1.0e-6),
            1 << 12
        )
        .unwrap());
    }

    /// A triangle in the plane `z = a y` as a bilinear net whose last row (v = 1) is the apex
    /// `(1, 0, 0)`, against the plane `z = 0`, along the x-axis from `(0, 0, 0)` to the
    /// apex. Near the apex the patch's `σ` vanishes, so fact 1 cannot close there: the
    /// collapsed side's fan (fact 3) encloses the feet and their normal, and the angle,
    /// `atan(a)` everywhere, is enclosed over the whole side (the fan's parts add `a / 64`:
    /// interval cross products of vectors in the plane leave that much across it).
    #[test]
    fn a_triangle_is_enclosed_up_to_its_apex() {
        let k = Kernel::default();
        let a = 2.0e-3_f64;
        let apex = CPoint::new(1.0, 0.0, 0.0, NOW);
        let net = vec![
            vec![CPoint::new(0.0, 0.0, 0.0, NOW), apex],
            vec![CPoint::new(0.0, 1.0, a, NOW), apex],
        ];
        let s = NurbSurface::new(
            net,
            1,
            1,
            vec![0.0, 0.0, 1.0, 1.0],
            vec![0.0, 0.0, 1.0, 1.0],
        )
        .unwrap();
        let triangle = Surface::from(BSplineSurface::from_nurb(s, false));
        let flat = leaning(0.0, 0.0);
        let angle = det::atan(a);
        let e = seam_angle_enclosure(
            &k,
            &x_axis(),
            Extent1d::from_min_max(0.0, 1.0),
            [&triangle, &flat],
            angle + 1.0e-4,
        )
        .unwrap()
        .unwrap();
        assert!(
            e.lower <= angle && angle <= e.upper,
            "{e:?} against {angle:e}"
        );
        assert!(e.upper <= angle + 1.0e-4, "{e:?}");
    }

    /// A rational triangular patch with distinct weights `[1, 1/sqrt(2), 1]` along its
    /// collapsed apex `(1, 0, 0)` satisfies exact projective equality (`x_i * w_0 == x_0 * w_i`)
    /// so `S(s, 1) == (1, 0, 0)` and `S_s(s, 1) == 0` identically; `NetSurface::collapsed_sides`
    /// detects it and `seam_angle_enclosure` encloses the angle up to the apex. Conversely, a
    /// far-from-origin rational boundary whose weighted coordinates round by 1 ulp is not
    /// identically constant in real arithmetic and must NOT be returned as an exact apex.
    #[test]
    fn a_rational_triangle_with_varying_weights_is_enclosed_up_to_its_apex() {
        let k = Kernel::default();
        let a = 2.0e-3_f64;
        let w_mid = std::f64::consts::FRAC_1_SQRT_2;
        let net = vec![
            vec![
                CPoint::new(0.0, 0.0, 0.0, 1.0),
                CPoint::new(1.0, 0.0, 0.0, 1.0),
            ],
            vec![
                CPoint::new(0.0, 0.5 * w_mid, 0.5 * a * w_mid, w_mid),
                CPoint::new(w_mid, 0.0, 0.0, w_mid),
            ],
            vec![
                CPoint::new(0.0, 1.0, a, 1.0),
                CPoint::new(1.0, 0.0, 0.0, 1.0),
            ],
        ];
        let s = NurbSurface::new(
            net,
            2,
            1,
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            vec![0.0, 0.0, 1.0, 1.0],
        )
        .unwrap();
        let triangle = Surface::from(BSplineSurface::from_nurb(s, false));
        let probe = [crate::math::Point2::new(0.5, 0.5)];
        let net_srf = NetSurface::of(&k, &triangle, &probe).unwrap().unwrap();
        assert_eq!(net_srf.collapsed_sides().len(), 1);

        let flat = leaning(0.0, 0.0);
        let angle = det::atan(a);
        // On a rational net with varying u-weights, interval evaluation of `S_uv` over a
        // coarse apex part carries the dependency width of `D'(u) D(u) - D(u) D'(u)`, so the
        // proved upper bound is looser than on the bilinear non-rational triangle, but still
        // closes to a finite enclosure holding `angle` (whereas without `collapsed_sides`
        // detecting the varying-weight apex, `seam_angle_enclosure` returns `None`).
        let e = seam_angle_enclosure(
            &k,
            &x_axis(),
            Extent1d::from_min_max(0.0, 1.0),
            [&triangle, &flat],
            0.5,
        )
        .unwrap()
        .unwrap();
        assert!(
            e.lower <= angle && angle <= e.upper,
            "{e:?} against {angle:e}"
        );
        assert!(e.upper <= 0.5, "{e:?}");

        // Far-from-origin rounded rational boundary: fl(100000.3 * w_mid) / w_mid != 100000.3
        // in real arithmetic, so NetSurface::collapsed_sides must not claim S_s(s, 1) == 0.
        let x_far = 100_000.3_f64;
        let rounded_net = vec![
            vec![
                CPoint::new(x_far - 1.0, 0.0, 0.0, 1.0),
                CPoint::new(x_far, 0.0, 0.0, 1.0),
            ],
            vec![
                CPoint::new((x_far - 1.0) * w_mid, 0.5 * w_mid, 0.5 * a * w_mid, w_mid),
                CPoint::new(x_far * w_mid, 0.0, 0.0, w_mid),
            ],
            vec![
                CPoint::new(x_far - 1.0, 1.0, a, 1.0),
                CPoint::new(x_far, 0.0, 0.0, 1.0),
            ],
        ];
        let rounded_s = NurbSurface::new(
            rounded_net,
            2,
            1,
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            vec![0.0, 0.0, 1.0, 1.0],
        )
        .unwrap();
        let rounded_tri = Surface::from(BSplineSurface::from_nurb(rounded_s, false));
        let rounded_ns = NetSurface::of(&k, &rounded_tri, &probe).unwrap().unwrap();
        assert!(rounded_ns.collapsed_sides().is_empty());
    }

    /// Fact 1b narrows a box of feet to the nearest point's, inside the domain and on its
    /// edge: on the plane `z = 0` (`x = u`, `y = 2 v − 1`), the nearest point to `(0.3, 0.3,
    /// 1e-3)` is `(0.3, 0.65)`, a zero of `J^T (S − C)`; to `(−1e-3, 0.3, 0)`, past the edge
    /// `u = 0`, it is `(0, 0.65)`, where `F_u ≠ 0` (an unconstrained Krawczyk box would drop
    /// it). Each narrowed box holds the point and is far narrower than the box it started
    /// from.
    #[test]
    fn the_feet_narrow_to_the_nearest_point_inside_and_on_an_edge() {
        let k = Kernel::default();
        let probe = [crate::math::Point2::new(0.5, 0.5)];
        let net = NetSurface::of(&k, &leaning(0.0, 0.0), &probe)
            .unwrap()
            .unwrap();
        let point = |x: f64, y: f64, z: f64| V3 {
            x: Ivl::from(x),
            y: Ivl::from(y),
            z: Ivl::from(z),
        };
        let start = (Ivl::new(0.25, 0.35), Ivl::new(0.6, 0.7));
        let (u, v) = nearest_box(&net, start, point(0.3, 0.3, 1.0e-3)).unwrap();
        assert!(
            u.lo <= 0.3 && 0.3 <= u.hi && v.lo <= 0.65 && 0.65 <= v.hi,
            "{u:?} {v:?}"
        );
        assert!(u.hi - u.lo < 1.0e-9 && v.hi - v.lo < 1.0e-9, "{u:?} {v:?}");
        let start = (Ivl::new(-0.05, 0.05), Ivl::new(0.6, 0.7));
        let (u, v) = nearest_box(&net, start, point(-1.0e-3, 0.3, 0.0)).unwrap();
        assert!(
            u.lo <= 0.0 && 0.0 <= u.hi && v.lo <= 0.65 && 0.65 <= v.hi,
            "{u:?} {v:?}"
        );
        assert!(u.hi - u.lo < 1.0e-9 && v.hi - v.lo < 1.0e-9, "{u:?} {v:?}");
    }

    /// Faces at a right angle: the normals' dot product straddles 0, so no station's lower
    /// bound is proved (0) and the upper bound is the acute angle's largest, `π / 2`; a
    /// reversed interval is an input error.
    #[test]
    fn a_right_angle_is_held_by_the_largest_acute_angle() {
        let mut k = Kernel::default();
        let b = crate::primitive::api_primitives::create_box(&mut k, Point3::ZERO, 1.0, 2.0, 3.0)
            .unwrap();
        let e = crate::query::api_queries::get_edges(&b).unwrap()[0];
        let right = std::f64::consts::FRAC_PI_2;
        assert_eq!(
            edge_seam_angle_enclosure(&k, &b, e, right).unwrap(),
            Some(SeamAngleEnclosure {
                lower: 0.0,
                upper: right
            })
        );
        let flat = leaning(0.0, 0.0);
        assert!(seam_angle_enclosure(
            &k,
            &x_axis(),
            Extent1d::from_raw(1.0, 0.0),
            [&flat, &flat],
            0.0,
        )
        .is_err());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
