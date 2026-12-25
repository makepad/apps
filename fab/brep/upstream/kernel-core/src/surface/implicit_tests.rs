
    use super::*;
    use crate::math::Point3;
    use crate::nurbs::b_spline_curve::KnotType;
    use crate::nurbs::b_spline_surface::{BSplineSurfaceForm, CanonicalSurfaceData};
    use crate::primitive::api_primitives as ap;

    /// The NURBS form of an analytic surface, and its implicit equation.
    fn form_and_equation(k: &Kernel, s: &Surface) -> (BSplineSurface, Implicit) {
        let form = crate::blend::fillet_section::station::as_b_spline(k, s)
            .unwrap()
            .unwrap();
        (
            form.into_owned(),
            AnalyticSupport::of(s).unwrap().implicit(),
        )
    }

    /// The side bounds' reading and decomposition are bounded before they start. A net of
    /// degree 2 whose patches would hold more than `MAX_SIDE_POINTS` control points (100 ×
    /// 100 spans, 9 points each: 90,000) has no bound and is not decomposed; one well under it
    /// (10 × 10 spans) has a bound entry for each of its 100 patches. So for a net of more
    /// points than that, which would make fewer (degree 1, every inner knot of multiplicity
    /// 3: 302 × 302 = 91,204 points, 101 × 101 spans of 4 points = 40,804 made), and for a
    /// single patch of a degree above `MAX_DEGREE` (19 × 2 points). The points are counted
    /// before any knot is read, and a knot vector longer than the net asks is refused unread.
    #[test]
    fn the_side_bounds_decompose_a_bounded_net_only() {
        use crate::nurbs::math::{CPoint, NOW};
        let grid = |p: usize, q: usize, u: Vec<f64>, v: Vec<f64>| {
            let (n, m) = (u.len() - p - 1, v.len() - q - 1);
            let rows = (0..n)
                .map(|i| {
                    (0..m)
                        .map(|j| CPoint::new(i as f64, j as f64, 0.0, NOW))
                        .collect()
                })
                .collect();
            crate::nurbs::srf_basic::Surface::new(rows, p, q, u, v).unwrap()
        };
        let quadratic = |spans: u32| {
            let knots: Vec<f64> = [0.0, 0.0]
                .into_iter()
                .chain((0..=spans).map(f64::from))
                .chain([f64::from(spans); 2])
                .collect();
            grid(2, 2, knots.clone(), knots)
        };
        let sphere = Revolution::Sphere {
            centre: Vec3::new(0.0, 0.0, 0.0),
            radius: 5.0,
        };
        let small = quadratic(10);
        assert_eq!(bezier_points(&small, &mut 0), Some(900));
        assert_eq!(side_points(&small), Some(900));
        assert_eq!(side_bounds(&small, &sphere, None).unwrap().len(), 100);
        let large = quadratic(100);
        assert_eq!(bezier_points(&large, &mut 0), Some(90_000));
        assert!(side_points(&large).is_some_and(|n| n > MAX_SIDE_POINTS));
        assert!(side_bounds(&large, &sphere, None).unwrap().is_empty());
        // (0, 0, 1, 1, 1, 2, 2, 2, …, 100, 100, 100, 101, 101)
        let tripled: Vec<f64> = [0.0, 0.0]
            .into_iter()
            .chain((1..=100).flat_map(|k| [f64::from(k); 3]))
            .chain([101.0, 101.0])
            .collect();
        let dense = grid(1, 1, tripled.clone(), tripled);
        assert_eq!(bezier_points(&dense, &mut 0), Some(40_804));
        assert_eq!(side_points(&dense), Some(91_204));
        assert!(side_bounds(&dense, &sphere, None).unwrap().is_empty());
        let ends = |d: usize| [vec![0.0; d + 1], vec![1.0; d + 1]].concat();
        let high = grid(MAX_DEGREE + 1, 1, ends(MAX_DEGREE + 1), ends(1));
        assert_eq!(bezier_points(&high, &mut 0), Some(38));
        assert_eq!(side_points(&high), None);
        assert!(side_bounds(&high, &sphere, None).unwrap().is_empty());
        // the preflight counted: the small net's spans read 11 knots each way (its 15 less
        // the degree's 2 at each end); the dense net, past the limit by its points alone,
        // reads none; a knot vector longer than its points and degree ask is refused, with
        // none read
        let mut reads = 0;
        assert_eq!(side_points_reading(&small, &mut reads), Some(900));
        assert_eq!(reads, 22);
        let mut reads = 0;
        assert_eq!(side_points_reading(&dense, &mut reads), Some(91_204));
        assert_eq!(reads, 0);
        let knots: Vec<f64> = [0.0, 0.0]
            .into_iter()
            .chain((0..=10).map(f64::from))
            .chain([10.0; 2])
            .collect();
        let long: Vec<f64> = knots.iter().copied().chain([10.0; 1000]).collect();
        let rows = small.cpts();
        let padded = crate::nurbs::srf_basic::Surface::new(rows, 2, 2, long, knots).unwrap();
        let mut reads = 0;
        assert_eq!(side_points_reading(&padded, &mut reads), None);
        assert_eq!(reads, 0);
        assert!(side_bounds(&padded, &sphere, None).unwrap().is_empty());
    }

    /// The cone about Z through the origin, radius `radius` there.
    fn cone(radius: f64, tan_angle: f64) -> Implicit {
        Implicit::Cone {
            origin: Vec3::ZERO,
            axis: Vec3::Z,
            radius,
            tan_angle,
        }
    }

    /// The barycentric coordinates' `[a, b, c]` (`t = a x + b y + c`) of the triangle `p0`,
    /// `p1`, `p2` in a plane, derived here on their own from the areas, for the conic tests.
    fn barycentric(p0: [f64; 2], p1: [f64; 2], p2: [f64; 2]) -> [[f64; 3]; 3] {
        let area = |a: [f64; 2], b: [f64; 2], c: [f64; 2]| {
            (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
        };
        let whole = area(p0, p1, p2);
        // t_i is the area of the triangle with p_i replaced by the point, over the whole
        let form = |b: [f64; 2], c: [f64; 2]| {
            [
                (b[1] - c[1]) / whole,
                (c[0] - b[0]) / whole,
                (b[0] * c[1] - c[0] * b[1]) / whole,
            ]
        };
        [form(p1, p2), form(p2, p0), form(p0, p1)]
    }

    /// (#30689) A two-distance fillet's section between two planes, the rational quadratic
    /// from foot (3, 0) to foot 2 (cos 110°, sin 110°) with its middle point at the edge and
    /// middle weight sin(110° / 2), swept 5 along z (also 150 off the origin): it lies on
    /// [`ConicSection::Sweep`] of that triangle and weight, and not on the one of a weight
    /// 1 % larger (a different conic through the same feet with the same tangents) nor of
    /// a foot moved by 1e-6.
    #[test]
    fn a_swept_conic_section_lies_on_its_conic_sweep_only() {
        let wedge = 110.0_f64.to_radians();
        let w = det::sin(0.5 * wedge);
        for shift in [Vec3::ZERO, Vec3::new(150.0, -150.0, 40.0)] {
            let f0 = [3.0, 0.0];
            let f2 = [2.0 * det::cos(wedge), 2.0 * det::sin(wedge)];
            let at = |p: [f64; 2], z: f64| Point3::new(p[0] + shift.x, p[1] + shift.y, z + shift.z);
            let points: Vec<Point3> = [f0, [0.0, 0.0], f2]
                .iter()
                .flat_map(|&p| [at(p, 0.0), at(p, 5.0)])
                .collect();
            let net = BSplineSurface::create_canonical(&CanonicalSurfaceData {
                u_degree: 2,
                v_degree: 1,
                control_points: &points,
                form: BSplineSurfaceForm::Unspecified,
                u_multiplicities: &[3, 3],
                v_multiplicities: &[2, 2],
                u_knots: &[0.0, 1.0],
                v_knots: &[0.0, 1.0],
                knot_type: KnotType::Unspecified,
                weights: Some(&[1.0, 1.0, w, w, 1.0, 1.0]),
                uv_domain: None,
            })
            .unwrap();
            let sweep = |f0: [f64; 2], weight: f64| {
                let [t0, t1, t2] = barycentric(f0, [0.0, 0.0], f2);
                ConicSection::Sweep {
                    origin: Vec3::new(shift.x, shift.y, shift.z),
                    forms: [t0, t1, t2].map(|[a, b, _]| Vec3::new(a, b, 0.0)),
                    offsets: [t0[2], t1[2], t2[2]],
                    weight,
                }
            };
            assert!(
                lies_on_conic(&net, &sweep(f0, w)).unwrap(),
                "shift {shift:?}"
            );
            assert!(
                !lies_on_conic(&net, &sweep(f0, w * 1.01)).unwrap(),
                "shift {shift:?}: weight 1 % off"
            );
            assert!(
                !lies_on_conic(&net, &sweep([3.0 + 1e-6, 0.0], w)).unwrap(),
                "shift {shift:?}: foot 1e-6 off"
            );
            // #30695 review: the forms do not read Z, but an origin that is not a number
            // refuses before Z is set aside
            let mut nan_origin = sweep(f0, w);
            if let ConicSection::Sweep { origin, .. } = &mut nan_origin {
                origin.z = f64::NAN;
            }
            let e = lies_on_conic(&net, &nan_origin).unwrap_err();
            assert_eq!(
                e.kind(),
                crate::error::ErrorKind::InvalidInput,
                "shift {shift:?}: NaN origin is an invalid input, not a mismatch"
            );
            // a surface with no NURBS data reports that, whatever the section
            let e = lies_on_conic(&BSplineSurface::new(), &nan_origin).unwrap_err();
            assert_eq!(e.surface_failure(), Some(&SurfaceFailure::NoNurb));
            assert_eq!(e.upstream_status(), Some(SM_ERR));
            // #30695 review: the net extruded to the most negative double along Z, which the
            // forms do not read, still lies on the section (+f64::MAX on Z is the 2D marker
            // NOZ, read as 0, so it would not reach the size the old precheck overflowed on).
            let canonical = |points: &[Point3], weights: &[f64]| {
                BSplineSurface::create_canonical(&CanonicalSurfaceData {
                    u_degree: 2,
                    v_degree: 1,
                    control_points: points,
                    form: BSplineSurfaceForm::Unspecified,
                    u_multiplicities: &[3, 3],
                    v_multiplicities: &[2, 2],
                    u_knots: &[0.0, 1.0],
                    v_knots: &[0.0, 1.0],
                    knot_type: KnotType::Unspecified,
                    weights: Some(weights),
                    uv_domain: None,
                })
                .unwrap()
            };
            let long: Vec<Point3> = [f0, [0.0, 0.0], f2]
                .iter()
                .flat_map(|&p| [at(p, 0.0), at(p, -f64::MAX)])
                .collect();
            let long = canonical(&long, &[1.0, 1.0, w, w, 1.0, 1.0]);
            assert!(
                lies_on_conic(&long, &sweep(f0, w)).unwrap(),
                "shift {shift:?}: extruded to f64::MAX"
            );
        }
    }

    /// #30695 review: a section whose `4 w^2` underflows is refused, not certified. The strip
    /// x in [0, 0.5], y = 0, z in [0, 1] against the forms ((1 - x - d y) / 2, d y,
    /// (1 + x - d y) / 2) with weight d = 1e-170 has the exact residual -d^2 (1 - x^2), off the
    /// conic; computed, every coefficient rounds to zero, so without the guard the strip would
    /// be taken to lie on it.
    #[test]
    fn a_conic_whose_weight_squared_underflows_is_refused() {
        let d = 1e-170;
        let points = [
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(0.0, 0.0, 1.0),
            Point3::new(0.5, 0.0, 0.0),
            Point3::new(0.5, 0.0, 1.0),
        ];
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
        let section = ConicSection::Sweep {
            origin: Vec3::ZERO,
            forms: [
                Vec3::new(-0.5, -0.5 * d, 0.0),
                Vec3::new(0.0, d, 0.0),
                Vec3::new(0.5, -0.5 * d, 0.0),
            ],
            offsets: [0.5, 0.0, 0.5],
            weight: d,
        };
        assert!(!lies_on_conic(&net, &section).unwrap());
    }

    /// (#30689) A two-distance fillet round a cylinder's foot on a plane, turned a quarter
    /// about the cylinder's axis: in the half-plane of (rho, z) the rational quadratic from
    /// the plane's foot (6, 0) to the cylinder's (4, 1), its middle point the edge (4, 0) and
    /// its middle weight sin(90° / 2), turned by the exact quarter circle (weights 1, √½, 1,
    /// so the net's weights are the products). It lies on [`ConicSection::Turn`] of that
    /// triangle and weight, about an axis through (0, 0, 2) or (150, 150, 2), and not on
    /// the one of a weight 1 % larger.
    #[test]
    fn a_turned_conic_section_lies_on_its_conic_turn_only() {
        let w = std::f64::consts::FRAC_1_SQRT_2;
        let (feet, corner) = ([[6.0, 0.0], [4.0, 1.0]], [4.0, 0.0]);
        let quarter = [([1.0, 0.0], 1.0), ([1.0, 1.0], w), ([0.0, 1.0], 1.0)];
        for centre in [Vec3::new(0.0, 0.0, 2.0), Vec3::new(150.0, 150.0, 2.0)] {
            let section = [(feet[0], 1.0), (corner, w), (feet[1], 1.0)];
            let mut points = Vec::new();
            let mut weights = Vec::new();
            for &([rho, z], ws) in &section {
                for &([cx, cy], wc) in &quarter {
                    points.push(Point3::new(
                        centre.x + rho * cx,
                        centre.y + rho * cy,
                        centre.z + z,
                    ));
                    weights.push(ws * wc);
                }
            }
            let net = BSplineSurface::create_canonical(&CanonicalSurfaceData {
                u_degree: 2,
                v_degree: 2,
                control_points: &points,
                form: BSplineSurfaceForm::Unspecified,
                u_multiplicities: &[3, 3],
                v_multiplicities: &[3, 3],
                u_knots: &[0.0, 1.0],
                v_knots: &[0.0, 1.0],
                knot_type: KnotType::Unspecified,
                weights: Some(&weights),
                uv_domain: None,
            })
            .unwrap();
            let turn = |weight: f64| ConicSection::Turn {
                origin: centre,
                axis: Vec3::Z,
                forms: barycentric(feet[0], corner, feet[1]),
                weight,
            };
            assert!(lies_on_conic(&net, &turn(w)).unwrap(), "centre {centre:?}");
            assert!(
                !lies_on_conic(&net, &turn(w * 1.01)).unwrap(),
                "centre {centre:?}: weight 1 % off"
            );
        }
    }

    /// #30689 review: a bilinear patch (weights 1) of four corners, row by row.
    fn bilinear(corners: [[f64; 3]; 4]) -> BSplineSurface {
        let points = corners.map(|[x, y, z]| Point3::new(x, y, z));
        BSplineSurface::create_canonical(&CanonicalSurfaceData {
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
        .unwrap()
    }

    /// #30689 review: the unit circle about the Z axis turns into the unit sphere, whose
    /// equation is even in rho (H = 0), so the squared one would be G^2: a patch 1e-7 off the
    /// sphere has G^2 ~ 4e-14, under the quartic's rounding (~3e-12), and passed. It is
    /// refused, while the exact octant of the sphere still lies on it. And a sweep whose
    /// forms are near the largest double (1e154) overflows its rounding to infinity, under
    /// which every coefficient passed: a patch off that section is refused, as it is with
    /// forms of 1e150, whose rounding stays finite.
    #[test]
    fn a_conic_check_holds_to_rounding_on_a_sphere_and_with_huge_forms() {
        let w = std::f64::consts::FRAC_1_SQRT_2;
        let sphere = ConicSection::Turn {
            origin: Vec3::ZERO,
            axis: Vec3::Z,
            forms: [[0.0, -1.0, 1.0], [1.0, 1.0, -1.0], [-1.0, 0.0, 1.0]],
            weight: w,
        };
        let (e, top) = (1e-7, 1.0 + 1e-7);
        let off = bilinear([[0.0, 0.0, top], [e, 0.0, top], [0.0, e, top], [e, e, top]]);
        assert!(
            !lies_on_conic(&off, &sphere).unwrap(),
            "a patch 1e-7 off the sphere"
        );
        let quarter = [([1.0, 0.0], 1.0), ([1.0, 1.0], w), ([0.0, 1.0], 1.0)];
        let mut points = Vec::new();
        let mut weights = Vec::new();
        for &([rho, z], ws) in &quarter {
            for &([cx, cy], wc) in &quarter {
                points.push(Point3::new(rho * cx, rho * cy, z));
                weights.push(ws * wc);
            }
        }
        let octant = BSplineSurface::create_canonical(&CanonicalSurfaceData {
            u_degree: 2,
            v_degree: 2,
            control_points: &points,
            form: BSplineSurfaceForm::Unspecified,
            u_multiplicities: &[3, 3],
            v_multiplicities: &[3, 3],
            u_knots: &[0.0, 1.0],
            v_knots: &[0.0, 1.0],
            knot_type: KnotType::Unspecified,
            weights: Some(&weights),
            uv_domain: None,
        })
        .unwrap();
        assert!(
            lies_on_conic(&octant, &sphere).unwrap(),
            "the sphere's own octant"
        );
        let sweep = |a: f64| ConicSection::Sweep {
            origin: Vec3::ZERO,
            forms: [
                Vec3::new(a, 0.0, 0.0),
                Vec3::new(-a, -a, 0.0),
                Vec3::new(0.0, a, 0.0),
            ],
            offsets: [0.0, 1.0, 0.0],
            weight: w,
        };
        let strip = bilinear([
            [0.9, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [0.9, 0.001, 0.0],
            [1.0, 0.001, 0.0],
        ]);
        for a in [1e150, 1e154] {
            assert!(!lies_on_conic(&strip, &sweep(a)).unwrap(), "forms of {a:e}");
        }
    }

    /// #30695 review: a sweep that does not read Z, on a patch 1e200 long in Z. Scaled by the
    /// largest coordinate of all three axes (about 6.5e-201), X, Y and W shrank until the
    /// quadratic's products (about 1e-400) underflowed: every coefficient and radius was 0, so
    /// the patch passed, although the section's equation is -1 at x = 1 for every length. The
    /// scale now comes from the axes the equation reads, and the patch is refused; the same
    /// patch 1 long in Z, which never underflowed, is refused too.
    #[test]
    fn a_sweep_s_check_is_not_shrunk_by_a_long_extent_it_does_not_read() {
        let sweep = ConicSection::Sweep {
            origin: Vec3::ZERO,
            forms: [
                Vec3::new(1.0, 0.0, 0.0),
                Vec3::new(-1.0, -1.0, 0.0),
                Vec3::new(0.0, 1.0, 0.0),
            ],
            offsets: [0.0, 1.0, 0.0],
            weight: std::f64::consts::FRAC_1_SQRT_2,
        };
        for length in [1.0, 1e200] {
            let patch = bilinear([
                [1.0, 1.0, 0.0],
                [2.0, 1.0, 0.0],
                [1.0, 1.0, length],
                [2.0, 1.0, length],
            ]);
            assert!(
                !lies_on_conic(&patch, &sweep).unwrap(),
                "a patch {length:e} long, off the section"
            );
        }
    }

    /// #30689 review: a turn holds the conic and its mirror image across the axis. The circle
    /// of radius 1 about (0.5, 0) in the half-plane, turned about Z, has its mirrored branch at
    /// (-0.5, 0): the point (0.3, 0, 0.6) lies on that branch ((0.3 + 0.5)^2 + 0.6^2 = 1), so its
    /// estimate is 0, where the positive branch alone gave about 0.47. A point on the positive
    /// branch, (1.5, 0, 0), stays at 0, and one 0.1 outside it, (1.6, 0, 0), at about 0.1.
    #[test]
    fn a_turn_s_distance_counts_its_mirrored_branch() {
        let turn = ConicSection::Turn {
            origin: Vec3::ZERO,
            axis: Vec3::Z,
            forms: [[0.0, -1.0, 1.0], [1.0, 1.0, -1.5], [-1.0, 0.0, 1.5]],
            weight: std::f64::consts::FRAC_1_SQRT_2,
        };
        let mirrored = turn.distance(Vec3::new(0.3, 0.0, 0.6));
        assert!(mirrored < 1e-12, "on the mirrored branch: {mirrored:e}");
        let on = turn.distance(Vec3::new(1.5, 0.0, 0.0));
        assert!(on < 1e-12, "on the positive branch: {on:e}");
        let off = turn.distance(Vec3::new(1.6, 0.0, 0.0));
        assert!((off - 0.1).abs() < 0.02, "0.1 outside: {off}");
    }

    /// #30689 review: a sweep's distance at forms of 1e70 and 1e80. At (1, 1, 0) the section
    /// `x`, `1 - x - y`, `y` of weight sqrt(1/2) has `F = 2a^2 - 4a + 1` and a gradient of
    /// about `(2a^2, 2a^2, 0)`, so the estimate is about sqrt(1/2) at both; at 1e80 the
    /// gradient's squares overflow, and the unscaled norm made it infinite and the estimate 0.
    #[test]
    fn a_sweep_s_distance_holds_with_huge_forms() {
        for a in [1e70, 1e80] {
            let sweep = ConicSection::Sweep {
                origin: Vec3::ZERO,
                forms: [
                    Vec3::new(a, 0.0, 0.0),
                    Vec3::new(-a, -a, 0.0),
                    Vec3::new(0.0, a, 0.0),
                ],
                offsets: [0.0, 1.0, 0.0],
                weight: std::f64::consts::FRAC_1_SQRT_2,
            };
            let d = sweep.distance(Vec3::new(1.0, 1.0, 0.0));
            assert!(
                (d - std::f64::consts::FRAC_1_SQRT_2).abs() < 1e-6,
                "forms of {a:e}: {d}"
            );
        }
    }

    /// #30695 review: the same sweep with forms of 1e154 and 1e200, where `t1 * t1` and
    /// `k t0 t2` both pass `f64::MAX`, so `F` was `inf - inf` and the estimate NaN. Scaled by a
    /// common power of two, the estimate is about sqrt(1/2) again, as at ordinary sizes.
    /// #30695 review: the ordinary-size estimate against its own value. Unit forms at (2, 2, 0):
    /// affine values 2, -3, 2, so `F = 9 - 2 * 4 = 1`, and the gradient
    /// `2 * (-3) * (-1, -1, 0) - 2 * (2, 2, 0) = (2, 2, 0)`, of length 2 sqrt 2: the estimate is
    /// `1 / (2 sqrt 2)`. Not a stationary point, so a wrong gradient or scale changes it.
    #[test]
    fn a_sweep_s_distance_at_an_ordinary_size() {
        let sweep = ConicSection::Sweep {
            origin: Vec3::ZERO,
            forms: [
                Vec3::new(1.0, 0.0, 0.0),
                Vec3::new(-1.0, -1.0, 0.0),
                Vec3::new(0.0, 1.0, 0.0),
            ],
            offsets: [0.0, 1.0, 0.0],
            weight: std::f64::consts::FRAC_1_SQRT_2,
        };
        let d = sweep.distance(Vec3::new(2.0, 2.0, 0.0));
        let want = 1.0 / (2.0 * std::f64::consts::SQRT_2);
        assert!((d - want).abs() < 1e-12, "{d} against {want}");
    }

    /// #30695 review: forms of 1e250 queried at (1e-100, 1e-100, 0): `F` is finite (about
    /// 2e300) but the gradient overflows. Read as a zero gradient, the estimate was `|F|`, about
    /// 2e300; the overflow now makes `first_order` scale and work the quotient again, about
    /// 7.07e-101.
    #[test]
    fn a_sweep_s_distance_retries_when_only_the_gradient_overflows() {
        let a = 1e250;
        let sweep = ConicSection::Sweep {
            origin: Vec3::ZERO,
            forms: [
                Vec3::new(a, 0.0, 0.0),
                Vec3::new(-a, -a, 0.0),
                Vec3::new(0.0, a, 0.0),
            ],
            offsets: [0.0, 1.0, 0.0],
            weight: std::f64::consts::FRAC_1_SQRT_2,
        };
        let d = sweep.distance(Vec3::new(1e-100, 1e-100, 0.0));
        assert!(d.is_finite() && (d / 7.07e-101 - 1.0).abs() < 1e-2, "{d:e}");
    }

    #[test]
    fn a_sweep_s_distance_holds_past_the_largest_double() {
        for a in [1e154, 1e200] {
            let sweep = ConicSection::Sweep {
                origin: Vec3::ZERO,
                forms: [
                    Vec3::new(a, 0.0, 0.0),
                    Vec3::new(-a, -a, 0.0),
                    Vec3::new(0.0, a, 0.0),
                ],
                offsets: [0.0, 1.0, 0.0],
                weight: std::f64::consts::FRAC_1_SQRT_2,
            };
            let d = sweep.distance(Vec3::new(1.0, 1.0, 0.0));
            assert!(
                d.is_finite() && (d - std::f64::consts::FRAC_1_SQRT_2).abs() < 1e-6,
                "forms of {a:e}: {d}"
            );
        }
    }

    /// #30695 review: the unit sweep `x`, `1 - x - y`, `y` with weight 1e-170, queried at
    /// (0.5, 0.5, 0), where the affine values are (0.5, 0, 0.5): `|F| = k / 4` and
    /// `|grad F| = k / sqrt 2`, so the estimate is sqrt(2) / 4, about 0.353553, at any weight.
    /// `4 w^2` underflowed to zero, and the estimate was 0. The same at weight 1e170, where it
    /// overflows.
    #[test]
    fn a_sweep_s_distance_holds_when_its_weight_squared_under_or_overflows() {
        for weight in [1e-170, 1e170] {
            let sweep = ConicSection::Sweep {
                origin: Vec3::ZERO,
                forms: [
                    Vec3::new(1.0, 0.0, 0.0),
                    Vec3::new(-1.0, -1.0, 0.0),
                    Vec3::new(0.0, 1.0, 0.0),
                ],
                offsets: [0.0, 1.0, 0.0],
                weight,
            };
            let d = sweep.distance(Vec3::new(0.5, 0.5, 0.0));
            let want = std::f64::consts::SQRT_2 / 4.0;
            assert!(
                (d - want).abs() < 1e-12,
                "weight {weight:e}: {d} against {want}"
            );
        }
    }

    /// #30695 review: the unit sweep of the test above at weights whose `4 w^2` is far below
    /// the doubles: a subnormal weight (1e-310) and `f64::MIN_POSITIVE`. The estimate at
    /// (0.5, 0.5, 0) is sqrt(2) / 4 at any weight; with a subnormal weight the old rescale was
    /// skipped and it read 0.
    #[test]
    fn a_sweep_s_distance_holds_at_a_subnormal_weight() {
        for weight in [1e-310, f64::MIN_POSITIVE] {
            let sweep = ConicSection::Sweep {
                origin: Vec3::ZERO,
                forms: [
                    Vec3::new(1.0, 0.0, 0.0),
                    Vec3::new(-1.0, -1.0, 0.0),
                    Vec3::new(0.0, 1.0, 0.0),
                ],
                offsets: [0.0, 1.0, 0.0],
                weight,
            };
            let d = sweep.distance(Vec3::new(0.5, 0.5, 0.0));
            let want = std::f64::consts::SQRT_2 / 4.0;
            assert!(
                (d - want).abs() < 1e-12,
                "weight {weight:e}: {d} against {want}"
            );
        }
    }

    /// #30695 review: where `t_0 = t_2 = 0`, `F = t_1^2` and `grad F = 2 t_1 g_1`, so the
    /// estimate is `|t_1| / (2 |g_1|)` whatever the weight and the other forms. The sweep
    /// `8x`, `1 - 8x - 8y`, `8y` at the origin, weight `f64::MIN_POSITIVE`: 1 / (16 sqrt 2);
    /// the middle gradient divided by the weight overflowed, and the estimate was infinite.
    /// The sweep `A x`, `B y`, `1 - A x - B y` with `A = 2^1020`, `B = 2^-10` at (0, 1024, 0),
    /// weight 1/2: 1 / (2 B) = 512; the inactive forms of 2^1020 set the gradient's scale, the
    /// quotient overflowed, and the estimate was infinite.
    #[test]
    fn a_sweep_s_distance_holds_beside_inactive_forms_of_any_size() {
        let tiny = ConicSection::Sweep {
            origin: Vec3::ZERO,
            forms: [
                Vec3::new(8.0, 0.0, 0.0),
                Vec3::new(-8.0, -8.0, 0.0),
                Vec3::new(0.0, 8.0, 0.0),
            ],
            offsets: [0.0, 1.0, 0.0],
            weight: f64::MIN_POSITIVE,
        };
        let d = tiny.distance(Vec3::ZERO);
        let want = 1.0 / (16.0 * std::f64::consts::SQRT_2);
        assert!(
            (d - want).abs() < 1e-15,
            "weight MIN_POSITIVE: {d} against {want}"
        );

        let (big, small) = (det::powi(2.0, 1020), det::powi(2.0, -10));
        let wide = ConicSection::Sweep {
            origin: Vec3::ZERO,
            forms: [
                Vec3::new(big, 0.0, 0.0),
                Vec3::new(0.0, small, 0.0),
                Vec3::new(-big, -small, 0.0),
            ],
            offsets: [0.0, 0.0, 1.0],
            weight: 0.5,
        };
        let d = wide.distance(Vec3::new(0.0, 1024.0, 0.0));
        assert!(
            (d - 512.0).abs() < 1e-9,
            "forms of 2^1020 beside 2^-10: {d}"
        );
    }

    /// #30695 review: a product that underflows is off by up to half the least subnormal,
    /// which a bound relative to the result does not hold. 1e-170 squared rounds to 0 while
    /// it is 1e-340: its bound must cover that, or a residual whose products all underflow
    /// reads 0 within 0. Before, the bound was 0.
    #[test]
    fn a_product_that_underflows_keeps_its_error_in_its_bound() {
        let d = Scalar::exact(1e-170).mul(Scalar::exact(1e-170));
        assert_eq!(d.v, 0.0);
        assert!(d.r >= UNDERFLOW, "bound {:e}", d.r);
    }

    /// #30695 review: the unit quarter `x`, `1 - x - y`, `y` of weight sqrt(1/2) swept 1
    /// along z, as made (degrees (2, 1)), as the same line elevated to degree 5 along z (six
    /// columns a fifth apart: the same surface), and with the homogeneous coordinates of its
    /// second column negated (x, y, z and w: the same points wherever W is not 0, and a
    /// residual that is homogeneous still vanishes, but W is 0 halfway across, a point at
    /// infinity). Brought in through `from_nurb`, since the canonical constructor refuses
    /// negative weights. The net as made is accepted; the mixed signs are refused; and the
    /// degree-5 net is not certified, which bounds the work of a high-degree patch.
    #[test]
    fn a_conic_check_refuses_a_vanishing_denominator_and_bounds_its_degree() {
        let w = std::f64::consts::FRAC_1_SQRT_2;
        let section = ConicSection::Sweep {
            origin: Vec3::ZERO,
            forms: [
                Vec3::new(1.0, 0.0, 0.0),
                Vec3::new(-1.0, -1.0, 0.0),
                Vec3::new(0.0, 1.0, 0.0),
            ],
            offsets: [0.0, 1.0, 0.0],
            weight: w,
        };
        let swept = |columns: usize| {
            let mut points = Vec::new();
            let mut weights = Vec::new();
            for &([x, y], ws) in &[([1.0, 0.0], 1.0), ([0.0, 0.0], w), ([0.0, 1.0], 1.0)] {
                for j in 0..columns {
                    #[allow(clippy::cast_precision_loss)]
                    let z = j as f64 / (columns - 1) as f64;
                    points.push(Point3::new(x, y, z));
                    weights.push(ws);
                }
            }
            BSplineSurface::create_canonical(&CanonicalSurfaceData {
                u_degree: 2,
                v_degree: columns - 1,
                control_points: &points,
                form: BSplineSurfaceForm::Unspecified,
                u_multiplicities: &[3, 3],
                v_multiplicities: &[columns, columns],
                u_knots: &[0.0, 1.0],
                v_knots: &[0.0, 1.0],
                knot_type: KnotType::Unspecified,
                weights: Some(&weights),
                uv_domain: None,
            })
            .unwrap()
        };
        let net = swept(2);
        assert!(lies_on_conic(&net, &section).unwrap(), "the net as made");
        let mut nurb = net.gw_nurb().unwrap().clone();
        for i in 0..3 {
            let c = nurb.cpt_mut(i, 1).unwrap();
            let cw = if c.w == NOW { 1.0 } else { c.w };
            (c.x, c.y, c.z, c.w) = (-c.x, -c.y, -c.z, -cw);
        }
        let mixed = BSplineSurface::from_nurb(nurb, false);
        assert!(
            !lies_on_conic(&mixed, &section).unwrap(),
            "a net whose W vanishes halfway"
        );
        assert!(
            !lies_on_conic(&swept(6), &section).unwrap(),
            "a degree-5 net is not certified"
        );
    }

    /// #30695 review: the least-weight guard through `from_nurb`, which checks no weight. The
    /// strip from (1, 0, z) at weight d = 1e-170 to (0, 0, z) at weight 1, homogeneous rows
    /// (d, 0, 0, d), (d, 0, d, d) and (0, 0, 0, 1), (0, 0, 1, 1), against the sweep of
    /// (1 - x - y, x, y) and weight 1/2, whose equation is 1 at (1, 0): every coefficient of
    /// the residual is about d^2, which rounds to zero, and without the guard the strip passed.
    #[test]
    fn a_net_whose_weights_underflow_when_multiplied_is_refused() {
        let d = 1e-170;
        let mut nurb = bilinear([
            [1.0, 0.0, 0.0],
            [1.0, 0.0, 1.0],
            [0.0, 0.0, 0.0],
            [0.0, 0.0, 1.0],
        ])
        .gw_nurb()
        .unwrap()
        .clone();
        for (i, j, c) in [
            (0, 0, [d, 0.0, 0.0, d]),
            (0, 1, [d, 0.0, d, d]),
            (1, 0, [0.0, 0.0, 0.0, 1.0]),
            (1, 1, [0.0, 0.0, 1.0, 1.0]),
        ] {
            let p = nurb.cpt_mut(i, j).unwrap();
            [p.x, p.y, p.z, p.w] = c;
        }
        let strip = BSplineSurface::from_nurb(nurb, false);
        let section = ConicSection::Sweep {
            origin: Vec3::ZERO,
            forms: [
                Vec3::new(-1.0, -1.0, 0.0),
                Vec3::new(1.0, 0.0, 0.0),
                Vec3::new(0.0, 1.0, 0.0),
            ],
            offsets: [1.0, 0.0, 0.0],
            weight: 0.5,
        };
        assert!(!lies_on_conic(&strip, &section).unwrap());
    }

    /// #30695 review: a turn whose radial forms are 2^-600 beside forms of 1, with the weight
    /// 1/2: t = (e rho + 1, 1, 1), so F = -e rho, zero only on the axis, and its gradient is
    /// -e along rho: a patch at rho in [1, 2] lies a whole unit and more off the section. The
    /// radial terms squared underflowed and the patch passed; such a patch is now refused.
    #[test]
    fn a_turn_whose_radial_forms_cannot_be_resolved_is_refused() {
        let e = det::powi(2.0, -600);
        let turn = ConicSection::Turn {
            origin: Vec3::ZERO,
            axis: Vec3::Z,
            forms: [[e, 0.0, 1.0], [0.0, 0.0, 1.0], [0.0, 0.0, 1.0]],
            weight: 0.5,
        };
        let off = bilinear([
            [1.0, 0.0, 0.0],
            [1.0, 0.0, 1.0],
            [2.0, 0.0, 0.0],
            [2.0, 0.0, 1.0],
        ]);
        assert!(!lies_on_conic(&off, &turn).unwrap());
    }

    /// #30695 review: the sweep x, B y, 1 - x - B y with B = 2^-600 and weight 2^-1000, at
    /// (0, 2^-600, 0): t = (0, 2^-1200, 1), F = 2^-2400 and grad F = (-2^-1998, 2^-1799, 0),
    /// so the estimate is 2^-601. The middle affine value rounded to zero in a double, and the
    /// estimate was 0.
    #[test]
    fn a_sweep_s_distance_keeps_an_affine_value_below_the_doubles() {
        let b = det::powi(2.0, -600);
        let sweep = ConicSection::Sweep {
            origin: Vec3::ZERO,
            forms: [
                Vec3::new(1.0, 0.0, 0.0),
                Vec3::new(0.0, b, 0.0),
                Vec3::new(-1.0, -b, 0.0),
            ],
            offsets: [0.0, 0.0, 1.0],
            weight: det::powi(2.0, -1000),
        };
        let d = sweep.distance(Vec3::new(0.0, b, 0.0));
        let want = det::powi(2.0, -601);
        assert!((d / want - 1.0).abs() < 1e-9, "{d:e} against {want:e}");
    }

    /// #30695 review: the sweep A x, B y, 1 - A x - B y with A = 2^1000, B = 2^-100 and weight
    /// 1/2, at (2^-1001, 0, 0): t = (1/2, 0, 1/2), |F| = 1/4, and the X terms of the gradient
    /// cancel, leaving B / 2 along Y: the estimate is 2^99. One exponent for the whole vector
    /// rounded B away before the cancellation, and the estimate was 1/4.
    #[test]
    fn a_sweep_s_distance_keeps_a_small_gradient_component_through_cancellation() {
        let (a, b) = (det::powi(2.0, 1000), det::powi(2.0, -100));
        let sweep = ConicSection::Sweep {
            origin: Vec3::ZERO,
            forms: [
                Vec3::new(a, 0.0, 0.0),
                Vec3::new(0.0, b, 0.0),
                Vec3::new(-a, -b, 0.0),
            ],
            offsets: [0.0, 0.0, 1.0],
            weight: 0.5,
        };
        let d = sweep.distance(Vec3::new(det::powi(2.0, -1001), 0.0, 0.0));
        let want = det::powi(2.0, 99);
        assert!((d / want - 1.0).abs() < 1e-9, "{d:e} against {want:e}");
    }

    /// #30695 review: the turn about Z of weight 1 with forms `[-1/(2D), 1/(4D), 1/4]`,
    /// `[0, -1/(2D), 1/2]`, `[1/(2D), 1/(4D), 1/4]` at D = 2^600, whose equation is
    /// `(rho/D)^2 - z/D`, against a unit-weight patch with x in [2D, 3D], y in [0, D] and
    /// z = 0, where it is 4 to 10. The radial forms squared (2^-1202) underflowed before
    /// `rho^2` (2^1202) took them back, so every coefficient read zero and the patch passed.
    /// The sphere's own octant, the positive control, is still certified
    /// ([`a_conic_check_holds_to_rounding_on_a_sphere_and_with_huge_forms`]).
    #[test]
    fn a_turn_far_out_with_tiny_radial_forms_is_refused_off_its_section() {
        let d = det::powi(2.0, 600);
        let turn = ConicSection::Turn {
            origin: Vec3::ZERO,
            axis: Vec3::Z,
            forms: [
                [-0.5 / d, 0.25 / d, 0.25],
                [0.0, -0.5 / d, 0.5],
                [0.5 / d, 0.25 / d, 0.25],
            ],
            weight: 1.0,
        };
        let off = bilinear([
            [2.0 * d, 0.0, 0.0],
            [3.0 * d, 0.0, 0.0],
            [2.0 * d, d, 0.0],
            [3.0 * d, d, 0.0],
        ]);
        assert!(!lies_on_conic(&off, &turn).unwrap());
    }

    /// #30695 review: the least-weight guard on its own. The strip from (0, 2, z) at weight
    /// d = 1e-170 to (0.4, 0.4, z) at weight 1, against the sweep `(1 - x - y, x, y)` of
    /// weight sqrt(1/2), whose equation `x^2 - 2 (1 - x - y) y` is 0 at (0.4, 0.4) and 4 at
    /// (0, 2). The terms are not small (the coordinates reach 0.4 and W reaches 1), so the
    /// per-term check passes; the coefficient at the light end is about d^2, which rounds
    /// to zero, and the mixed one vanishes with `x = 0` there. Without the guard the strip
    /// passed.
    #[test]
    fn a_net_with_one_end_of_underflowing_weight_is_refused() {
        let d = 1e-170;
        let mut nurb = bilinear([
            [0.0, 2.0, 0.0],
            [0.0, 2.0, 1.0],
            [0.4, 0.4, 0.0],
            [0.4, 0.4, 1.0],
        ])
        .gw_nurb()
        .unwrap()
        .clone();
        for (j, z) in [(0, 0.0), (1, 1.0)] {
            let c = nurb.cpt_mut(0, j).unwrap();
            [c.x, c.y, c.z, c.w] = [0.0, 2.0 * d, z * d, d];
            // the other end at weight 1, marked rational too: a net mixing weights with
            // the non-rational marker is refused before the check runs
            let c = nurb.cpt_mut(1, j).unwrap();
            [c.x, c.y, c.z, c.w] = [0.4, 0.4, z, 1.0];
        }
        let strip = BSplineSurface::from_nurb(nurb, false);
        let section = ConicSection::Sweep {
            origin: Vec3::ZERO,
            forms: [
                Vec3::new(-1.0, -1.0, 0.0),
                Vec3::new(1.0, 0.0, 0.0),
                Vec3::new(0.0, 1.0, 0.0),
            ],
            offsets: [1.0, 0.0, 0.0],
            weight: std::f64::consts::FRAC_1_SQRT_2,
        };
        assert!(!lies_on_conic(&strip, &section).unwrap());
    }

    /// #30695 review: the strip of [`a_net_with_one_end_of_underflowing_weight_is_refused`]
    /// with a light end of weight 1e-20, and of 1e-5, normal doubles whose squares the
    /// least-weight guard lets through. Its coefficients' rounding is set at the heavy end
    /// (about 1e-31 for d = 1e-20), while at the light end the coefficient is `d^2 F` =
    /// 4e-40: the strip, 4 off the section there, passed. A sweep's net whose weights differ
    /// by more than 2^6.5 (their square past 2^13) is now refused.
    #[test]
    fn a_net_whose_weights_differ_by_a_large_ratio_is_refused() {
        for d in [1e-20, 1e-5] {
            let mut nurb = bilinear([
                [0.0, 2.0, 0.0],
                [0.0, 2.0, 1.0],
                [0.4, 0.4, 0.0],
                [0.4, 0.4, 1.0],
            ])
            .gw_nurb()
            .unwrap()
            .clone();
            for (j, z) in [(0, 0.0), (1, 1.0)] {
                let c = nurb.cpt_mut(0, j).unwrap();
                [c.x, c.y, c.z, c.w] = [0.0, 2.0 * d, z * d, d];
                // the other end at weight 1, marked rational too: a net mixing weights with
                // the non-rational marker is refused before the check runs
                let c = nurb.cpt_mut(1, j).unwrap();
                [c.x, c.y, c.z, c.w] = [0.4, 0.4, z, 1.0];
            }
            let strip = BSplineSurface::from_nurb(nurb, false);
            let section = ConicSection::Sweep {
                origin: Vec3::ZERO,
                forms: [
                    Vec3::new(-1.0, -1.0, 0.0),
                    Vec3::new(1.0, 0.0, 0.0),
                    Vec3::new(0.0, 1.0, 0.0),
                ],
                offsets: [1.0, 0.0, 0.0],
                weight: std::f64::consts::FRAC_1_SQRT_2,
            };
            assert!(!lies_on_conic(&strip, &section).unwrap(), "light end {d:e}");
        }
    }

    /// #30695 review: both sides of the weight-ratio cap, on nets that lie on their section.
    /// The weights `(1, w, 1)` of a conic row become `(1/t, w, t)` under a rational
    /// reparametrisation (the same points, the same surface).
    /// - Swept: at t = 8 the ratio is 64 (amplification 4096) and the net is still
    ///   certified; at t = 16 it is 256 (65536) and is refused, though on the section.
    /// - Turned (the sphere's octant, the section reparametrised; a sphere's turn is even in
    ///   rho, so its residual is the quadratic `G`, held to the turn's cap): at t = 2 the net's
    ///   ratio is 5.7 (amplification about 1024) and it is certified; at t = 4 it is 22.6
    ///   and is refused.
    /// - Below the cap, an off-section net is still refused by the residual itself: the strip
    ///   of [`a_net_whose_weights_differ_by_a_large_ratio_is_refused`] with a light end of
    ///   1/64.
    #[test]
    fn the_weight_ratio_cap_keeps_reparametrised_conics_and_refuses_past_it() {
        let w = std::f64::consts::FRAC_1_SQRT_2;
        let net = |points: &[Point3], weights: &[f64], (p, q): (usize, usize)| {
            BSplineSurface::create_canonical(&CanonicalSurfaceData {
                u_degree: p,
                v_degree: q,
                control_points: points,
                form: BSplineSurfaceForm::Unspecified,
                u_multiplicities: &[p + 1, p + 1],
                v_multiplicities: &[q + 1, q + 1],
                u_knots: &[0.0, 1.0],
                v_knots: &[0.0, 1.0],
                knot_type: KnotType::Unspecified,
                weights: Some(weights),
                uv_domain: None,
            })
            .unwrap()
        };
        // the unit quarter x, 1 - x - y, y swept 1 along z, its row weights (1/t, w, t)
        let sweep = ConicSection::Sweep {
            origin: Vec3::ZERO,
            forms: [
                Vec3::new(1.0, 0.0, 0.0),
                Vec3::new(-1.0, -1.0, 0.0),
                Vec3::new(0.0, 1.0, 0.0),
            ],
            offsets: [0.0, 1.0, 0.0],
            weight: w,
        };
        let swept = |t: f64| {
            let mut points = Vec::new();
            let mut weights = Vec::new();
            for &([x, y], ws) in &[([1.0, 0.0], 1.0 / t), ([0.0, 0.0], w), ([0.0, 1.0], t)] {
                for z in [0.0, 1.0] {
                    points.push(Point3::new(x, y, z));
                    weights.push(ws);
                }
            }
            net(&points, &weights, (2, 1))
        };
        assert!(lies_on_conic(&swept(1.0), &sweep).unwrap(), "swept, t = 1");
        assert!(lies_on_conic(&swept(8.0), &sweep).unwrap(), "swept, t = 8");
        assert!(
            !lies_on_conic(&swept(16.0), &sweep).unwrap(),
            "swept, t = 16"
        );
        // the unit sphere's octant, its section reparametrised
        let sphere = ConicSection::Turn {
            origin: Vec3::ZERO,
            axis: Vec3::Z,
            forms: [[0.0, -1.0, 1.0], [1.0, 1.0, -1.0], [-1.0, 0.0, 1.0]],
            weight: w,
        };
        let octant = |t: f64| {
            let quarter = [([1.0, 0.0], 1.0), ([1.0, 1.0], w), ([0.0, 1.0], 1.0)];
            let section = [([1.0, 0.0], 1.0 / t), ([1.0, 1.0], w), ([0.0, 1.0], t)];
            let mut points = Vec::new();
            let mut weights = Vec::new();
            for &([rho, z], ws) in &section {
                for &([cx, cy], wc) in &quarter {
                    points.push(Point3::new(rho * cx, rho * cy, z));
                    weights.push(ws * wc);
                }
            }
            net(&points, &weights, (2, 2))
        };
        assert!(
            lies_on_conic(&octant(2.0), &sphere).unwrap(),
            "octant, t = 2"
        );
        assert!(
            !lies_on_conic(&octant(4.0), &sphere).unwrap(),
            "octant, t = 4"
        );
        // below the cap, off the section: refused by the residual
        let d = 1.0 / 64.0;
        let mut nurb = bilinear([
            [0.0, 2.0, 0.0],
            [0.0, 2.0, 1.0],
            [0.4, 0.4, 0.0],
            [0.4, 0.4, 1.0],
        ])
        .gw_nurb()
        .unwrap()
        .clone();
        for (j, z) in [(0, 0.0), (1, 1.0)] {
            let c = nurb.cpt_mut(0, j).unwrap();
            [c.x, c.y, c.z, c.w] = [0.0, 2.0 * d, z * d, d];
            // the other end at weight 1, marked rational too: a net mixing weights with
            // the non-rational marker is refused before the check runs
            let c = nurb.cpt_mut(1, j).unwrap();
            [c.x, c.y, c.z, c.w] = [0.4, 0.4, z, 1.0];
        }
        let strip = BSplineSurface::from_nurb(nurb, false);
        let section = ConicSection::Sweep {
            origin: Vec3::ZERO,
            forms: [
                Vec3::new(-1.0, -1.0, 0.0),
                Vec3::new(1.0, 0.0, 0.0),
                Vec3::new(0.0, 1.0, 0.0),
            ],
            offsets: [1.0, 0.0, 0.0],
            weight: w,
        };
        assert!(
            !lies_on_conic(&strip, &section).unwrap(),
            "off, light end 1/64"
        );
    }

    /// #30695 review: a unit-weight bilinear strip at x in [2, 3], y = 0, z in [-D/2, D/2] is off
    /// the turn `rho^2 + (z / D)^2 = 1` about Z (its residual is at least 3 at any D). With
    /// rho^2 taken as |x|^2 - along^2, at D = 2^40 the two axial squares' rounding was larger
    /// than the whole radial signal, and the strip was certified. The sphere octant (D = 1, on
    /// the section) stays certified.
    #[test]
    fn a_turn_check_keeps_the_radial_signal_of_a_long_thin_turn() {
        let w = std::f64::consts::FRAC_1_SQRT_2;
        for d in [1.0, det::powi(2.0, 20), det::powi(2.0, 40)] {
            let turn = ConicSection::Turn {
                origin: Vec3::ZERO,
                axis: Vec3::new(0.0, 0.0, 1.0),
                forms: [[0.0, -1.0 / d, 1.0], [1.0, 1.0 / d, -1.0], [-1.0, 0.0, 1.0]],
                weight: w,
            };
            let (lo, hi) = (-d / 2.0, d / 2.0);
            let strip = bilinear([
                [2.0, 0.0, lo],
                [2.0, 0.0, hi],
                [3.0, 0.0, lo],
                [3.0, 0.0, hi],
            ]);
            assert!(
                !lies_on_conic(&strip, &turn).unwrap(),
                "strip off the turn, D = {d:e}"
            );
        }
    }

    /// #30695 review: forms of 1e250 and 1e308 queried at (1e-170, 1e-170, 0). The affine
    /// values are about (1e80, -2e80, 1e80) times `a / 1e250`, and the gradients about `a`:
    /// `F = 2e160`, `|grad F| = 2 sqrt 2 e330` (for 1e250), so the estimate is about 7.07e-171
    /// at either size. One common scale for both took the gradients to 1 and the values to
    /// 1e-170, whose squares underflowed: the estimate was 0.
    #[test]
    fn a_sweep_s_distance_holds_for_a_tiny_query_against_huge_forms() {
        for a in [1e250, 1e308] {
            let sweep = ConicSection::Sweep {
                origin: Vec3::ZERO,
                forms: [
                    Vec3::new(a, 0.0, 0.0),
                    Vec3::new(-a, -a, 0.0),
                    Vec3::new(0.0, a, 0.0),
                ],
                offsets: [0.0, 1.0, 0.0],
                weight: std::f64::consts::FRAC_1_SQRT_2,
            };
            let d = sweep.distance(Vec3::new(1e-170, 1e-170, 0.0));
            assert!(
                d.is_finite() && (d / 7.07e-171 - 1.0).abs() < 1e-2,
                "forms of {a:e}: {d:e}"
            );
        }
    }

    /// #30695 review: the unit sweep at the origin, where the affine values are (0, 1, 0), so
    /// the weight's term adds nothing to `F` or its gradient: the estimate is `1 / (2 sqrt 2)`
    /// at any weight. At weight 1e170 the middle term, divided by `2 w`, was squared to zero.
    #[test]
    fn a_sweep_s_distance_holds_when_only_the_middle_form_is_active_at_a_huge_weight() {
        for weight in [0.5, 1e170, 1e308] {
            let sweep = ConicSection::Sweep {
                origin: Vec3::ZERO,
                forms: [
                    Vec3::new(1.0, 0.0, 0.0),
                    Vec3::new(-1.0, -1.0, 0.0),
                    Vec3::new(0.0, 1.0, 0.0),
                ],
                offsets: [0.0, 1.0, 0.0],
                weight,
            };
            let d = sweep.distance(Vec3::ZERO);
            let want = 1.0 / (2.0 * std::f64::consts::SQRT_2);
            assert!(
                (d - want).abs() < 1e-12,
                "weight {weight:e}: {d} against {want}"
            );
        }
    }

    /// #30695 review: a turn about (1, 1, 0) / sqrt 2 queried at (1.3e308, -1.3e308, 0), on
    /// the plane through the origin square to the axis, so the axial coordinate is 0 and the
    /// radius about 1.84e308. The cross product `v x axis` overflows before its length is
    /// taken, and an overflowed one read as a zero radius gave the pole's estimate, 0. The
    /// estimate scales with the query, so it must be 2^1000 times that of the query scaled
    /// down by 2^1000.
    #[test]
    fn a_turn_s_distance_holds_when_its_cross_product_overflows() {
        let turn = ConicSection::Turn {
            origin: Vec3::ZERO,
            axis: Vec3::new(1.0, 1.0, 0.0) * std::f64::consts::FRAC_1_SQRT_2,
            forms: [[0.0, -1.0, 0.0], [1.0, 1.0, 0.0], [-1.0, 0.0, 1.0]],
            weight: std::f64::consts::FRAC_1_SQRT_2,
        };
        let (big, down) = (1.3e308, det::powi(2.0, -1000));
        let d = turn.distance(Vec3::new(big, -big, 0.0));
        let want = turn.distance(Vec3::new(big * down, -big * down, 0.0)) / down;
        assert!(
            d.is_finite() && want > 0.0 && (d / want - 1.0).abs() < 1e-9,
            "{d:e} against {want:e}"
        );
    }

    /// #30695 review: a bilinear strip at y = 1e-200, x in [5e199, 1e200], z in [0, 1], against
    /// the sweep `x / 1e200`, `1 - x / 1e200 - y / 1e-200`, `y / 1e-200` of weight sqrt(1/2).
    /// The strip is off the conic (its residual runs from about -1 to -2), but the residual
    /// scales the forms by the power of two near the largest, 1e200, and the x coefficient,
    /// 1e-200, became 0: the strip was certified. It is not certified now.
    #[test]
    fn a_conic_check_refuses_forms_that_scaling_would_erase() {
        let section = ConicSection::Sweep {
            origin: Vec3::ZERO,
            forms: [
                Vec3::new(1e-200, 0.0, 0.0),
                Vec3::new(-1e-200, -1e200, 0.0),
                Vec3::new(0.0, 1e200, 0.0),
            ],
            offsets: [0.0, 1.0, 0.0],
            weight: std::f64::consts::FRAC_1_SQRT_2,
        };
        let points = [
            Point3::new(5e199, 1e-200, 0.0),
            Point3::new(5e199, 1e-200, 1.0),
            Point3::new(1e200, 1e-200, 0.0),
            Point3::new(1e200, 1e-200, 1.0),
        ];
        let strip = BSplineSurface::create_canonical(&CanonicalSurfaceData {
            u_degree: 1,
            v_degree: 1,
            control_points: &points,
            form: BSplineSurfaceForm::Unspecified,
            u_multiplicities: &[2, 2],
            v_multiplicities: &[2, 2],
            u_knots: &[0.0, 1.0],
            v_knots: &[0.0, 1.0],
            knot_type: KnotType::Unspecified,
            weights: None,
            uv_domain: None,
        })
        .unwrap();
        assert!(
            !lies_on_conic(&strip, &section).unwrap(),
            "a strip off the conic"
        );
    }

    /// #30695 review: forms of 1e308 overflow `f1 . v` itself at (1, 1, 0), before
    /// `first_order` can scale, and the estimate was infinite. With the forms and the query
    /// scaled first it is about sqrt(1/2) again, as at forms of 1e70.
    #[test]
    fn a_sweep_s_distance_holds_when_its_affine_values_overflow() {
        let a = 1e308;
        let sweep = ConicSection::Sweep {
            origin: Vec3::ZERO,
            forms: [
                Vec3::new(a, 0.0, 0.0),
                Vec3::new(-a, -a, 0.0),
                Vec3::new(0.0, a, 0.0),
            ],
            offsets: [0.0, 1.0, 0.0],
            weight: std::f64::consts::FRAC_1_SQRT_2,
        };
        let d = sweep.distance(Vec3::new(1.0, 1.0, 0.0));
        assert!(
            d.is_finite() && (d - std::f64::consts::FRAC_1_SQRT_2).abs() < 1e-6,
            "{d}"
        );
    }

    /// #30695 review: the unit sphere's turn with its radial and axial coefficients divided
    /// by 2^1022, queried at (1.3e308, 1.3e308, 0): the radius, about 1.84e308, passes
    /// `f64::MAX`, and both branches were infinite. The estimate scales with the query, so it
    /// must be 2^1000 times that of the same section and query both scaled down by 2^1000.
    #[test]
    fn a_turn_s_distance_holds_when_its_radius_overflows() {
        let turn = |scale: f64| ConicSection::Turn {
            origin: Vec3::ZERO,
            axis: Vec3::Z,
            forms: [
                [0.0, -1.0 / scale, 1.0],
                [1.0 / scale, 1.0 / scale, -1.0],
                [-1.0 / scale, 0.0, 1.0],
            ],
            weight: std::f64::consts::FRAC_1_SQRT_2,
        };
        let (big, down) = (1.3e308, det::powi(2.0, -1000));
        let d = turn(det::powi(2.0, 1022)).distance(Vec3::new(big, big, 0.0));
        let want = turn(det::powi(2.0, 22)).distance(Vec3::new(big * down, big * down, 0.0)) / down;
        assert!(
            d.is_finite() && want.is_finite() && (d / want - 1.0).abs() < 1e-9,
            "{d:e} against {want:e}"
        );
    }

    /// #30695 review: a turn about (1, 1, 0) / sqrt 2 of the meridian triangle (6, 0),
    /// (4, 0), (4, sqrt 2 D) with weight sqrt(1/2), queried at (D, D, 4): its last foot, at
    /// radius 4 and height sqrt 2 D. At D = 2^53 the radius as the length of `v - axis z` took
    /// the axial rounding, (-2, -2, 4), and the estimate was about 1.27; as the length of
    /// `v x axis` it is 4, and the estimate 0 to rounding.
    #[test]
    fn a_turn_s_distance_takes_its_radius_without_the_axial_rounding() {
        let d = det::powi(2.0, 53);
        let turn = ConicSection::Turn {
            origin: Vec3::ZERO,
            axis: Vec3::new(1.0, 1.0, 0.0) * std::f64::consts::FRAC_1_SQRT_2,
            forms: barycentric([6.0, 0.0], [4.0, 0.0], [4.0, std::f64::consts::SQRT_2 * d]),
            weight: std::f64::consts::FRAC_1_SQRT_2,
        };
        let e = turn.distance(Vec3::new(d, d, 4.0));
        assert!(e < 1e-6, "{e}");
    }

    /// #30695 review: the quarter conic `x / D`, `1 - x / D - y`, `y` of weight sqrt(1/2) at
    /// D = 1e200. A unit-weight patch at y = 1 with x in [D / 2, D] is off it (coefficients
    /// about -1 to -0.75 at D = 1), but a scale taken from the coordinates alone shrank the
    /// terms to 1e-200 and their products to zero, so it passed. The section's own sweep at
    /// that size, from (D, 0) through the corner (0, 0) to (0, 1), still lies on it.
    #[test]
    fn a_conic_check_scales_by_its_terms_not_its_coordinates() {
        let (big, w) = (1e200, std::f64::consts::FRAC_1_SQRT_2);
        let section = ConicSection::Sweep {
            origin: Vec3::ZERO,
            forms: [
                Vec3::new(1.0 / big, 0.0, 0.0),
                Vec3::new(-1.0 / big, -1.0, 0.0),
                Vec3::new(0.0, 1.0, 0.0),
            ],
            offsets: [0.0, 1.0, 0.0],
            weight: w,
        };
        let off = bilinear([
            [big / 2.0, 1.0, 0.0],
            [big, 1.0, 0.0],
            [big / 2.0, 1.0, 1.0],
            [big, 1.0, 1.0],
        ]);
        assert!(
            !lies_on_conic(&off, &section).unwrap(),
            "a patch off the conic at 1e200"
        );
        let mut points = Vec::new();
        let mut weights = Vec::new();
        for &([x, y], ws) in &[([big, 0.0], 1.0), ([0.0, 0.0], w), ([0.0, 1.0], 1.0)] {
            for z in [0.0, 0.5, 1.0] {
                points.push(Point3::new(x, y, z));
                weights.push(ws);
            }
        }
        let net = BSplineSurface::create_canonical(&CanonicalSurfaceData {
            u_degree: 2,
            v_degree: 2,
            control_points: &points,
            form: BSplineSurfaceForm::Unspecified,
            u_multiplicities: &[3, 3],
            v_multiplicities: &[3, 3],
            u_knots: &[0.0, 1.0],
            v_knots: &[0.0, 1.0],
            knot_type: KnotType::Unspecified,
            weights: Some(&weights),
            uv_domain: None,
        })
        .unwrap();
        assert!(
            lies_on_conic(&net, &section).unwrap(),
            "the section's own sweep at 1e200"
        );
    }

    /// #30695 review: the unit sphere's turn moved D = 2^30 along its axis (forms
    /// `[0, -1, D + 1]`, `[1, 1, -D - 1]`, `[-1, 0, 1]`). A unit-weight patch at z = D with x
    /// in [2, 3] is at least one unit off the sphere, but checked from the turn's origin its
    /// terms of size D^2 hid that in their rounding, and it passed. Checked from the point of
    /// the axis level with the patch it is refused, and the sphere's octant moved by D still
    /// lies on it.
    #[test]
    fn a_turn_far_along_its_axis_is_checked_level_with_the_patch() {
        let (d, w) = (det::powi(2.0, 30), std::f64::consts::FRAC_1_SQRT_2);
        let sphere = ConicSection::Turn {
            origin: Vec3::ZERO,
            axis: Vec3::Z,
            forms: [[0.0, -1.0, d + 1.0], [1.0, 1.0, -d - 1.0], [-1.0, 0.0, 1.0]],
            weight: w,
        };
        let off = bilinear([[2.0, 0.0, d], [3.0, 0.0, d], [2.0, 1.0, d], [3.0, 1.0, d]]);
        assert!(
            !lies_on_conic(&off, &sphere).unwrap(),
            "a patch off the moved sphere"
        );
        let quarter = [([1.0, 0.0], 1.0), ([1.0, 1.0], w), ([0.0, 1.0], 1.0)];
        let mut points = Vec::new();
        let mut weights = Vec::new();
        for &([rho, z], ws) in &quarter {
            for &([cx, cy], wc) in &quarter {
                points.push(Point3::new(rho * cx, rho * cy, z + d));
                weights.push(ws * wc);
            }
        }
        let octant = BSplineSurface::create_canonical(&CanonicalSurfaceData {
            u_degree: 2,
            v_degree: 2,
            control_points: &points,
            form: BSplineSurfaceForm::Unspecified,
            u_multiplicities: &[3, 3],
            v_multiplicities: &[3, 3],
            u_knots: &[0.0, 1.0],
            v_knots: &[0.0, 1.0],
            knot_type: KnotType::Unspecified,
            weights: Some(&weights),
            uv_domain: None,
        })
        .unwrap();
        assert!(
            lies_on_conic(&octant, &sphere).unwrap(),
            "the sphere's octant moved by D"
        );
    }

    /// #30689 review: the quarter conic `x`, `1 - x - y`, `y` of weight `w = sqrt(1/2)`
    /// swept along Z, whose forms do not use Z. Against a section of weight `1.01 w` its
    /// largest residual coefficient is about 0.0067, refused at length 5 and, now that Z's
    /// extent no longer enters the rounding, at length 1e6 too, where the shared extent took
    /// the tolerance to about 0.057. The section of the sweep's own weight still holds at
    /// both lengths.
    #[test]
    fn a_long_sweep_does_not_widen_the_conic_check() {
        let w = std::f64::consts::FRAC_1_SQRT_2;
        let section = |weight: f64| ConicSection::Sweep {
            origin: Vec3::ZERO,
            forms: [
                Vec3::new(1.0, 0.0, 0.0),
                Vec3::new(-1.0, -1.0, 0.0),
                Vec3::new(0.0, 1.0, 0.0),
            ],
            offsets: [0.0, 1.0, 0.0],
            weight,
        };
        for length in [5.0, 1e6] {
            let mut points = Vec::new();
            let mut weights = Vec::new();
            for ([x, y], wc) in [([1.0, 0.0], 1.0), ([0.0, 0.0], w), ([0.0, 1.0], 1.0)] {
                for z in [0.0, length] {
                    points.push(Point3::new(x, y, z));
                    weights.push(wc);
                }
            }
            let swept = BSplineSurface::create_canonical(&CanonicalSurfaceData {
                u_degree: 2,
                v_degree: 1,
                control_points: &points,
                form: BSplineSurfaceForm::Unspecified,
                u_multiplicities: &[3, 3],
                v_multiplicities: &[2, 2],
                u_knots: &[0.0, 1.0],
                v_knots: &[0.0, 1.0],
                knot_type: KnotType::Unspecified,
                weights: Some(&weights),
                uv_domain: None,
            })
            .unwrap();
            assert!(
                lies_on_conic(&swept, &section(w)).unwrap(),
                "its own section, length {length:e}"
            );
            assert!(
                !lies_on_conic(&swept, &section(1.01 * w)).unwrap(),
                "weight 1.01 w, length {length:e}"
            );
        }
    }

    /// [`off_surface_bound`] of a plane patch a known distance off a plane: the bilinear
    /// patch at x = 2 (y, z from 0 to 1) lies 0.5 from the plane x = 1.5, and its equation
    /// is linear in the homogeneous coordinates (weights 1), so the bound is 0.5 within a
    /// few roundings (PROVEN: never below the true distance), and on the plane x = 2 only
    /// the counted rounding (the slack `2 γ₄₈ · 4 · 2 ≈ 8.5e-14`, `4 = |H|∞ + |O|∞ W`, plus
    /// the coefficients' `τ = γ₃₂ · 4 ≈ 1.4e-14`, under 2e-13). Not a number in a control
    /// point or in the equation has no bound. Cut from a net a million times larger, the
    /// same patch carries that net's rounding: at least `2 γ₄₈ · 2e6 · 2 ≈ 4.3e-8`.
    #[test]
    fn a_plane_patch_off_a_plane_is_bounded_by_its_distance() {
        let patch = BSplineSurface::create_canonical(&CanonicalSurfaceData {
            u_degree: 1,
            v_degree: 1,
            control_points: &[
                Point3::new(2.0, 0.0, 0.0),
                Point3::new(2.0, 1.0, 0.0),
                Point3::new(2.0, 0.0, 1.0),
                Point3::new(2.0, 1.0, 1.0),
            ],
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
        let plane = |x: f64| Implicit::Plane {
            origin: Vec3::new(x, 0.0, 0.0),
            normal: Vec3::X,
        };
        let off = off_surface_bound(&patch, &plane(1.5), &patch)
            .unwrap()
            .unwrap();
        assert!((0.5..=0.5 * (1.0 + 1e-12)).contains(&off), "{off:e}");
        let on = off_surface_bound(&patch, &plane(2.0), &patch)
            .unwrap()
            .unwrap();
        assert!((0.0..=2e-13).contains(&on), "{on:e}");
        let large = BSplineSurface::create_canonical(&CanonicalSurfaceData {
            u_degree: 1,
            v_degree: 1,
            control_points: &[
                Point3::new(2e6, 0.0, 0.0),
                Point3::new(2e6, 1.0, 0.0),
                Point3::new(2e6, 0.0, 1.0),
                Point3::new(2e6, 1.0, 1.0),
            ],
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
        let from_large = off_surface_bound(&patch, &plane(2.0), &large)
            .unwrap()
            .unwrap();
        assert!(from_large >= 2.0 * gamma(48) * 2e6 * 2.0, "{from_large:e}");
        // (not a number in the equation, or in a control point)
        let nan_plane = Implicit::Plane {
            origin: Vec3::new(f64::NAN, 0.0, 0.0),
            normal: Vec3::X,
        };
        assert_eq!(off_surface_bound(&patch, &nan_plane, &patch).unwrap(), None);
        assert_eq!(
            off_surface_bound(&patch, &cone(1.0, f64::NAN), &patch).unwrap(),
            None
        );
        let nan_patch = BSplineSurface::create_canonical(&CanonicalSurfaceData {
            u_degree: 1,
            v_degree: 1,
            control_points: &[
                Point3::new(2.0, 0.0, 0.0),
                Point3::new(f64::NAN, 1.0, 0.0),
                Point3::new(2.0, 0.0, 1.0),
                Point3::new(2.0, 1.0, 1.0),
            ],
            form: BSplineSurfaceForm::Unspecified,
            u_multiplicities: &[2, 2],
            v_multiplicities: &[2, 2],
            u_knots: &[0.0, 1.0],
            v_knots: &[0.0, 1.0],
            knot_type: KnotType::Unspecified,
            weights: Some(&[1.0; 4]),
            uv_domain: None,
        });
        // (a patch so small that its coefficients' rounding `τ` is below
        // `MIN_POSITIVE / ε`, where underflow is outside the `γ` model: no bound)
        let tiny = BSplineSurface::create_canonical(&CanonicalSurfaceData {
            u_degree: 1,
            v_degree: 1,
            control_points: &[
                Point3::new(2e-300, 0.0, 0.0),
                Point3::new(2e-300, 1e-300, 0.0),
                Point3::new(2e-300, 0.0, 1e-300),
                Point3::new(2e-300, 1e-300, 1e-300),
            ],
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
        let tiny_plane = Implicit::Plane {
            origin: Vec3::new(1.5e-300, 0.0, 0.0),
            normal: Vec3::X,
        };
        assert_eq!(off_surface_bound(&tiny, &tiny_plane, &tiny).unwrap(), None);
        // (not a number in one coordinate of a source point outside the patch, the others
        // finite: `max` would hide it, and the source's size would not be a number)
        let mut source = patch.gw_nurb().unwrap().clone();
        source.cpt_mut(0, 1).unwrap().x = f64::NAN;
        let source = BSplineSurface::from_nurb(source, true);
        assert_eq!(
            off_surface_bound(&patch, &plane(1.5), &source).unwrap(),
            None
        );
        // (a surface that cannot be made from it is refused earlier, as well)
        if let Ok(nan_patch) = nan_patch {
            assert_eq!(
                off_surface_bound(&nan_patch, &plane(2.0), &nan_patch).unwrap_or(None),
                None
            );
        }
    }

    /// [`off_surface_bound`] of a cylinder r 50, z 0 to 100, as the kernel stores it (a
    /// rational form, exact in exact arithmetic): within roundings of 0 against its own
    /// equation, and against the cylinders r 50 ∓ 1e-3 about the same axis, which every
    /// point of it lies exactly 1e-3 from, at least 1e-3 (PROVEN: never below the true
    /// distance) and at most 5e-3: `|ρ² − ρ_P²| / ρ_P` is `(ρ + ρ_P) / ρ_P ≈ 2` times the
    /// distance, and the rational form's weights 1 and √2/2 give coefficients up to `W₀⁻² =
    /// 2` times the values (ARGUED, so about 4e-3).
    #[test]
    fn a_cylinder_is_bounded_by_its_distance_from_a_coaxial_cylinder() {
        let k = Kernel::default();
        let s = Surface::from(ap::create_cylinder_surface(&k, Point3::ZERO, 50.0, 100.0).unwrap());
        let (form, own) = form_and_equation(&k, &s);
        let on = off_surface_bound(&form, &own, &form).unwrap().unwrap();
        assert!((0.0..=1e-9).contains(&on), "{on:e}");
        for r in [50.0 - 1e-3, 50.0 + 1e-3] {
            let off = off_surface_bound(&form, &cone(r, 0.0), &form)
                .unwrap()
                .unwrap();
            assert!((1e-3..=5e-3).contains(&off), "{r} {off:e}");
        }
    }

    /// [`off_surface_bound`] of a frustum r 50 at z 0 to r 30 at z 100 as the kernel
    /// stores it: within roundings of 0 against its own equation; against the cone of the
    /// same axis and angle shifted out by 1e-3 in radius (every point of the frustum is
    /// 1e-3 · cos(semi-angle) from it), at least that distance (PROVEN) and at most eight
    /// times it: `|ρ² − ρ_P²|` is up to `(50 + 50)` times the radial offset and is divided
    /// by the least radius 30, the weights give up to 2 more, and the radial offset is
    /// `√(1 + t²)` times the distance (ARGUED, so about 6.8; MEASURED 6.80). A sphere's
    /// equation has no bound (`None`).
    #[test]
    fn a_cone_is_bounded_by_its_distance_from_a_shifted_cone() {
        let k = Kernel::default();
        let s =
            Surface::from(ap::create_cone_surface(&k, Point3::ZERO, 50.0, 30.0, 100.0).unwrap());
        let (form, own) = form_and_equation(&k, &s);
        let on = off_surface_bound(&form, &own, &form).unwrap().unwrap();
        assert!((0.0..=1e-9).contains(&on), "{on:e}");
        let Implicit::Cone {
            origin,
            axis,
            radius,
            tan_angle,
        } = own
        else {
            panic!("{own:?}");
        };
        let shifted = Implicit::Cone {
            origin,
            axis,
            radius: radius + 1e-3,
            tan_angle,
        };
        let d = 1e-3 / (1.0 + tan_angle * tan_angle).sqrt();
        let off = off_surface_bound(&form, &shifted, &form).unwrap().unwrap();
        assert!(d <= off && off <= 8.0 * d, "{d:e} {off:e}");
        let sphere = Implicit::Sphere {
            centre: Vec3::ZERO,
            radius: 50.0,
        };
        assert_eq!(off_surface_bound(&form, &sphere, &form).unwrap(), None);
    }

    /// solidcore#3472: [`cone_radius_floor`] of the frustum r 50 at z 0 to r 30 at z 100
    /// against its own equation is its least radius 30, less only its roundings (PROVEN:
    /// at most 30, the floor encloses it). Cut at half the generator's span (`net_cut`),
    /// each half's floor is its own least radius, 40 below and 30 above (whichever end the
    /// generator starts at), the 40 less what the cut reaches past the half: `net_cut` cuts
    /// a box widened by `2e-8 (1 + |bound|)` past the extraction's snapping (MEASURED
    /// 39.9999998). Against the same cone narrowed by 40 (radii 10 to −10) the
    /// frustum runs through the apex onto the other nappe, and the floor is negative,
    /// about −10. A sphere's equation is not a cone (`None`).
    #[test]
    fn a_cone_radius_floor_is_the_least_radius_over_the_net() {
        use crate::boolean::topology_intersector::curved_strip::net_cut;
        let k = Kernel::default();
        let s =
            Surface::from(ap::create_cone_surface(&k, Point3::ZERO, 50.0, 30.0, 100.0).unwrap());
        let (form, own) = form_and_equation(&k, &s);
        let near = |got: f64, want: f64| want - 1e-9 <= got && got <= want;
        let whole = cone_radius_floor(&form, &own, &form).unwrap().unwrap();
        assert!(near(whole, 30.0), "{whole}");
        // the generator runs along v unless the parameters are swapped: cut its span in two
        // and find the halves' floors 40 and 30 in some order
        let dom = form.natural_uv_domain();
        let halves = [(0.0, 0.5), (0.5, 1.0)].map(|(a, b)| {
            [
                Extent2d::from_bounds(
                    dom.min().x,
                    dom.v_interval().evaluate(a),
                    dom.max().x,
                    dom.v_interval().evaluate(b),
                ),
                Extent2d::from_bounds(
                    dom.u_interval().evaluate(a),
                    dom.min().y,
                    dom.u_interval().evaluate(b),
                    dom.max().y,
                ),
            ]
        });
        let floors = |i: usize| {
            let mut got = halves.map(|h| {
                let cut = BSplineSurface::from_nurb(net_cut(&form, &h[i]).unwrap(), true);
                cone_radius_floor(&cut, &own, &form).unwrap().unwrap()
            });
            got.sort_by(f64::total_cmp);
            got
        };
        let [low, high] = [floors(0), floors(1)]
            .into_iter()
            .find(|f| f[1] > 35.0)
            .unwrap();
        // (the cut half reaches past the middle by the widening, where the radius is lower)
        let past = |got: f64, want: f64| want - 1e-6 <= got && got <= want;
        assert!(near(low, 30.0) && past(high, 40.0), "{low} {high}");
        let Implicit::Cone {
            origin,
            axis,
            radius,
            tan_angle,
        } = own
        else {
            panic!("{own:?}");
        };
        let narrowed = Implicit::Cone {
            origin,
            axis,
            radius: radius - 40.0,
            tan_angle,
        };
        let through = cone_radius_floor(&form, &narrowed, &form).unwrap().unwrap();
        assert!(near(through, -10.0), "{through}");
        let sphere = Implicit::Sphere {
            centre: Vec3::ZERO,
            radius: 50.0,
        };
        assert_eq!(cone_radius_floor(&form, &sphere, &form).unwrap(), None);
    }

    /// A homogeneous point and the length of the longest chain of
    /// [`CPoint::combine2`](crate::nurbs::math::CPoint::combine2) levels behind it.
    type Tracked = (crate::nurbs::math::CPoint, usize);

    fn mix(a: f64, x: Tracked, b: f64, y: Tracked) -> Tracked {
        (
            crate::nurbs::math::CPoint::combine2(a, x.0, b, y.0),
            x.1.max(y.1) + 1,
        )
    }

    /// One column (or row) of `extract_patch` over `[a, b]`, its loops as written there
    /// (`a`, `b` inside the domain and off the knots, so nothing snaps).
    fn extract_line(pts: &[Tracked], p: usize, u: &[f64], a: f64, b: f64) -> Vec<Tracked> {
        use crate::nurbs::knots::{KnotVector, Side};
        let kv = KnotVector::from_slice(u).unwrap();
        let (span_l, mul) = kv.find_span_and_mult(p, a, Side::Left).unwrap();
        let (span_r, mur) = kv.find_span_and_mult(p, b, Side::Left).unwrap();
        let (p, span_l, mul, span_r, mur) = (
            p as isize,
            span_l as isize,
            mul as isize,
            span_r as isize,
            mur as isize,
        );
        let at = |i: isize| u[i as usize];
        let (is, ie) = (span_l - p, span_r - mur);
        let n = ie - is;
        let mut aw: Vec<Tracked> = pts[is as usize..=ie as usize].to_vec();
        let ll = span_l - p;
        for i in 1..=p - mul {
            for j in 0..=p - i - mul {
                let left = at(ll + i + j);
                let alf = (a - left) / (at(span_l + j + 1) - left);
                let (j, oma) = (j as usize, 1.0 - alf);
                aw[j] = mix(alf, aw[j + 1], oma, aw[j]);
            }
        }
        let (lr, lk) = (span_r - p, n - p + mur);
        for i in 1..=p - mur {
            let mut j = p - i - mur;
            while j >= 0 {
                let k = (lk + i + j) as usize;
                let left = at(lr + i + j).max(a);
                let alf = (b - left) / (at(span_r + j + 1) - left);
                aw[k] = mix(alf, aw[k], 1.0 - alf, aw[k - 1]);
                j -= 1;
            }
        }
        aw
    }

    /// One column (or row) of [`decompose_to_bez`], its loops as written there: the
    /// Bézier segments.
    fn decompose_line(pts: &[Tracked], p: usize, u: &[f64]) -> Vec<Vec<Tracked>> {
        let r = u.len() - 1;
        let mut bw: Vec<Tracked> = pts[..=p].to_vec();
        let mut nbw = bw.clone();
        let (mut al, mut om) = (vec![0.0; p], vec![0.0; p]);
        let (mut isu, mut ieu) = (p, p + 1);
        let mut out = Vec::new();
        while ieu < r {
            let i0 = ieu;
            while ieu < r && u[ieu] == u[ieu + 1] {
                ieu += 1;
            }
            let mlu = ieu - i0 + 1;
            // (the last strip ends at the clamped end, `mlu = p + 1`: no insertion, and
            // nothing is saved)
            let ru = p.saturating_sub(mlu);
            if mlu < p {
                let num = u[ieu] - u[isu];
                for i in (mlu + 1..=p).rev() {
                    let x = num / (u[isu + i] - u[isu]);
                    al[i - mlu - 1] = x;
                    om[i - mlu - 1] = 1.0 - x;
                }
                for i in 1..=ru {
                    let su = mlu + i;
                    for j in (su..=p).rev() {
                        bw[j] = mix(al[j - su], bw[j], om[j - su], bw[j - 1]);
                    }
                    if ieu < r {
                        nbw[ru - i] = bw[p];
                    }
                }
            }
            out.push(bw.clone());
            if ieu < r {
                for i in ru..=p {
                    nbw[i] = pts[ieu - p + i];
                }
            }
            isu = ieu;
            ieu += 1;
            core::mem::swap(&mut bw, &mut nbw);
        }
        out
    }

    /// The deepest chain over the Bézier patches of `net` (rows u, columns v), decomposed
    /// as [`decompose_to_bez`] does, each point checked bit-equal to `real`'s.
    fn deepest(
        net: &[Vec<Tracked>],
        p: usize,
        q: usize,
        u: &[f64],
        v: &[f64],
        real: &[Vec<crate::nurbs::srf_basic::Surface>],
    ) -> usize {
        let cols: Vec<Vec<Vec<Tracked>>> = (0..net[0].len())
            .map(|l| {
                let col: Vec<Tracked> = net.iter().map(|row| row[l]).collect();
                decompose_line(&col, p, u)
            })
            .collect();
        let mut depth = 0;
        for (iu, real_row) in real.iter().enumerate() {
            assert_eq!(cols[0].len(), real.len());
            for k in 0..=p {
                let row: Vec<Tracked> = cols.iter().map(|c| c[iu][k]).collect();
                let segs = decompose_line(&row, q, v);
                assert_eq!(segs.len(), real_row.len());
                for (seg, patch) in segs.iter().zip(real_row) {
                    let got: Vec<_> = patch.rows().nth(k).unwrap().to_vec();
                    let want: Vec<_> = seg.iter().map(|t| t.0).collect();
                    assert_eq!(got, want, "p {p} q {q} strip {iu} row {k}");
                    depth = seg.iter().fold(depth, |d, t| d.max(t.1));
                }
            }
        }
        depth
    }

    /// B7 of #18612's review: [`off_surface_bound`]'s `γ` covers the longest chain of
    /// knot-insertion levels its patches carry. For degrees 1 to 10 in u and v, on
    /// nets with simple interior knots (where the decomposition's chains through saved
    /// points are longest, `p (p − 1) / 2`) and with knots of mixed multiplicity, the
    /// loops of `extract_patch` and [`decompose_to_bez`] run on tracked points (bit-equal
    /// to the real ones), from the net itself (`form` as its own `source`) and from every
    /// patch cut from inside one span to inside the same or a later one. The deepest chain
    /// `L` must be within [`insertion_levels`] and `γ`'s index at least `8 L + 9` (eight
    /// roundings a level, one for the size's feedback, eight for the coefficients'
    /// scale). MEASURED: simple knots give the decomposition alone exactly
    /// `p (p − 1) / 2 + q (q − 1) / 2`, the cut patches 4 levels at `(1, 1)` (the count's
    /// 4), 41 at `(9, 1)` and 96 at `(10, 10)` (counted 130). The count before r4,
    /// `32 (p + q) + 8` from `L ≤ 4 (p + q) − 4`, fails it from `(1, 9)` and `(9, 1)`.
    #[test]
    fn the_rounding_count_covers_the_insertion_chains() {
        use crate::nurbs::math::CPoint;
        use crate::nurbs::srf_basic::Surface as Net;
        use crate::nurbs::srf_tool::p1::extract_patch;
        // clamped knots on [0, spans] with interior multiplicities `mults`
        let knots = |p: usize, mults: &[usize]| {
            let mut u = vec![0.0; p + 1];
            for (i, &m) in mults.iter().enumerate() {
                let t = (i + 1) as f64 + 0.13 * ((i * 7) % 5) as f64;
                u.extend(std::iter::repeat_n(t, m.min(p)));
            }
            let end = (mults.len() + 1) as f64 + 0.5;
            u.extend(std::iter::repeat_n(end, p + 1));
            u
        };
        let mut worst = 0;
        for p in 1..=10_usize {
            for q in 1..=10_usize {
                let simple = |d: usize| vec![1; d + 2];
                let mixed = |d: usize| (0..d + 3).map(|i| [1, 2, 1, 3][i % 4]).collect::<Vec<_>>();
                for (mu, mv) in [(simple(p), simple(q)), (mixed(p), mixed(q))] {
                    let (u, v) = (knots(p, &mu), knots(q, &mv));
                    let (rows, cols) = (u.len() - p - 1, v.len() - q - 1);
                    let net: Vec<Vec<CPoint>> = (0..rows)
                        .map(|i| {
                            (0..cols)
                                .map(|j| {
                                    let (x, y) = (i as f64, j as f64);
                                    let w = 1.0 + 0.25 * det::sin(1.3 * x + 0.7 * y).abs();
                                    CPoint::new(
                                        w * (x + 0.1 * det::sin(y)),
                                        w * (y + 0.1 * det::cos(x)),
                                        w * det::sin(0.3 * x * y),
                                        w,
                                    )
                                })
                                .collect()
                        })
                        .collect();
                    let tracked: Vec<Vec<Tracked>> = net
                        .iter()
                        .map(|row| row.iter().map(|&c| (c, 0)).collect())
                        .collect();
                    let source = Net::new(net, p, q, u.clone(), v.clone()).unwrap();
                    // the net decomposed as it is
                    let own = deepest(&tracked, p, q, &u, &v, &decompose_to_bez(&source).unwrap());
                    // patches cut from it, each from inside a span to inside a later one
                    // (or the same), the same choice in u and v: the extraction's chains
                    // feed the decomposition's
                    let spans = |k: &[f64], d: usize| -> Vec<usize> {
                        (d..k.len() - d - 1).filter(|&i| k[i] < k[i + 1]).collect()
                    };
                    let (su, sv) = (spans(&u, p), spans(&v, q));
                    let inside = |k: &[f64], i: usize, f: f64| k[i] + f * (k[i + 1] - k[i]);
                    let mut from_cut = 0;
                    for a in 0..su.len().max(sv.len()) {
                        for b in a..su.len().max(sv.len()) {
                            let pick = |s: &[usize], i: usize| s[i.min(s.len() - 1)];
                            let (ul, ur) = (
                                inside(&u, pick(&su, a), 0.37),
                                inside(&u, pick(&su, b), 0.61),
                            );
                            let (vl, vr) = (
                                inside(&v, pick(&sv, a), 0.41),
                                inside(&v, pick(&sv, b), 0.58),
                            );
                            let rect = crate::nurbs::geom::Rectangle {
                                ul,
                                ur,
                                vb: vl,
                                vt: vr,
                            };
                            let cut = extract_patch(&source, rect).unwrap();
                            let (_, _, cr, cs) = cut.array_sizes();
                            let aw: Vec<Vec<Tracked>> = (0..cols)
                                .map(|l| {
                                    let col: Vec<Tracked> =
                                        tracked.iter().map(|row| row[l]).collect();
                                    extract_line(&col, p, &u, ul, ur)
                                })
                                .collect();
                            let cut_net: Vec<Vec<Tracked>> = (0..aw[0].len())
                                .map(|i| {
                                    let row: Vec<Tracked> = aw.iter().map(|c| c[i]).collect();
                                    extract_line(&row, q, &v, vl, vr)
                                })
                                .collect();
                            let real: Vec<Vec<CPoint>> =
                                cut.rows().map(<[CPoint]>::to_vec).collect();
                            let mirror: Vec<Vec<CPoint>> = cut_net
                                .iter()
                                .map(|row| row.iter().map(|t| t.0).collect())
                                .collect();
                            assert_eq!(real, mirror, "p {p} q {q} box {a} {b}: the extraction");
                            from_cut = from_cut.max(deepest(
                                &cut_net,
                                p,
                                q,
                                &cut.u_knots()[..=cr],
                                &cut.v_knots()[..=cs],
                                &decompose_to_bez(&cut).unwrap(),
                            ));
                        }
                    }
                    let chain = own.max(from_cut);
                    worst = worst.max(chain);
                    assert!(
                        chain <= insertion_levels(p, q),
                        "p {p} q {q}: {chain} levels, {} counted",
                        insertion_levels(p, q)
                    );
                    assert!(
                        rounding_index(p, q) >= 8 * chain + 9,
                        "p {p} q {q}: γ index {} below 8 · {chain} + 9",
                        rounding_index(p, q)
                    );
                    // (simple knots: the decomposition alone reaches its count)
                    if mu.iter().all(|&m| m == 1) && mv.iter().all(|&m| m == 1) {
                        assert_eq!(own, p * (p - 1) / 2 + q * (q - 1) / 2, "p {p} q {q}");
                    }
                }
            }
        }
        assert_eq!(worst, 96, "the deepest chain, at (10, 10)");
    }

    /// A drafted cylinder whose cone support starts the face at a different meridian.
    #[test]
    fn offset_seam_keeps_the_drafted_cone_sweep_and_step_points() {
        let k = Kernel::default();
        let placement = Axis2Placement::IDENTITY;
        let radius = 5.0_f64;
        let height = 8.0_f64;
        let angle_deg = -1.0_f64;
        let slope = det::tan(angle_deg.to_radians());
        let support = AnalyticSupport::Cone {
            placement,
            base_radius: radius,
            semi_angle_deg: angle_deg,
        };

        for (start, span, expected_min, expected_max) in [
            (0.0_f64, 270.0, 0.0, 270.0),
            (90.0, 270.0, 90.0, 360.0),
            (90.0, 315.0, -270.0, 45.0),
        ] {
            let (x, y) = if start == 0.0 {
                (placement.x_axis(), placement.y_axis())
            } else {
                (placement.y_axis(), -placement.x_axis())
            };
            let mut cylinder = Cone::new_cylinder_bounded(
                placement.origin(),
                x,
                y,
                radius,
                0.0,
                span,
                height,
                false,
                false,
                false,
            );
            cylinder.make_nurb(&k).unwrap();
            let drafted = cylinder.lean_cylinder(&k, slope, 0.0).unwrap();
            let form = drafted.rev.base().copy();
            let (raw_min, raw_max) = sweep_about(&placement, drafted.rev.swap_uv, &form)
                .unwrap()
                .expect("recover cone meridians");
            assert!((raw_min - start).abs() < 1e-8);
            assert!((raw_max - (start + span)).abs() < 1e-8);
            let placed = support.place_on(&k, &form).expect("place drafted cone");
            assert_eq!(AnalyticSupport::of(&placed), Some(support));
            let SurfaceKind::Cone(cone) = placed.kind() else {
                panic!("expected analytic cone");
            };
            let angles = cone.rev.anal_uv_domain;
            assert!(
                (angles.u_min() - expected_min).abs() < 1e-8
                    && (angles.u_max() - expected_max).abs() < 1e-8,
                "CONE DOMAIN: {start} + {span} returned {angles:?}"
            );
            let domain = form.natural_uv_domain();
            for u in [0.1, 0.3, 0.6, 0.9] {
                for v in [0.2, 0.7] {
                    let uv = domain.evaluate(u, v);
                    let step = placed.convert_uv_from_nurbs_to_step(&k, uv).unwrap();
                    let actual = placed.evaluate_step_point(&k, step).unwrap();
                    let expected = form.evaluate_point(uv).unwrap();
                    assert!((actual - expected).length() < 1e-9);
                }
            }
            eprintln!("CONE PASS: {start} + {span} retained label, span, and STEP points");
        }
    }

    /// #25712: a near-semicircular cylinder whose `reparam_mult_knots` placed unequal interior
    /// double knots builds as a drafted cone via `exact_form_converter`, round-trips its label,
    /// and both a turned support frame (#2588) and a Moebius-reparametrised span are still
    /// refused.
    #[test]
    fn drafted_near_semicircle_cone_builds_and_refuses_moebius() {
        use crate::kernel::KernelOptions;
        use crate::nurbs::math::CPoint;
        let k = Kernel::new(&KernelOptions::default());
        let placement = Axis2Placement::IDENTITY;
        let radius = 5.0_f64;
        let height = 8.0_f64;
        let angle_rad = 1.0_f64.to_radians();
        let slope = -det::tan(angle_rad);

        for eps in [2.834e-12_f64, -4.006e-12_f64] {
            let sweep_deg = (PI + eps).to_degrees();
            let mut cyl = Cone::new_cylinder_bounded(
                placement.origin(),
                placement.x_axis(),
                placement.y_axis(),
                radius,
                0.0,
                sweep_deg,
                height,
                false,
                false,
                false,
            );
            cyl.make_nurb(&k).unwrap();
            let leaned = cyl.lean_cylinder(&k, slope, 0.0).unwrap();
            let form = leaned.rev.base().copy();
            let support = AnalyticSupport::Cone {
                placement,
                base_radius: radius,
                semi_angle_deg: -1.0,
            };
            let built = support.build(&k, form.copy()).unwrap();
            assert_eq!(AnalyticSupport::of(&built), Some(support));
            // Check interior evaluation at both spans.
            let dom = form.natural_uv_domain();
            for fu in [0.15, 0.37, 0.63, 0.85] {
                for fv in [0.2, 0.8] {
                    let uv = dom.evaluate(fu, fv);
                    let got = built.evaluate_point(&k, uv).unwrap();
                    let want = form.evaluate_point(uv).unwrap();
                    let off = (got - want).length();
                    assert!(
                        off <= 64.0 * f64::EPSILON * 10.0,
                        "eps={eps:e}: off={off:e}"
                    );
                }
            }
            // Turning the support frame by 1e-6 rad about its axis must still be refused (#2588).
            let (ct, st) = (det::cos(1e-6_f64), det::sin(1e-6_f64));
            let turned_support = AnalyticSupport::Cone {
                placement: Axis2Placement::new(
                    placement.origin(),
                    placement.x_axis() * ct + placement.y_axis() * st,
                    -placement.x_axis() * st + placement.y_axis() * ct,
                ),
                base_radius: radius,
                semi_angle_deg: -1.0,
            };
            assert!(
                turned_support.build(&k, form).is_err(),
                "eps={eps:e}: turned support frame must be refused"
            );
        }

        // A Moebius reparametrisation of the sweep span must still be refused.
        for c in [2.0_f64, 1.0 + 1e-6] {
            let w = core::f64::consts::FRAC_1_SQRT_2 * c;
            let arc = [(2.0, 0.0, 1.0), (2.0, 2.0, w), (0.0, 2.0, c * c)];
            let rows: Vec<Vec<CPoint>> = [0.0, 5.0]
                .iter()
                .map(|&z| {
                    arc.iter()
                        .map(|&(x, y, wt)| CPoint::new(x * wt, y * wt, z * wt, wt))
                        .collect()
                })
                .collect();
            let nurb = crate::nurbs::srf_basic::Surface::new(
                rows,
                1,
                2,
                vec![0.0, 0.0, 1.0, 1.0],
                vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            )
            .unwrap();
            let moved = BSplineSurface::from_nurb(nurb, true);
            let support = AnalyticSupport::Cylinder {
                placement,
                radius: 2.0,
            };
            assert!(
                support.build(&k, moved).is_err(),
                "Moebius reparametrisation c={c} must be refused"
            );
        }
    }

    /// SolidCraft #26082: `place_on` must verify `evaluates_as` and fall back to
    /// `Reading::AboutAxis` when a stored cylinder or cone placement's `x_axis` is rotated by a
    /// quarter turn (90°, 180°, 270°) from the form's first meridian, rather than returning a
    /// `Cone` whose STEP points and NURBS `base` normals disagree by that rotation. A non-quarter
    /// rotation must be refused.
    #[test]
    fn place_on_handles_quarter_rotated_placement_and_refuses_turned_frame() {
        use crate::kernel::KernelOptions;
        use crate::nurbs::knots::Side;
        let k = Kernel::new(&KernelOptions::default());
        let origin = Point3::new(18.8, 5.55, 1.75);
        let radius = 0.85_f64;
        let height = 3.0_f64;
        let axis_z = Point3::new(0.0, 1.0, 0.0);
        let x0 = Point3::new(0.0, 0.0, 1.0);
        let y0 = axis_z.cross(x0);

        // Sweep from 90° to 270° in `(x0, y0)`: the form's first meridian lies along `y0`,
        // 90° from `placement.x_axis()` (`x0`), matching the cylinder support in SolidCraft #26082.
        for &(start_deg, end_deg) in &[(90.0_f64, 270.0_f64), (180.0, 360.0), (270.0, 360.0)] {
            let mut cyl = Cone::new_cylinder_bounded(
                origin, x0, y0, radius, start_deg, end_deg, height, false, false, false,
            );
            cyl.make_nurb(&k).unwrap();
            let form = cyl.rev.base().copy();
            let support = AnalyticSupport::Cylinder {
                placement: cyl.rev.position,
                radius,
            };
            let placed = support.place_on(&k, &form).unwrap();
            assert_eq!(AnalyticSupport::of(&placed), Some(support));
            let dom = form.natural_uv_domain();
            for fu in [0.1, 0.5, 0.9] {
                for fv in [0.2, 0.8] {
                    let uv = dom.evaluate(fu, fv);
                    let got_p = placed.evaluate_point(&k, uv).unwrap();
                    let want_p = form.evaluate_point(uv).unwrap();
                    assert!(
                        (got_p - want_p).length() < 1e-11,
                        "sweep ({start_deg}, {end_deg}) point mismatch: {}",
                        (got_p - want_p).length()
                    );
                    let got_n = placed
                        .evaluate_normal(&k, uv, Side::Right, Side::Right)
                        .unwrap();
                    let radial = (got_p - origin) - axis_z * (got_p - origin).dot(axis_z);
                    let want_n = radial / radial.length();
                    assert!(
                        got_n.dot(want_n).abs() > 0.999_999,
                        "sweep ({start_deg}, {end_deg}) normal dot {} (expected ~1)",
                        got_n.dot(want_n)
                    );
                }
            }

            // A non-quarter frame rotation must be refused by `place_on`.
            let (ct, st) = (det::cos(0.1_f64), det::sin(0.1_f64));
            let turned = AnalyticSupport::Cylinder {
                placement: Axis2Placement::new(origin, x0 * ct + y0 * st, -x0 * st + y0 * ct),
                radius,
            };
            assert!(
                turned.place_on(&k, &form).is_err(),
                "sweep ({start_deg}, {end_deg}): turned frame must be refused by place_on"
            );
        }
    }

    #[test]
    fn offset_seam_uses_an_equivalent_cylinder_angle_interval() {
        let k = Kernel::default();
        let origin = Point3::new(4.0, -3.0, 2.0);
        let x = Vec3::new(1.0, 0.0, 0.0);
        let y = Vec3::new(0.0, 1.0, 0.0);
        let support = AnalyticSupport::Cylinder {
            placement: Axis2Placement::new(origin, x, y),
            radius: 10.0,
        };
        for (x0, y0, span) in [
            (x, y, 360.0),
            (y, -x, 360.0),
            (-x, -y, 360.0),
            (-x, -y, 270.0),
            (-x, -y, 180.0),
            (-y, x, 360.0),
        ] {
            for swap in [false, true] {
                let mut cylinder = Cone::new_cylinder_bounded(
                    origin, x0, y0, 10.0, 0.0, span, 15.0, swap, false, false,
                );
                cylinder.make_nurb(&k).unwrap();
                let form = cylinder.rev.base().copy();
                let placed = support.place_on(&k, &form).unwrap();
                assert_eq!(AnalyticSupport::of(&placed), Some(support));
                let SurfaceKind::Cone(c) = placed.kind() else {
                    panic!("expected a cylindrical surface");
                };
                let d = c.rev.anal_uv_domain;
                assert!(d.u_min() >= -360.0 && d.u_max() <= 360.0, "{d:?}");
                assert!((d.u_max() - d.u_min() - span).abs() < 1e-8, "{d:?}");
                let d = form.natural_uv_domain();
                for u in [0.1, 0.3, 0.6, 0.9] {
                    for v in [0.2, 0.7] {
                        let uv = d.evaluate(u, v);
                        let step = placed.convert_uv_from_nurbs_to_step(&k, uv).unwrap();
                        let p = placed.evaluate_step_point(&k, step).unwrap();
                        assert!((p - form.evaluate_point(uv).unwrap()).length() < 1e-9);
                    }
                }
            }
        }
    }

    /// A quarter circle r 0.001 at height 1000 on the z axis, its middle control point moved
    /// out radially by a few parts in 10⁴ of the radius: [`curve_lies_on`] still accepts it on
    /// the cylinder r 0.001 (the move is inside the rounding of the equation's coefficients
    /// at that size), though its middle point lies far further off than the rounding of a
    /// point there. [`curve_distance_bound`] bounds how far every point of it lies off the
    /// cylinder (radially) and the plane z 1000, and is near `|F| / 2ρ`, not `√|F|`.
    #[test]
    fn curve_distance_bound_encloses_a_circle_moved_within_the_rounding() {
        use crate::nurbs::crv_basic::Curve as NurbCurve;
        use crate::nurbs::math::CPoint;
        let (rho, h) = (1e-3, 1000.0);
        let w = std::f64::consts::FRAC_1_SQRT_2;
        let out = 1.0 + 5e-4;
        let pw = vec![
            CPoint::new(rho, 0.0, h, 1.0),
            CPoint::new(rho * out * w, rho * out * w, h * w, w),
            CPoint::new(0.0, rho, h, 1.0),
        ];
        let nurb = NurbCurve::new(pw, 2, vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0]).unwrap();
        let curve = BSplineCurve::from_nurb(nurb, 3, false);
        let cylinder = Implicit::Cone {
            origin: Vec3::new(0.0, 0.0, 0.0),
            axis: Vec3::Z,
            radius: rho,
            tan_angle: 0.0,
        };
        let plane = Implicit::Plane {
            origin: Vec3::new(0.0, 0.0, h),
            normal: Vec3::Z,
        };
        assert!(curve_lies_on(&curve, &cylinder).unwrap());
        let radial = curve_distance_bound(&curve, &cylinder, [0.0, 0.0])
            .unwrap()
            .unwrap();
        let height = curve_distance_bound(&curve, &plane, [0.0, 0.0])
            .unwrap()
            .unwrap();
        let mut off = 0.0_f64;
        for i in 0..=256 {
            let t = f64::from(i) / 256.0;
            let b = [(1.0 - t) * (1.0 - t), 2.0 * t * (1.0 - t) * w, t * t];
            let mid = rho * out * w;
            let x = (b[0] * rho + b[1] * mid / w) / (b[0] + b[1] + b[2]);
            let y = (b[1] * mid / w + b[2] * rho) / (b[0] + b[1] + b[2]);
            off = off.max((det::hypot(x, y) - rho).abs());
        }
        // far off the cylinder for the rounding of a point at height 1000 (about 1e-12)
        assert!(off > 1e-7, "{off}");
        assert!(off <= radial && radial < 1e-4, "{off} {radial}");
        // every point is at height 1000 (its weights cancel), the plane's bound small
        assert!(height < 1e-9, "{height}");
        // a move outside the coefficients' rounding is refused
        let far = vec![
            CPoint::new(rho, 0.0, h, 1.0),
            CPoint::new(rho * 1.1 * w, rho * 1.1 * w, h * w, w),
            CPoint::new(0.0, rho, h, 1.0),
        ];
        let far = BSplineCurve::from_nurb(
            NurbCurve::new(far, 2, vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0]).unwrap(),
            3,
            false,
        );
        assert_eq!(
            curve_distance_bound(&far, &cylinder, [0.0, 0.0]).unwrap(),
            None
        );
    }

    /// A straight segment 100 long held 1e-10 off the plane z = 0 (both ends at that height)
    /// and a quarter circle of radius 5 grown out by 1e-10 about the cylinder r 5: both are
    /// off their supports by more than the rounding [`curve_lies_on`] accepts, and
    /// [`curve_off_bound`] encloses the true distance with a bound of the same size. A segment
    /// 1e-3 off has a bound near 1e-3; a sphere has none.
    #[test]
    fn curve_off_bound_encloses_curves_just_off_a_plane_and_a_cylinder() {
        use crate::nurbs::crv_basic::Curve as NurbCurve;
        use crate::nurbs::math::CPoint;
        let plane = Implicit::Plane {
            origin: Vec3::new(0.0, 0.0, 0.0),
            normal: Vec3::Z,
        };
        let segment = |z: f64| {
            let pw = vec![
                CPoint::new(0.0, 0.0, z, NOW),
                CPoint::new(100.0, 0.0, z, NOW),
            ];
            BSplineCurve::from_nurb(
                NurbCurve::new(pw, 1, vec![0.0, 0.0, 1.0, 1.0]).unwrap(),
                3,
                false,
            )
        };
        let near = segment(1e-10);
        assert!(!curve_lies_on(&near, &plane).unwrap());
        let d = curve_off_bound(&near, &plane).unwrap().unwrap();
        assert!((1e-10..2e-10).contains(&d), "{d}");
        let far = curve_off_bound(&segment(1e-3), &plane).unwrap().unwrap();
        assert!((1e-3..1.0001e-3).contains(&far), "{far}");
        let (r, e) = (5.0, 1e-10);
        let w = std::f64::consts::FRAC_1_SQRT_2;
        let out = r + e;
        let pw = vec![
            CPoint::new(out, 0.0, 0.0, 1.0),
            CPoint::new(out * w, out * w, 0.0, w),
            CPoint::new(0.0, out, 0.0, 1.0),
        ];
        let arc = BSplineCurve::from_nurb(
            NurbCurve::new(pw, 2, vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0]).unwrap(),
            3,
            false,
        );
        let cylinder = Implicit::Cone {
            origin: Vec3::new(0.0, 0.0, 0.0),
            axis: Vec3::Z,
            radius: r,
            tan_angle: 0.0,
        };
        assert!(!curve_lies_on(&arc, &cylinder).unwrap());
        let d = curve_off_bound(&arc, &cylinder).unwrap().unwrap();
        assert!((e..1e-8).contains(&d), "{d}");
        // the ends' coefficients are `2 r e`, over the least weight's square (1/2): `|F| ≤ 4 r e`,
        // so `|F| / ρ_P` alone gave at least 4 e; `|F| / (2 ρ_P - e₁)` gives about 2 e
        assert!(d < 3.0 * e, "{d}");
        let sphere = Implicit::Sphere {
            centre: Vec3::new(0.0, 0.0, 0.0),
            radius: r,
        };
        assert_eq!(curve_off_bound(&arc, &sphere).unwrap(), None);
    }

    /// `spans_are_arcs` (#35560): a span the table set-up did not flag exact is still an arc
    /// where its measured span is the one its weight gives to the rounding of the circle's points
    /// ([`same_point_angles`]: a chord of `SM_EFF_ZERO * (1 + scale)` at each end, so half the
    /// span within that over the radius), and is refused past it: on a cylinder of radius 0.1
    /// about 1e4 from the origin, a span whose half is measured half that bound off its weight's
    /// 45 degrees is an arc, one twice it off is not, nor one whose end weights differ.
    #[test]
    fn a_span_off_its_weight_by_its_rounding_is_an_arc_and_past_it_is_not() {
        let k = Kernel::default();
        let origin = Point3::new(3066.009363562935, -4778.341083578629, 8232.074044341985);
        let (x, y) = (Vec3::new(1.0, 0.0, 0.0), Vec3::new(0.0, 1.0, 0.0));
        let radius = 0.1;
        let mut cyl =
            Cone::new_cylinder_bounded(origin, x, y, radius, 0.0, 360.0, 0.1, false, false, false);
        cyl.make_nurb(&k).unwrap();
        assert!(spans_are_arcs(&cyl).unwrap());
        let circle = cyl.rev.polar_curve().unwrap();
        let scale = circle.position().origin().max_dimension() + circle.radius().abs();
        // the half span's bound, in degrees; the span's is twice it
        let bound_deg = crate::math::EFF_ZERO * (1.0 + scale) / radius * 180.0 / PI;
        let measured = cyl.rev.polar.angles.clone();
        for (moved_by, arc) in [(0.0, true), (bound_deg, true), (4.0 * bound_deg, false)] {
            let mut c = cyl.clone();
            c.rev.polar.exact_conversion[1] = false;
            c.rev.polar.angles[2] = measured[2] + moved_by;
            assert_eq!(
                spans_are_arcs(&c).unwrap(),
                arc,
                "{moved_by:e} of {bound_deg:e}"
            );
        }
        // a span whose end weights differ is no arc, though its middle weight over its end one
        // is still the cosine its measured span gives: the first point's weight 1e-6 heavier
        // (the same point) on a span not flagged exact
        let mut c = cyl.clone();
        c.rev.polar.exact_conversion[0] = false;
        let polar = c.rev.polar_curve.as_mut().and_then(|p| match p.kind_mut() {
            crate::curve::curve::CurveKind::Ellipse(e) => e.base.nurb.as_mut(),
            _ => None,
        });
        let first = &mut polar.unwrap().cpts_mut()[0];
        let f = 1.0 + 1e-6;
        (first.x, first.y, first.z, first.w) = (first.x * f, first.y * f, first.z * f, first.w * f);
        assert!(!spans_are_arcs(&c).unwrap());
    }

    /// SolidCraft #32347: rebuilding a small-radius cylinder far from the origin via
    /// `AnalyticSupport::build` must keep the generator's `line_scale` at `1.0` (cone
    /// validity Test #5) and sync the polar converter's knots to the form's clamped
    /// double-knot sweep vector (revolution validity Test #7) even when far-from-origin
    /// arc-length rounding shifts interior knots past `EFF_ZERO`.
    #[test]
    fn far_small_cylinder_build_keeps_gen_line_scale_and_polar_knots_valid() {
        use crate::geom::assert_array::{AssertArray, ObjectKey};
        use crate::nurbs::srf_basic::Surface as NurbSurface;

        let k = Kernel::default();
        let origin = Point3::new(100_000.0, -200_000.0, 50_000.0);
        let x = Vec3::new(1.0, 0.0, 0.0);
        let y = Vec3::new(0.0, 1.0, 0.0);
        let radius = 0.14_f64;
        let height = 0.24_f64;

        let mut cyl = Cone::new_cylinder_bounded(
            origin, x, y, radius, 0.0, 360.0, height, false, false, false,
        );
        cyl.make_nurb(&k).unwrap();
        let nurb = cyl.rev.base().gw_nurb().unwrap();
        let (u_deg, v_deg) = nurb.degrees();
        let mut u_knots = nurb.u_knots().to_vec();
        // Shift interior double knots by ~2e-11 (past Test #7's EFF_ZERO = 1e-12),
        // matching the far-from-origin arc-length rounding drift on `s=0.01 far`.
        for idx in [3, 4] {
            u_knots[idx] -= 2.0e-11;
        }
        for idx in [5, 6] {
            u_knots[idx] += 1.5e-11;
        }
        let drifted = NurbSurface::new(
            nurb.cpts().clone(),
            u_deg,
            v_deg,
            u_knots,
            nurb.v_knots().to_vec(),
        )
        .unwrap();
        let form = BSplineSurface::from_nurb(drifted, false);

        let support = AnalyticSupport::Cylinder {
            placement: Axis2Placement::new(origin, x, y),
            radius,
        };
        let built = support.build(&k, form.copy()).unwrap();
        assert_eq!(AnalyticSupport::of(&built), Some(support));

        let mut report = AssertArray::new();
        let valid = built
            .assert_valid(&k, Some(&mut report), 2, ObjectKey(1))
            .unwrap();
        assert!(
            valid,
            "rebuilt far small cylinder failed assert_valid: {report:?}"
        );

        let SurfaceKind::Cone(c) = built.kind() else {
            panic!("expected a cylindrical surface");
        };
        let polar_curve = c.rev.polar_curve().unwrap();
        let current = polar_curve
            .polar_converter()
            .is_current(&k, polar_curve, None, ObjectKey(2))
            .unwrap();
        assert!(
            current,
            "polar curve converter must stay current after knot sync"
        );

        // A turned support frame must still be refused.
        let (ct, st) = (det::cos(1e-3_f64), det::sin(1e-3_f64));
        let turned = AnalyticSupport::Cylinder {
            placement: Axis2Placement::new(origin, x * ct + y * st, -x * st + y * ct),
            radius,
        };
        assert!(
            turned.build(&k, form).is_err(),
            "turned frame must still be refused"
        );
    }

    /// The band between `are_same` and `evaluates_as` (solidcraft#32347 follow-up): a cylinder
    /// of radius 1000 whose form's interior sweep knots (arc lengths 1571 to 4712) are moved by
    /// 1e-10, inside `are_same`'s `EFF_ZERO * (1 + |knot|)` (about 2e-9) but past the rounding
    /// `evaluates_as` allows. Kept canonical, the knots do not prove the form; both readings
    /// then take the form's own knots (`proved_with_form_knots`), so `build` and `place_on`
    /// give back the support, valid.
    #[test]
    fn cylinder_knots_between_are_same_and_evaluates_as_build_with_the_forms_knots() {
        use crate::geom::assert_array::{AssertArray, ObjectKey};
        use crate::nurbs::srf_basic::Surface as NurbSurface;

        let k = Kernel::default();
        let (origin, x, y) = (
            Point3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
        );
        let radius = 1000.0_f64;
        let mut cyl =
            Cone::new_cylinder_bounded(origin, x, y, radius, 0.0, 360.0, 10.0, false, false, false);
        cyl.make_nurb(&k).unwrap();
        let nurb = cyl.rev.base().gw_nurb().unwrap();
        let (u_deg, v_deg) = nurb.degrees();
        let canonical = nurb.u_knots().to_vec();
        let mut u_knots = canonical.clone();
        for (idx, shift) in [(3, -1.0e-10), (4, -1.0e-10), (5, 1.0e-10), (6, 1.0e-10)] {
            u_knots[idx] += shift;
        }
        assert!(
            canonical
                .iter()
                .zip(&u_knots)
                .all(|(&a, &b)| crate::geom::tol::are_same(a, b)),
            "the moved knots are the canonical ones to are_same"
        );
        let moved = NurbSurface::new(
            nurb.cpts().clone(),
            u_deg,
            v_deg,
            u_knots,
            nurb.v_knots().to_vec(),
        )
        .unwrap();
        let form = BSplineSurface::from_nurb(moved, false);
        let support = AnalyticSupport::Cylinder {
            placement: Axis2Placement::new(origin, x, y),
            radius,
        };
        let kept = support.on_form(&k, &form, Reading::Recognised).unwrap();
        assert!(
            !evaluates_as(&k, &kept, &form).unwrap(),
            "with the canonical knots kept the form is not proved: the band is real"
        );

        for (how, built) in [
            ("build", support.build(&k, form.copy()).unwrap()),
            ("place_on", support.place_on(&k, &form).unwrap()),
        ] {
            assert_eq!(AnalyticSupport::of(&built), Some(support), "{how}");
            assert!(
                evaluates_as(&k, &built, &form).unwrap(),
                "{how} evaluates as the form"
            );
            let mut report = AssertArray::new();
            let valid = built
                .assert_valid(&k, Some(&mut report), 2, ObjectKey(1))
                .unwrap();
            assert!(valid, "{how}: assert_valid failed: {report:?}");
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
