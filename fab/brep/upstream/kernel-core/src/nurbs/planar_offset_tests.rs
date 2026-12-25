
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

    /// The parabola y = x^2 / 2 over [-1, 1], one quadratic: its least radius of curvature is
    /// 1, at the vertex, on the side of +y (the left of its tangent: a negative offset).
    fn parabola() -> Vec<ProfilePiece> {
        vec![ProfilePiece {
            a: 0.0,
            b: 1.0,
            cps: vec![Point2::new(-1.0, 0.5), Point2::new(0.0, -0.5), Point2::new(1.0, 0.5)],
        }]
    }

    #[test]
    fn an_offset_close_to_a_radius_of_curvature_is_fitted_and_runs_forward() {
        let pieces = parabola();
        for d in [-0.95, -0.995] {
            let fit = fit_planar_offset(&pieces, d, 1.0e-6).expect("short of the radius");
            assert!(fit.bound <= 1.0e-6);
            for sp in bezier_pieces(&fit.curve).expect("pieces") {
                let speed = hodograph(&sp.cps);
                for i in 0..=40 {
                    let u = f64::from(i) / 40.0;
                    let x = 2.0 * (sp.a + u * (sp.b - sp.a)) - 1.0;
                    let v = eval(&speed, u);
                    assert!(v.x + x * v.y > 0.0, "the fit at {d} turns back at x = {x}");
                }
            }
        }
        assert!(fit_planar_offset(&pieces, -1.01, 1.0e-6).is_none());
    }

    #[test]
    fn a_fit_that_turns_back_is_not_proved() {
        // the offset by -0.995 is short at the vertex: 0.005 of the profile's speed. A piece
        // within the tolerance of it whose inner points change places there runs back
        let bz = restrict(&parabola()[0].cps, 0.4995, 0.5005);
        let good = hermite(&bz, 0.4995, 0.5005, -0.995).expect("piece");
        assert!(certify_offset_piece(&bz, &good, -0.995, 1.0e-4).is_some());
        let mut back = good;
        back.swap(1, 4);
        assert!(certify_offset_piece(&bz, &back, -0.995, 1.0e-4).is_none());
    }

    #[test]
    fn the_least_inward_radius_is_where_the_offset_folds() {
        let r = min_offset_radius(&parabola(), -1.0).expect("bends to its left");
        assert!((r - 1.0).abs() < 1.0e-9, "{r}");
        // it never bends to its right, and a line bends to neither side
        assert!(min_offset_radius(&parabola(), 1.0).is_none());
        let line = [ProfilePiece {
            a: 0.0,
            b: 1.0,
            cps: vec![Point2::new(0.0, 0.0), Point2::new(1.0, 0.0), Point2::new(2.0, 0.0)],
        }];
        assert!(min_offset_radius(&line, 1.0).is_none() && min_offset_radius(&line, -1.0).is_none());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
