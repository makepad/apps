
    use super::*;

    fn frame(origin: [f64; 3], x_axis: [f64; 3], y_axis: [f64; 3]) -> Frame {
        Frame {
            origin,
            x_axis,
            y_axis,
        }
    }

    #[test]
    fn a_short_certified_arc_far_from_the_origin_keeps_its_selected_sweep() {
        let source = frame([1e6, 0., 0.], [1., 0., 0.], [0., 1., 0.]);
        let target = frame([1e6, 0., 0.], [0.8, 0., 0.6], [0., 1., 0.]);
        let arc = PlanarPiece::Seg(Seg2::Arc {
            center: Vec2::ZERO,
            radius: 1.,
            start: 0.,
            sweep: 0.0005,
        });
        let projected = project_arcs(&target, &source, &[arc], 1e9)
            .unwrap()
            .unwrap();
        assert_eq!(projected.len(), 1);
        let points = match &projected[0] {
            Projection::Conic { a, apex, b, .. } => vec![*a, *apex, *b],
            Projection::Spline { spline, .. } => spline.points.clone(),
            Projection::Line(a, b) => vec![*a, *b],
            other => panic!("a tiny selected arc must not become a full ellipse: {other:?}"),
        };
        let expected = |t: f64| {
            to_local(
                &target,
                to_world(&source, Vec2::new(det::cos(t), det::sin(t)), 0.),
            )
        };
        assert!(points.first().unwrap().distance(expected(0.)) < 1e-7);
        assert!(points.last().unwrap().distance(expected(0.0005)) < 1e-7);
        assert!(points.iter().all(|p| p.distance(expected(0.)) < 0.001));
    }

    #[test]
    fn a_full_certified_circle_projects_to_an_ellipse() {
        let source = frame([0., 0., 0.], [1., 0., 0.], [0., 1., 0.]);
        let target = frame([0., 0., 0.], [0.8, 0., 0.6], [0., 1., 0.]);
        let arc = PlanarPiece::Seg(Seg2::Arc {
            center: Vec2::ZERO,
            radius: 5.,
            start: 0.,
            sweep: std::f64::consts::TAU,
        });
        let projected = project_arcs(&target, &source, &[arc], 1e9)
            .unwrap()
            .unwrap();
        assert!(
            matches!(projected.as_slice(), [Projection::Ellipse { center, major, minor }] if *center == Vec2::ZERO && (major.length() - 5.).abs() < 1e-14 && (*minor - 4.).abs() < 1e-14)
        );
    }

    #[test]
    fn a_retraced_linear_image_keeps_its_complete_extent_once() {
        let projected = coalesce_linear(vec![
            Projection::Line(Vec2::new(1., 0.), Vec2::new(4., 0.)),
            Projection::Line(Vec2::new(4., 0.), Vec2::new(-2., 0.)),
        ]);
        assert_eq!(
            projected,
            vec![Projection::Line(Vec2::new(4., 0.), Vec2::new(-2., 0.))]
        );
    }

    #[test]
    fn representability_is_checked_before_a_projection_is_stored() {
        let pts = vec![Vec2::new(1e10, 0.), Vec2::new(1e10, 5.)];
        assert!(classify_control(pts, 1, None, 1e10, true, 1e9).is_err());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
