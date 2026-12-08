
    use super::super::graph::GRAPH_DEPTH;
    use super::*;
    use crate::math::det;
    use crate::math::Point3;
    use std::cell::Cell;

    thread_local! {
        /// The binomials the reference products evaluate.
        static EVALUATIONS: Cell<usize> = const { Cell::new(0) };
    }

    fn counted_binomial(n: usize, k: usize) -> f64 {
        EVALUATIONS.with(|e| e.set(e.get() + 1));
        binomial(n, k).unwrap()
    }

    /// `sm_SbTMulFast` as it was ported before the table: each coefficient's binomials
    /// evaluated where it is scaled and unscaled.
    fn reference_mul(a: &Tensor, b: &Tensor) -> Tensor {
        let mut c = t_make(a.p + b.p, a.q + b.q);
        let mut sa = vec![0.0; a.c.len()];
        let mut sb = vec![0.0; b.c.len()];
        for i in 0..=a.p {
            for j in 0..=a.q {
                sa[i * (a.q + 1) + j] =
                    a.c[i * (a.q + 1) + j] * counted_binomial(a.p, i) * counted_binomial(a.q, j);
            }
        }
        for i in 0..=b.p {
            for j in 0..=b.q {
                sb[i * (b.q + 1) + j] =
                    b.c[i * (b.q + 1) + j] * counted_binomial(b.p, i) * counted_binomial(b.q, j);
            }
        }
        for i in 0..=a.p {
            for j in 0..=a.q {
                let av = sa[i * (a.q + 1) + j];
                if av == 0.0 {
                    continue;
                }
                for k in 0..=b.p {
                    let row = (i + k) * (c.q + 1) + j;
                    for l in 0..=b.q {
                        c.c[row + l] += av * sb[k * (b.q + 1) + l];
                    }
                }
            }
        }
        for i in 0..=c.p {
            for j in 0..=c.q {
                let f = counted_binomial(c.p, i) * counted_binomial(c.q, j);
                c.c[i * (c.q + 1) + j] /= f;
            }
        }
        c
    }

    fn reference_det3(m: [[&Tensor; 3]; 3]) -> Tensor {
        let mut s = t_make(0, 0);
        for j in 0..3 {
            let (j1, j2) = ((j + 1) % 3, (j + 2) % 3);
            let [r0, r1, r2] = m;
            let minor = t_axpy(
                &reference_mul(r1[j1], r2[j2]),
                -1.0,
                &reference_mul(r1[j2], r2[j1]),
            )
            .unwrap();
            s = t_axpy(&s, 1.0, &reference_mul(r0[j], &minor)).unwrap();
        }
        s
    }

    fn reference_det4(m: [&[Tensor; 4]; 4]) -> Tensor {
        let mut s = t_make(0, 0);
        let [r0, r1, r2, r3] = m;
        for (c, last) in r3.iter().enumerate() {
            let pm = minor_without([r0, r1, r2], c).unwrap();
            let sign = if (3 + c) % 2 == 0 { 1.0 } else { -1.0 };
            s = t_axpy(&s, sign, &reference_mul(last, &reference_det3(pm))).unwrap();
        }
        s
    }

    /// `sm_SbAffineFundamentals` as it was ported before the table: every product of every
    /// determinant and of every unknown's share taken afresh.
    fn reference_affine_fundamentals(p: &AffinePatch, e: Vec3) -> AffineFundamentals {
        let rows = rows_of(&p.base, e).unwrap();
        let o = reference_det4([&rows.h, &rows.hu, &rows.hv, &rows.one]);
        let mut q0: [Tensor; 3] = Default::default();
        let mut qj: [Vec<Tensor>; 3] = Default::default();
        for k in 0..3 {
            let prows = [&rows.h, &rows.hu, &rows.hv, &rows.hx[k]];
            q0[k] = reference_det4(prows);
            let mut cof: [Tensor; 4] = Default::default();
            for r in 0..3 {
                let mut pr = prows;
                pr[r] = &rows.one;
                cof[r] = reference_det4(pr);
            }
            cof[3] = o.clone();
            for zt in &p.z {
                let zu = t_du(zt).unwrap();
                let zv = t_dv(zt).unwrap();
                let zx = match k {
                    0 => t_du(&zu).unwrap(),
                    1 => t_dv(&zu).unwrap(),
                    _ => t_dv(&zv).unwrap(),
                };
                let mut s = reference_mul(zt, &cof[0]);
                s = t_axpy(&s, 1.0, &reference_mul(&zu, &cof[1])).unwrap();
                s = t_axpy(&s, 1.0, &reference_mul(&zv, &cof[2])).unwrap();
                s = t_axpy(&s, 1.0, &reference_mul(&zx, &cof[3])).unwrap();
                qj[k].push(s);
            }
        }
        AffineFundamentals { q0, qj, o }
    }

    /// A fixed-seed generator of coefficients in [-1, 1), with exact zeros (both signs)
    /// sprinkled in: the products skip a zero scaled coefficient.
    struct Lcg(u64);

    impl Lcg {
        fn next(&mut self) -> f64 {
            self.0 = self
                .0
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            let x = ((self.0 >> 11) as f64) / ((1u64 << 53) as f64) * 2.0 - 1.0;
            match self.0 % 11 {
                0 => 0.0,
                1 => -0.0,
                _ => x,
            }
        }

        fn tensor(&mut self, p: usize, q: usize) -> Tensor {
            let mut t = t_make(p, q);
            for c in &mut t.c {
                *c = self.next();
            }
            t
        }
    }

    fn same_bits(a: &Tensor, b: &Tensor) {
        assert_eq!((a.p, a.q), (b.p, b.q));
        for (x, y) in a.c.iter().zip(&b.c) {
            assert_eq!(x.to_bits(), y.to_bits(), "{x} vs {y}");
        }
    }

    #[test]
    fn products_from_the_table_are_the_per_coefficient_products_bit_for_bit() {
        let mut rng = Lcg(1557);
        let mut binomials = Binomials::default();
        for (p, q, r, s) in [
            (0, 0, 0, 0),
            (0, 3, 2, 0),
            (1, 1, 9, 9),
            (3, 9, 12, 27),
            (9, 9, 9, 9),
            (2, 5, 0, 7),
        ] {
            let (a, b) = (rng.tensor(p, q), rng.tensor(r, s));
            let want = reference_mul(&a, &b);
            same_bits(&t_mul_fast(&a, &b).unwrap(), &want);
            same_bits(&t_mul_with(&a, &b, &mut binomials).unwrap(), &want);
            let (sa, sb) = (
                t_scaled(&a, &mut binomials).unwrap(),
                t_scaled(&b, &mut binomials).unwrap(),
            );
            same_bits(&t_mul_scaled(&sa, &sb, &mut binomials).unwrap(), &want);
        }
    }

    /// A rational net of degree (3, 7) about a point away from the origin, its weights in
    /// [0.5, 1.5], moved along e by five unknowns (four dense shares, one a single
    /// coefficient), as the setback fill's patches are.
    fn rational_patch(rng: &mut Lcg) -> AffinePatch {
        let (p, q) = (3, 7);
        let mut pts = Vec::new();
        for i in 0..=p {
            for j in 0..=q {
                let w = 1.0 + 0.5 * rng.next();
                let (x, y, z) = (
                    f64::from(i as u32) + 0.1 * rng.next(),
                    f64::from(j as u32) + 0.1 * rng.next(),
                    0.3 * rng.next(),
                );
                pts.push([(x + 20.0) * w, (y - 7.0) * w, (z + 3.0) * w, w]);
            }
        }
        let mut z: Vec<Tensor> = (0..4).map(|_| rng.tensor(p, q)).collect();
        let mut single = t_make(p, q);
        single.c[9] = 1.0;
        z.push(single);
        AffinePatch {
            base: Net { p, q, pts },
            index: (0..z.len()).collect(),
            z,
        }
    }

    #[test]
    fn affine_fundamentals_are_the_forks_bit_for_bit_with_each_binomial_evaluated_once() {
        let mut rng = Lcg(14460);
        let patch = rational_patch(&mut rng);
        let e = Vec3::new(0.3, -0.2, 1.0);
        EVALUATIONS.with(|c| c.set(0));
        let want = reference_affine_fundamentals(&patch, e);
        let forks = EVALUATIONS.with(Cell::get);
        let mut binomials = Binomials::default();
        let got = affine_fundamentals_with(&patch, e, &mut binomials).unwrap();
        same_bits(&got.o, &want.o);
        for k in 0..3 {
            same_bits(&got.q0[k], &want.q0[k]);
            assert_eq!(got.qj[k].len(), want.qj[k].len());
            for (a, b) in got.qj[k].iter().zip(&want.qj[k]) {
                same_bits(a, b);
            }
        }
        // The work counted, never timed: one evaluation per binomial up to the products'
        // largest degree, where the fork's evaluates two per coefficient of every factor and
        // of every product.
        let largest = [&got.o, &got.q0[0], &got.q0[1], &got.q0[2]]
            .iter()
            .map(|t| t.p.max(t.q))
            .max()
            .unwrap();
        assert!(
            binomials.evaluations <= (largest + 1) * (largest + 2) / 2,
            "{} evaluations",
            binomials.evaluations
        );
        assert!(
            forks > 500 * binomials.evaluations,
            "{forks} against {}",
            binomials.evaluations
        );
        // and the curvature determinants of the net itself
        let net = &patch.base;
        let rows = rows_of(net, e).unwrap();
        let [huu, huv, hvv] = &rows.hx;
        let got = fundamentals(net, e).unwrap();
        for (k, last) in [huu, huv, hvv, &rows.one].into_iter().enumerate() {
            same_bits(
                &got[k],
                &reference_det4([&rows.h, &rows.hu, &rows.hv, last]),
            );
        }
    }

    /// A biquadratic net of the height `a[(u + u^2) v + 128 v^2]` over the `(u, v)`
    /// plane, `a = 2^-42`: its first column lies exactly on the plane `z = 0` and its
    /// second is `a` off it (`1.1e-13` of its scale, inside the fork's `1e-12` mark and
    /// a hundred times any rounding), and its Gaussian curvature is negative over the
    /// strip `v < (1 + 2u)^2 / 512` (the height's Hessian determinant is
    /// `a^2 (512 v - (1 + 2u)^2)`). Under the fork's mark the side was read as
    /// planar-by-construction, its `L` and `M` boundary coefficients zeroed, and the
    /// saddle certified,
    /// while the same net against a parallel plane a unit away was refused: the
    /// reference plane alone decided. The mark now takes only the construction's
    /// rounding, and the saddle is refused at either plane (#13775).
    #[test]
    fn a_side_only_near_its_plane_keeps_its_curvature() {
        let a = det::powi(2f64, -42);
        let u = [0.0, 0.5, 2.0];
        let v = [0.0, 0.0, 1.0];
        let mut pts = Vec::new();
        for (i, &cu) in u.iter().enumerate() {
            for (j, &dv) in v.iter().enumerate() {
                let (x, y) = (f64::from(i as u32) * 0.5, f64::from(j as u32) * 0.5);
                pts.push([x, y, a * (cu * y + 128.0 * dv), 1.0]);
            }
        }
        let net = Net { p: 2, q: 2, pts };
        let e = Vec3::new(0.0, 0.0, 1.0);
        for z in [0.0, 1.0] {
            let plane = Face::plane(Point3::new(0.0, 0.0, z), e);
            let on = sides_on_planes(std::slice::from_ref(&net), 1, &[plane], &[0]);
            assert_eq!(on, vec![false, false], "the saddle counts as on z = {z}");
            assert_eq!(
                certified_convex(std::slice::from_ref(&net), &on, e, GRAPH_DEPTH).unwrap(),
                Err(0),
                "the saddle was certified against z = {z}"
            );
        }
    }

    /// The construction's own sides stay marked: the graph fill puts a planar side's
    /// first two columns on the plane exactly (every one of the box corners' G1 fills'
    /// 960 deviations measures 0.0), and along such a side the normal is the plane's,
    /// so `L = M = 0` there and [`certified_convex`] zeroes their boundary coefficients
    /// instead of reading rounding. A patch of two exact columns and a convex remainder
    /// (`z = v^2`) marks its side and is certified through it.
    #[test]
    fn a_side_exactly_on_its_plane_is_marked_and_certified() {
        let mut pts = Vec::new();
        for i in 0..3 {
            for j in 0..3 {
                let (x, y) = (f64::from(i as u32) * 0.5, f64::from(j as u32) * 0.5);
                pts.push([x, y, if j < 2 { 0.0 } else { 1.0 }, 1.0]);
            }
        }
        let net = Net { p: 2, q: 2, pts };
        let e = Vec3::new(0.0, 0.0, 1.0);
        let plane = Face::plane(Point3::new(0.0, 0.0, 0.0), e);
        let on = sides_on_planes(std::slice::from_ref(&net), 1, &[plane], &[0]);
        assert_eq!(on, vec![true, false]);
        assert_eq!(
            certified_convex(std::slice::from_ref(&net), &on, e, GRAPH_DEPTH).unwrap(),
            Ok(())
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
