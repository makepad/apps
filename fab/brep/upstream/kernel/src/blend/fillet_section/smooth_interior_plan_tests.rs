
    use super::*;
    use crate::blend::fillet_section::smooth_interior::correction_kernels;
    use crate::math::det;

    fn station() -> CorrectionStation {
        let j = JumpJet {
            first: [Vec3::ZERO; 3],
            second: [Vec3::ZERO; 3],
        };
        CorrectionStation {
            s: 0.5,
            lambda: 0.125,
            rail_jumps: [j; 2],
        }
    }

    fn contains(i: Ivl, v: f64) {
        assert!(i.lo <= v && v <= i.hi, "{v:e} outside {i:?}");
    }

    #[test]
    fn uniform_bounds_enclose_kernels_and_hermite_residual_through_shrinking_windows() {
        let st = station();
        let av = [1.0, -2.0, 0.5];
        let bv = [0.2, -0.5, 1.0];
        let a = av.map(Ivl::from);
        let b = bv.map(Ivl::from);
        // Both sides, adjacent and non-adjacent refined spans, including spans
        // straddling a moving window edge. Coefficients are exact polynomials,
        // so the input enclosures here hold by construction, not measurement.
        for (lo, hi) in [(0.5, 0.51), (0.49, 0.5), (0.51, 0.54), (0.4, 0.48)] {
            let span = Ivl::new(lo, hi);
            let enclosure = st.enclose(span, Ivl::new(0.0, 1.0), a, b).unwrap();
            for t in [1e-15, 1e-10, 1e-5, 0.01, 0.2, 0.5, 0.99, 1.0 - 1e-10] {
                let r = t * (1.0 - t);
                let eps = 4.0 * st.lambda * r;
                let jet = |s: f64, i: usize| {
                    let (g, g2) = correction_kernels(s - st.s, eps, hi <= st.s).unwrap();
                    [
                        av[i] * r * g.value + bv[i] * g2.value,
                        av[i] * r * g.first + bv[i] * g2.first,
                        av[i] * r * g.second + bv[i] * g2.second,
                    ]
                };
                let h = hi - lo;
                for q in 0..=32 {
                    let u = f64::from(q) / 32.0;
                    let s = lo + h * u;
                    for (i, _) in av.iter().enumerate() {
                        let p = jet(s, i);
                        contains(enclosure.value[i], p[0]);
                        contains(enclosure.first[i], p[1]);
                        contains(enclosure.second[i], p[2]);
                        let l = jet(lo, i);
                        let rr = jet(hi, i);
                        let herm = (2.0 * det::powi(u, 3) - 3.0 * u * u + 1.0) * l[0]
                            + (det::powi(u, 3) - 2.0 * u * u + u) * h * l[1]
                            + (-2.0 * det::powi(u, 3) + 3.0 * u * u) * rr[0]
                            + (det::powi(u, 3) - u * u) * h * rr[1];
                        contains(enclosure.hermite_error[i], herm - p[0]);
                    }
                }
            }
        }
    }

    #[test]
    fn hermite_error_bound_converges_quadratically_without_inverse_rail_width() {
        let st = station();
        let a = [Ivl::new(-2.0, 3.0); 3];
        let b = [Ivl::new(-1.0, 1.0); 3];
        let full = st
            .enclose(Ivl::new(0.5, 0.625), Ivl::new(0.0, 1.0), a, b)
            .unwrap();
        let half = st
            .enclose(Ivl::new(0.5, 0.5625), Ivl::new(0.0, 1.0), a, b)
            .unwrap();
        assert!((full.hermite_error[0].hi / half.hermite_error[0].hi - 4.0).abs() < 1e-12);
        let tiny = st
            .enclose(Ivl::new(0.5, 0.625), Ivl::new(0.0, 1e-20), a, b)
            .unwrap();
        assert!(tiny.value[0].mag() < 1e-38);
        assert!(tiny.first[0].mag() < 1e-19);
        assert!(tiny.second[0].mag().is_finite());
    }

    #[test]
    fn exact_rails_and_disjoint_windows_have_zero_correction() {
        let st = station();
        for (span, t) in [
            (Ivl::new(0.5, 0.6), Ivl::from(0.0)),
            (Ivl::new(0.4, 0.5), Ivl::from(1.0)),
            (Ivl::new(0.8, 0.9), Ivl::new(0.0, 1.0)),
        ] {
            let e = st
                .enclose(span, t, [Ivl::from(1.0); 3], [Ivl::from(1.0); 3])
                .unwrap();
            assert_eq!(e.value, [Ivl::from(0.0); 3]);
            assert_eq!(e.first, [Ivl::from(0.0); 3]);
            assert_eq!(e.second, [Ivl::from(0.0); 3]);
            assert_eq!(e.hermite_error, [Ivl::from(0.0); 3]);
        }
    }

    #[test]
    fn invalid_enclosures_and_spans_crossing_the_station_are_refused() {
        let st = station();
        let z = [Ivl::from(0.0); 3];
        assert!(st
            .enclose(Ivl::new(0.4, 0.6), Ivl::new(0.0, 1.0), z, z)
            .is_err());
        assert!(st
            .enclose(Ivl::new(0.5, 0.6), Ivl::new(-0.1, 1.0), z, z)
            .is_err());
        assert!(st
            .enclose(Ivl::new(0.6, 0.5), Ivl::new(0.0, 1.0), z, z)
            .is_err());
        assert!(st
            .enclose(Ivl::new(0.5, 0.6), Ivl::new(0.0, 1.0), [Ivl::whole(); 3], z)
            .is_err());
    }

    #[test]
    fn rail_check_refuses_each_missing_vanishing_order() {
        let mut a = vec![vec![Vec3::ZERO; 3]; 3];
        a[1][0] = Vec3::X;
        a[0][1] = Vec3::Y;
        assert!(check_rail_jets(&a, &a).is_ok());
        for (s, t, v) in [
            (1, 0, Vec3::Y),
            (1, 1, Vec3::Z),
            (2, 0, Vec3::Z),
            (0, 2, Vec3::Z),
        ] {
            let mut b = a.clone();
            b[s][t] += v * 1e-6;
            assert!(check_rail_jets(&a, &b).is_err(), "{s},{t}");
        }
        let mut b = a.clone();
        b[1][1] = Vec3::X;
        b[2][0] = Vec3::Y;
        // Permitted tangential jumps must remain available to the correction.
        assert!(check_rail_jets(&a, &b).is_ok());
        b[1][0] = Vec3::ZERO;
        assert!(check_rail_jets(&b, &b).is_err());
        b[1][0] = Vec3::new(f64::NAN, 0.0, 0.0);
        assert!(check_rail_jets(&b, &b).is_err());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
