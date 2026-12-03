
    use super::*;
    use crate::primitive::api_curves::{create_circle, create_curve, create_rectangle};

    fn p(x: f64, y: f64, z: f64) -> Point3 {
        Point3::new(x, y, z)
    }

    #[test]
    fn interp_checks_inputs() {
        let pts = [p(0.0, 0.0, 0.0), p(1.0, 1.0, 0.0), p(2.0, 0.0, 0.0)];
        assert!(matches!(
            create_curve_interp_points(&pts, ParamMethod::Uniform),
            Err(SolidError::InvalidInput { .. })
        ));
        let dup = [
            p(0.0, 0.0, 0.0),
            p(0.0, 0.0, 0.0),
            p(1.0, 1.0, 0.0),
            p(2.0, 0.0, 0.0),
        ];
        assert!(matches!(
            create_curve_interp_points(&dup, ParamMethod::ChordLength),
            Err(SolidError::InvalidInput { .. })
        ));
        let ok = [
            p(0.0, 0.0, 0.0),
            p(1.0, 1.0, 0.0),
            p(2.0, 0.0, 0.0),
            p(3.0, 1.0, 0.0),
        ];
        assert!(create_curve_interp_points(&ok, ParamMethod::Centripetal).is_ok());
    }

    #[test]
    fn offset_of_a_straight_curve_stays_in_its_plane() {
        let k = Kernel::default();
        let pts: Vec<Point3> = (0..4).map(|i| p(f64::from(i) * 10.0, 0.0, 0.0)).collect();
        let line = Curve::from(create_curve(&pts).unwrap());
        let off = offset_curve(&k, &line, 2.0).unwrap();
        let interval = off.natural_interval();
        let start = off.evaluate_point(&k, interval.min()).unwrap();
        assert!(start.z.abs() < 1.0e-9);
        assert!((start.y.abs() - 2.0).abs() < 1.0e-6);
    }

    #[test]
    fn continuity_rejects_outside_parameters() {
        let k = Kernel::default();
        let c = Curve::from(create_circle(p(0.0, 0.0, 0.0), 5.0).unwrap());
        let ivl = c.natural_interval();
        assert!(evaluate_continuity(&k, &c, ivl.max() + 1.0).is_err());
        assert!(evaluate_continuity(&k, &c, f64::NAN).is_err());
        assert!(evaluate_continuity(&k, &c, ivl.evaluate(0.5)).is_ok());
    }

    #[test]
    fn compatible_and_order_need_two_curves() {
        let k = Kernel::default();
        assert!(make_curves_compatible(&mut []).is_err());
        let mut circles = vec![
            create_circle(p(0.0, 0.0, 0.0), 5.0).unwrap(),
            create_circle(p(0.0, 0.0, 5.0), 3.0).unwrap(),
        ];
        assert!(make_curves_compatible(&mut circles).is_ok());
        assert!(order_curves(&k, &[]).is_err());
        let rect: Vec<Curve> = create_rectangle(p(0.0, 0.0, 0.0), 10.0, 6.0)
            .unwrap()
            .into_iter()
            .map(Curve::from)
            .collect();
        let order = order_curves(&k, &rect).unwrap();
        assert_eq!(order.len(), 4);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
