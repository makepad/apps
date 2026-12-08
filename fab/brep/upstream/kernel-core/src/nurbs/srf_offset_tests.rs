
    use super::*;
    use crate::nurbs::crv_fit::p1::ParamMethod;
    use crate::nurbs::math::NOW;
    use crate::nurbs::srf_tool::p1::insert_knot;

    fn check_offset(s: &Surface, q: &Surface, d: f64, tol: f64) {
        assert_eq!(s.parameter_bounds(), q.parameter_bounds());
        let b = s.parameter_bounds();
        for i in 0..=40 {
            for j in 0..=20 {
                let u = b.ul + (b.ur - b.ul) * (f64::from(i) / 40.0);
                let v = b.vb + (b.vt - b.vb) * (f64::from(j) / 20.0);
                let e = s
                    .eval_pt_deriv_normal_fast(u, v, Side::Left, Side::Left)
                    .unwrap();
                let p = q.eval(u, v, Side::Left, Side::Left).unwrap();
                let error = (p - pt_along_vector(e.p, d, e.n)).length();
                assert!(error <= tol, "u={u} v={v} error={error} tol={tol}");
            }
        }
    }

    #[test]
    fn conditioned_sampling_handles_slivers_in_either_parameter_direction() {
        for width in [2.1e-4, 1e-6] {
            let s = grid(3, 3, |x, y| 0.2 * x * x - 0.1 * y * y + 0.05 * x * y);
            let s = insert_knot(&s, 0.5, 3, Direction::U).unwrap();
            let mut s = insert_knot(&s, 0.5 + width, 3, Direction::U).unwrap();
            s.reparam_to_interval(Rectangle::new(20.0, 60.0, -2.0, 3.0), Direction::UV)
                .unwrap();
            for _ in 0..2 {
                for d in [-0.25, 0.25] {
                    let q = s
                        .offset_with(
                            d,
                            3,
                            3,
                            OffsetParam::Inherited,
                            1e-6,
                            1e-4,
                            OffsetOptions {
                                condition_sampling: true,
                                ..OffsetOptions::default()
                            },
                        )
                        .unwrap();
                    check_offset(&s, &q, d, 1e-4);
                    assert!(q
                        .cpts()
                        .iter()
                        .flatten()
                        .all(|p| p.to_euclid().length() < 10.0));
                }
                s.swap_uv();
            }
        }
    }

    #[test]
    fn extrusion_test_is_independent_of_length_and_rejects_oblique_axes() {
        let options = OffsetOptions {
            normalize_extrusion_direction: true,
            ..OffsetOptions::default()
        };
        for length in [0.1, 100.0] {
            for tilt in [1e-8, 1e-3] {
                for dir in [Direction::U, Direction::V] {
                    let mut curve = Curve::new(
                        vec![
                            CPoint::from_point(Vec3::new(0.0, 0.0, 0.0)),
                            CPoint::from_point(Vec3::new(1.0, 2.0, 0.0)),
                            CPoint::from_point(Vec3::new(3.0, 1.0, 0.0)),
                            CPoint::from_point(Vec3::new(4.0, 0.0, 0.0)),
                        ],
                        3,
                        vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
                    )
                    .unwrap();
                    let mut s =
                        extrude_crv(&mut curve, Vec3::new(tilt, 0.0, 1.0), length, dir).unwrap();
                    s.reparam_to_interval(Rectangle::new(20.0, 60.0, -2.0, 3.0), Direction::UV)
                        .unwrap();
                    let q = s
                        .offset_with(0.1, 3, 3, OffsetParam::Inherited, 1e-6, 1e-4, options)
                        .unwrap();
                    let expected = if tilt == 1e-3 {
                        (3, 3)
                    } else if dir == Direction::U {
                        (1, 3)
                    } else {
                        (3, 1)
                    };
                    assert_eq!(q.degrees(), expected);
                    check_offset(&s, &q, 0.1, 1e-4);
                }
            }
        }
    }

    fn grid(n: usize, m: usize, f: impl Fn(f64, f64) -> f64) -> Surface {
        let net: Vec<Vec<CPoint>> = (0..=n)
            .map(|i| {
                (0..=m)
                    .map(|j| {
                        let (x, y) = (i as f64, j as f64);
                        CPoint::new(x, y, f(x, y), NOW)
                    })
                    .collect()
            })
            .collect();
        let kn = |n: usize| {
            let mut k = vec![0.0; 4];
            for i in 1..n - 2 {
                k.push(i as f64 / (n - 2) as f64);
            }
            k.extend([1.0; 4]);
            k
        };
        Surface::new(net, 3, 3, kn(n), kn(m)).unwrap()
    }

    #[test]
    fn plane_offset_translates() {
        let s = grid(3, 3, |_, _| 0.0);
        let q = s
            .offset(0.5, 3, 3, OffsetParam::Inherited, 1e-3, 1e-4)
            .unwrap();
        for row in q.cpts() {
            for pw in row {
                assert!((pw.to_euclid().z.abs() - 0.5).abs() < 1e-12);
            }
        }
        let q = s
            .offset(
                0.5,
                3,
                3,
                OffsetParam::Fit(ParamMethod::ChordLength),
                1e-3,
                1e-4,
            )
            .unwrap();
        assert_eq!(q.degrees(), (1, 1));
    }

    #[test]
    fn freeform_offset_is_at_distance() {
        let s = grid(4, 4, |x, y| 0.2 * x * x - 0.1 * y * y + 0.05 * x * y);
        let d = 0.25;
        let q = s
            .offset(d, 3, 3, OffsetParam::Inherited, 1e-6, 1e-4)
            .unwrap();
        let e = s
            .eval_pt_deriv_normal_fast(0.0, 0.0, Side::Left, Side::Left)
            .unwrap();
        let o = pt_along_vector(e.p, d, e.n);
        let a = q.cpt(0, 0).unwrap().to_euclid();
        assert!((a - o).length() < 1e-6);
    }

    #[test]
    fn large_patches_take_area_bound_and_total_cap() {
        let s = grid(5, 5, |x, y| 300.0 * (x * x - y * y) + 100.0 * x * y);
        let tol: f64 = 1e-4;
        // The sample count of some patch exceeds `slm`.
        let f1 = det::powf(1.0 / tol, 0.34);
        let big = decompose_to_bez(&s).unwrap().iter().flatten().any(|b| {
            let mut b = b.clone();
            b.reparam_to_interval(UNIT_SQUARE, Direction::UV).unwrap();
            let md = offset_get_max_deriv(&b, 0.5).unwrap();
            let num = 0.125 * (md.muu + md.mvv) + 0.25 * md.muv;
            (f1 * max2(6.0, num.sqrt())).ceil() >= SLM
        });
        assert!(big);
        let q = s
            .offset(0.5, 3, 3, OffsetParam::Inherited, 1e-2, tol)
            .unwrap();
        assert_eq!(q.degrees(), (3, 3));
    }

    #[test]
    fn bad_tolerance() {
        let s = grid(4, 4, |x, y| 0.2 * x * x - 0.1 * y * y);
        let e = s.offset(0.1, 3, 3, OffsetParam::Inherited, 1e-6, 0.0);
        assert!(matches!(
            e,
            Err(ref e) if matches!(e.nurbs_failure(), Some(NurbsFailure::Numerical))
        ));
    }

    #[test]
    fn sample_counts_follow_the_nl_index_cast() {
        assert_eq!(count(3.0).unwrap(), 3);
        // Finite counts beyond 1e15 cast fine upstream (and lose to `slm`).
        assert!(count(1.0e16).unwrap() >= 1000);
        assert!(count(f64::INFINITY).is_err());
        assert!(count(f64::NAN).is_err());
        assert!(count(9.3e18).is_err());
        assert!(count(-1.0).is_err());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
