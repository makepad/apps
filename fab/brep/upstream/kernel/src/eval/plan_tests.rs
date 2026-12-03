
    use crate::math::det;
use super::*;

    fn close(a: Vec3, b: Vec3, tol: f64) -> bool {
        a.dist(b) <= tol
    }

    fn line(a: Vec3, b: Vec3) -> EvalCurve {
        EvalCurve {
            degree: 1,
            knots: vec![0.0, 0.0, 1.0, 1.0],
            ctrl: vec![[a.x, a.y, a.z, 1.0], [b.x, b.y, b.z, 1.0]],
        }
    }

    const IDENTITY: [[f64; 4]; 3] = [
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
    ];

    #[test]
    fn analytic_surface_jets_recover_polynomial_mixed_derivatives() {
        let mut ctrl = Vec::new();
        for j in 0..3 {
            for i in 0..3 {
                let (x, y) = (i as f64 / 2.0, j as f64 / 2.0);
                let z =
                    if i == 2 { 0.4 } else { 0.0 } - if j == 2 { 0.2 } else { 0.0 } + 0.1 * x * y;
                ctrl.push([x, y, z, 1.0]);
            }
        }
        let s = EvalSurface::Nurbs {
            degree: [2, 2],
            knots: [vec![0., 0., 0., 1., 1., 1.], vec![0., 0., 0., 1., 1., 1.]],
            count: [3, 3],
            ctrl,
            closed: [false, false],
        };
        for (u, v) in [(0., 0.), (0.23, 0.71), (1., 1.)] {
            let jet = s.jet(u, v).unwrap();
            assert!(close(
                jet.point,
                Vec3::new(u, v, 0.4 * u * u - 0.2 * v * v + 0.1 * u * v),
                1e-12
            ));
            assert!(close(jet.du, Vec3::new(1., 0., 0.8 * u + 0.1 * v), 1e-12));
            assert!(close(jet.dv, Vec3::new(0., 1., -0.4 * v + 0.1 * u), 1e-12));
            assert!(close(jet.duu, Vec3::Z * 0.8, 1e-12));
            assert!(close(jet.duv, Vec3::Z * 0.1, 1e-12));
            assert!(close(jet.dvv, Vec3::Z * (-0.4), 1e-12));
            let (p, du, dv) = s.derivs(u, v).unwrap();
            assert!(
                close(jet.point, p, 1e-12) && close(jet.du, du, 1e-12) && close(jet.dv, dv, 1e-12)
            );
        }
        assert!(s.jet(f64::NAN, 0.0).is_none());
        let mut invalid = s.clone();
        if let EvalSurface::Nurbs { count, .. } = &mut invalid {
            *count = [usize::MAX, 2];
        }
        assert!(invalid.jet(0.0, 0.0).is_none());
    }
    #[test]
    fn rational_and_revolved_jets_measure_the_full_cylinder_curvature_tensor() {
        let w = std::f64::consts::FRAC_1_SQRT_2;
        let s = EvalSurface::Nurbs {
            degree: [2, 1],
            knots: [vec![0., 0., 0., 1., 1., 1.], vec![0., 0., 1., 1.]],
            count: [3, 2],
            ctrl: vec![
                [3., 0., 0., 1.],
                [3. * w, 3. * w, 0., w],
                [0., 3., 0., 1.],
                [3., 0., 5., 1.],
                [3. * w, 3. * w, 5. * w, w],
                [0., 3., 5., 1.],
            ],
            closed: [false, false],
        };
        for u in [0.0, 0.13, 0.56, 1.0] {
            let jet = s.jet(u, 0.37).unwrap();
            let around = jet.du.normalized().unwrap();
            assert!((jet.curvature(around, around).unwrap() + 1.0 / 3.0).abs() < 1e-12);
            assert!(jet.curvature(Vec3::Z, Vec3::Z).unwrap().abs() < 1e-12);
            assert!(jet.curvature(around, Vec3::Z).unwrap().abs() < 1e-12);
        }
        for swap in [false, true] {
            let s = EvalSurface::Revolved {
                profile: line(Vec3::new(3., 0., 0.), Vec3::new(3., 0., 5.)),
                origin: Vec3::ZERO,
                axis: Vec3::Z,
                transform: IDENTITY,
                swap,
            };
            let (u, v) = if swap { (0.8, 0.4) } else { (0.4, 0.8) };
            let jet = s.jet(u, v).unwrap();
            let around = Vec3::new(-det::sin(0.8_f64), det::cos(0.8_f64), 0.);
            assert!((jet.curvature(around, around).unwrap().abs() - 1.0 / 3.0).abs() < 1e-12);
            assert!(jet.curvature(around, Vec3::Z).unwrap().abs() < 1e-12);
            let (p, du, dv) = s.derivs(u, v).unwrap();
            assert!(
                close(jet.point, p, 1e-12) && close(jet.du, du, 1e-12) && close(jet.dv, dv, 1e-12)
            );
        }
        let curve = line(Vec3::new(1., 2., 3.), Vec3::new(3., 5., 7.));
        for t in [-0.2, 0., 0.5, 1., 1.3] {
            let jet = curve.jet(t).unwrap();
            assert!(close(
                jet.point,
                Vec3::new(1., 2., 3.) + Vec3::new(2., 3., 4.) * t,
                1e-12
            ));
            assert!(close(jet.second, Vec3::ZERO, 1e-12));
        }
    }

    #[test]
    fn a_translated_regular_boundary_keeps_its_normal() {
        let base = det::powi(2.0_f64, 47);
        let surface = EvalSurface::nurbs(
            [1, 1],
            [vec![0.0, 0.0, 1e-6, 1e-6], vec![0.0, 0.0, 1e-6, 1e-6]],
            [2, 2],
            vec![
                [base, base, base, 1.0],
                [base, base + 1.0, base, 1.0],
                [base, base, base + 1.0, 1.0],
                [base, base + 1.0, base + 1.0, 1.0],
            ],
        );
        assert!(surface.eval(0.0, 0.0).1.dist(Vec3::X) < 1e-12);
    }

    #[test]
    fn rational_second_order_poles_keep_their_normal_at_every_scale_and_orientation() {
        for degree in [2, 6, MAX_SPLINE_DEGREE] {
            for scale in [1e-7, 1.0, 1e7] {
                for rational in [false, true] {
                    for reverse in [false, true] {
                        for swap in [false, true] {
                            let degrees = if swap { [1, degree] } else { [degree, 1] };
                            let counts = degrees.map(|d| d + 1);
                            let knots = degrees.map(|d| {
                                std::iter::repeat_n(0.0, d + 1)
                                    .chain(std::iter::repeat_n(1.0, d + 1))
                                    .collect()
                            });
                            let mut controls = Vec::new();
                            for j in 0..counts[1] {
                                for i in 0..counts[0] {
                                    let (r, t) = if swap { (j, i) } else { (i, j) };
                                    let r = if reverse { degree - r } else { r };
                                    let x = r as f64 / degree as f64;
                                    let z = (r * r.saturating_sub(1)) as f64
                                        / (degree * (degree - 1)) as f64
                                        * t as f64;
                                    let w = if rational {
                                        1.0 + 0.1 * (r % 3) as f64
                                    } else {
                                        1.0
                                    };
                                    controls.push([
                                        scale * (7.0 + x) * w,
                                        scale * 2.0 * w,
                                        scale * (5.0 + z) * w,
                                        w,
                                    ]);
                                }
                            }
                            // The entire rational surface is in y=2*scale; its
                            // positive-r side has outward normal -Y. At r=0 the
                            // cross product vanishes quadratically, not linearly.
                            let surface = EvalSurface::nurbs(degrees, knots, counts, controls);
                            let expected = Vec3::Y * if reverse != swap { 1.0 } else { -1.0 };
                            for t in [0.0, 0.37, 1.0] {
                                let pole = if reverse { 1.0 } else { 0.0 };
                                let uv = if swap { [t, pole] } else { [pole, t] };
                                let (_, normal) = surface.eval(uv[0], uv[1]);
                                assert!(
                                    normal.dist(expected) < 1e-8,
                                    "degree={degree} scale={scale} rational={rational} reverse={reverse} swap={swap} uv={uv:?}: {normal:?}"
                                );
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn plane_point_and_normal() {
        let s = EvalSurface::Plane {
            origin: Vec3::new(1.0, 2.0, 3.0),
            du: Vec3::X,
            dv: Vec3::Y,
        };
        let (p, n) = s.eval(2.0, 3.0);
        assert!(close(p, Vec3::new(3.0, 5.0, 3.0), 1e-12));
        assert!(close(n, Vec3::Z, 1e-12));
    }

    #[test]
    fn revolved_line_is_a_cylinder() {
        // A vertical line at radius 2 turned about Z.
        let s = EvalSurface::Revolved {
            profile: line(Vec3::new(2.0, 0.0, 0.0), Vec3::new(2.0, 0.0, 5.0)),
            origin: Vec3::ZERO,
            axis: Vec3::Z,
            transform: IDENTITY,
            swap: false,
        };
        for &(u, v) in &[(0.0, 0.0), (0.5, 1.0), (1.0, 4.0), (0.25, 6.0)] {
            let (p, n) = s.eval(u, v);
            assert!(close(p, Vec3::new(2.0 * det::cos(v), 2.0 * det::sin(v), 5.0 * u), 1e-12), "{p:?}");
            // S_u = +Z, S_v = tangential: the normal points inward (−radial) for this profile.
            assert!(close(n, Vec3::new(-det::cos(v), -det::sin(v), 0.0), 1e-12), "{n:?}");
        }
    }

    #[test]
    fn swapped_parameters_reverse_the_normal() {
        let mk = |swap| EvalSurface::Revolved {
            profile: line(Vec3::new(2.0, 0.0, 0.0), Vec3::new(2.0, 0.0, 5.0)),
            origin: Vec3::ZERO,
            axis: Vec3::Z,
            transform: IDENTITY,
            swap,
        };
        let (p0, n0) = mk(false).eval(0.3, 1.1);
        let (p1, n1) = mk(true).eval(1.1, 0.3);
        assert!(close(p0, p1, 1e-12));
        assert!(close(n0, -n1, 1e-12));
    }

    #[test]
    fn mirror_transform_keeps_the_normal_outward() {
        let mirror = [
            [-1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
        ];
        let s = EvalSurface::Revolved {
            profile: line(Vec3::new(2.0, 0.0, 0.0), Vec3::new(2.0, 0.0, 5.0)),
            origin: Vec3::ZERO,
            axis: Vec3::Z,
            transform: mirror,
            swap: false,
        };
        let (p, n) = s.eval(0.5, 0.0);
        assert!(close(p, Vec3::new(-2.0, 0.0, 2.5), 1e-12));
        // The unmirrored normal at θ = 0 is −X; mirrored it is +X, still pointing to the axis.
        assert!(close(n, Vec3::X, 1e-12), "{n:?}");
    }

    #[test]
    fn rational_quarter_circle_profile_is_exact() {
        // A quarter circle of radius 3 in the XZ plane, turned about Z: a sphere zone.
        let w = std::f64::consts::FRAC_1_SQRT_2;
        let profile = EvalCurve {
            degree: 2,
            knots: vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            ctrl: vec![
                [3.0, 0.0, 0.0, 1.0],
                [3.0 * w, 0.0, 3.0 * w, w],
                [0.0, 0.0, 3.0, 1.0],
            ],
        };
        let s = EvalSurface::Revolved {
            profile,
            origin: Vec3::ZERO,
            axis: Vec3::Z,
            transform: IDENTITY,
            swap: false,
        };
        for i in 0..=10 {
            for j in 0..=6 {
                let (u, v) = (i as f64 / 10.0, j as f64);
                let (p, n) = s.eval(u, v);
                assert!((p.len() - 3.0).abs() < 1e-12, "{p:?}");
                // S_u × S_v points into this sphere. At the pole (u = 1) the normal comes from
                // a step inside: within ~1e-6 rad, and the same way (a step past the pole would
                // turn it over).
                assert!(
                    n.cross(p).len() < 3e-5 && n.dot(p) < 0.0,
                    "normal {n:?} not inward at {p:?}"
                );
            }
        }
    }

    #[test]
    fn bilinear_nurbs_patch_and_derivatives() {
        // Degree (1, 1) over [0, 2] × [0, 1] with corners lifted: a hyperbolic paraboloid.
        let ctrl = vec![
            [0.0, 0.0, 0.0, 1.0],
            [2.0, 0.0, 0.0, 1.0],
            [0.0, 1.0, 0.0, 1.0],
            [2.0, 1.0, 1.0, 1.0],
        ];
        let s = EvalSurface::nurbs(
            [1, 1],
            [vec![0.0, 0.0, 2.0, 2.0], vec![0.0, 0.0, 1.0, 1.0]],
            [2, 2],
            ctrl,
        );
        let Some((p, du, dv)) = s.derivs(1.0, 0.5) else {
            panic!("evaluates")
        };
        assert!(close(p, Vec3::new(1.0, 0.5, 0.25), 1e-12), "{p:?}");
        assert!(close(du, Vec3::new(1.0, 0.0, 0.25), 1e-12), "{du:?}");
        assert!(close(dv, Vec3::new(0.0, 1.0, 0.5), 1e-12), "{dv:?}");
    }

    #[test]
    fn hostile_surfaces_do_not_panic() {
        let bad = [
            EvalSurface::nurbs([9, 1], [vec![0.0; 3], vec![0.0; 3]], [1, 1], vec![]),
            EvalSurface::nurbs(
                [1, 1],
                [vec![0.0, 0.0, 1.0, 1.0], vec![0.0, 0.0, 1.0, 1.0]],
                [2, 2],
                vec![[0.0; 4]; 4],
            ),
            EvalSurface::Revolved {
                profile: EvalCurve {
                    degree: 0,
                    knots: vec![],
                    ctrl: vec![],
                },
                origin: Vec3::ZERO,
                axis: Vec3::Z,
                transform: IDENTITY,
                swap: false,
            },
        ];
        for s in &bad {
            for &(u, v) in &[(0.5, 0.5), (f64::NAN, 0.0), (1e300, -1e300)] {
                let (p, n) = s.eval(u, v);
                assert!(p.is_finite() && n.is_finite());
            }
        }
    }

    #[test]
    fn span_of_and_nurbs_derivs_match_on_dense_knot_vectors() {
        let linear_span = |knots: &[f64], p: usize, n: usize, t: f64| {
            let mut k = p;
            for i in p..n {
                let (Some(&a), Some(&b)) = (knots.get(i), knots.get(i + 1)) else { continue };
                if a < b {
                    if a <= t {
                        k = i;
                    } else {
                        break;
                    }
                }
            }
            k
        };
        let clamped = |p: usize, n: usize| {
            let mut k = vec![0.0; p + 1];
            let inner = n - p - 1;
            k.extend((1..=inner).map(|i| i as f64 / (inner + 1) as f64));
            k.extend(vec![1.0; p + 1]);
            k
        };
        let (nu, nv) = (361, 12);
        let ku = clamped(3, nu);
        let kv = clamped(3, nv);
        for &t in &[-1.0, 0.0, 1e-6, 0.123, 0.5, 0.75, 1.0 - 1e-9, 1.0, 2.0, f64::NAN, f64::NEG_INFINITY, f64::INFINITY] {
            assert_eq!(span_of(&ku, 3, nu, t), linear_span(&ku, 3, nu, t), "t = {t}");
        }
        for &knots in &[
            &[0.0, 0.0, 0.0, 1.0, 1.0, 2.0, 2.0, 2.0][..],
            &[0.0, 0.0, 0.0, 0.0, 1.0, 2.0, 2.0, 2.0][..],
            &[0.0, 0.0, 0.0, 1.0, 2.0, 2.0, 2.0, 2.0][..],
        ] {
            for &t in &[-1.0, 0.0, 0.5, 1.0, 1.5, 2.0, 3.0] {
                assert_eq!(span_of(knots, 2, 5, t), linear_span(knots, 2, 5, t), "{knots:?} at {t}");
            }
        }
        let mut ctrl = Vec::with_capacity(nu * nv);
        for j in 0..nv {
            let s = j as f64 / (nv - 1) as f64;
            for i in 0..nu {
                let t = std::f64::consts::TAU * (i as f64 / (nu - 1) as f64);
                let r = 10.0 + 0.4 * det::sin(24.0 * t + 0.6 * s) + 0.3 * det::sin(3.0 * t + 0.2 * s);
                ctrl.push([r * det::cos(t), r * det::sin(t), 30.0 * s, 1.0]);
            }
        }
        let surf = EvalSurface::nurbs([3, 3], [ku, kv], [nu, nv], ctrl);
        for i in 0..10 {
            let u = (i as f64 + 0.37) / 10.0;
            for j in 0..4 {
                let v = (j as f64 + 0.29) / 4.0;
                let (p, du, dv) = surf.derivs(u, v).unwrap();
                let d = surf.partials(u, v).unwrap();
                assert!(close(p, d[0][0], 1e-12), "p at ({u}, {v})");
                assert!(close(du, d[1][0], 1e-11), "du at ({u}, {v})");
                assert!(close(dv, d[0][1], 1e-11), "dv at ({u}, {v})");
            }
        }
    }

    #[test]
    fn nurbs_derivs_extreme_homogeneous_controls_stay_finite() {
        // Degree (2, 2) flat unit square scaled homogeneously by M = 1e308:
        // at (u, v) = (0.05, 0.5), N'_0(u) = -1.9 so `nu1 * M` overflows f64::MAX (~1.797e308),
        // whereas per-term `(nu1 * nv0) * M` stays finite because max(nv0) = 0.5.
        let m = 1e308;
        let knots = [vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0], vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0]];
        let mut ctrl = Vec::with_capacity(9);
        for j in 0..3u8 {
            let y = 0.5 * f64::from(j);
            for i in 0..3u8 {
                let x = 0.5 * f64::from(i);
                ctrl.push([x * m, y * m, 0.0, m]);
            }
        }
        let surf = EvalSurface::nurbs([2, 2], knots, [3, 3], ctrl);
        let (p, du, dv) = surf.derivs(0.05, 0.5).expect("extreme homogeneous controls stay finite");
        assert!(p.is_finite() && du.is_finite() && dv.is_finite(), "p={p:?} du={du:?} dv={dv:?}");
        assert!(close(p, Vec3::new(0.05, 0.5, 0.0), 1e-12), "{p:?}");
        assert!(close(du, Vec3::new(1.0, 0.0, 0.0), 1e-12), "{du:?}");
        assert!(close(dv, Vec3::new(0.0, 1.0, 0.0), 1e-12), "{dv:?}");
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
