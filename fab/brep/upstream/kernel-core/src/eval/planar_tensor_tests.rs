
    use super::*;
    use crate::eval::Surface;

    #[test]
    fn parameter_bounds_refuse_nonfinite_trim_controls_and_projected_overflow() {
        for point in [
            [f64::NAN, f64::NAN],
            [f64::INFINITY, 0.0],
            [0.0, f64::NEG_INFINITY],
        ] {
            let curve = Curve2::Spline {
                knots: vec![0.0, 0.0, 0.5, 1.0, 1.0],
                points: vec![[0.0, 0.0], [1.0, 1.0], point],
            };
            assert!(PlanarTensor::parameter_box(std::iter::once(&curve)).is_none());
        }
        let curve = Curve2::RationalSpline {
            knots: vec![0.0, 0.0, 0.5, 1.0, 1.0],
            homogeneous: vec![
                [0.0, 0.0, 1.0],
                [1.0, 1.0, 1.0],
                [f64::MAX, 0.0, f64::MIN_POSITIVE],
            ],
        };
        assert!(PlanarTensor::parameter_box(std::iter::once(&curve)).is_none());
        let curve = Curve2::Spline {
            knots: vec![0.0, 0.0, 1.0, 1.0],
            points: vec![[0.0, 0.0], [1.0, 2.0]],
        };
        assert_eq!(
            PlanarTensor::parameter_box(std::iter::once(&curve)),
            Some([[0.0, 1.0], [0.0, 2.0]])
        );
    }

    #[test]
    fn flat_tensor_projects_rational_controls_in_the_original_parameter() {
        let knots = vec![0.0, 0.0, 1.0, 1.0];
        let tensor = |z| Surface::Spline {
            u_knots: knots.clone(),
            v_knots: knots.clone(),
            points: vec![
                vec![[2.0, 3.0, 4.0], [2.0, 5.0, 4.0]],
                vec![[4.0, 3.0, 4.0], [4.0, 5.0, z]],
            ],
        };
        let plane =
            PlanarTensor::of(&SurfaceEval::new(&tensor(4.0)).unwrap(), [[0.0, 1.0]; 2]).unwrap();
        let curve = Curve::RationalSpline {
            knots: knots.clone(),
            homogeneous: vec![[2.0, 3.0, 4.0, 1.0], [8.0, 10.0, 8.0, 2.0]],
        };
        let curve = plane.parameter_curve(curve).unwrap();
        assert_eq!(curve.eval(0.0), Some([-1.0, -1.0]));
        assert_eq!(curve.eval(1.0), Some([1.0, 1.0]));
        assert!(
            PlanarTensor::of(&SurfaceEval::new(&tensor(4.001)).unwrap(), [[0.0, 1.0]; 2]).is_none()
        );
    }

    #[test]
    fn coincident_support_normal_obeys_chart_orientation() {
        let plane = |u_axis, v_axis| {
            SurfaceEval::new(&Surface::Plane {
                origin: [0.0; 3],
                u_axis,
                v_axis,
            })
            .unwrap()
        };
        let x = [1.0, 0.0, 0.0];
        let y = [0.0, 1.0, 0.0];
        let a = plane(x, y);
        let b = plane(y, x);
        let domain = [[0.0, 1.0]; 2];
        assert_eq!(a.opposed_to(domain, &a, domain), Some(false));
        assert_eq!(a.opposed_to(domain, &b, domain), Some(true));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
