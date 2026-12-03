
    use super::*;
    use crate::math::det;

    /// The series of `1 + 2 sigma + 3 eps` (and 0 elsewhere).
    fn lin() -> Ser<f64> {
        let mut x = Ser::constant(1.0);
        x.set(1, 0, 2.0);
        x.set(0, 1, 3.0);
        x
    }

    #[test]
    fn truncation_is_bounded() {
        assert!(Trunc::new(MAX_S, MAX_E).is_ok());
        assert!(Trunc::new(MAX_S + 1, 0).is_err());
        assert!(Trunc::new(1, MAX_E + 1).is_err());
        assert!(Trunc::new(0, MAX_E + 1).is_ok());
        assert!(Trunc::new(0, MAX_E + 2).is_err());
    }

    #[test]
    fn product_is_the_truncated_polynomial_product() {
        let tr = Trunc::new(3, 2).unwrap();
        // (1 + 2 s + 3 e)^2 = 1 + 4 s + 6 e + 4 s^2 + 12 s e + 9 e^2
        let sq = lin().mul(&lin(), tr);
        assert_eq!(sq.c[0][0], 1.0);
        assert_eq!(sq.c[1][0], 4.0);
        assert_eq!(sq.c[0][1], 6.0);
        assert_eq!(sq.c[2][0], 4.0);
        assert_eq!(sq.c[1][1], 12.0);
        assert_eq!(sq.c[0][2], 9.0);
        // nothing kept past the truncation
        let tr0 = Trunc::new(1, 0).unwrap();
        let sq0 = lin().mul(&lin(), tr0);
        assert_eq!(sq0.c[0][1], 0.0);
        assert_eq!(sq0.c[2][0], 0.0);
    }

    #[test]
    fn inv_sqrt_squares_to_the_reciprocal() {
        let tr = Trunc::new(MAX_S, MAX_E).unwrap();
        let mut x = Ser::constant(4.0);
        x.set(1, 0, 1.0);
        x.set(0, 1, -0.5);
        x.set(1, 1, 0.25);
        let y = x.inv_sqrt(tr).unwrap();
        // y^2 x = 1 to every kept order
        let one = y.mul(&y, tr).mul(&x, tr);
        for i in 0..=MAX_S {
            for k in 0..=MAX_E {
                let want = if i == 0 && k == 0 { 1.0 } else { 0.0 };
                // the binomial sum stops at tr.s + tr.e terms, which covers every kept order
                assert!(
                    (one.c[i][k] - want).abs() < 1e-12,
                    "{i} {k} {}",
                    one.c[i][k]
                );
            }
        }
        assert_eq!(y.c[0][0], 0.5);
        assert!(Ser::constant(0.0_f64).inv_sqrt(tr).is_err());
    }

    #[test]
    fn interval_series_enclose_the_double_ones() {
        let tr = Trunc::new(2, 2).unwrap();
        let xd = lin();
        let mut xi = Ser::constant(Ivl::from(1.0));
        xi.set(1, 0, Ivl::from(2.0));
        xi.set(0, 1, Ivl::from(3.0));
        let yd = xd.inv_sqrt(tr).unwrap();
        let yi = xi.inv_sqrt(tr).unwrap();
        for i in 0..=2 {
            for k in 0..=2 {
                assert!(yi.c[i][k].lo <= yd.c[i][k] && yd.c[i][k] <= yi.c[i][k].hi);
            }
        }
    }

    /// A series without a constant term, with coefficients of mixed sign and size.
    fn no_constant() -> Ser<f64> {
        let mut x = Ser::constant(0.0);
        let mut v = 0.37_f64;
        for i in 0..=MAX_S {
            for k in 0..=MAX_E {
                if i + k > 0 {
                    v = (v * 7.3 + 0.11) % 2.0 - 1.0;
                    x.set(i, k, v * det::powi(10f64, i as i32 - 3));
                }
            }
        }
        x
    }

    #[test]
    fn a_power_left_without_its_zero_terms_is_the_product_bit_for_bit_in_f64() {
        let du = no_constant();
        let mut dv = no_constant();
        dv.set(1, 0, -2.5);
        for (s, e) in [(MAX_S, 2), (6, 2), (5, 3), (2, MAX_E)] {
            let tr = Trunc::new(s, e).unwrap();
            for degree in 0..=(s + e) {
                let trd = tr.computing(degree, e);
                let (mut pu, mut pv) = (vec![Ser::constant(1.0)], vec![Ser::constant(1.0)]);
                let (mut qu, mut qv) = (pu.clone(), pv.clone());
                for a in 1..=(s + e) {
                    pu.push(pu[a - 1].mul(&du, trd));
                    pv.push(pv[a - 1].mul(&dv, trd));
                    qu.push(qu[a - 1].mul_valued(&du, a - 1, 1, trd));
                    qv.push(qv[a - 1].mul_valued(&dv, a - 1, 1, trd));
                    assert_eq!(pu[a], qu[a], "{s} {e} {degree} {a}");
                }
                let (mut o, mut q) = (Ser::constant(0.25), Ser::constant(0.25));
                for a in 0..=(s + e) {
                    for b in 0..=(s + e - a) {
                        o.add_scaled(&pu[a].mul(&pv[b], trd), -1.75, trd);
                        q.add_scaled_from(&qu[a].mul_valued(&qv[b], a, b, trd), -1.75, a + b, trd);
                    }
                }
                assert_eq!(o, q, "{s} {e} {degree}");
            }
        }
        let tr = Trunc::new(6, 2).unwrap();
        let mut x = no_constant();
        x.set(0, 0, 3.0);
        let y = x.inv_sqrt(tr).unwrap();
        // the binomial sum the old way: pow.mul and add of scale
        let mut z = x.scale(1.0 / 3.0, tr);
        z.set(0, 0, 0.0);
        let (mut pow, mut sum, mut binom) = (Ser::constant(1.0), Ser::constant(1.0), 1.0_f64);
        for m in 1..=8 {
            binom *= (-0.5 - f64::from(m - 1)) / f64::from(m);
            pow = pow.mul(&z, tr);
            sum = sum.add(&pow.scale(binom, tr), tr);
        }
        assert_eq!(y, sum.scale(1.0 / 3.0_f64.sqrt(), tr));
    }

    #[test]
    fn a_power_left_without_its_zero_terms_encloses_the_product_in_intervals() {
        let tr = Trunc::new(6, 2).unwrap();
        let d = no_constant();
        let mut di = Ser::constant(Ivl::from(0.0));
        for i in 0..=MAX_S {
            for k in 0..=MAX_E {
                di.set(i, k, Ivl::from(d.c[i][k]));
            }
        }
        let (mut p, mut q, mut pd) = (
            Ser::constant(Ivl::from(1.0)),
            Ser::constant(Ivl::from(1.0)),
            Ser::constant(1.0),
        );
        for a in 1..=8 {
            p = p.mul(&di, tr);
            q = q.mul_valued(&di, a - 1, 1, tr);
            pd = pd.mul(&d, tr);
            for i in 0..=MAX_S {
                for k in 0..=MAX_E {
                    let (pc, qc) = (p.c[i][k], q.c[i][k]);
                    // within the old enclosure, and still holding the double product
                    assert!(
                        pc.lo <= qc.lo && qc.hi <= pc.hi,
                        "{a} {i} {k} {pc:?} {qc:?}"
                    );
                    assert!(qc.lo <= pd.c[i][k] && pd.c[i][k] <= qc.hi, "{a} {i} {k}");
                    if i + k < a {
                        assert_eq!((qc.lo, qc.hi), (0.0, 0.0));
                    }
                }
            }
        }
    }

    #[test]
    fn vector_series_dot_and_cross() {
        let tr = Trunc::new(1, 1).unwrap();
        let e1 = VSer::<f64>::constant(V3::from_vec3(Vec3::new(1.0, 0.0, 0.0)));
        let e2 = VSer::constant(V3::from_vec3(Vec3::new(0.0, 1.0, 0.0)));
        let e3 = e1.cross(&e2, tr);
        assert_eq!(e3.a[2].c[0][0], 1.0);
        assert_eq!(e1.dot(&e2, tr).c[0][0], 0.0);
        let s = lin();
        let p = e1.add(&e2, tr).times(&s, tr).sub(&e2, tr);
        assert_eq!(p.a[0].c[1][0], 2.0);
        assert_eq!(p.a[1].c[0][0], 0.0);
    }

    #[test]
    fn a_vanishing_normal_is_a_typed_failure() {
        let tr = Trunc::new(1, 0).unwrap();
        let op = "blend::fillet_section::Ser::inv_sqrt";
        let why = BlendFailure::SectionDegenerate(SectionDegeneracy::VectorVanishes);
        let error = Ser::constant(0.0).inv_sqrt(tr).unwrap_err();
        assert_eq!(error, SolidError::blend(op, why));
        assert_eq!(error.upstream_status(), Some(crate::error::SM_ERR));
        let mut pows = InvSqrtSeries::<f64>::default();
        let error = pows.update(&Ser::constant(-1.0), tr).unwrap_err();
        assert_eq!(error, SolidError::blend(op, why));
    }

    #[test]
    fn in_place_series_ops_match_reference_bit_for_bit() {
        let mut a_f = no_constant();
        a_f.set(0, 0, 2.25);
        let mut b_f = no_constant();
        b_f.set(0, 0, -1.5);
        b_f.set(2, 1, 0.75);
        let mut a_i = Ser::constant(Ivl::new(2.0, 2.5));
        let mut b_i = Ser::constant(Ivl::new(-2.0, -1.0));
        for i in 0..=MAX_S {
            for k in 0..=MAX_E {
                if i + k > 0 {
                    let av = a_f.at(i, k);
                    let bv = b_f.at(i, k);
                    a_i.set(i, k, Ivl::new(av - 0.05, av + 0.05));
                    b_i.set(i, k, Ivl::new(bv - 0.03, bv + 0.07));
                }
            }
        }
        let sentinel_i = Ivl::new(-999.0, 999.0);
        for (s, e) in [(MAX_S, MAX_E), (6, 2), (2, 0), (0, STORE_E)] {
            let base = Trunc::new(s, e).unwrap();
            let skip = if s >= 1 { Trunc::bit(1, 0) } else { 0 };
            for tr in [
                base,
                base.computing((s + e) / 2, e.min(2)),
                base.skipping(skip),
            ] {
                let check_ivl = |got: &Ser<Ivl>, want: &Ser<Ivl>, label: &str| {
                    for i in 0..=MAX_S {
                        for k in 0..=STORE_E {
                            if tr.computes(i, k) {
                                assert_eq!(
                                    got.at(i, k),
                                    want.at(i, k),
                                    "{label} ({s},{e}) ({i},{k})"
                                );
                            } else {
                                assert_eq!(
                                    got.at(i, k),
                                    sentinel_i,
                                    "{label} clobbered uncomputed ({i},{k})"
                                );
                            }
                        }
                    }
                };
                let mut out = Ser::<Ivl> {
                    c: <Ivl as GnScalar>::Storage::filled(sentinel_i),
                };
                a_i.add_into(&b_i, tr, &mut out);
                check_ivl(&out, &a_i.add(&b_i, tr), "add_into");

                out.c = <Ivl as GnScalar>::Storage::filled(sentinel_i);
                a_i.sub_into(&b_i, tr, &mut out);
                check_ivl(&out, &a_i.sub(&b_i, tr), "sub_into");

                let f = Ivl::new(-1.25, 0.75);
                out.c = <Ivl as GnScalar>::Storage::filled(sentinel_i);
                a_i.scale_into(f, tr, &mut out);
                check_ivl(&out, &a_i.scale(f, tr), "scale_into");

                out.c = <Ivl as GnScalar>::Storage::filled(sentinel_i);
                a_i.mul_into(&b_i, tr, &mut out);
                check_ivl(&out, &a_i.mul(&b_i, tr), "mul_into");

                out.c = <Ivl as GnScalar>::Storage::filled(sentinel_i);
                a_i.mul_valued_into(&b_i, 1, 1, tr, &mut out);
                check_ivl(&out, &a_i.mul_valued(&b_i, 1, 1, tr), "mul_valued_into");

                out.c = <Ivl as GnScalar>::Storage::filled(sentinel_i);
                a_i.add_mul_into(&a_i, &b_i, tr, &mut out);
                let want_am = a_i.add(&a_i.mul(&b_i, tr), tr);
                check_ivl(&out, &want_am, "add_mul_into");

                // VSer dot_into and cross_into match reference (including rounding order).
                let va = VSer {
                    a: [a_i.clone(), b_i.clone(), a_i.add(&b_i, base)],
                };
                let vb = VSer {
                    a: [b_i.clone(), a_i.sub(&b_i, base), a_i.clone()],
                };
                out.c = <Ivl as GnScalar>::Storage::filled(sentinel_i);
                va.dot_into(&vb, tr, &mut out);
                let want_dot = va.a[0]
                    .mul(&vb.a[0], tr)
                    .add(&va.a[1].mul(&vb.a[1], tr), tr)
                    .add(&va.a[2].mul(&vb.a[2], tr), tr);
                check_ivl(&out, &want_dot, "dot_into");

                let mut vout = VSer {
                    a: core::array::from_fn(|_| Ser::<Ivl> {
                        c: <Ivl as GnScalar>::Storage::filled(sentinel_i),
                    }),
                };
                va.cross_into(&vb, tr, &mut vout);
                let want_cross = [
                    va.a[1]
                        .mul(&vb.a[2], tr)
                        .sub(&va.a[2].mul(&vb.a[1], tr), tr),
                    va.a[2]
                        .mul(&vb.a[0], tr)
                        .sub(&va.a[0].mul(&vb.a[2], tr), tr),
                    va.a[0]
                        .mul(&vb.a[1], tr)
                        .sub(&va.a[1].mul(&vb.a[0], tr), tr),
                ];
                for (got, want) in vout.a.iter().zip(&want_cross) {
                    check_ivl(got, want, "cross_into");
                }
            }
            // InvSqrtSeries incremental updates match Ser::inv_sqrt bit for bit.
            let want_inv_i = a_i.inv_sqrt(base).unwrap();
            let want_inv_f = a_f.inv_sqrt(base).unwrap();
            let mut inc_i = InvSqrtSeries::<Ivl>::default();
            let mut inc_f = InvSqrtSeries::<f64>::default();
            let mut seen = 0_u64;
            for deg in 0..=(s + e) {
                let step = base.computing(deg, e).skipping(seen);
                let gi = inc_i.update(&a_i, step).unwrap().clone();
                let gf = inc_f.update(&a_f, step).unwrap();
                seen |= step.computed_mask();
                for i in 0..=s {
                    for k in 0..=e {
                        if i + k <= deg {
                            assert_eq!(gi.at(i, k), want_inv_i.at(i, k));
                            assert_eq!(gf.at(i, k).to_bits(), want_inv_f.at(i, k).to_bits());
                        }
                    }
                }
            }
        }
        // Edge cases: wide intervals, whole line, NaN, and non-positive constant term.
        let tr = Trunc::new(2, 1).unwrap();
        let mut wide = Ser::constant(Ivl::new(0.25, 100.0));
        wide.set(1, 0, Ivl::new(-10.0, 10.0));
        wide.set(0, 1, Ivl::whole());
        let mut inc_w = InvSqrtSeries::<Ivl>::default();
        let got_w = inc_w.update(&wide, tr).unwrap();
        let want_w = wide.inv_sqrt(tr).unwrap();
        assert_eq!(got_w, &want_w);
        assert!(Ser::constant(Ivl::new(-1.0, 1.0)).inv_sqrt(tr).is_err());
        assert!(Ser::constant(Ivl::new(f64::NAN, 1.0)).inv_sqrt(tr).is_err());
        assert!(Ser::constant(Ivl::whole()).inv_sqrt(tr).is_err());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
