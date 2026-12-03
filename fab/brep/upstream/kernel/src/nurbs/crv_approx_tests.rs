
    use super::*;

    fn circle_arc(as_: f64, ae: f64) -> CircArcData {
        let (a, b) = (as_.to_radians(), ae.to_radians());
        CircArcData {
            center: Vec3::new(1.0, 2.0, 0.0),
            x: Vec3::new(1.0, 0.0, 0.0),
            y: Vec3::new(0.0, 1.0, 0.0),
            radius: 2.0,
            start_angle: as_,
            end_angle: ae,
            start: Vec3::new(1.0 + 2.0 * det::cos(a), 2.0 + 2.0 * det::sin(a), 0.0),
            end: Vec3::new(1.0 + 2.0 * det::cos(b), 2.0 + 2.0 * det::sin(b), 0.0),
        }
    }

    #[test]
    fn num_cpts_table_values() {
        // At table nodes the bilinear interpolant reproduces the table.
        assert_eq!(
            calc_num_cpts_to_approx_arc(0.001, 90.0, 3, None).unwrap(),
            8
        );
        assert_eq!(
            calc_num_cpts_to_approx_arc(0.1, 360.0, 2, None).unwrap(),
            23
        );
        assert_eq!(calc_num_cpts_to_approx_arc(1.0, 45.0, 4, None).unwrap(), 4);
        // Clamped tolerance.
        assert_eq!(
            calc_num_cpts_to_approx_arc(1e-9, 180.0, 2, None).unwrap(),
            calc_num_cpts_to_approx_arc(1e-5, 180.0, 2, None).unwrap()
        );
        let f = arc_cpts_function(3).unwrap();
        assert_eq!(
            calc_num_cpts_to_approx_arc(0.003, 100.0, 3, Some(&f)).unwrap(),
            calc_num_cpts_to_approx_arc(0.003, 100.0, 3, None).unwrap()
        );
    }

    #[test]
    fn num_cpts_errors() {
        assert!(calc_num_cpts_to_approx_arc(0.1, 90.0, 5, None).is_err());
        assert!(calc_num_cpts_to_approx_arc(0.1, 0.0, 3, None).is_err());
        assert!(calc_num_cpts_to_approx_arc(0.1, 360.5, 3, None).is_err());
        assert!(arc_cpts_function(1).is_err());
    }

    #[test]
    fn arc_fits_stay_near_circle() {
        for deg in 2..=4 {
            for nc in [deg, deg + 1, 8, 15] {
                let arc = circle_arc(10.0, 120.0);
                let c = approx_circ_arc_with_crv_data(&arc, deg, nc).unwrap();
                assert_eq!(c.degree(), deg);
                let (a, b) = c.param_bounds();
                for k in 0..=20 {
                    let t = a + (b - a) * f64::from(k) / 20.0;
                    let p = c.eval(t, Side::Left).unwrap();
                    let r = (det::powi(p.x - 1.0, 2) + det::powi(p.y - 2.0, 2)).sqrt();
                    let lim = if nc == deg { 0.4 } else { 0.05 };
                    assert!((r - 2.0).abs() < lim, "deg {deg} nc {nc}: r = {r}");
                }
            }
        }
    }

    #[test]
    fn arc_fit_errors() {
        let arc = circle_arc(0.0, 90.0);
        assert!(approx_circ_arc_with_crv_data(&arc, 5, 8).is_err());
        assert!(approx_circ_arc_with_crv_data(&arc, 3, 2).is_err());
        let mut bad = arc;
        bad.radius = 0.0;
        assert!(approx_circ_arc_with_crv_data(&bad, 3, 5).is_err());
        let mut bad = arc;
        bad.x = Vec3::default();
        assert!(approx_circ_arc_with_crv_data(&bad, 3, 5).is_err());
        // Half circle, degree 2 parabola: parallel tangents.
        let half = circle_arc(0.0, 180.0);
        assert!(approx_circ_arc_with_crv_data(&half, 2, 2).is_err());
    }

    #[test]
    fn non_rat_approx_of_quarter_circle() {
        let w = std::f64::consts::FRAC_1_SQRT_2;
        let c = Curve::new(
            vec![
                CPoint::new(1.0, 0.0, 0.0, 1.0),
                CPoint::new(w, w, 0.0, w),
                CPoint::new(0.0, 1.0, 0.0, 1.0),
            ],
            2,
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        )
        .unwrap();
        for par in [
            ParamSource::Inherited,
            ParamSource::Method(ParamMethod::ChordLength),
        ] {
            for tan in [false, true] {
                let q = approx_nurbs_with_non_rat_crv(&c, 1e-4, 3, par, tan).unwrap();
                assert!(!q.is_rational());
                let (a, b) = q.param_bounds();
                assert_eq!((a, b), (0.0, 1.0));
                for k in 0..=10 {
                    let t = a + (b - a) * f64::from(k) / 10.0;
                    let p = q.eval(t, Side::Left).unwrap();
                    let r = (p.x * p.x + p.y * p.y).sqrt();
                    assert!((r - 1.0).abs() < 1e-3, "r = {r}");
                }
            }
        }
        assert!(approx_nurbs_with_non_rat_crv(&c, 0.0, 3, ParamSource::Inherited, false).is_err());
    }

    /// Fuzz regression: a control point count whose `nc + p + 1` / `4 nc` overflows
    /// is an error, not a panic.
    #[test]
    fn absurd_cpt_count_is_an_error() {
        let arc = circle_arc(10.0, 100.0);
        assert!(approx_circ_arc_with_crv_data(&arc, 3, i64::MAX as usize).is_err());
        assert!(approx_circ_arc_with_crv_data(&arc, 4, 1 << 62).is_err());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
