
    use super::*;
    use crate::error::nurbs::NurbsFailure;
    use crate::error::SM_ERR_INVALID_INPUT;
    use crate::math::det;
    use crate::nurbs::srf_basic::Surface;

    /// A rational quadratic arc from `p0` to `p2` with tangent corner `c` and corner
    /// weight `w` (the cosine of half the arc angle).
    fn arc3(p0: [f64; 3], c: [f64; 3], w: f64, p2: [f64; 3]) -> SmCurve {
        let pw = vec![
            CPoint::new(p0[0], p0[1], p0[2], 1.0),
            CPoint::new(c[0] * w, c[1] * w, c[2] * w, w),
            CPoint::new(p2[0], p2[1], p2[2], 1.0),
        ];
        let cur = crate::nurbs::crv_basic::Curve::new(pw, 2, vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0])
            .expect("curve");
        SmCurve::from(BSplineCurve::from_nurb(cur, 3, false))
    }

    /// WR-562 (fork tangency-labs/smlib 8088f5e): an iso curve over a domain of no
    /// length along it (v in `[0.5, 0.5]`) is the whole untrimmed curve upstream (`Trim`
    /// refuses the interval) and a degenerate curve at the surface point here.
    #[test]
    fn wr562_iso_curve_over_a_sliver_domain_is_degenerate() {
        let surface = BSplineSurface::create_bilinear_surface(
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(4.0, 0.0, 0.0),
            Vec3::new(0.0, 2.0, 0.0),
            Vec3::new(4.0, 2.0, 1.0),
        )
        .unwrap();
        let options = IsoCurveOptions {
            domain: Some(Extent2d::from_bounds(0.0, 0.5, 1.0, 0.5)),
            uv_iso_curve: false,
        };
        let ends = |c: &BSplineCurve| {
            let ivl = c.natural_interval();
            (
                c.evaluate_point(ivl.min()).unwrap(),
                c.evaluate_point(ivl.max()).unwrap(),
            )
        };

        let k = Kernel::default();
        let fixed = surface
            .create_iso_parametric_curve(&k, SurfParamType::U, 0.25, options)
            .unwrap();
        let at = surface.evaluate_point(Point2::new(0.25, 0.5)).unwrap();
        let (a, b) = ends(&fixed.curve);
        assert!(
            a.distance(at) < 1e-12 && b.distance(at) < 1e-12,
            "{a:?} {b:?} {at:?}"
        );
    }

    /// #17896 (heal `gen0242`): the four iso curves of a sub-domain of a surface whose net
    /// has `x = s i`, `y = s j` (the sides of a face made from it) meet exactly in `x` and
    /// `y` at every corner: both sides take the coordinate from the same net values
    /// through the same de Boor triangle. Before, a side's end at the right of its
    /// interval came from control points the trim's left insertion had already rounded
    /// (an ulp or two off; 9.1e-13 near 3000 in `gen0242`), and an extraction could round
    /// a coordinate shared along it. Fails without either `end_at_insertion_point` or the
    /// `CPoint::affine2` combination in `extract_iso_crv`.
    #[test]
    fn iso_sides_of_a_sub_domain_meet_exactly_in_the_net_coordinates() {
        let k = Kernel::default();
        let mut seed = 0x2545_f491_4f6c_dd1d_u64;
        let mut rnd = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed >> 11) as f64 / (1u64 << 53) as f64
        };
        let knots = |deg: usize, last: usize, rnd: &mut dyn FnMut() -> f64| {
            let mut inner: Vec<f64> = (0..last - deg).map(|_| rnd()).collect();
            inner.sort_by(f64::total_cmp);
            let mut u = vec![0.0; deg + 1];
            u.extend(inner);
            u.extend(vec![1.0; deg + 1]);
            u
        };
        for case in 0..243_usize {
            let (p, q) = (1 + case % 3, 1 + (case / 3) % 3);
            let (n, m) = (p + (case / 9) % 3, q + (case / 27) % 3);
            let s = [1e-3, 1.0, 1e3][(case / 81) % 3];
            let uk = knots(p, n, &mut rnd);
            let vk = knots(q, m, &mut rnd);
            let net = (0..=n)
                .map(|i| {
                    (0..=m)
                        .map(|j| CPoint::new(i as f64 * s, j as f64 * s, (rnd() - 0.5) * s, NOW))
                        .collect()
                })
                .collect();
            let surface =
                BSplineSurface::from_nurb(Surface::new(net, p, q, uk, vk).unwrap(), false);
            let (u0, u1) = (0.3 * rnd(), 1.0 - 0.3 * rnd());
            let (v0, v1) = (0.3 * rnd(), 1.0 - 0.3 * rnd());
            let domain = Extent2d::from_bounds(u0, v0, u1, v1);
            let side = |dir: SurfParamType, t: f64| {
                let options = IsoCurveOptions {
                    domain: Some(domain),
                    uv_iso_curve: false,
                };
                let iso = surface
                    .create_iso_parametric_curve(&k, dir, t, options)
                    .unwrap();
                let pw = iso.curve.nurb_ref().unwrap().cpts().to_vec();
                (pw[0], pw[pw.len() - 1])
            };
            // constant u: a curve in v from v0 to v1; constant v: in u from u0 to u1
            let (a, b) = (side(SurfParamType::U, u0), side(SurfParamType::U, u1));
            let (c, d) = (side(SurfParamType::V, v0), side(SurfParamType::V, v1));
            for (name, e, f) in [
                ("(u0, v0)", a.0, c.0),
                ("(u0, v1)", a.1, d.0),
                ("(u1, v0)", b.0, c.1),
                ("(u1, v1)", b.1, d.1),
            ] {
                assert_eq!(
                    (e.x.to_bits(), e.y.to_bits()),
                    (f.x.to_bits(), f.y.to_bits()),
                    "case {case} corner {name}: {e:?} {f:?}"
                );
            }
        }
    }

    /// Three radius-5 rational quadratic arcs of 120 degrees about the origin, closing a
    /// loop: the positive control for the common-centre check.
    fn concentric_arcs() -> Vec<SmCurve> {
        let r = 5.0_f64;
        let step = 120.0_f64.to_radians();
        let half = step / 2.0;
        let w = det::cos(half);
        let point = |a: f64| [r * det::cos(a), r * det::sin(a), 0.0];
        let corner = |a: f64| {
            let mid = a + half;
            let d = r / det::cos(half);
            [d * det::cos(mid), d * det::sin(mid), 0.0]
        };
        vec![
            arc3(point(0.0), corner(0.0), w, point(step)),
            arc3(point(step), corner(step), w, point(2.0 * step)),
            arc3(point(2.0 * step), corner(2.0 * step), w, point(0.0)),
        ]
    }

    /// WR-103: three radius-5 arcs about two centres (the first two share their start
    /// point) are refused with `SM_ERR` and `OP_SPHERE` (upstream's aliased check accepts
    /// them and the sphere is about another centre).
    #[test]
    fn sphere_from_arcs_common_centre_refuses_two_centres() {
        let arcs = [
            arc3(
                [5.0, 0.0, 0.0],
                [5.0, 8.660_254_037_844_386, 0.0],
                0.5,
                [-2.5, 4.330_127_018_922_193, 0.0],
            ),
            arc3(
                [5.0, 0.0, 0.0],
                [5.0, 0.0, 5.0],
                std::f64::consts::FRAC_1_SQRT_2,
                [10.0, 0.0, 5.0],
            ),
            arc3(
                [10.0, 5.0, 0.0],
                [10.0, 5.0, 2.886_751_345_948_129],
                0.866_025_403_784_438_6,
                [10.0, 2.5, 4.330_127_018_922_193],
            ),
        ];
        // the centres differ, so the arcs are refused
        let on = Kernel::default();
        let err = BSplineSurface::create_sphere_from_arcs(&on, &arcs, 1e-6).unwrap_err();
        assert!(
            matches!(
                err.nurbs_failure(),
                Some(&NurbsFailure::BSpline(BSplineFailure::ArcCentresApart { distance, tolerance }))
                    if distance > tolerance && tolerance == 1e-6
            ),
            "{err:?}"
        );
        assert_eq!(err.kind(), crate::error::ErrorKind::InvalidInput);
        assert_eq!(err.sm_status(), Some(1001));
        assert_eq!(err.operation(), OP_SPHERE);

        // four arcs of one centre still get their sphere (WR-502)
        assert!(BSplineSurface::create_sphere_from_arcs(&on, &four_arcs(), 1e-6).is_ok());
    }

    /// The common-centre check on three arcs of one centre: the sphere is radius 5 about the
    /// origin over the whole NURB domain.
    #[test]
    fn sphere_from_arcs_common_centre_keeps_concentric_sphere() {
        let arcs = concentric_arcs();
        let off = Kernel::default();
        let a = BSplineSurface::create_sphere_from_arcs(&off, &arcs, 1e-6).unwrap();

        let first_centre = curve_is_arc(&off, &arcs[0], 5, 1e-6)
            .unwrap()
            .unwrap()
            .frame
            .origin();
        let surface = crate::surface::surface::Surface::from(a.sphere);
        let domain = surface.natural_uv_domain_with_nurb(&off).unwrap();
        let (lo, hi) = (domain.min(), domain.max());
        for i in 0..=4 {
            for j in 0..=4 {
                let uv = Point2::new(
                    lo.x + (hi.x - lo.x) * f64::from(i) / 4.0,
                    lo.y + (hi.y - lo.y) * f64::from(j) / 4.0,
                );
                let d = surface
                    .evaluate_point(&off, uv)
                    .unwrap()
                    .distance(first_centre);
                assert!(
                    (d - 5.0).abs() <= 1e-9 * d.abs().max(5.0),
                    "{uv:?}: {d} from {first_centre:?}"
                );
            }
        }
    }

    /// At an interior knot of multiplicity above the degree `N_SrfExtractIsoCrv`
    /// fails and upstream returns the curve `sm_AllocateNurbCurve` calloc'd: every
    /// control point, weight and knot zero, sized like the surface's direction.
    #[test]
    fn iso_curve_at_knot_above_degree_is_the_zero_curve() {
        let net = (0..4)
            .map(|i| {
                (0..2)
                    .map(|j| CPoint::new(f64::from(i), f64::from(j), 0.0, NOW))
                    .collect()
            })
            .collect();
        let sur = Surface::new(
            net,
            1,
            1,
            vec![0.0, 0.0, 0.5, 0.5, 1.0, 1.0],
            vec![0.0, 0.0, 1.0, 1.0],
        )
        .expect("surface");
        let s = BSplineSurface::from_nurb(sur, false);
        let k = Kernel::default();
        let iso = s
            .create_iso_parametric_curve(&k, SurfParamType::U, 0.5, IsoCurveOptions::default())
            .expect("iso curve");
        let cur = iso.curve.gw_nurb().expect("nurb");
        assert_eq!((cur.n(), cur.degree(), cur.m()), (1, 1, 3));
        assert!(cur.cpts().iter().all(|c| *c == CPoint::ZERO));
        assert!(cur.knots().iter().all(|&u| u == 0.0));
        // a regular u gives the real curve
        let iso = s
            .create_iso_parametric_curve(&k, SurfParamType::U, 0.25, IsoCurveOptions::default())
            .expect("iso curve");
        let cur = iso.curve.gw_nurb().expect("nurb");
        assert!(cur.cpts().iter().all(|c| c.w == NOW));
    }

    /// Four great-circle arcs of radius 2 about the origin, closing a loop round +z (a corner
    /// where four equal rounds meet), as rational quadratic arcs.
    fn four_arcs() -> Vec<SmCurve> {
        four_arcs_with(40.0, |_| 2.0, |_| [0.0; 3])
    }

    /// [`four_arcs`] at the polar angle `theta_deg`, arc `i` of radius `radius(i)` about the
    /// origin moved by `offset(i)`.
    fn four_arcs_with(
        theta_deg: f64,
        radius: impl Fn(usize) -> f64,
        offset: impl Fn(usize) -> [f64; 3],
    ) -> Vec<SmCurve> {
        let theta = theta_deg.to_radians();
        let u = |i: usize| {
            let phi = std::f64::consts::FRAC_PI_2 * i as f64;
            [
                det::sin(theta) * det::cos(phi),
                det::sin(theta) * det::sin(phi),
                det::cos(theta),
            ]
        };
        (0..4)
            .map(|i| {
                let (a, b) = (u(i), u((i + 1) % 4));
                let (r, o) = (radius(i), offset(i));
                let cos = a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
                let c = [0, 1, 2].map(|j| o[j] + r * (a[j] + b[j]) / (1.0 + cos));
                arc3(
                    [0, 1, 2].map(|j| o[j] + r * a[j]),
                    c,
                    det::cos(det::acos(cos) / 2.0),
                    [0, 1, 2].map(|j| o[j] + r * b[j]),
                )
            })
            .collect()
    }

    /// The sphere's checks of its arcs name their causes and keep the status `SM_ERR`.
    #[test]
    fn sphere_from_arcs_names_what_it_refuses() {
        let k = Kernel::default();
        let arcs = four_arcs();
        let cause = |given: &[SmCurve]| {
            let e = BSplineSurface::create_sphere_from_arcs(&k, given, 1e-6).unwrap_err();
            assert_eq!(e.upstream_status(), Some(crate::error::SM_ERR), "{e:?}");
            match e.nurbs_failure() {
                Some(NurbsFailure::BSpline(b)) => *b,
                other => panic!("{other:?}"),
            }
        };
        assert_eq!(
            cause(&arcs[..2]),
            BSplineFailure::SphereArcCount { given: 2 }
        );
        assert_eq!(
            cause(&[
                arcs[0].clone(),
                arcs[0].clone(),
                arcs[0].clone(),
                arcs[0].clone()
            ]),
            BSplineFailure::ArcsDoNotMeet
        );
        // the four-arc path names each condition its one phrase stood for
        let bigger = four_arcs_with(40.0, |i| if i == 2 { 2.5 } else { 2.0 }, |_| [0.0; 3]);
        assert!(
            matches!(
                cause(&bigger),
                BSplineFailure::ArcRadiiDiffer { radius, other, .. } if (radius - 2.0).abs() < 1e-9 && (other - 2.5).abs() < 1e-9
            ),
            "{:?}",
            cause(&bigger)
        );
        let moved = four_arcs_with(
            40.0,
            |_| 2.0,
            |i| if i == 1 { [0.0, 0.0, 0.5] } else { [0.0; 3] },
        );
        assert!(
            matches!(
                cause(&moved),
                BSplineFailure::ArcCentresApart { distance, .. } if (distance - 0.5).abs() < 1e-9
            ),
            "{:?}",
            cause(&moved)
        );
        // a great circle: closed, but its end directions cancel, so no side is faced
        let equator = four_arcs_with(90.0, |_| 2.0, |_| [0.0; 3]);
        assert!(
            matches!(
                cause(&equator),
                BSplineFailure::ArcLoopDegenerate { facing, tolerance, .. } if facing <= tolerance
            ),
            "{:?}",
            cause(&equator)
        );
    }

    /// WR-502: the four arcs get the sphere they lie on, where upstream refuses ("only
    /// works for 3 now").

    #[test]
    fn four_arcs_get_their_sphere() {
        let k = Kernel::default();
        let arcs = four_arcs();
        let sphere = BSplineSurface::create_sphere_from_arcs(&k, &arcs, 1e-6)
            .unwrap()
            .sphere;
        let surface = crate::surface::surface::Surface::from(sphere);
        let domain = surface.natural_uv_domain_with_nurb(&k).unwrap();
        let (lo, hi) = (domain.min(), domain.max());
        for i in 0..=6 {
            for j in 0..=6 {
                let uv = Point2::new(
                    lo.x + (hi.x - lo.x) * f64::from(i) / 6.0,
                    lo.y + (hi.y - lo.y) * f64::from(j) / 6.0,
                );
                let d = surface.evaluate_point(&k, uv).unwrap().length();
                assert!((d - 2.0).abs() < 1e-9, "{uv:?}: {d}");
            }
        }
    }

    /// Arc `i` of four of radius 2 about the origin, between the points at the polar angle
    /// 40 degrees and the azimuths 90 `i` and 90 (`i` + 1) degrees; `reversed` runs it from
    /// the second to the first.
    fn loop_arc(i: usize, reversed: bool) -> SmCurve {
        let theta = 40f64.to_radians();
        let u = |i: usize| {
            let phi = std::f64::consts::FRAC_PI_2 * i as f64;
            [
                det::sin(theta) * det::cos(phi),
                det::sin(theta) * det::sin(phi),
                det::cos(theta),
            ]
        };
        let (a, b) = (u(i), u(i + 1));
        let cos = a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
        let c = [0, 1, 2].map(|j| 2.0 * (a[j] + b[j]) / (1.0 + cos));
        let (a, b) = (a.map(|x| 2.0 * x), b.map(|x| 2.0 * x));
        let w = det::cos(det::acos(cos) / 2.0);
        if reversed {
            arc3(b, c, w, a)
        } else {
            arc3(a, c, w, b)
        }
    }

    /// #33152: four arcs given in any order and direction come back as one loop: each arc
    /// once, each starting (as it is run) where the one before ends, counter-clockwise
    /// about the direction from the centre out to them (+z here: the arcs lie about it at
    /// z > 0, and the azimuth rises counter-clockwise about +z).
    #[test]
    fn four_arcs_come_back_as_a_counter_clockwise_loop() {
        let k = Kernel::default();
        for (order, reversed) in [
            ([0, 1, 2, 3], [false; 4]),
            ([0, 2, 1, 3], [false; 4]),
            ([3, 1, 0, 2], [false, true, false, true]),
            ([0, 1, 2, 3], [true; 4]),
            ([2, 1, 0, 3], [true, false, false, true]),
        ] {
            let arcs: Vec<SmCurve> = order
                .iter()
                .zip(reversed)
                .map(|(&i, r)| loop_arc(i, r))
                .collect();
            let made = BSplineSurface::create_sphere_from_arcs(&k, &arcs, 1e-6).unwrap();
            let mut seen = made.ccw_arcs.clone();
            seen.sort_unstable();
            assert_eq!(seen, [0, 1, 2, 3], "{order:?} {reversed:?}");
            assert_eq!(made.orients.len(), 4);
            // each arc's start and end as the loop runs it
            let runs: Vec<(Point3, Point3)> = made
                .ccw_arcs
                .iter()
                .zip(&made.orients)
                .map(|(&i, &o)| {
                    let ivl = arcs[i].natural_interval();
                    let s = arcs[i].evaluate_point(&k, ivl.min()).unwrap();
                    let e = arcs[i].evaluate_point(&k, ivl.max()).unwrap();
                    match o {
                        OrientType::Same => (s, e),
                        OrientType::Opposite => (e, s),
                        OrientType::Unknown => panic!("{order:?} {reversed:?}: no direction"),
                    }
                })
                .collect();
            for i in 0..4 {
                let (s, e) = runs[i];
                assert!(
                    e.distance(runs[(i + 1) % 4].0) < 1e-9,
                    "{order:?} {reversed:?}: arc {i} of the loop does not meet the next"
                );
                // the azimuth rises along each arc: (s x e) . z > 0
                assert!(
                    s.x * e.y - s.y * e.x > 0.0,
                    "{order:?} {reversed:?}: arc {i} of the loop runs clockwise"
                );
            }
        }
    }

    /// A biquadratic 3 x 3 patch over `[0, 2] x [0, 1]`.
    fn patch(rational: bool) -> BSplineSurface {
        let net = (0..3)
            .map(|i| {
                (0..3)
                    .map(|j| {
                        let w = match (rational, i) {
                            (false, _) => NOW,
                            (true, 1) => 2.0,
                            (true, _) => 1.0,
                        };
                        let (x, y, z) = (f64::from(i), f64::from(j), f64::from(i * j) * 0.25);
                        if w == NOW {
                            CPoint::new(x, y, z, NOW)
                        } else {
                            CPoint::new(w * x, w * y, w * z, w)
                        }
                    })
                    .collect()
            })
            .collect();
        let sur = Surface::new(
            net,
            2,
            2,
            vec![0.0, 0.0, 0.0, 2.0, 2.0, 2.0],
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        )
        .expect("surface");
        BSplineSurface::from_nurb(sur, false)
    }

    #[test]
    fn transpose_matches_smtarray() {
        let mut a = vec![1, 2, 3, 4, 5, 6]; // 2 x 3 read as 3 rows of 2 columns
        transpose(&mut a, 3);
        assert_eq!(a, vec![1, 4, 2, 5, 3, 6]);
        let mut e: Vec<i32> = Vec::new();
        transpose(&mut e, 3);
        assert!(e.is_empty());
    }

    #[test]
    fn control_points_and_bilinear() {
        let s = patch(true);
        assert!(!s.is_bilinear());
        let (p, w) = s
            .control_point(ControlPointForm::EuclideanRational, 1, 2)
            .expect("cp");
        assert_eq!((p, w), (Point3::new(1.0, 2.0, 0.5), 2.0));
        let (p, w) = s
            .control_point(ControlPointForm::NonRational, 0, 0)
            .expect("cp");
        assert_eq!((p, w), (Point3::new(0.0, 0.0, 0.0), 1.0));
        assert!(s
            .control_point(ControlPointForm::NonRational, 3, 0)
            .is_err());
        let block = ControlPointBlock {
            start_u: 0,
            end_u: 1,
            start_v: 1,
            end_v: 2,
            u_stride: 8,
            v_stride: 4,
        };
        let v = s
            .control_points_expert(ControlPointForm::HomogeneousRational, &block)
            .expect("expert");
        assert_eq!(v.len(), 16);
        assert_eq!(v.get(12..16), Some(&[2.0, 4.0, 1.0, 2.0][..]));
    }

    #[test]
    fn control_points_expert_max_end_v_rejected() {
        let s = patch(true);
        let block = ControlPointBlock {
            start_u: 0,
            end_u: 1,
            start_v: 0,
            end_v: usize::MAX,
            u_stride: 8,
            v_stride: 4,
        };
        assert_eq!(
            s.control_points_expert(ControlPointForm::HomogeneousRational, &block),
            Err(SolidError::invalid_input(
                OP_EXPERT,
                "inconsistent input args"
            ))
        );
    }

    #[test]
    fn control_points_expert_invalid_ranges_and_strides() {
        let s = patch(true);
        for (start_u, end_u, start_v, end_v, u_stride, v_stride) in [
            (0, usize::MAX, 0, 1, 8, 4),
            (0, 1, usize::MAX, usize::MAX, 8, 4),
            (usize::MAX, 0, 0, 1, 8, 4),
            (0, 1, usize::MAX, 0, 8, 4),
            (1, 0, 0, 1, 8, 4),
            (0, 1, 1, 0, 8, 4),
            (0, 1, 0, 1, usize::MAX, usize::MAX),
            (0, 1, 0, 1, usize::MAX, usize::MAX / 2 + 1),
            (0, 1, 0, 1, 8, 3),
            (0, 1, 0, 1, 7, 4),
        ] {
            let block = ControlPointBlock {
                start_u,
                end_u,
                start_v,
                end_v,
                u_stride,
                v_stride,
            };
            assert_eq!(
                s.control_points_expert(ControlPointForm::HomogeneousRational, &block),
                Err(SolidError::invalid_input(
                    OP_EXPERT,
                    "inconsistent input args"
                )),
                "{block:?}"
            );
        }
    }

    /// A u stride of 2^31 over two rows asks for 2^31 + 8 values (16 GiB), more than
    /// `limits::MAX_ALLOC_BYTES`: refused before anything is zero-filled.
    #[test]
    fn control_points_expert_huge_output_is_refused() {
        let s = patch(true);
        let block = ControlPointBlock {
            start_u: 0,
            end_u: 1,
            start_v: 0,
            end_v: 1,
            u_stride: 1 << 31,
            v_stride: 4,
        };
        assert_eq!(
            s.control_points_expert(ControlPointForm::HomogeneousRational, &block),
            Err(SolidError::invalid_input(OP_EXPERT, "output too large"))
        );
    }

    #[test]
    fn control_points_expert_single_point_ignores_strides() {
        let s = patch(true);
        for stride in [0, usize::MAX] {
            let block = ControlPointBlock {
                start_u: 1,
                end_u: 1,
                start_v: 2,
                end_v: 2,
                u_stride: stride,
                v_stride: stride,
            };
            assert_eq!(
                s.control_points_expert(ControlPointForm::HomogeneousRational, &block),
                Ok(vec![2.0, 4.0, 1.0, 2.0])
            );
            let outside = ControlPointBlock {
                start_v: usize::MAX,
                end_v: usize::MAX,
                ..block
            };
            assert_eq!(
                s.control_points_expert(ControlPointForm::HomogeneousRational, &outside),
                Err(SolidError::invalid_input(
                    OP_EXPERT,
                    "control point index outside the net"
                ))
            );
            let empty = ControlPointBlock {
                start_u: usize::MAX,
                end_u: 0,
                ..block
            };
            assert_eq!(
                s.control_points_expert(ControlPointForm::HomogeneousRational, &empty),
                Ok(Vec::new())
            );
        }
    }

    #[test]
    fn set_control_point_euclidean_makes_rational() {
        let mut s = patch(false);
        s.set_control_point(
            ControlPointForm::EuclideanRational,
            1,
            1,
            Point3::new(1.0, 1.0, 2.0),
            0.5,
        )
        .expect("set");
        assert!(s.is_rational());
        let (p, w) = s
            .control_point(ControlPointForm::EuclideanRational, 1, 1)
            .expect("cp");
        assert_eq!((p, w), (Point3::new(1.0, 1.0, 2.0), 0.5));
        let e = s
            .set_control_point(ControlPointForm::NonRational, 5, 0, Point3::ZERO, 1.0)
            .unwrap_err();
        assert!(
            matches!(
                e.nurbs_failure(),
                Some(&NurbsFailure::BSpline(BSplineFailure::NetIndexOutside {
                    u_index: 5,
                    v_index: 0,
                    ..
                }))
            ),
            "{e:?}"
        );
        assert_eq!(e.upstream_status(), Some(crate::error::SM_ERR));
    }

    #[test]
    fn editing_control_points_scans_again_if_a_weight_is_cleared() {
        let counters = WorkCounters::default();
        let mut batched = patch(false);
        let mut single = batched.clone();
        let mut edit = batched.edit_control_points(Some(&counters));
        let euclidean = ControlPointForm::EuclideanRational;
        let homogeneous = ControlPointForm::HomogeneousRational;
        let point = Point3::new(1.0, 2.0, 3.0);
        for (form, i, j, weight) in [
            (euclidean, 0, 0, 0.5),
            (homogeneous, 1, 1, NOW),
            (euclidean, 0, 1, 0.25),
            (euclidean, 1, 2, 0.75),
        ] {
            edit.set_control_point(form, i, j, point, weight).unwrap();
            single.set_control_point(form, i, j, point, weight).unwrap();
        }
        assert_eq!(counters.surface_control_net_weight_passes(), 2);
        assert_eq!(
            batched.control_point_net().unwrap(),
            single.control_point_net().unwrap()
        );
    }

    #[test]
    fn swap_uv_transposes() {
        let mut s = patch(true);
        let before = s.control_point(ControlPointForm::EuclideanRational, 1, 2);
        s.swap_uv().expect("swap");
        let after = s.control_point(ControlPointForm::EuclideanRational, 2, 1);
        assert_eq!(before.ok(), after.ok());
        let d = s.natural_uv_domain();
        assert_eq!((d.max().x, d.max().y), (1.0, 2.0));
    }

    #[test]
    fn split_and_sub_patch() {
        let s = patch(false);
        let (l, r) = s.split_at(1.0, SurfParamType::U).expect("split");
        assert_eq!(l.natural_uv_domain().max().x, 1.0);
        assert_eq!(r.natural_uv_domain().min().x, 1.0);
        assert!(s.split_at(0.0, SurfParamType::U).is_err());
        let e = s.split_at(1.0, SurfParamType::Both).unwrap_err();
        assert_eq!(
            e.nurbs_failure(),
            Some(&NurbsFailure::BSpline(BSplineFailure::DirectionNotUOrV {
                direction: SurfParamType::Both
            }))
        );
        assert_eq!(e.upstream_status(), Some(crate::error::SM_ERR));
        let sub = s
            .copy_sub_patch(&Extent2d::from_bounds(0.5, 0.25, 5.0, 0.75))
            .expect("patch");
        let d = sub.natural_uv_domain();
        assert_eq!(
            (d.min().x, d.max().x, d.min().y, d.max().y),
            (0.5, 2.0, 0.25, 0.75)
        );
        assert!(s
            .copy_sub_patch(&Extent2d::from_bounds(5.0, 5.0, 6.0, 6.0))
            .is_err());
    }

    #[test]
    fn iso_curve_clamps_and_trims() {
        let k = Kernel::default();
        let s = patch(false);
        let c = s
            .create_iso_parametric_curve(
                &k,
                SurfParamType::U,
                2.0 + 1e-9,
                IsoCurveOptions::default(),
            )
            .expect("iso");
        let ivl = c.curve.natural_interval();
        assert_eq!((ivl.min(), ivl.max()), (0.0, 1.0));
        assert!(s
            .create_iso_parametric_curve(&k, SurfParamType::U, 2.1, IsoCurveOptions::default())
            .is_err());
        let opts = IsoCurveOptions {
            domain: Some(Extent2d::from_bounds(0.0, 0.25, 2.0, 0.75)),
            uv_iso_curve: false,
        };
        let c = s
            .create_iso_parametric_curve(&k, SurfParamType::U, 1.0, opts)
            .expect("iso");
        let ivl = c.curve.natural_interval();
        assert_eq!((ivl.min(), ivl.max()), (0.25, 0.75));
        let opts = IsoCurveOptions {
            domain: None,
            uv_iso_curve: true,
        };
        let c = s
            .create_iso_parametric_curve(&k, SurfParamType::U, 1.0, opts)
            .expect("iso u");
        assert!(c.uv_iso_curve.is_some());
        let c = s
            .create_iso_parametric_curve(&k, SurfParamType::V, 0.5, opts)
            .expect("iso v");
        // constant v has its UV line too (WR-30)
        assert!(c.uv_iso_curve.is_some());
        assert!(matches!(
            BSplineSurface::new().create_iso_parametric_curve(
                &k,
                SurfParamType::U,
                0.0,
                IsoCurveOptions::default()
            ),
            Err(e) if e.sm_status() == Some(1006)
                && e.upstream_status() == Some(1006)
                && e.nurbs_failure() == Some(&NurbsFailure::BSpline(BSplineFailure::NoNurbsForm))
        ));
    }

    #[test]
    fn revolution_of_a_line() {
        let line = BSplineCurve::create_line_segment(
            3,
            Point3::new(1.0, 0.0, 0.0),
            Point3::new(1.0, 0.0, 2.0),
        )
        .expect("line");
        let s = BSplineSurface::create_surf_of_revolution(
            &Kernel::default(),
            &line,
            Point3::ZERO,
            Vec3::new(0.0, 0.0, 3.0),
            90.0,
            false,
            None,
        )
        .expect("rev");
        assert_eq!(s.form(), BSplineSurfaceForm::SurfOfRevolution);
        assert_eq!(s.degree(SurfParamType::U), 2);
        assert_eq!(s.degree(SurfParamType::V), 1);
        let on_axis =
            BSplineCurve::create_line_segment(3, Point3::ZERO, Point3::new(0.0, 0.0, 1.0))
                .expect("axis line");
        assert!(BSplineSurface::create_surf_of_revolution(
            &Kernel::default(),
            &on_axis,
            Point3::ZERO,
            Vec3::new(0.0, 0.0, 1.0),
            90.0,
            true,
            None
        )
        .is_err());
        // `SER(sAxisDir.Unitize())`: a zero axis is the exact `SM_ERR_INVALID_INPUT`
        let r = BSplineSurface::create_surf_of_revolution(
            &Kernel::default(),
            &line,
            Point3::ZERO,
            Vec3::new(0.0, 0.0, -0.0),
            90.0,
            false,
            None,
        );
        assert_eq!(
            r.err().and_then(|e| e.sm_status()),
            Some(SM_ERR_INVALID_INPUT)
        );
    }

    /// #22584: a drafted wall that a plane nearly fits, a bilinear patch whose far edge is
    /// 7e-6 longer than its near one. The plane recognised through it misses the far
    /// corner by that much: within the zone tolerance (1e-5), so the plain copy is that
    /// plane, but not within half of an edge's 1e-5, so a copy asked for 5e-6 keeps the
    /// B-spline, its corner where it was.
    #[test]
    fn a_plane_off_a_corner_by_more_than_asked_keeps_the_b_spline() {
        let k = &Kernel::default();
        let p = |x: f64, z: f64| CPoint::new(x, 0.0, z, NOW);
        let net = vec![
            vec![p(0.0, 0.0), p(0.0, 80.0)],
            vec![p(2.0, 0.0), p(2.0 + 7e-6, 80.0)],
        ];
        let nurb = Surface::new(
            net,
            1,
            1,
            vec![0.0, 0.0, 1.0, 1.0],
            vec![0.0, 0.0, 1.0, 1.0],
        )
        .unwrap();
        let s = BSplineSurface::from_nurb(nurb, false);
        let is_plane = |c: &crate::surface::surface::Surface| {
            matches!(c.kind(), crate::surface::surface::SurfaceKind::Plane(_))
        };
        assert!(is_plane(&s.copy_and_add_analytics(k).unwrap()));
        let kept = s.copy_and_add_analytics_within(k, 5e-6).unwrap();
        assert!(!is_plane(&kept));
        let far = s.natural_uv_domain().evaluate(1.0, 1.0);
        let corner = s.evaluate_point(far).unwrap();
        assert!(kept.evaluate_point(k, far).unwrap().distance(corner) < 1e-12);
    }

    /// The bound asked for holds on a large face too: the check's scale floor (`1e-9` of the
    /// points' box) never raises it. The same wall 8000 wide, its far edge 7e-6 longer: the
    /// floor is 8e-6, under the zone tolerance, so the plain copy is the plane; a copy asked
    /// for 5e-6 keeps the B-spline, though 7e-6 is under the floor.
    #[test]
    fn the_scale_floor_never_raises_the_bound_asked_for() {
        let k = &Kernel::default();
        let p = |x: f64, z: f64| CPoint::new(x, 0.0, z, NOW);
        let net = vec![
            vec![p(0.0, 0.0), p(0.0, 80.0)],
            vec![p(8000.0, 0.0), p(8000.0 + 7e-6, 80.0)],
        ];
        let nurb = Surface::new(
            net,
            1,
            1,
            vec![0.0, 0.0, 1.0, 1.0],
            vec![0.0, 0.0, 1.0, 1.0],
        )
        .unwrap();
        let s = BSplineSurface::from_nurb(nurb, false);
        let is_plane = |c: &crate::surface::surface::Surface| {
            matches!(c.kind(), crate::surface::surface::SurfaceKind::Plane(_))
        };
        assert!(is_plane(&s.copy_and_add_analytics(k).unwrap()));
        assert!(!is_plane(
            &s.copy_and_add_analytics_within(k, 5e-6).unwrap()
        ));
    }

    #[test]
    fn copy_and_add_analytics_preserves_extrusion_geometry() {
        let k = &Kernel::default();
        for swap_uv in [false, true] {
            let net = [(1.0, 0.0), (1.0, 1.0), (0.0, 1.0)]
                .into_iter()
                .map(|(x, y)| vec![CPoint::new(x, y, 0.0, NOW), CPoint::new(x, y, 2.0, NOW)])
                .collect();
            let nurb = Surface::new(
                net,
                2,
                1,
                vec![-1.0, -1.0, -1.0, 3.0, 3.0, 3.0],
                vec![2.0, 2.0, 4.0, 4.0],
            )
            .unwrap();
            let mut s = BSplineSurface::from_nurb(nurb, false);
            if swap_uv {
                s.swap_uv().unwrap();
            }
            let domain = s.natural_uv_domain();
            let samples = [(0.0, 0.0), (0.25, 0.75), (0.5, 0.5), (1.0, 1.0)];
            let before: Vec<_> = samples
                .iter()
                .map(|&(u, v)| s.evaluate_point(domain.evaluate(u, v)).unwrap())
                .collect();
            let copy = s.copy_and_add_analytics(k).unwrap();
            assert!(matches!(
                copy.kind(),
                crate::surface::surface::SurfaceKind::SurfOfExtrusion(_)
            ));
            if let crate::surface::surface::SurfaceKind::SurfOfExtrusion(extrusion) = copy.kind() {
                // Only swapped, unequal domains make Reparameterize build the NURB.
                assert_eq!(extrusion.base().gw_nurb().is_some(), swap_uv);
            }
            assert_eq!(copy.natural_uv_domain_if_built(), domain);
            for ((u, v), expected) in samples.into_iter().zip(before) {
                let uv = domain.evaluate(u, v);
                assert_eq!(s.evaluate_point(uv).unwrap(), expected);
                assert!(copy.evaluate_point(k, uv).unwrap().distance(expected) < 1e-12);
            }
            if let crate::surface::surface::SurfaceKind::SurfOfExtrusion(extrusion) = copy.kind() {
                // the evaluations made the missing NURB and the extrusion keeps it
                assert!(extrusion.base().gw_nurb().is_some());
            }
        }
    }

    /// #387's half cylinder (centre (0,50), r 40, z -60..60) as SolidCraft's record has
    /// it: a rational quadratic in four equal spans (weights 1, .75, .5, .5, .75, 1).
    fn rational_half_cylinder() -> BSplineSurface {
        let ring = [
            (-32.714_727_726_319_09, 26.983_775_509_593_045),
            (-25.042_652_896_183_43, 16.078_866_267_486_678),
            (6.658_860_627_247_413, 5.777_160_028_477_432),
            (39.373_588_353_566_504, 28.793_384_518_884_38),
            (40.386_802_556_454_75, 62.111_315_248_300_59),
            (32.714_727_726_319_09, 73.016_224_490_406_96),
        ];
        let w = [1.0, 0.75, 0.5, 0.5, 0.75, 1.0];
        let net = ring
            .iter()
            .zip(w)
            .map(|(&(x, y), w)| {
                [-60.0, 60.0]
                    .map(|z| CPoint::new(w * x, w * y, w * z, w))
                    .to_vec()
            })
            .collect();
        let knots = vec![0.0, 0.0, 0.0, 0.25, 0.5, 0.75, 1.0, 1.0, 1.0];
        let nurb = Surface::new(net, 2, 1, knots, vec![0.0, 0.0, 1.0, 1.0]).unwrap();
        BSplineSurface::from_nurb(nurb, false)
    }

    /// WR-450 (#387): the recognised analytic of the rational half cylinder has SMLib's
    /// own parameterization, so a face's UV trims would no longer fit it: the copy keeps
    /// the exact surface.
    #[test]
    fn rational_half_cylinder_copy_keeps_parameterization() {
        let k = Kernel::default();
        let s = rational_half_cylinder();
        let domain = s.natural_uv_domain();
        let worst = |k: &Kernel, c: &crate::surface::surface::Surface| {
            let mut worst = 0.0_f64;
            for i in 0..=6 {
                for j in 0..=6 {
                    let uv = domain.evaluate(f64::from(i) / 6.0, f64::from(j) / 6.0);
                    let a = s.evaluate_point(uv).unwrap();
                    worst = worst.max(a.distance(c.evaluate_point(k, uv).unwrap()));
                }
            }
            worst
        };
        // upstream's copy: the recognised analytic, off the surface at the same parameters
        let analytic = recognise_analytic(&k, &s)
            .unwrap()
            .expect("recognised as analytic");
        let off_gap = worst(&k, &analytic);
        assert!(off_gap > 1e-3, "the analytic is off by {off_gap}");

        let on = s.copy_and_add_analytics(&k).unwrap();
        assert!(matches!(
            on.kind(),
            crate::surface::surface::SurfaceKind::BSpline(_)
        ));
        assert!(worst(&k, &on) < 1e-12);
        // a surface whose analytic form shares its parameterization stays analytic
        let ext = {
            let net = [(1.0, 0.0), (1.0, 1.0), (0.0, 1.0)]
                .into_iter()
                .map(|(x, y)| vec![CPoint::new(x, y, 0.0, NOW), CPoint::new(x, y, 2.0, NOW)])
                .collect();
            let nurb = Surface::new(
                net,
                2,
                1,
                vec![-1.0, -1.0, -1.0, 3.0, 3.0, 3.0],
                vec![2.0, 2.0, 4.0, 4.0],
            )
            .unwrap();
            BSplineSurface::from_nurb(nurb, false)
        };
        assert!(!matches!(
            ext.copy_and_add_analytics(&k).unwrap().kind(),
            crate::surface::surface::SurfaceKind::BSpline(_)
        ));
    }

    #[test]
    fn back_edges_are_wired() {
        let k = &Kernel::default();
        let s = patch(false);
        // no recogniser takes the patch: a B-spline copy
        let copy = s.copy_and_add_analytics(k).unwrap();
        assert!(matches!(
            copy.kind(),
            crate::surface::surface::SurfaceKind::BSpline(_)
        ));
        // (wired through surface.surface_p1 / surface.surface_p7)
        assert!(s.max_analytic_domain(k,).is_ok());
        assert!(s.is_degenerate_point(k, 1e-6, None).is_ok());
        let sub = Extent2d::from_bounds(0.0, 0.0, 0.5, 0.5);
        assert!(!s.is_degenerate_point(k, 1e-6, Some(&sub)).unwrap());
        assert!(matches!(
            BSplineSurface::create_sphere_from_arcs(k, &[], 1e-6),
            Err(e) if e.sm_status() == Some(1001)
        ));
    }

    #[test]
    fn trimmed_plane_from_rectangle() {
        let c1 = BSplineCurve::create_line_segment(3, Point3::ZERO, Point3::new(1.0, 0.0, 0.0))
            .expect("c1");
        let c2 = BSplineCurve::create_line_segment(
            3,
            Point3::new(0.0, 1.0, 0.0),
            Point3::new(1.0, 1.0, 0.0),
        )
        .expect("c2");
        let r = BSplineSurface::create_trimmed_plane_from_ruled(&Kernel::default(), &c1, &c2);
        // the lines run the same way: param1 = 0, param2 = 1
        let t = r.expect("plane");
        assert!(t.plane.is_bilinear());
        assert!(t.trimming_curves.is_empty());
    }

    /// #26246 keeps the recognisers as upstream's: a revolved vase's meridian, an arc of
    /// radius 41.1 about a centre 16 past the axis, is recognised as a surface of
    /// revolution, not as a spindle torus.
    #[test]
    fn a_revolved_arc_is_recognised_as_a_surface_of_revolution() {
        use crate::surface::surface::SurfaceKind;
        let k = Kernel::default();
        let frame = Axis2Placement::new(Point3::new(-16.0, 0.0, 33.0), Vec3::X, Vec3::Z);
        let meridian = BSplineCurve::create_circle_segment(
            3,
            &frame,
            41.1,
            -4.0,
            41.0,
            NurbCircleParam::Quadratic,
        )
        .unwrap();
        let rev = BSplineSurface::create_surf_of_revolution(
            &k,
            &meridian,
            Point3::ZERO,
            Vec3::Z,
            360.0,
            false,
            None,
        )
        .unwrap();
        let found = rev.recognised_analytic(&k).unwrap().unwrap();
        assert!(
            matches!(found.kind(), SurfaceKind::SurfOfRevolution(_)),
            "{}",
            found.type_string()
        );
    }

    /// Regression for #30054: revolving a generator by 359.995..359.9999 deg must keep the
    /// end meridian open at the requested angle rather than snapping it onto the start
    /// meridian via `DEFAULT_ANGLE_TOL = 0.01` deg, while 360 deg still closes exactly.
    #[test]
    fn revolved_surface_keeps_near_full_turn_open() {
        let k = Kernel::default();
        let line = BSplineCurve::create_line_segment(
            3,
            Point3::new(30.0, 0.0, -5.0),
            Point3::new(30.0, 0.0, 5.0),
        )
        .unwrap();
        for angle_deg in [359.995_f64, 359.999, 359.9999] {
            let rev = BSplineSurface::create_surf_of_revolution(
                &k,
                &line,
                Point3::ZERO,
                Vec3::Z,
                angle_deg,
                false,
                None,
            )
            .unwrap();
            let dom = rev.natural_uv_domain();
            let p_start = rev.evaluate_point(dom.evaluate(0.0, 0.5)).unwrap();
            let p_end = rev.evaluate_point(dom.evaluate(1.0, 0.5)).unwrap();
            let want_slit = 2.0 * 30.0 * det::sin((360.0 - angle_deg).to_radians() * 0.5);
            let got_slit = p_start.distance(p_end);
            assert!(
                (got_slit - want_slit).abs() < 1e-10,
                "angle {angle_deg}: slit {got_slit:e} != expected {want_slit:e}"
            );
        }
        let full = BSplineSurface::create_surf_of_revolution(
            &k,
            &line,
            Point3::ZERO,
            Vec3::Z,
            360.0,
            false,
            None,
        )
        .unwrap();
        let dom = full.natural_uv_domain();
        let p_start = full.evaluate_point(dom.evaluate(0.0, 0.5)).unwrap();
        let p_end = full.evaluate_point(dom.evaluate(1.0, 0.5)).unwrap();
        assert_eq!(p_start, p_end, "360 deg revolution must close exactly");
    }

    /// #30032: revolving a large semicircle whose south pole sits at the world origin (radius at
    /// least 9900 mm) must collapse the south-pole control row cleanly to a zero-derivative pole
    /// (`su = 0`, matching the same sphere centred at the origin), while a long thin rod
    /// parallel to the axis (radius `1e-6` mm, length `100000` mm) must NOT be collapsed.
    #[test]
    fn revolved_surface_collapses_origin_pole_without_collapsing_thin_rod() {
        let k = Kernel::default();
        // Semicircle of radius 10000 centred at (0, 0, 10000) from -90 deg to +90 deg in XZ:
        // its south pole sits at (~-1.84e-12, 0, 0), within O(eps * R) of the Z axis.
        let frame = Axis2Placement::new(
            Point3::new(0.0, 0.0, 10000.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 0.0, 1.0),
        );
        let meridian = BSplineCurve::create_circle_segment(
            3,
            &frame,
            10000.0,
            -90.0,
            90.0,
            NurbCircleParam::Quadratic,
        )
        .unwrap();
        let rev = BSplineSurface::create_surf_of_revolution(
            &k,
            &meridian,
            Point3::new(0.0, 0.0, 10000.0),
            Vec3::Z,
            360.0,
            false,
            None,
        )
        .unwrap();
        let surf = crate::surface::surface::Surface::from(rev);
        let uv0 = surf
            .natural_uv_domain_with_nurb(&k)
            .unwrap()
            .evaluate(0.0, 0.0);
        let sing = surf.is_singularity(&k, uv0, 1e-5, true).unwrap();
        assert!(
            sing.singular,
            "south pole at origin must be singular: {sing:?}"
        );

        // Negative control: a 100 m tall vertical line at radial distance 1e-6 mm from Z must
        // keep its cylinder radius (not collapse to the axis).
        let thin_line = BSplineCurve::create_line_segment(
            3,
            Point3::new(1e-6, 0.0, 0.0),
            Point3::new(1e-6, 0.0, 100_000.0),
        )
        .unwrap();
        let tube = BSplineSurface::create_surf_of_revolution(
            &k,
            &thin_line,
            Point3::ZERO,
            Vec3::Z,
            360.0,
            false,
            None,
        )
        .unwrap();
        let tube_surf = crate::surface::surface::Surface::from(tube);
        let uv_mid = tube_surf
            .natural_uv_domain_with_nurb(&k)
            .unwrap()
            .evaluate(0.25, 0.5);
        let pt = tube_surf.evaluate_point(&k, uv_mid).unwrap();
        let radial = (pt.x * pt.x + pt.y * pt.y).sqrt();
        assert!(
            (radial - 1e-6).abs() < 1e-11,
            "thin rod radius must stay 1e-6 mm, got {radial:e}"
        );

        // Negative control (mixed-radius generator): a line from (5e-5, 0, 0) to (1e8, 0, 1)
        // revolved about Z through the origin has max_radius = 1e8, yet the first row's
        // genuine r = 5e-5 circle must be preserved (reaching (-5e-5, 0, 0) at half turn).
        let funnel_line = BSplineCurve::create_line_segment(
            3,
            Point3::new(5e-5, 0.0, 0.0),
            Point3::new(1e8, 0.0, 1.0),
        )
        .unwrap();
        let funnel = BSplineSurface::create_surf_of_revolution(
            &k,
            &funnel_line,
            Point3::ZERO,
            Vec3::Z,
            360.0,
            false,
            None,
        )
        .unwrap();
        let funnel_surf = crate::surface::surface::Surface::from(funnel);
        let dom = funnel_surf.natural_uv_domain_with_nurb(&k).unwrap();
        // v = 0 is the (5e-5, 0, 0) row; u = 0.5 is half turn (180 deg).
        let half_turn = funnel_surf
            .evaluate_point(&k, dom.evaluate(0.5, 0.0))
            .unwrap();
        assert!(
            (half_turn.x - (-5e-5)).abs() < 1e-9
                && half_turn.y.abs() < 1e-9
                && half_turn.z.abs() < 1e-9,
            "mixed-radius generator's r = 5e-5 row must reach (-5e-5, 0, 0) at half turn, got {half_turn:?}"
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
