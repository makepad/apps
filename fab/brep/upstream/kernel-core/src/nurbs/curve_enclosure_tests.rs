
    use super::*;

    /// The clamped knots of `n` control points of degree `p` over [0, 1], evenly spaced.
    fn even_knots(p: usize, n: usize) -> Vec<f64> {
        let mut u = vec![0.0; p + 1];
        u.extend((1..n - p).map(|i| i as f64 / (n - p) as f64));
        u.extend(std::iter::repeat_n(1.0, p + 1));
        u
    }

    fn same_bits(a: &Ivl, b: &Ivl) -> bool {
        a.lo.to_bits() == b.lo.to_bits() && a.hi.to_bits() == b.hi.to_bits()
    }

    /// The basis with its scratch on the stack, and the interval form with stored reciprocals,
    /// against the generic loop on heap scratch, for degrees on both sides of the stack limit.
    #[test]
    fn stack_ders_basis_matches_heap_bit_for_bit() {
        for p in [1_usize, 2, 3, 4, 5, 7, 8, 9, 10] {
            let n = p + 3;
            let u = even_knots(p, n);
            for x in [
                Ivl::from(0.125),
                Ivl::from(0.4),
                Ivl::from(0.99),
                Ivl::new(0.4, 0.6),
            ] {
                let sp = span(&u, p, n, x.lo);
                for d in 0..=p {
                    let mut expected = vec![IZ; (d + 1) * (p + 1)];
                    ders_basis_into_heap(&u, sp, p, x, d, &mut expected);
                    let flat = ders_basis_flat(&u, sp, p, x, d).data;
                    // stale scratch is not read
                    let mut stored = vec![Ivl::from(7.0); (d + 1) * (p + 1)];
                    ders_basis_ivl_into_slice(&u, sp, p, x, d, &mut stored);
                    for got in [&flat, &stored] {
                        assert_eq!(got.len(), expected.len());
                        for (a, b) in got.iter().zip(&expected) {
                            assert!(same_bits(a, b), "p={p} d={d} x={x:?}: {a:?} {b:?}");
                        }
                    }
                }
            }
        }
    }

    /// The loop over one span as it was before it kept its Taylor steps and reciprocals: every
    /// step, product and quotient taken where it is used.
    #[allow(clippy::too_many_arguments)]
    fn old_span_loop(
        cn: &NurbsCurve,
        k: usize,
        a: f64,
        b: f64,
        ld: usize,
        shift: CurveShift,
        nb: &mut [Ivl],
        am: &mut [V3<Ivl>],
        wm: &mut [Ivl],
        av: &mut [V3<Ivl>],
        wv: &mut [Ivl],
        cv: &mut [V3<Ivl>],
        rd: &mut [V3<Ivl>],
        first: &mut bool,
    ) {
        let p = cn.p;
        let stride = p + 1;
        // the homogeneous curve is a polynomial of degree p on the span: its derivatives
        // over [a, b] are its Taylor polynomials at the middle m, from exact point
        // derivatives (rounding only)
        let m = 0.5 * (a + b);
        ders_basis_into(&cn.u, k, p, Ivl::from(m), p, nb);
        for d in 0..=p {
            let (mut x, mut y, mut z, mut w) = (IZ, IZ, IZ, IZ);
            let row = d * stride;
            for j in 0..=p {
                // k >= p (sm_Span)
                let li = 4 * (k + j - p);
                let nj = nb.get(row + j).copied().unwrap_or(IZ);
                let weight = pw_at(&cn.pw, li + 3);
                let coordinate = |axis: usize| {
                    let value = Ivl::from(pw_at(&cn.pw, li + axis));
                    match shift {
                        // Subtract before summing derivatives. At collapsed
                        // polynomial endpoints this preserves the exact zero
                        // controls instead of subtracting two wide sums.
                        CurveShift::About(o) => {
                            let origin = Ivl::from(o.get(axis).copied().unwrap_or(f64::NAN));
                            value
                                - if weight == 1.0 {
                                    origin
                                } else {
                                    origin * Ivl::from(weight)
                                }
                        }
                        _ => value,
                    }
                };
                x = x + nj * coordinate(0);
                y = y + nj * coordinate(1);
                z = z + nj * coordinate(2);
                w = w + nj * Ivl::from(weight);
            }
            if let (Some(ad), Some(wd)) = (am.get_mut(d), wm.get_mut(d)) {
                *ad = V3 { x, y, z };
                *wd = w;
            }
        }
        let (about, add_back) = match shift {
            CurveShift::None | CurveShift::About(_) => (None, false),
            CurveShift::Middle if a == b => (None, false),
            CurveShift::Middle => {
                // The curve's point at the piece's middle, as doubles: any finite point is
                // sound, and this makes C − o smallest over [a, b].
                let a0 = at1(am, 0, VZ);
                let w0 = at1(wm, 0, IZ).mid();
                let o = [a0.x.mid() / w0, a0.y.mid() / w0, a0.z.mid() / w0];
                let finite = o.iter().all(|x| x.is_finite());
                (finite.then_some(o), finite)
            }
        };
        if let Some([ox, oy, oz]) = about {
            for (ad, &w) in am.iter_mut().zip(wm.iter()).take(stride) {
                // (A − o w): the homogeneous form of C − o
                ad.x = ad.x - Ivl::from(ox) * w;
                ad.y = ad.y - Ivl::from(oy) * w;
                ad.z = ad.z - Ivl::from(oz) * w;
            }
        }
        let dt = Ivl::new(a, b) - Ivl::from(m);
        for d in 0..=ld {
            let (mut x, mut y, mut z, mut w, mut pwr) = (IZ, IZ, IZ, IZ, Ivl::from(1.0));
            let mut f = 1.0_f64;
            for j in d..=p {
                if j > d {
                    pwr = pwr * dt;
                    f *= (j - d) as f64;
                }
                let c = pwr * (Ivl::from(1.0) / Ivl::from(f));
                let aj = at1(am, j, VZ);
                x = x + aj.x * c;
                y = y + aj.y * c;
                z = z + aj.z * c;
                w = w + at1(wm, j, IZ) * c;
            }
            if let (Some(ad), Some(wd)) = (av.get_mut(d), wv.get_mut(d)) {
                *ad = V3 { x, y, z };
                *wd = w;
            }
        }
        let w0 = at1(wv, 0, IZ);
        for d in 0..=ld {
            let mut v = at1(av, d, VZ);
            let mut c = 1.0_f64;
            for i in 1..=d {
                c = c * (d - i + 1) as f64 / i as f64;
                let wi = at1(wv, i, IZ);
                let cdi = at1(cv, d - i, VZ);
                v.x = v.x - Ivl::from(c) * wi * cdi.x;
                v.y = v.y - Ivl::from(c) * wi * cdi.y;
                v.z = v.z - Ivl::from(c) * wi * cdi.z;
            }
            if let Some(cd) = cv.get_mut(d) {
                *cd = V3 {
                    x: v.x / w0,
                    y: v.y / w0,
                    z: v.z / w0,
                };
            }
        }
        if let (true, Some([ox, oy, oz])) = (add_back, about) {
            // C = (C − o) + o, rounded outward
            if let Some(c0) = cv.first_mut() {
                c0.x = c0.x + Ivl::from(ox);
                c0.y = c0.y + Ivl::from(oy);
                c0.z = c0.z + Ivl::from(oz);
            }
        }
        for (r, c) in rd.iter_mut().zip(cv.iter().take(ld + 1)) {
            if *first {
                *r = *c;
            } else {
                *r = v_hull(*r, *c);
            }
        }
        *first = false;
    }

    /// [`derivs_over`] with [`old_span_loop`], over the spans the interval covers.
    fn old_derivs_over(
        cn: &NurbsCurve,
        s: Ivl,
        ld: usize,
        piece: Option<usize>,
        shift: CurveShift,
    ) -> Vec<V3<Ivl>> {
        let (p, n) = (cn.p, cn.n);
        let (mut rd, mut first) = (vec![VZ; ld + 1], true);
        let spans = match piece {
            Some(k) => k..=k,
            None => span(&cn.u, p, n, s.lo)..=span(&cn.u, p, n, s.hi),
        };
        for k in spans {
            let (from, to) = (knot(&cn.u, k as isize), knot(&cn.u, k as isize + 1));
            let a = if k == p || piece.is_some() {
                s.lo
            } else {
                cmax(s.lo, from)
            };
            let b = if k + 1 == n || piece.is_some() {
                s.hi
            } else {
                cmin(s.hi, to)
            };
            if from < to && a <= b && (a < b || s.lo == s.hi) {
                let (ivls, points) = (|| vec![IZ; (p + 1) * (p + 1)], || vec![VZ; p + ld + 1]);
                old_span_loop(
                    cn,
                    k,
                    a,
                    b,
                    ld,
                    shift,
                    &mut ivls(),
                    &mut points(),
                    &mut ivls(),
                    &mut points(),
                    &mut vec![IZ; ld + 1],
                    &mut points(),
                    &mut rd,
                    &mut first,
                );
            }
        }
        assert!(!first);
        rd
    }

    /// The point at `t` by de Boor in intervals: it holds the exact point.
    fn de_boor(cn: &NurbsCurve, t: f64) -> [Ivl; 3] {
        let (p, k, t) = (cn.p, span(&cn.u, cn.p, cn.n, t), Ivl::from(t));
        let u = |i: usize| Ivl::from(cn.u[i]);
        let mut d: Vec<[Ivl; 4]> = (k - p..=k)
            .map(|i| core::array::from_fn(|c| Ivl::from(cn.pw[4 * i + c])))
            .collect();
        for r in 1..=p {
            for j in (r..=p).rev() {
                let i = j + k - p;
                let alpha = (t - u(i)) / (u(i + 1 + p - r) - u(i));
                let (q, h) = (d[j - 1], d[j]);
                d[j] = core::array::from_fn(|c| (Ivl::from(1.0) - alpha) * q[c] + alpha * h[c]);
            }
        }
        let [x, y, z, w] = d[p];
        [x / w, y / w, z / w]
    }

    /// Every bound of a rational curve's derivatives is the old loop's bit for bit, and the
    /// curve's own points lie in the enclosure, for degrees on both sides of both stack limits.
    #[test]
    fn derivs_over_has_the_bits_of_the_old_loop_and_covers_the_curve() {
        for p in [1_usize, 2, 3, 4, 5, 7, 8, 9, 10] {
            let n = p + 4;
            let mut pw = Vec::new();
            for i in 0..n {
                let t = i as f64 / (n - 1) as f64;
                let w = 1.0 + 0.3 * (i % 3) as f64;
                let y = [1.0, -0.5, 2.0, 0.25][i % 4];
                pw.extend([(3.0 * t - 1.0) * w, y * w, (0.1 + t * t) * w, w]);
            }
            let u = even_knots(p, n);
            let cn = NurbsCurve { p, n, u, pw };
            let wide = Ivl::new(0.2, 0.7);
            let one = span(&cn.u, p, n, 0.3);
            let about = CurveShift::About([0.4, 0.2, 0.1]);
            for shift in [CurveShift::None, CurveShift::Middle, about] {
                for (s, piece) in [
                    (wide, None),
                    (Ivl::new(0.0, 1.0), None),
                    (Ivl::from(0.3), None),
                    (Ivl::new(0.26, 0.31), Some(one)),
                ] {
                    for ld in 0..=3 {
                        let got = derivs_over(&cn, s, ld, piece, shift).unwrap();
                        let old = old_derivs_over(&cn, s, ld, piece, shift);
                        assert_eq!(got.len(), ld + 1);
                        for (a, b) in got.iter().zip(&old) {
                            for (a, b) in [(a.x, b.x), (a.y, b.y), (a.z, b.z)] {
                                assert!(a.is_finite(), "p={p} ld={ld} {s:?}");
                                assert!(same_bits(&a, &b), "p={p} ld={ld} {s:?}: {a:?} {b:?}");
                            }
                        }
                    }
                }
            }
            let over = derivs_over(&cn, wide, 0, None, CurveShift::Middle).unwrap();
            for i in 0..=50 {
                let t = 0.2 + 0.5 * (f64::from(i) / 50.0);
                let point = de_boor(&cn, t.min(0.7));
                for (a, b) in point.iter().zip([over[0].x, over[0].y, over[0].z]) {
                    assert!(b.lo <= a.hi && a.lo <= b.hi, "p={p} t={t}: {a:?} {b:?}");
                }
            }
        }
    }

    /// A curve's fields are public: a degree no scratch can hold is refused with the curve's
    /// other faults. Where no span covers the interval that is the answer, whatever the degree;
    /// where one does, the degree is refused, never a panic sizing its scratch.
    #[test]
    fn a_degree_past_the_scratch_is_refused_after_the_spans() {
        let no_span = NurbsCurve {
            p: usize::MAX - 1,
            n: 0,
            u: Vec::new(),
            pw: Vec::new(),
        };
        let err = curve_derivs_over(&no_span, Ivl::new(0.0, 1.0), 0, Some(0)).unwrap_err();
        assert!(
            err.to_string()
                .contains(SectionDegeneracy::NoSpanCoversInterval.what()),
            "{err}"
        );
        let spanned = NurbsCurve {
            p: usize::MAX,
            n: 0,
            u: vec![0.0, 1.0],
            pw: Vec::new(),
        };
        let err = curve_derivs_over(&spanned, Ivl::new(0.0, 1.0), 0, Some(0)).unwrap_err();
        assert!(err.to_string().contains("scratch"), "{err}");
        let order = NurbsCurve {
            p: 1,
            n: 2,
            u: vec![0.0, 0.0, 1.0, 1.0],
            pw: vec![0.0, 0.0, 0.0, 1.0, 1.0, 0.0, 0.0, 1.0],
        };
        assert!(curve_derivs_over(&order, Ivl::new(0.0, 1.0), usize::MAX, None).is_err());
    }

    #[test]
    fn ders_basis_into_and_derivs_over_cover_deg3_stack_and_heap_paths() {
        // Test degrees 1, 2, 3 (deg-3 stack), 5 (deg-8 stack), and 9 (heap fallback).
        for p in [1usize, 2, 3, 5, 9] {
            let n = p + 2;
            let mut u = vec![0.0; p + 1];
            u.push(0.5);
            u.extend(std::iter::repeat_n(1.0, p + 1));
            let k = span(&u, p, n, 0.25);
            let x = Ivl::from(0.25);
            let d = p.min(3);
            let flat = ders_basis_flat(&u, k, p, x, d);
            let mut heap_out = vec![IZ; (d + 1) * (p + 1)];
            ders_basis_into_heap(&u, k, p, x, d, &mut heap_out);
            assert_eq!(flat.data.len(), heap_out.len());
            for (a, b) in flat.data.iter().zip(&heap_out) {
                assert_eq!(a.lo.to_bits(), b.lo.to_bits(), "p={p}");
                assert_eq!(a.hi.to_bits(), b.hi.to_bits(), "p={p}");
            }
            // Partition of unity for 0th derivatives.
            let sum: Ivl = (0..=p).fold(IZ, |acc, j| acc + flat.at(0, j as isize));
            assert!(sum.lo <= 1.0 && 1.0 <= sum.hi, "p={p}, sum={sum:?}");

            // Check curve_derivs_over on a straight rational curve of degree `p`.
            let mut pw = Vec::new();
            for i in 0..n {
                let t = (i as f64) / ((n - 1) as f64);
                let w = if i % 2 == 1 { 1.25 } else { 1.0 };
                pw.extend_from_slice(&[t * w, 2.0 * t * w, -0.5 * t * w, w]);
            }
            let cn = NurbsCurve { p, n, u, pw };
            let ds = curve_derivs_over(&cn, Ivl::new(0.1, 0.4), d, None).unwrap();
            assert_eq!(ds.len(), d + 1);
            assert!(ds[0].x.is_finite() && ds[1].x.lo > 0.0);
            let centred = curve_derivs_over_centred(&cn, Ivl::new(0.1, 0.4), d, None).unwrap();
            assert_eq!(centred.len(), d + 1);
            assert!(centred[0].x.is_finite() && centred[1].x.lo > 0.0);
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
