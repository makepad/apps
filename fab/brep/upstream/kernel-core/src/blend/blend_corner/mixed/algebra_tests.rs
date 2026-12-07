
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
        // a quarter circle's rational quadratic, weights 1, sqrt(1/2), 1 scaled by 2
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

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
