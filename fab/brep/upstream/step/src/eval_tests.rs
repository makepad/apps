
    use super::*;
    use crate::geom::{CurveForm, KnotSpec, SurfaceForm};

    fn ref_expanded(knots: &[f64], mults: &[usize], points: usize, degree: usize) -> Option<Vec<f64>> {
        if knots.len() != mults.len() || degree >= points {
            return None;
        }
        let total = mults.iter().try_fold(0usize, |a, m| a.checked_add(*m))?;
        if total != points.checked_add(degree)?.checked_add(1)? {
            return None;
        }
        let mut v = Vec::with_capacity(total);
        for (k, m) in knots.iter().zip(mults) {
            v.extend(std::iter::repeat_n(*k, *m));
        }
        Some(v)
    }

    fn ref_de_boor(u: &[f64], degree: usize, ctrl: &[[f64; 4]], t: f64) -> Option<[f64; 4]> {
        let lo = *u.get(degree)?;
        let hi = *u.get(ctrl.len())?;
        if !(t >= lo - 1e-12 * (1.0 + lo.abs()) && t <= hi + 1e-12 * (1.0 + hi.abs())) {
            return None;
        }
        let mut k = degree;
        while k + 1 < ctrl.len() && *u.get(k + 1)? <= t {
            k += 1;
        }
        let mut d: Vec<[f64; 4]> = (0..=degree).map(|j| ctrl.get(j + k - degree).copied()).collect::<Option<_>>()?;
        for r in 1..=degree {
            for j in (r..=degree).rev() {
                let i = j + k - degree;
                let a = *u.get(i)?;
                let b = *u.get(i + 1 + degree - r)?;
                let alpha = if b - a > 0.0 { (t - a) / (b - a) } else { 0.0 };
                let p = *d.get(j - 1)?;
                let q = *d.get(j)?;
                let mut out = [0.0; 4];
                for ((out, pv), qv) in out.iter_mut().zip(p).zip(q) {
                    *out = (1.0 - alpha) * pv + alpha * qv;
                }
                *d.get_mut(j)? = out;
            }
        }
        d.get(degree).copied()
    }

    #[test]
    fn bspline_curve_and_surface_match_reference_bit_for_bit() {
        let curve = BSplineCurve {
            degree: 3,
            points: vec![[0.0, 0.0, 0.0], [1.0, 2.0, -0.5], [3.0, 1.5, 1.0], [4.0, -1.0, 2.0], [6.0, 0.5, 0.0], [7.0, 3.0, -1.0]],
            weights: Some(vec![1.0, 0.8, 1.3, 0.7, 1.1, 1.0]),
            knots: vec![-1.0, 0.25, 1.5, 3.0],
            multiplicities: vec![4, 1, 1, 4],
            form: CurveForm::Unspecified,
            closed: Logical::False,
            self_intersect: Logical::False,
            knot_spec: KnotSpec::Unspecified,
        };
        let u_ref = ref_expanded(&curve.knots, &curve.multiplicities, curve.points.len(), curve.degree).unwrap();
        assert_eq!(curve.domain(), Some((*u_ref.get(3).unwrap(), *u_ref.get(6).unwrap())));
        let ctrl: Vec<[f64; 4]> = curve.points.iter().zip(curve.weights.as_ref().unwrap()).map(|(p, w)| homogeneous(*p, *w)).collect();
        for step in 0..=40 {
            let t = -1.0 + 4.0 * (step as f64 / 40.0);
            let got = curve.point(t).unwrap();
            let want = from_homogeneous(ref_de_boor(&u_ref, curve.degree, &ctrl, t).unwrap()).unwrap();
            for (g, w) in got.iter().zip(want.iter()) {
                assert_eq!(g.to_bits(), w.to_bits(), "curve mismatch at t={t}");
            }
        }
        assert!(curve.point(-1.5).is_none());
        assert!(curve.point(3.5).is_none());

        let surf = BSplineSurface {
            u_degree: 2,
            v_degree: 3,
            points: (0..5).map(|i| (0..6).map(|j| [i as f64 * 1.2, j as f64 * 0.9, solidcore::math::det::sin((i * j) as f64)]).collect()).collect(),
            weights: Some((0..5).map(|i| (0..6).map(|j| 0.7 + 0.1 * ((i + j) % 5) as f64).collect()).collect()),
            u_knots: vec![0.0, 1.0, 2.5, 4.0],
            u_multiplicities: vec![3, 1, 1, 3],
            v_knots: vec![-2.0, -0.5, 0.5, 2.0],
            v_multiplicities: vec![4, 1, 1, 4],
            form: SurfaceForm::Unspecified,
            u_closed: Logical::False,
            v_closed: Logical::False,
            self_intersect: Logical::False,
            knot_spec: KnotSpec::Unspecified,
        };
        let uk = ref_expanded(&surf.u_knots, &surf.u_multiplicities, 5, 2).unwrap();
        let vk = ref_expanded(&surf.v_knots, &surf.v_multiplicities, 6, 3).unwrap();
        for iu in 0..=8 {
            let s = 4.0 * (iu as f64 / 8.0);
            for iv in 0..=8 {
                let t = -2.0 + 4.0 * (iv as f64 / 8.0);
                let got = surf.point(s, t).unwrap();
                let col: Vec<[f64; 4]> = surf
                    .points
                    .iter()
                    .zip(surf.weights.as_ref().unwrap())
                    .map(|(row, wrow)| {
                        let c: Vec<[f64; 4]> = row.iter().zip(wrow).map(|(p, w)| homogeneous(*p, *w)).collect();
                        ref_de_boor(&vk, 3, &c, t).unwrap()
                    })
                    .collect();
                let want = from_homogeneous(ref_de_boor(&uk, 2, &col, s).unwrap()).unwrap();
                for (g, w) in got.iter().zip(want.iter()) {
                    assert_eq!(g.to_bits(), w.to_bits(), "surface mismatch at ({s}, {t})");
                }
            }
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
