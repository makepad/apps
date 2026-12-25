
    use super::*;

    fn line(a: [f64; 3], b: [f64; 3]) -> Crv {
        Crv {
            brk: vec![0.0, 1.0],
            seg: vec![vec![
                point(Point3::new(a[0], a[1], a[2]), 1.0),
                point(Point3::new(b[0], b[1], b[2]), 1.0),
            ]],
        }
    }

    /// A line in (u, v) crossing a v break before a u break is composed patch by patch. The
    /// surface is a tent in z over v (0 at v = 0 and 1, 1 at the break v = 0.3), flat in u, so
    /// each patch's z is linear in v and differs from its neighbour's: a piece expanded in the
    /// wrong patch is off the surface. The crossings are found u break first (t = 0.5), then v
    /// break (t = 0.3), unsorted.
    #[test]
    fn compose_splits_at_every_crossing_in_order() {
        let ub = vec![0.0, 0.5, 1.0];
        let vb = vec![0.0, 0.3, 1.0];
        let z = |v: f64| if v <= 0.3 { v / 0.3 } else { (1.0 - v) / 0.7 };
        let mut p = Vec::new();
        for i in 0..2 {
            for j in 0..2 {
                let mut pts = Vec::new();
                for a in 0..2 {
                    for b in 0..2 {
                        let (u, v) = (ub[i + a], vb[j + b]);
                        pts.push(point(Point3::new(u, v, z(v)), 1.0));
                    }
                }
                p.push(pts);
            }
        }
        let srf = Srf {
            du: 1,
            dv: 1,
            ub,
            vb,
            p,
        };
        let pc = line([0.0, 0.0, 0.0], [1.0, 1.0, 0.0]);
        let c = compose(&srf, &pc).unwrap();
        // The crossings come from Bernstein root finding, not exact arithmetic: v = 0.3 is
        // found as 0.29999999999999993 (5.6e-17 off). 1e-12 holds that rounding; a skipped or
        // misplaced crossing is off by at least 0.2 here.
        let want = [0.0, 0.3, 0.5, 1.0];
        assert_eq!(c.brk.len(), want.len(), "breaks {:?}", c.brk);
        for (got, want) in c.brk.iter().zip(want) {
            assert!((got - want).abs() < 1e-12, "breaks {:?}", c.brk);
        }
        for t in [0.1, 0.25, 0.35, 0.45, 0.6, 0.9] {
            let q = project(eval(&c, t).unwrap());
            assert!(
                q.distance(Point3::new(t, t, z(t))) < 1e-12,
                "t {t}: {q:?} vs z {}",
                z(t)
            );
        }
    }

    #[test]
    fn refine_and_elevate_keep_the_curve() {
        let c = elevate(&line([0.0, 0.0, 0.0], [2.0, 4.0, 6.0]), 3).unwrap();
        let r = refine(&c, &[0.25, 0.5]).unwrap();
        assert_eq!(r.brk, vec![0.0, 0.25, 0.5, 1.0]);
        for t in [0.1, 0.3, 0.6, 0.9] {
            let a = project(eval(&c, t).unwrap());
            let b = project(eval(&r, t).unwrap());
            assert!(a.distance(b) < 1e-14);
            assert!(a.distance(Point3::new(2.0 * t, 4.0 * t, 6.0 * t)) < 1e-14);
        }
    }

    #[test]
    fn unit_weights_makes_end_weights_one() {
        // a quarter circle's rational quadratic: weights 1, sqrt(1/2) and 1, scaled by 2
        let w = 0.5f64.sqrt();
        let c = Crv {
            brk: vec![0.0, 1.0],
            seg: vec![vec![
                point(Point3::new(1.0, 0.0, 0.0), 2.0),
                point(Point3::new(1.0, 1.0, 0.0), 2.0 * w),
                point(Point3::new(0.0, 1.0, 0.0), 2.0),
            ]],
        };
        let u = unit_weights(&c).unwrap();
        assert!((eval(&u, 0.0).unwrap()[3] - 1.0).abs() < 1e-15);
        assert!((eval(&u, 1.0).unwrap()[3] - 1.0).abs() < 1e-15);
        for t in [0.2, 0.5, 0.7] {
            let p = project(eval(&u, t).unwrap());
            assert!((p.x * p.x + p.y * p.y - 1.0).abs() < 1e-14);
        }
    }

    #[test]
    fn solve_is_least_norm() {
        // x + y = 2 (one row): least-norm (1, 1)
        let (x, res) = solve(&[vec![1.0, 1.0]], &[2.0]).unwrap();
        assert!((x[0] - 1.0).abs() < 1e-14 && (x[1] - 1.0).abs() < 1e-14);
        assert!(res < 1e-14);
    }

    #[test]
    fn roots_finds_the_crossing() {
        let mut r = Vec::new();
        roots(&[0.0, 1.0], 0.25, 0.0, 1.0, 0, &mut r).unwrap();
        assert_eq!(r.len(), 1);
        assert!((r[0] - 0.25).abs() < 1e-15);
    }

    #[test]
    fn c1_keeps_a_c1_joint() {
        let c0 = elevate(&line([0.0, 0.0, 0.0], [2.0, 0.0, 0.0]), 2).unwrap();
        let mut c = refine(&c0, &[0.5]).unwrap();
        let before = c.clone();
        c1(&mut c, &mut []).unwrap();
        for (a, b) in c.seg.iter().flatten().zip(before.seg.iter().flatten()) {
            for k in 0..4 {
                assert!((a[k] - b[k]).abs() < 1e-14);
            }
        }
    }

    #[test]
    fn union_does_not_panic_on_nan_breaks() {
        let mut a: Vec<f64> = (0..24).rev().map(|i| f64::from(i) * 0.1).collect();
        a.insert(12, f64::NAN);
        a.insert(5, f64::NAN);
        let got = union(&a, &[0.5]);
        let finite: Vec<f64> = got.into_iter().filter(|x| x.is_finite()).collect();
        assert_eq!(finite.len(), 24);
        assert!(finite.windows(2).all(|w| w[0] <= w[1]));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
