
    use super::*;
    use crate::curve::arc::ArcDefinition;
    use crate::curve::ellipse::Ellipse;
    use crate::geom::vector3d::Point3;
    use crate::geom::vector3d::Vec3;
    use crate::kernel::Kernel;

    #[test]
    fn a_stretched_circle_is_the_ellipse_of_the_stretch() {
        let k = Kernel::default();
        let arc = ArcDefinition {
            centre: Point3::ZERO,
            axis: Vec3::Z,
            reference: Vec3::X,
            radius: 1.0,
            start: 0.0,
            end: std::f64::consts::TAU,
        };
        let circle = Ellipse::arc(&k, &arc).unwrap();
        // x * 2, y * 3, moved by (1, 1, 1): the ellipse ((x - 1)/2)^2 + ((y - 1)/3)^2 = 1.
        // TODO(d0b44726f): takes the arc's net as on its circle (bound 0 by its label).
        let t = Transform::from_axes(
            Vec3::new(2.0, 0.0, 0.0),
            Vec3::new(0.0, 3.0, 0.0),
            Vec3::Z,
            Vec3::new(1.0, 1.0, 1.0),
        );
        let (image, bound) = circle.base().affine_image(&t).unwrap();
        assert!(bound > 0.0 && bound < 1e-14);
        assert_eq!(
            image.canonical().unwrap().weights,
            circle.base().canonical().unwrap().weights
        );
        let iv = image.natural_interval();
        for i in 0..=16 {
            let s = iv.min() + (iv.max() - iv.min()) * f64::from(i) / 16.0;
            let p = image.evaluate_point(s).unwrap();
            let q = circle.base().evaluate_point(s).unwrap();
            // The image of each point is the point of the image.
            assert!((p - t.transform_point(q)).length() < 1e-13);
            let (x, y) = ((p.x - 1.0) / 2.0, (p.y - 1.0) / 3.0);
            assert!((x * x + y * y - 1.0).abs() < 1e-13);
            assert!((p.z - 1.0).abs() < 1e-15);
        }
    }

    #[test]
    fn a_weight_not_positive_is_refused() {
        // A quadratic whose middle weight is made negative in its net (the canonical
        // constructor refuses one, but a net edited in place can carry it): its points are
        // no convex combination of its control points, so no bound holds.
        let points = [
            Point3::ZERO,
            Point3::new(1.0, 1.0, 0.0),
            Point3::new(2.0, 0.0, 0.0),
        ];
        let data = CanonicalData {
            dim: 3,
            degree: 2,
            control_points: &points,
            form: BSplineCurveForm::Unspecified,
            knot_multiplicities: &[3, 3],
            knots: &[0.0, 1.0],
            knot_type: KnotType::Unspecified,
            weights: Some(&[1.0, 0.5, 1.0]),
            trim: None,
        };
        let mut c = BSplineCurve::create_canonical(&data).unwrap();
        assert!(c.affine_image(&Transform::IDENTITY).is_ok());
        for w in [-0.5, 0.0] {
            if let Some(p) = c.get_or_create_gw_nurb().unwrap().cpts_mut().get_mut(1) {
                p.w = w;
            }
            assert_eq!(c.canonical().unwrap().weights.get(1), Some(&w));
            assert!(matches!(
                c.affine_image(&Transform::IDENTITY),
                Err(SolidError::InvalidInput { .. })
            ));
        }
    }

    #[test]
    fn a_singular_map_is_refused() {
        let line = crate::curve::line::Line::create_line_segment(3, Point3::ZERO, Point3::X, None)
            .unwrap();
        let b = line.base_with_nurb().unwrap().into_owned();
        let flat = Transform::from_axes(Vec3::X, Vec3::Y, Vec3::ZERO, Point3::ZERO);
        assert!(matches!(
            b.affine_image(&flat),
            Err(SolidError::InvalidInput { .. })
        ));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
