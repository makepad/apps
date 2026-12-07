
    use super::*;

    fn circle_quarter_pieces(r: f64) -> Vec<ProfilePiece> {
        // a polynomial curve that is not a circle: a cubic Bezier
        let _ = r;
        vec![ProfilePiece {
            a: 0.0,
            b: 1.0,
            cps: vec![
                Point2::new(0.0, 0.0),
                Point2::new(10.0, 0.0),
                Point2::new(20.0, 10.0),
                Point2::new(30.0, 10.0),
            ],
        }]
    }

    fn eval(c: &[Point2], t: f64) -> Point2 {
        let (l, _) = split_points(c, t);
        *l.last().expect("point")
    }

    #[test]
    fn a_bezier_offset_is_one_compact_spline_within_its_bound() {
        let pieces = circle_quarter_pieces(0.0);
        for d in [2.0, -2.0] {
            let fit = fit_planar_offset(&pieces, d, 1.0e-6).expect("fit");
            assert!(fit.bound <= 1.0e-6);
            // sampled against the exact offset at the same parameter (a lower bound of the
            // true error, which the certificate must not undercut)
            let stored = bezier_pieces(&fit.curve).expect("pieces");
            let pc = pieces.first().expect("piece");
            let mut worst = 0.0_f64;
            for sp in &stored {
                for i in 0..=20 {
                    let u = f64::from(i) / 20.0;
                    let t = sp.a + u * (sp.b - sp.a);
                    let f = eval(&sp.cps, u);
                    let tt = (t - pc.a) / (pc.b - pc.a);
                    let b = eval(&pc.cps, tt);
                    let v = eval(&hodograph(&pc.cps), tt);
                    let len = (v.x * v.x + v.y * v.y).sqrt();
                    let o = Point2::new(b.x + d * v.y / len, b.y - d * v.x / len);
                    worst =
                        worst.max(((f.x - o.x) * (f.x - o.x) + (f.y - o.y) * (f.y - o.y)).sqrt());
                }
            }
            assert!(
                worst <= fit.bound,
                "sampled {worst} over the bound {}",
                fit.bound
            );
        }
    }

    #[test]
    fn an_offset_past_a_radius_of_curvature_is_refused() {
        // the Bezier's tightest bend has a radius of a few mm: 50 mm into it folds
        let pieces = circle_quarter_pieces(0.0);
        assert!(fit_planar_offset(&pieces, 50.0, 1.0e-6).is_none());
        assert!(fit_planar_offset(&pieces, -50.0, 1.0e-6).is_none());
    }

    #[test]
    fn the_profile_on_the_fits_knots_is_the_profile() {
        let pieces = circle_quarter_pieces(0.0);
        let fit = fit_planar_offset(&pieces, 2.0, 1.0e-6).expect("fit");
        let on = profile_on_knots(&pieces, fit.curve.degree, &fit.curve.knots).expect("profile");
        assert_eq!(on.knots, fit.curve.knots);
        assert_eq!(on.points.len(), fit.curve.points.len());
        let pc = pieces.first().expect("piece");
        for sp in bezier_pieces(&on).expect("pieces") {
            for i in 0..=8 {
                let u = f64::from(i) / 8.0;
                let t = sp.a + u * (sp.b - sp.a);
                let a = eval(&sp.cps, u);
                let b = eval(&pc.cps, t);
                assert!(((a.x - b.x) * (a.x - b.x) + (a.y - b.y) * (a.y - b.y)).sqrt() < 1.0e-12);
            }
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
