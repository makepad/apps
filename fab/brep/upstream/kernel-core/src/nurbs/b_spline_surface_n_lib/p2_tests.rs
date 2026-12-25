
    use super::*;
    use crate::nurbs::math::{CPoint, NOW};

    /// A bilinear-ish patch over `[0, 1]^2` of degree `(p, q)`.
    fn plane(p: usize, q: usize, z: impl Fn(usize, usize) -> f64) -> BSplineSurface {
        let n = p;
        let m = q;
        let net: Vec<Vec<CPoint>> = (0..=n)
            .map(|i| {
                (0..=m)
                    .map(|j| CPoint::new(i as f64 / n as f64, j as f64 / m as f64, z(i, j), NOW))
                    .collect()
            })
            .collect();
        let mut u = vec![0.0; p + 1];
        u.extend(vec![1.0; p + 1]);
        let mut v = vec![0.0; q + 1];
        v.extend(vec![1.0; q + 1]);
        let s = Surface::new(net, p, q, u, v).unwrap();
        BSplineSurface::from_nurb(s, false)
    }

    #[test]
    fn evaluate_matches_simple_without_zero_tangents() {
        let s = plane(2, 2, |i, j| (i * j) as f64 * 0.3);
        let uv = Point2::new(0.3, 0.6);
        let a = s.evaluate(uv, 2, 2, EvaluateFlags::default()).unwrap();
        let b = s.evaluate_simple(uv, 2, 2, true, true, false).unwrap();
        assert_eq!(a, b);
    }

    #[test]
    fn evaluate_rejects_bad_orders() {
        let s = plane(1, 1, |_, _| 0.0);
        let uv = Point2::new(0.5, 0.5);
        let flags = EvaluateFlags {
            only_upper_half: true,
            ..EvaluateFlags::default()
        };
        assert!(matches!(
            s.evaluate(uv, 1, 2, flags),
            Err(SolidError::InvalidInput { .. })
        ));
        assert!(matches!(
            s.evaluate(uv, 5, 0, EvaluateFlags::default()),
            Err(SolidError::InvalidInput { .. })
        ));
    }

    #[test]
    fn evaluate_fixes_degenerate_side() {
        // the u = 0 row collapses to a point: Sv = 0 there
        let mut s = plane(2, 2, |_, _| 0.0);
        if let Some(sur) = s.nurb.as_mut() {
            for j in 0..=2 {
                *sur.cpt_mut(0, j).unwrap() = CPoint::new(0.0, 0.5, 0.0, NOW);
            }
        }
        let uv = Point2::new(0.0, 0.5);
        let d = s.evaluate(uv, 1, 1, EvaluateFlags::default()).unwrap();
        assert!(d[0][1].length() > 0.0);
        let raw = s.evaluate_simple(uv, 1, 1, true, true, false).unwrap();
        assert_eq!(raw[0][1].length(), 0.0);
    }

    #[test]
    fn trim_with_domain_extracts_patch() {
        let mut s = plane(2, 3, |i, j| (i + j) as f64 * 0.1);
        let mut dom = Extent2d::from_bounds(0.25, 0.1, 0.75, 0.9);
        s.trim_with_domain(&mut dom).unwrap();
        let nd = s.natural_uv_domain();
        assert!((nd.min().x - 0.25).abs() < 1e-12);
        assert!((nd.max().y - 0.9).abs() < 1e-12);
        // outside the domain fails
        let mut bad = Extent2d::from_bounds(-1.0, 0.0, 0.5, 0.5);
        let e = s.trim_with_domain(&mut bad).unwrap_err();
        assert_b_spline(&e, BSplineFailure::TrimDomainOutside, crate::error::SM_ERR);
    }

    /// A cubic-by-linear surface with u knots `u` (clamped) and v knots `v`, its
    /// control points on z = 0.
    fn net_with_knots(u: &[f64], v: &[f64]) -> BSplineSurface {
        let (p, q) = (3, 1);
        let nu = u.len() - p - 1;
        let nv = v.len() - q - 1;
        let net: Vec<Vec<CPoint>> = (0..nu)
            .map(|i| {
                (0..nv)
                    .map(|j| CPoint::new(i as f64, j as f64, 0.0, NOW))
                    .collect()
            })
            .collect();
        let s = Surface::new(net, p, q, u.to_vec(), v.to_vec()).unwrap();
        BSplineSurface::from_nurb(s, false)
    }

    fn u_knots(s: &BSplineSurface) -> Vec<f64> {
        s.knots(SurfParamType::U, None).unwrap().0
    }

    fn v_knots(s: &BSplineSurface) -> Vec<f64> {
        s.knots(SurfParamType::V, None).unwrap().0
    }

    /// tangency-labs/solidcore#472: the round's u knots and face domains of the
    /// (+x,-y) and (-x,+y) rounds of a drafted box (their domains differ by one ULP).
    #[test]
    fn trim_one_ulp_inside_a_knot_leaves_a_sliver_upstream_and_none_with_snapping() {
        let k = 20.152507010543033_f64;
        let (k2, end) = (60.45751479, 80.61001657);
        let u = [0.0, 0.0, 0.0, 0.0, k, k, k, k2, k2, k2, end, end, end, end];
        let v = [0.0, 0.0, 0.5, 1.0, 1.0];
        let below = f64::from_bits(k.to_bits() - 1);
        assert!(below < k && k - below < 4e-15);
        let ur = 60.601175783809218;

        // on the knot: no sliver
        let mut s = net_with_knots(&u, &v);
        let mut dom = Extent2d::from_bounds(k, 0.0, ur, 1.0);
        s.trim_with_domain(&mut dom).unwrap();
        assert_eq!(u_knots(&s), vec![k, k2, ur]);
        assert_eq!(dom.min().x, k);

        // one ULP inside the knot: upstream moves the boundary 10 * 1e-6 * (1 + u) away
        let mut s = net_with_knots(&u, &v);
        let mut dom = Extent2d::from_bounds(below, 0.0, ur, 1.0);
        s.trim_with_domain(&mut dom).unwrap();
        let sliver = k - 10.0 * EFF_ZERO_SQRT * (1.0 + below.abs());
        assert_eq!(u_knots(&s), vec![sliver, k, k2, ur]);
        assert!((k - sliver - 2.115e-4).abs() < 1e-6);

        // with snapping: the boundary goes onto the knot, as for the face on it
        let snap = TrimOptions {
            snap_roundoff_to_knots: true,
        };
        let mut s = net_with_knots(&u, &v);
        let mut dom = Extent2d::from_bounds(below, 0.0, ur, 1.0);
        s.trim_with_domain_with(&mut dom, snap).unwrap();
        assert_eq!(u_knots(&s), vec![k, k2, ur]);
        assert_eq!(dom.min().x, k);
        assert_eq!(s.natural_uv_domain().min().x, k);
    }

    #[test]
    fn snapping_covers_upper_and_v_boundaries() {
        let u = [0.0, 0.0, 0.0, 0.0, 2.0, 2.0, 2.0, 5.0, 5.0, 5.0, 5.0];
        let v = [0.0, 0.0, 0.5, 1.0, 1.0];
        let snap = TrimOptions {
            snap_roundoff_to_knots: true,
        };
        let above = 2.0 + 1e-12;
        let v_above = 0.5 + 1e-13;

        // upstream: an upper boundary just outside a knot is moved further out
        let mut s = net_with_knots(&u, &v);
        let mut dom = Extent2d::from_bounds(0.5, 0.0, above, v_above);
        s.trim_with_domain(&mut dom).unwrap();
        assert_eq!(dom.max().x, 2.0 + 10.0 * EFF_ZERO_SQRT * (1.0 + above));
        assert_eq!(dom.max().y, 0.5 + 10.0 * EFF_ZERO_SQRT * (1.0 + v_above));
        assert_eq!(u_knots(&s).len(), 3);

        // with snapping both go onto their knots
        let mut s = net_with_knots(&u, &v);
        let mut dom = Extent2d::from_bounds(0.5, 0.0, above, v_above);
        s.trim_with_domain_with(&mut dom, snap).unwrap();
        assert_eq!((dom.max().x, dom.max().y), (2.0, 0.5));
        assert_eq!(u_knots(&s), vec![0.5, 2.0]);
        assert_eq!(v_knots(&s), vec![0.0, 0.5]);

        // lower v boundary just inside a knot
        let mut s = net_with_knots(&u, &v);
        let mut dom = Extent2d::from_bounds(0.5, 0.5 - 1e-13, 4.0, 1.0);
        s.trim_with_domain_with(&mut dom, snap).unwrap();
        assert_eq!(dom.min().y, 0.5);
        assert_eq!(v_knots(&s), vec![0.5, 1.0]);
    }

    #[test]
    fn snapping_leaves_boundaries_beyond_eff_zero_param_to_upstream() {
        let u = [0.0, 0.0, 0.0, 0.0, 2.0, 2.0, 2.0, 5.0, 5.0, 5.0, 5.0];
        let v = [0.0, 0.0, 1.0, 1.0];
        let snap = TrimOptions {
            snap_roundoff_to_knots: true,
        };
        for ul in [2.0 - 3e-8, 2.0 - 1e-6, 2.0 + 1e-9, 1.0] {
            let mut a = net_with_knots(&u, &v);
            let mut b = a.clone();
            let mut da = Extent2d::from_bounds(ul, 0.0, 4.0, 1.0);
            let mut db = da;
            a.trim_with_domain(&mut da).unwrap();
            b.trim_with_domain_with(&mut db, snap).unwrap();
            assert_eq!(da, db, "ul = {ul}");
            assert_eq!(u_knots(&a), u_knots(&b), "ul = {ul}");
        }
    }

    #[test]
    fn issue_32126_trim_with_domain_allows_narrow_span_at_large_parameter() {
        // Large knot domain matching an extended offset face of a 40000-wide block.
        let u = [
            -48_284.247_105_33,
            -48_284.247_105_33,
            -48_284.247_105_33,
            -48_284.247_105_33,
            88_284.247_105_284_3,
            88_284.247_105_284_3,
            88_284.247_105_284_3,
            88_284.247_105_284_3,
        ];
        let v = [0.0, 0.0, 25_000.0, 25_000.0];

        // Valid narrow spans (0.02 cavity and 2e-5 cavity) near u = 20000 must succeed
        // and evaluate identically to the original surface.
        for width in [0.02, 2.0e-5] {
            let ul = 20_000.0 - 0.5 * width;
            let ur = 20_000.0 + 0.5 * width;
            let orig = net_with_knots(&u, &v);
            let mut trimmed = orig.clone();
            let mut dom = Extent2d::from_bounds(ul, 0.0, ur, 5_000.0);
            trimmed.trim_with_domain(&mut dom).unwrap();
            let nd = trimmed.natural_uv_domain();
            assert!((nd.min().x - ul).abs() < 1e-12);
            assert!((nd.max().x - ur).abs() < 1e-12);
            let mid = Point2::new(20_000.0, 2_500.0);
            let p_orig = orig.evaluate_point(mid).unwrap();
            let p_trim = trimmed.evaluate_point(mid).unwrap();
            assert!(
                (p_orig - p_trim).length() < 1e-9,
                "{p_orig:?} vs {p_trim:?}"
            );
        }

        // Degenerate zero-width and sub-roundoff intervals must still be refused.
        for (ul, ur) in [(20_000.0, 20_000.0), (20_000.0, 20_000.0 + 1.0e-11)] {
            let mut s = net_with_knots(&u, &v);
            let mut dom = Extent2d::from_bounds(ul, 0.0, ur, 5_000.0);
            let err = s.trim_with_domain(&mut dom).unwrap_err();
            assert!(
                matches!(err, SolidError::InvalidInput { .. }),
                "expected InvalidInput for [{ul}, {ur}], got {err:?}"
            );
        }

        // Near zero, spans narrower than `EFF_ZERO_PARAM` must be refused instead of
        // being silently widened by `from_gw_nurb`, while spans above that floor succeed.
        let u_unit = [-1.0, -1.0, -1.0, -1.0, 1.0, 1.0, 1.0, 1.0];
        let v_unit = [0.0, 0.0, 1.0, 1.0];
        {
            let mut s = net_with_knots(&u_unit, &v_unit);
            let mut dom = Extent2d::from_bounds(0.0, 0.0, 1.0e-9, 1.0);
            let err = s.trim_with_domain(&mut dom).unwrap_err();
            assert!(
                matches!(err, SolidError::InvalidInput { .. }),
                "expected InvalidInput for [0, 1e-9], got {err:?}"
            );
        }
        {
            let orig = net_with_knots(&u_unit, &v_unit);
            let mut trimmed = orig.clone();
            let mut dom = Extent2d::from_bounds(0.0, 0.0, 2.0e-5, 1.0);
            trimmed.trim_with_domain(&mut dom).unwrap();
            let nd = trimmed.natural_uv_domain();
            assert!((nd.min().x - 0.0).abs() < 1e-12);
            assert!((nd.max().x - 2.0e-5).abs() < 1e-12);
            let mid = Point2::new(1.0e-5, 0.5);
            let p_orig = orig.evaluate_point(mid).unwrap();
            let p_trim = trimmed.evaluate_point(mid).unwrap();
            assert!(
                (p_orig - p_trim).length() < 1e-12,
                "{p_orig:?} vs {p_trim:?}"
            );
        }
    }

    #[test]
    fn corner_blend_needs_four_curves() {
        let k = &crate::Kernel::default();
        let r = BSplineSurface::create_corner_blend(k, &[], &[], &[], &[], 1e-3, 0.1, true);
        assert_b_spline(
            &r.unwrap_err(),
            BSplineFailure::TooFewBoundaryCurves { given: 0 },
            crate::error::SM_ERR,
        );
    }

    /// `e` is the B-spline failure `cause` with `status`, of the class the cause names.
    fn assert_b_spline(e: &SolidError, cause: BSplineFailure, status: i32) {
        assert_eq!(
            e.nurbs_failure(),
            Some(&crate::error::nurbs::NurbsFailure::BSpline(cause)),
            "{e:?}"
        );
        assert_eq!(e.upstream_status(), Some(status), "{e:?}");
        assert_eq!(e.kind(), cause.kind(), "{e:?}");
    }

    /// WR-613: a corner control point next to a side on a face of the body and a blend
    /// side goes into the face side's tangent plane, so the patch keeps its tangency to
    /// the face exactly; next to two sides of one kind it goes onto their mean plane.
    #[test]
    fn wr_613_corner_point_goes_into_the_face_sides_plane() {
        use crate::geom::axis2_placement::Axis2Placement;
        use crate::surface::plane::Plane;

        let k = crate::Kernel::default();
        // a bicubic patch over [0, 1]^2, 5 x 5 control points, off both side planes
        let net: Vec<Vec<CPoint>> = (0..5)
            .map(|i| {
                (0..5)
                    .map(|j| {
                        let z = 0.01 * f64::from((i + 1) * (j + 2));
                        CPoint::new(f64::from(i) / 4.0, f64::from(j) / 4.0, z, NOW)
                    })
                    .collect()
            })
            .collect();
        let knots = vec![0.0, 0.0, 0.0, 0.0, 0.5, 1.0, 1.0, 1.0, 1.0];
        let patch = BSplineSurface::from_nurb(
            Surface::new(net, 3, 3, knots.clone(), knots).unwrap(),
            false,
        );
        // left side (u = 0) on the plane z = 0, bottom side (v = 0) on a plane tilted
        // about x, normal (0, -sin a, cos a)
        let a = 0.3_f64;
        let flat = SmSurface::from(Plane::create_canonical(&Axis2Placement::default()).unwrap());
        let tilted = SmSurface::from(
            Plane::create_canonical(&Axis2Placement::new(
                Point3::ZERO,
                Vec3::X,
                Vec3::new(0.0, det::cos(a), det::sin(a)),
            ))
            .unwrap(),
        );
        let n_bot = Vec3::new(0.0, -det::sin(a), det::cos(a));
        let uv = |x: f64| {
            BSplineCurve::create_line_segment(2, Point3::new(x, 0.0, 0.0), Point3::new(x, 1.0, 0.0))
                .unwrap()
        };
        let uv_curves = [Some(uv(0.0)), Some(uv(0.0)), None, None];
        let surfaces = [Some(&flat), Some(&tilted), None, None];

        let corner = |face_sides: u32| -> Point3 {
            let mut p = patch.clone();
            project_coons_side_rows(&k, &mut p, &uv_curves, &surfaces, face_sides).unwrap();
            p.control_point(ControlPointForm::NonRational, 1, 1)
                .unwrap()
                .0
        };
        let anchor = |i, j| {
            patch
                .control_point(ControlPointForm::NonRational, i, j)
                .unwrap()
                .0
        };
        let off_left = |p: Point3| (p - anchor(0, 1)).dot(Vec3::Z);
        let off_bot = |p: Point3| (p - anchor(1, 0)).dot(n_bot);

        // left on a face, bottom a blend side: in the left side's plane
        let left = corner(1 << LEFT);
        assert!(off_left(left).abs() <= 1e-15, "{}", off_left(left));
        assert!(off_bot(left).abs() > 1e-3, "{}", off_bot(left));
        // bottom on a face, left a blend side: in the bottom side's plane
        let bot = corner(1 << BOT);
        assert!(off_bot(bot).abs() <= 1e-15, "{}", off_bot(bot));
        assert!(off_left(bot).abs() > 1e-3, "{}", off_left(bot));
        // no face side, or both: the mean plane, off each side's plane (upstream's)
        let mean = corner(0);
        assert_eq!(corner((1 << LEFT) | (1 << BOT)), mean);
        assert!(off_left(mean).abs() > 1e-3, "{}", off_left(mean));
        assert!(off_bot(mean).abs() > 1e-3, "{}", off_bot(mean));
        // a point next to one side only goes into that side's plane either way
        for face_sides in [0, 1 << LEFT, 1 << BOT] {
            let mut p = patch.clone();
            project_coons_side_rows(&k, &mut p, &uv_curves, &surfaces, face_sides).unwrap();
            let q = p
                .control_point(ControlPointForm::NonRational, 1, 2)
                .unwrap()
                .0;
            assert!((q - anchor(0, 2)).dot(Vec3::Z).abs() <= 1e-15);
        }

        // WR-613's zero-sum transfer at the corner point. With `d_f`, `d_b` its signed
        // distances from the face side's and the blend side's planes and `c` the cosine
        // between their normals: the mean move keeps the gap `d_f - d_b` exactly (it moves
        // along the bisector, as far from each plane), and the face move changes it by
        // `(1 - c) d_f` exactly (it moves along the face normal: `d_b` drops by `c d_f`).
        // So the blend side's miss after the face move is at most both sides' misses on
        // the mean plane plus `(1 - c) |d_f|`: what the face side gains, the blend side
        // loses, to within `1 - cos` of the angle between the sides.
        let p = anchor(1, 1);
        let (d_f, d_b) = (off_left(p), off_bot(p));
        let c = Vec3::Z.dot(n_bot);
        // each distance is a dot product of a unit normal with a difference of points of
        // size at most 2 (error at most γ_3 of 2 + 2u), and each identity sums four of
        // them plus each move's own rounding (a product and a difference per coordinate):
        // 64 ε bounds the lot
        let rnd = 64.0 * f64::EPSILON;
        let gap = d_f - d_b;
        let mean_gap = off_left(mean) - off_bot(mean);
        assert!((mean_gap - gap).abs() <= rnd, "{mean_gap} vs {gap}");
        let face_gap = off_left(left) - off_bot(left);
        assert!(
            (face_gap - (gap - (1.0 - c) * d_f)).abs() <= rnd,
            "{face_gap} vs {gap} - (1 - {c}) {d_f}"
        );
        let rise = off_bot(left).abs() - off_bot(mean).abs();
        assert!(
            rise <= off_left(mean).abs() + (1.0 - c) * d_f.abs() + rnd,
            "the blend side's miss rose by {rise}, more than the face side's {} gave up",
            off_left(mean).abs()
        );
        // and the transfer is real: the face side's whole miss went to the blend side
        assert!(rise > 0.5 * off_left(mean).abs(), "{rise}");
    }

    /// WR-613: `grade_corner_spans` halves the first knot span toward each corner between
    /// a face side and a blend side, in the direction the blend side runs, `grade` times,
    /// and leaves the surface's shape alone.
    #[test]
    fn wr_613_corner_spans_are_graded_along_the_blend_side() {
        let net: Vec<Vec<CPoint>> = (0..5)
            .map(|i| {
                (0..5)
                    .map(|j| {
                        let z = 0.01 * f64::from((i + 1) * (j + 2));
                        CPoint::new(f64::from(i) / 4.0, f64::from(j) / 4.0, z, NOW)
                    })
                    .collect()
            })
            .collect();
        let knots = vec![0.0, 0.0, 0.0, 0.0, 0.5, 1.0, 1.0, 1.0, 1.0];
        let patch = BSplineSurface::from_nurb(
            Surface::new(net, 3, 3, knots.clone(), knots).unwrap(),
            false,
        );
        let graded = |face_sides: u32, grade: u32| {
            let mut p = patch.clone();
            grade_corner_spans(&mut p, face_sides, grade).unwrap();
            let u = p.knots(SurfParamType::U, None).unwrap().0;
            let v = p.knots(SurfParamType::V, None).unwrap().0;
            (p, u, v)
        };
        // left a face side, bottom and top blend sides (running along u): u's first span
        // halved twice
        let (p, u, v) = graded(1 << LEFT, 2);
        assert_eq!(u, [0.0, 0.125, 0.25, 0.5, 1.0]);
        assert_eq!(v, [0.0, 0.5, 1.0]);
        let k = crate::Kernel::default();
        let at = |q: &BSplineSurface, s: f64, t: f64| {
            crate::surface::surface::p1::evaluate_1st_derivatives(
                &k,
                q,
                Point2::new(s, t),
                Side::Left,
                Side::Left,
            )
            .unwrap()
            .0
        };
        for (s, t) in [(0.1, 0.2), (0.6, 0.9), (0.01, 0.99)] {
            let (a, b) = (at(&patch, s, t), at(&p, s, t));
            // knot insertion only re-expresses the surface: rounding on coordinates < 1
            assert!(a.distance(b) <= 1e-14, "{a:?} {b:?}");
        }
        // top a face side, left and right blend sides (running along v): v's last span
        // halved three times
        let (_, u, v) = graded(1 << TOP, 3);
        assert_eq!(u, [0.0, 0.5, 1.0]);
        assert_eq!(v, [0.0, 0.5, 0.75, 0.875, 0.9375, 1.0]);
        // no face side, every side one, or grade 0: no knot
        for (face_sides, grade) in [(0, 3), (0b1111, 3), (1 << LEFT, 0)] {
            let (_, u, v) = graded(face_sides, grade);
            assert_eq!((u.len(), v.len()), (3, 3));
        }
        // a face side and its blend sides at both ends: both ends graded, each once
        let (_, u, v) = graded((1 << BOT) | (1 << TOP), 1);
        assert_eq!(u, [0.0, 0.5, 1.0]);
        assert_eq!(v, [0.0, 0.25, 0.5, 0.75, 1.0]);
    }

    /// WR-613: the limit a candidate is held to is the largest proved lower bound of the
    /// shipped patch's angle over its sides with a surface, capped at the target
    /// ([`seam_limit`]; none where nothing is proved, or a NaN); the screen
    /// ([`read_within`]) passes a candidate only where every side with a surface reads at
    /// or below that limit, so one side may rise while the largest angle does not, and a
    /// side that reads nothing, or a NaN, refuses it.
    #[test]
    fn wr_613_face_sided_patch_is_held_to_the_shipped_patchs_largest_angle() {
        use SideSeam::{Free, Read};
        let target = 8.7e-3;
        let surfaced = [true, true, true, false];
        // the shipped patch's proved lower bounds: its largest angle is at least 6.2e-3,
        // so a candidate within that on every side has no larger largest angle
        let bar = [Some(3.3e-3), Some(4.9e-3), Some(6.2e-3), None];
        assert_eq!(seam_limit(target, &bar, surfaced), Some(6.2e-3));
        // a free side's bound does not count; the target caps the limit
        assert_eq!(
            seam_limit(target, &[Some(1e-3), None, None, Some(9e-3)], surfaced),
            Some(1e-3)
        );
        assert_eq!(
            seam_limit(target, &[Some(9e-3), None, None, None], surfaced),
            Some(target)
        );
        // nothing proved of the shipped patch (or a NaN): no limit, nothing is taken
        assert_eq!(seam_limit(target, &[None; 4], surfaced), None);
        assert_eq!(
            seam_limit(target, &[Some(f64::NAN), None, None, None], surfaced),
            None
        );
        // the screen: every side with a surface read at or below the limit; a side may
        // rise (here the blend side, to the limit) while the largest angle falls
        let limit = 6.2e-3;
        assert!(read_within(
            &[
                Read(Some(5.9e-3)),
                Read(Some(6.2e-3)),
                Read(Some(1e-4)),
                Free
            ],
            limit
        ));
        assert!(!read_within(
            &[
                Read(Some(5.9e-3)),
                Read(Some(6.3e-3)),
                Read(Some(1e-4)),
                Free
            ],
            limit
        ));
        assert!(!read_within(
            &[Read(None), Read(Some(1e-3)), Read(Some(1e-4)), Free],
            limit
        ));
        assert!(!read_within(
            &[Read(Some(f64::NAN)), Read(Some(1e-3)), Free, Free],
            limit
        ));
    }

    /// A planar triangle as a cubic patch at `at`, its top side (v = 1) collapsed to the
    /// apex, in the plane `z = 0.3 x + 0.2 y` (relative to `at`), so its normal is
    /// computed with rounding; with the plane as neighbour on its other three sides (UV
    /// lines across it), as `CreateCornerBlend` pads a three-sided corner.
    fn far_triangle(at: Vec3) -> (BSplineSurface, SmSurface, Vec<Option<BSplineCurve>>) {
        let plane_z = |x: f64, y: f64| 0.3 * x + 0.2 * y;
        let net: Vec<Vec<CPoint>> = (0..=3)
            .map(|i| {
                (0..=3)
                    .map(|j| {
                        let (a, b) = (f64::from(i) / 3.0, f64::from(j) / 3.0);
                        let (x, y) = (0.5 * b + a * (1.0 - b), b);
                        CPoint::new(at.x + x, at.y + y, at.z + plane_z(x, y), NOW)
                    })
                    .collect()
            })
            .collect();
        let knots = vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0];
        let patch = BSplineSurface::from_nurb(
            Surface::new(net, 3, 3, knots.clone(), knots).unwrap(),
            false,
        );
        let net: Vec<Vec<CPoint>> = [-1.0, 2.0]
            .iter()
            .map(|&x| {
                [-1.0, 2.0]
                    .iter()
                    .map(|&y| CPoint::new(at.x + x, at.y + y, at.z + plane_z(x, y), NOW))
                    .collect()
            })
            .collect();
        let lin = vec![0.0, 0.0, 1.0, 1.0];
        let plane =
            BSplineSurface::from_nurb(Surface::new(net, 1, 1, lin.clone(), lin).unwrap(), false);
        let uv = BSplineCurve::create_line_segment(
            2,
            Point3::new(0.2, 0.2, 0.0),
            Point3::new(0.8, 0.8, 0.0),
        )
        .unwrap();
        let uvs = vec![Some(uv.clone()), Some(uv.clone()), Some(uv), None];
        (patch, SmSurface::from(plane), uvs)
    }

    /// A candidate whose certification would need more piece bounds than its budget is
    /// refused (WR-613): the budget only bounds the work. The triangle lies in its
    /// neighbour's plane, so along a line in that plane the largest angle is proved 0 with
    /// the kernel's budget, [`CERTIFY_PIECES`]; with fewer piece bounds than the
    /// certification has starting pieces nothing is proved and the same candidate is not
    /// taken ([`certified_within`] with that budget).
    #[test]
    fn wr_613_a_candidate_past_the_certification_budget_is_refused() {
        use SideSeam::{Free, Read};
        let k = &crate::Kernel::default();
        let (patch, plane, uvs) = far_triangle(Vec3::new(0.0, 0.0, 0.0));
        let plane_z = |x: f64, y: f64| 0.3 * x + 0.2 * y;
        let line = BSplineCurve::create_line_segment(
            3,
            Point3::new(0.3, 0.2, plane_z(0.3, 0.2)),
            Point3::new(0.6, 0.4, plane_z(0.6, 0.4)),
        )
        .unwrap();
        let curves = vec![SmCurve::from(line.clone()); 4];
        let surfaces = [Some(&plane), None, None, None];
        let sides = CoonsSides {
            curves: &curves,
            uv_curves: &uvs,
            surfaces: &surfaces,
            face_sides: 0,
        };
        let seams = [Read(Some(0.0)), Free, Free, Free];
        let limit = 1.0e-3;
        assert!(certified_within(k, &patch, &seams, limit, &sides, CERTIFY_PIECES).unwrap());
        for budget in [0, crate::query::seam_bound::WITHIN_PIECES - 1] {
            assert!(
                !certified_within(k, &patch, &seams, limit, &sides, budget).unwrap(),
                "budget {budget}"
            );
        }
    }

    /// The face-sided attempt never fails a corner the shipped patch builds (WR-613): an
    /// error inside it (here building the face-sided patch from three sides, as
    /// [`BSplineSurface::create_coons_patch_on_faces`] refuses) returns the shipped patch
    /// bit for bit, while the kernel's unported and cancelled statuses are passed on and a
    /// taken candidate is returned.
    #[test]
    fn wr_613_an_error_in_the_face_sided_attempt_keeps_the_shipped_patch() {
        let k = &crate::Kernel::default();
        let (bar, plane, uvs) = far_triangle(Vec3::new(0.0, 0.0, 0.0));
        let side = BSplineCurve::create_line_segment(
            3,
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(1.0, 0.0, 0.3),
        )
        .unwrap();
        let curves = vec![SmCurve::from(side.clone()); 4];
        let surfaces = [Some(&plane); 4];
        let sides = CoonsSides {
            curves: &curves,
            uv_curves: &uvs,
            surfaces: &surfaces,
            face_sides: 1 << LEFT,
        };
        // the attempt does fail: three sides are no Coons patch
        let three = vec![side.clone(); 3];
        assert!(BSplineSurface::create_coons_patch_on_faces(
            1e-6,
            false,
            &mut three.clone(),
            &mut Vec::new(),
            COONS_FACE_LEFT,
        )
        .is_err());
        let kept = face_sided_or_bar(
            k,
            1e-6,
            (three, Vec::new()),
            COONS_FACE_LEFT,
            &sides,
            bar.clone(),
            1e-3,
        )
        .expect("an error in the attempt keeps the shipped patch");
        assert_eq!(
            kept.gw_nurb(),
            bar.gw_nurb(),
            "the shipped patch, bit for bit"
        );
        assert_eq!(kept.is_rational(), bar.is_rational());

        // the mapping itself: any other error keeps the bar; unported and cancelled are
        // passed on; a taken candidate is returned
        let other = Err(SolidError::invalid_input("test", "a failed attempt"));
        assert!(matches!(keep_bar_on_error(other), Ok(None)));
        let unported = Err(SolidError::unported("sm_Test", "test.unit"));
        assert!(matches!(
            keep_bar_on_error(unported),
            Err(SolidError::Unported { .. })
        ));
        let cancelled = Err(SolidError::Cancelled { operation: "test" });
        assert!(matches!(
            keep_bar_on_error(cancelled),
            Err(SolidError::Cancelled { .. })
        ));
        let taken = keep_bar_on_error(Ok(Some(bar.clone()))).unwrap();
        assert_eq!(
            taken.map(|t| t.gw_nurb().cloned()),
            Some(bar.gw_nurb().cloned())
        );
    }

    /// Near a collapsed corner far from the origin the patch normal is lost in rounding:
    /// the stations whose cross product is within its rounding bound of zero are left out
    /// (bound `PI`), so they neither decide nor tie; every other station is kept with its
    /// angle and bound. Measured with corner stations at both ends of every side, so that
    /// stations next to the apex are measured (the kernel places none there,
    /// [`coons_corner_stations`]).
    #[test]
    fn coons_side_angle_leaves_out_a_collapsed_corner() {
        let k = &crate::Kernel::default();
        let (patch, plane, uvs) = far_triangle(Vec3::new(1e8, 1e8, 1e8));
        let surfaces = [Some(&plane), Some(&plane), Some(&plane), None];
        let frames = coons_side_frames_at(k, &patch, &uvs, &surfaces, |_| [true, true]).unwrap();
        let mut log = Vec::new();
        let angle = coons_side_angle(&patch, &frames, Some(&mut log)).unwrap();
        assert!(
            angle.sides[TOP].is_none(),
            "the collapsed side has no surface"
        );
        for ii in [LEFT, RIGHT] {
            let st: Vec<&CoonsStationLog> = log.iter().filter(|s| s.side == ii).collect();
            // the apex itself has no certified normal (its `du` is rounding of size `1e-8`
            // here, so it may get past the scale test); next to it the bound is PI too
            let apex = st
                .iter()
                .find(|s| s.s == 1.0)
                .expect("a station at the apex");
            assert_eq!(apex.err, PI, "side {ii}: a certified normal at the apex");
            assert!(
                st.iter()
                    .any(|s| s.angle.is_some() && s.err == PI && s.s > 0.999),
                "side {ii}: no station next to the apex left out"
            );
            let side = angle.sides[ii].as_ref().expect("the side has a surface");
            assert_eq!(side.len(), st.len(), "side {ii}: one angle a station");
            for (a, s) in side.iter().zip(&st) {
                let expect = s.angle.and_then(|angle| certified_station(angle, s.err));
                assert_eq!(*a, expect, "side {ii} at {}", s.s);
            }
            assert!(
                side.iter().flatten().count() > 20,
                "side {ii}: few certified stations"
            );
        }
    }

    /// Corner stations go only at a corner the loop fixes: the triangle's top side has no
    /// surface (a collapsed side), so its left and right sides get corner stations at
    /// their bottom ends and none towards the apex, where only the span stations remain;
    /// its bottom side, between two fixed corners, gets them at both ends.
    #[test]
    fn no_corner_stations_at_a_collapsed_corner() {
        let k = &crate::Kernel::default();
        let (patch, plane, uvs) = far_triangle(Vec3::new(0.0, 0.0, 0.0));
        let surfaces = [Some(&plane), Some(&plane), Some(&plane), None];
        for ii in [LEFT, RIGHT] {
            assert_eq!(coons_fixed_corners(&surfaces, ii), [true, false]);
        }
        assert_eq!(coons_fixed_corners(&surfaces, BOT), [true, true]);
        let along = Extent1d::from_min_max(0.0, 1.0);
        let spans: Vec<f64> = (0..=1024).map(|i| f64::from(i) / 1024.0).collect();
        let on_span = |s: f64| spans.contains(&s);
        let frames = coons_side_frames(k, &patch, &uvs, &surfaces).unwrap();
        for ii in [LEFT, RIGHT, BOT] {
            let stations: Vec<f64> = frames.sides[ii]
                .as_ref()
                .unwrap()
                .iter()
                .map(|f| f.0)
                .collect();
            let all = coons_common_stations(&patch, SurfParamType::V, &along, [true, true]);
            // near the start the corner stations are there on every side
            assert!(stations.iter().any(|&s| s > 0.0 && s < 1e-5), "side {ii}");
            let near_end = stations.iter().filter(|&&s| s > 1.0 - 1.0 / 1024.0);
            if ii == BOT {
                assert_eq!(stations, all, "side {ii}");
            } else {
                // towards the apex only the span stations: the end itself
                assert!(near_end.copied().all(on_span), "side {ii}");
                assert!(stations.iter().all(|s| all.contains(s)), "side {ii}");
                assert!(stations.len() < all.len(), "side {ii}");
            }
        }
    }

    /// A patch with no certified station keeps the unrefined patch: at `1e13` from the
    /// origin every station's rounding bound is `PI`, and no refined copy can be shown
    /// no worse than it.
    #[test]
    fn a_patch_with_no_certified_station_is_kept() {
        let k = &crate::Kernel::default();
        let (patch, plane, uvs) = far_triangle(Vec3::new(1e13, 1e13, 1e13));
        let surfaces = [Some(&plane), Some(&plane), Some(&plane), None];
        let frames = coons_side_frames(k, &patch, &uvs, &surfaces).unwrap();
        let angle = coons_side_angle(&patch, &frames, None).unwrap();
        assert!(angle.sides.iter().flatten().flatten().all(Option::is_none));
        assert_eq!(angle.sup(), None);
        let kept = make_coons_patch_tangent_to_sides(k, &patch, &uvs, &surfaces, 0.0).unwrap();
        assert!(kept.is_none(), "a refined copy replaced the patch");
    }

    /// One side of station angles, every station certified.
    fn side_of(angles: &[(f64, f64)]) -> Vec<StationAngle> {
        angles.iter().map(|&a| Some(a)).collect()
    }

    /// A [`SideAngle`] with one station a side.
    fn one_station(sides: [Option<(f64, f64)>; 4]) -> SideAngle {
        SideAngle {
            sides: sides.map(|s| s.map(|a| side_of(&[a]))),
        }
    }

    /// M4 (review of WR-713): a bound of `PI / 2` or more bounds nothing (the exact angle
    /// lies in `[0, PI / 2]`), so such a station is not certified; the old rule kept every
    /// bound below `PI`.
    #[test]
    fn a_bound_of_a_right_angle_certifies_nothing() {
        let half = std::f64::consts::FRAC_PI_2;
        assert_eq!(certified_station(0.3, half), None);
        assert_eq!(certified_station(0.3, 2.0), None);
        assert_eq!(certified_station(0.3, f64::NAN), None);
        let below = next_down(half);
        assert_eq!(certified_station(0.3, below), Some((0.3, below)));
    }

    /// M5 (review of WR-713): every candidate is measured at the same stations, which
    /// hold every station of the bare patch and of each refinement; a side measured at
    /// other stations does not compare.
    #[test]
    fn candidates_are_measured_at_common_stations() {
        let (patch, _, _) = far_triangle(Vec3::new(0.0, 0.0, 0.0));
        let along = Extent1d::from_min_max(0.0, 1.0);
        let common = coons_common_stations(&patch, SurfParamType::U, &along, [true, true]);
        assert!(common.windows(2).all(|w| w[0] < w[1]), "not ascending");
        let knots = [0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0];
        let mut levels = vec![knots.to_vec()];
        levels.extend(COONS_REFINEMENTS.map(|spans| refinement_knots(&knots, spans)));
        for level in &levels {
            for s in coons_stations(Some(level), 1, &along, [true, true]) {
                assert!(common.contains(&s), "station {s} missing");
            }
        }
        // a peak the held copy sees only at a station the candidate is not measured at
        // is not compared away
        let held = [Some((0.2, 1e-9)), Some((0.8, 1e-9)), Some((0.2, 1e-9))];
        assert_eq!(
            compare_side(&[Some((0.1, 1e-9)), Some((0.1, 1e-9))], &held, 0.0),
            SideVerdict::Uncertified
        );
        let cand = [Some((0.1, 1e-9)), Some((0.9, 1e-9)), Some((0.1, 1e-9))];
        assert_eq!(compare_side(&cand, &held, 0.0), SideVerdict::Worse);
    }

    /// M3 (review of WR-713): a candidate that loses a station the held copy certifies is
    /// not shown no worse there, whatever its other stations read; a station only the
    /// candidate certifies constrains nothing.
    #[test]
    fn a_lost_certification_is_not_better() {
        let held = [Some((0.5, 1e-9)), Some((0.9, 1e-9))];
        assert_eq!(
            compare_side(&[Some((0.1, 1e-9)), None], &held, COONS_RESOLUTION),
            SideVerdict::Uncertified
        );
        let held_angle = SideAngle {
            sides: [Some(side_of(&[(0.5, 1e-9)])), None, None, None],
        };
        let lost = SideAngle {
            sides: [Some(vec![None]), None, None, None],
        };
        assert!(!lost.no_worse_than(&held_angle, COONS_RESOLUTION));
        let gained = SideAngle {
            sides: [Some(vec![None]), None, None, None],
        };
        assert!(held_angle.no_worse_than(&gained, COONS_RESOLUTION));
    }

    /// M2 (review of WR-713): a side certainly worse vetoes a candidate even where its
    /// largest angle over all sides improves (0.9 down to 0.5).
    #[test]
    fn a_worse_side_vetoes_a_better_maximum() {
        let held = one_station([Some((0.9, 1e-6)), Some((0.1, 1e-6)), None, None]);
        let cand = one_station([Some((0.5, 1e-6)), Some((0.4, 1e-6)), None, None]);
        assert!(cand.sup() < held.sup());
        assert_eq!(
            cand.verdicts(&held, COONS_RESOLUTION),
            [
                SideVerdict::NoWorse,
                SideVerdict::Worse,
                SideVerdict::NoWorse,
                SideVerdict::NoWorse
            ]
        );
        assert!(!coons_takes(&[held], &cand));
    }

    /// M1 (review of WR-713): each candidate must be no worse than every copy held, not
    /// only the last: two rises of 0.004 radians, each a tie with the copy before (within
    /// both bounds of 0.002 and within the resolution), would carry the chosen copy
    /// 0.008 above the bare patch, which is certainly worse than it.
    #[test]
    fn a_chain_of_ties_does_not_drift() {
        let bare = one_station([None, Some((1.000, 2e-3)), None, None]);
        let first = one_station([None, Some((1.004, 2e-3)), None, None]);
        let second = one_station([None, Some((1.008, 2e-3)), None, None]);
        assert!(coons_takes(std::slice::from_ref(&bare), &first));
        assert!(second.no_worse_than(&first, COONS_RESOLUTION));
        assert!(!coons_takes(&[bare, first], &second));
    }

    /// B2 (review of WR-713): a comparison the bounds leave undecided does not take the
    /// candidate. `Endcap_corner_blend_3`'s left side reads 1.566 within 1.03 on the bare
    /// patch: a refined copy reading 1.2 within 1.0 there is not shown better, and its
    /// bottom side (1.1353 against 1.0752, each within 0.0034) is certainly worse.
    #[test]
    fn an_undecided_side_is_not_no_worse() {
        let bare = one_station([Some((1.566, 1.03)), Some((1.0752, 0.0034)), None, None]);
        let refined = one_station([Some((1.2, 1.0)), Some((1.0752, 0.0034)), None, None]);
        assert_eq!(
            refined.verdicts(&bare, COONS_RESOLUTION)[LEFT],
            SideVerdict::Undecided
        );
        assert!(!coons_takes(std::slice::from_ref(&bare), &refined));
        let worse = one_station([Some((1.2, 1.0)), Some((1.1353, 0.0034)), None, None]);
        assert_eq!(
            worse.verdicts(&bare, COONS_RESOLUTION)[BOT],
            SideVerdict::Worse
        );
        // a tie within the resolution, every side decided, takes the finer copy
        let tie = one_station([None, Some((1.0752 + 1e-3, 0.0034)), None, None]);
        let bare_bot = one_station([None, Some((1.0752, 0.0034)), None, None]);
        assert!(coons_takes(&[bare_bot], &tie));
    }

    /// A rise certainly above the held copy but within the resolution does not veto a
    /// copy whose largest angle is certainly lower by more than the resolution:
    /// `blend_crossing`'s crease corner (the solidcore-ops test
    /// `a_round_ending_at_a_crease_is_not_refused_over_rounds_it_never_reaches`), whose
    /// bare patch reads 0 along its right side and 12 and 29 degrees along the others,
    /// against 0.40, 0.32 and 0.31 degrees on the 64-span copy. A rise past the
    /// resolution still vetoes, and so does a rise within it that lowers no seam
    /// (analytic064's torus corner: every refined copy 6e-5 radians above the bare patch
    /// on two sides, equal on the others).
    #[test]
    fn a_certain_rise_within_the_resolution_trades_only_for_a_lower_seam() {
        let bare = one_station([
            Some((0.215_204, 5.01e-7)),
            Some((0.499_652, 1.19e-7)),
            Some((0.0, 1.20e-6)),
            None,
        ]);
        let finer = one_station([
            Some((0.005_665, 2.51e-6)),
            Some((0.005_362, 1.20e-7)),
            Some((0.006_924, 5.53e-6)),
            None,
        ]);
        let (_, finer_hi) = station_enclosure((0.006_924, 5.53e-6));
        let (_, bare_hi) = station_enclosure((0.0, 1.20e-6));
        assert!(
            finer_hi - 2.0 * 5.53e-6 > bare_hi,
            "the rise is not certain"
        );
        assert_eq!(
            finer.verdicts(&bare, COONS_RESOLUTION),
            [
                SideVerdict::NoWorse,
                SideVerdict::NoWorse,
                SideVerdict::Rises,
                SideVerdict::NoWorse
            ]
        );
        assert!(finer.lowers_sup(&bare, COONS_RESOLUTION));
        assert!(coons_takes(std::slice::from_ref(&bare), &finer));
        // the same rise without the lower seam: the bare patch's other sides as low
        let flat = one_station([
            Some((0.005_665, 2.51e-6)),
            Some((0.005_362, 1.20e-7)),
            Some((0.0, 1.20e-6)),
            None,
        ]);
        assert!(!finer.lowers_sup(&flat, COONS_RESOLUTION));
        assert!(!coons_takes(std::slice::from_ref(&flat), &finer));
        // analytic064: two sides certainly 6e-5 above, the others equal, no lower seam
        let torus = one_station([
            Some((0.517_153_939_750_907, 6.3e-10)),
            Some((0.517_153_939_750_907, 6.3e-10)),
            Some((0.517_153_939_749_756, 5.0e-10)),
            Some((0.517_153_939_749_756, 5.0e-10)),
        ]);
        let refined = one_station([
            Some((0.517_214_025_819_062, 6.3e-10)),
            Some((0.517_153_939_750_907, 6.3e-10)),
            Some((0.517_214_025_817_678, 5.0e-10)),
            Some((0.517_153_939_749_756, 5.0e-10)),
        ]);
        assert_eq!(
            refined.verdicts(&torus, COONS_RESOLUTION),
            [
                SideVerdict::Rises,
                SideVerdict::NoWorse,
                SideVerdict::Rises,
                SideVerdict::NoWorse
            ]
        );
        assert!(!coons_takes(&[torus], &refined));
        let past = one_station([
            Some((0.005_665, 2.51e-6)),
            Some((0.005_362, 1.20e-7)),
            Some((COONS_RESOLUTION + 1e-4, 5.53e-6)),
            None,
        ]);
        assert_eq!(
            past.verdicts(&bare, COONS_RESOLUTION)[RIGHT],
            SideVerdict::Worse
        );
        assert!(!coons_takes(&[bare], &past));
    }

    /// `lowers_sup` compares the candidate's upper end with the held copy's lower end
    /// less the resolution, rounded down a step: a candidate is certainly lower by more
    /// than the resolution only then. Swapping either end, or dropping the step, trades
    /// a rise for a seam that is not certainly lower.
    #[test]
    fn lowers_sup_compares_the_candidate_upper_end_with_the_held_lower_end() {
        let res = COONS_RESOLUTION;
        let held_station = (0.5, 0.1);
        let held = one_station([Some(held_station), None, None, None]);
        let (h_lo, h_hi) = station_enclosure(held_station);
        let edge = h_lo - res;
        // the candidate's enclosure straddles `h_lo - res`, below `h_hi - res`: by the
        // held copy's upper end, or by the candidate's lower end, it would trade
        let straddle = (edge, 0.05);
        let (c_lo, c_hi) = station_enclosure(straddle);
        assert!(c_lo < edge && edge < c_hi && c_hi < h_hi - res);
        assert!(!one_station([Some(straddle), None, None, None]).lowers_sup(&held, res));
        // an exact candidate whose upper end is `edge` itself: not below it by a step
        let at_edge = (next_down(edge), 0.0);
        assert_eq!(station_enclosure(at_edge).1, edge);
        assert!(!one_station([Some(at_edge), None, None, None]).lowers_sup(&held, res));
        // a step lower: certainly lower by more than the resolution
        let below = (next_down(next_down(edge)), 0.0);
        assert_eq!(station_enclosure(below).1, next_down(edge));
        assert!(one_station([Some(below), None, None, None]).lowers_sup(&held, res));
    }

    /// A tie of the largest angles hides a side read precisely: `vase_rev_corner_blend_3`'s
    /// refined copies tie the bare patch within the radian that the left and right sides'
    /// bounds leave, while their bottom side is certainly ten degrees worse.
    #[test]
    fn a_tie_does_not_hide_a_worse_side() {
        let bare = one_station([
            Some((0.0059, 1.38)),
            Some((1.3896, 2.6e-5)),
            Some((1.5705, 1.41)),
            None,
        ]);
        let finer = one_station([
            Some((0.1565, 1.16)),
            Some((1.570_779, 3.3e-5)),
            Some((1.570_780, 1.01)),
            None,
        ]);
        assert_eq!(
            finer.verdicts(&bare, COONS_RESOLUTION)[BOT],
            SideVerdict::Worse
        );
        assert!(!coons_takes(std::slice::from_ref(&bare), &finer));
    }

    #[test]
    fn skinned_surface_needs_sections() {
        let k = &crate::Kernel::default();
        let r = BSplineSurface::create_skinned_surface(k, &[], SkinnedSurfaceOptions::default());
        assert!(matches!(r, Err(SolidError::InvalidInput { .. })));
        // a spine asked for without the rail
        let spine = SkinnedSurfaceOptions {
            rail1_used_as_spine_curve: true,
            ..SkinnedSurfaceOptions::default()
        };
        let r = BSplineSurface::create_skinned_surface(k, &[], spine);
        assert_b_spline(
            &r.unwrap_err(),
            BSplineFailure::SpineRailMissing,
            SM_ERR_NULL_POINTER,
        );
        // a spine rail without the intersections: upstream's NER, 1006
        let mut rail =
            BSplineCurve::create_line_segment(3, Point3::ZERO, Point3::new(1.0, 0.0, 0.0)).unwrap();
        let spine = SkinnedSurfaceOptions {
            rail1: Some(&mut rail),
            rail1_used_as_spine_curve: true,
            ..SkinnedSurfaceOptions::default()
        };
        let r = BSplineSurface::create_skinned_surface(k, &[], spine);
        assert_b_spline(
            &r.unwrap_err(),
            BSplineFailure::RailIntersectionsMissing,
            SM_ERR_NULL_POINTER,
        );
        // a rail without the intersections and no spine: the same cause, upstream's 1001
        let mut rail =
            BSplineCurve::create_line_segment(3, Point3::ZERO, Point3::new(1.0, 0.0, 0.0)).unwrap();
        let rails = SkinnedSurfaceOptions {
            rail1: Some(&mut rail),
            ..SkinnedSurfaceOptions::default()
        };
        let r = BSplineSurface::create_skinned_surface(k, &[], rails);
        assert_b_spline(
            &r.unwrap_err(),
            BSplineFailure::RailIntersectionsMissing,
            crate::error::SM_ERR,
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
