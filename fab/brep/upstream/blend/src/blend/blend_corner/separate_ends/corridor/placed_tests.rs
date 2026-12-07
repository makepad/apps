
    use super::*;
    use crate::curve::line::BoundedLineOptions;
    use crate::geom::extent1d::Extent1d;
    use crate::geom::extent2d::Extent2d;
    use crate::math::det;
    use crate::math::Vec2;

    #[test]
    fn contact_with_a_tilted_cap_does_not_put_the_endpoint_at_the_placed_level() {
        let axis = Axis::new(Vec3::X).unwrap();
        let rise = 1e-8;
        let contact = Point3::new(rise, 0.0, 1.0);
        let zero = Ivl::from(0.0);
        assert!(reaches_cap((zero, zero), (zero, zero)));
        let offset = axis.level_offset(contact, 0.0).unwrap();
        assert!(!reaches_cap((offset, zero), (offset, zero)));
    }

    #[test]
    fn an_opening_wall_needs_its_actual_trim_to_stop_at_the_start() {
        let axes = [Vec3::X, Vec3::Y, Vec3::Z].map(|axis| Axis::new(axis).unwrap());
        let frame = Frame { axes };
        let levels = Levels::build(&Kernel::default(), &Brep::default(), &frame)
            .unwrap()
            .unwrap();
        let zone = 1e-4;
        let placed = Placed {
            frame,
            levels,
            zone,
        };
        let arm = Arm::new(
            Point3::ZERO,
            Point3::X,
            Point3::Y,
            Point3::Z,
            1.0,
            [FaceId::from_index(0); 5],
        )
        .unwrap();
        let nominal = [
            Span::between(0.0, 0.0),
            Span::between(-2.0, 0.0),
            Span::between(-2.0, 0.0),
        ];
        assert_eq!(placed.foreign_contact(arm, nominal, None), None);
        assert_eq!(
            placed.foreign_contact(arm, nominal, Some(nominal)),
            Some(false)
        );
        let mut advanced = nominal;
        advanced[2].hi = zone / 2.0;
        assert_eq!(placed.foreign_contact(arm, nominal, Some(advanced)), None);
    }

    #[test]
    fn a_long_edge_does_not_hide_an_offset_across_a_cardinal_cap() {
        let length = det::powi(2.0_f64, 20);
        let line = Line::bounded(
            Point3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 0.6, 0.8),
            &Extent1d::from_min_max(0.0, length),
            &BoundedLineOptions::default(),
        );
        let axis = Axis::new(Vec3::new(1.0, 0.0, 0.0)).expect("finite cap normal");
        let anchor = Point3::new(1.0, 0.0, 0.0);
        let offset = det::powi(2.0_f64, -35);
        assert!(line.point_error(length).expect("finite end error") > offset);
        for t in [0.0, length] {
            let (spatial, error) = axis
                .edge_residual(&line, t, anchor)
                .expect("finite line endpoint");
            assert!(reaches_level(spatial, error, 0.0));
            assert!(!reaches_level(Ivl::from(offset), error, 0.0));
        }
    }

    #[test]
    fn tangential_travel_and_translation_do_not_hide_a_shift_across_the_cap() {
        let length = det::powi(2.0_f64, 20);
        let offset = det::powi(2.0_f64, -35);
        let diagonal = std::f64::consts::FRAC_1_SQRT_2;
        let normal = Vec3::new(0.6, 0.8, 0.0);
        for (origin, normal, tangent, parameters) in [
            (
                normal,
                normal,
                Vec3::new(-0.8, 0.6, 0.0),
                [length, length + 1.0],
            ),
            (
                Point3::new(length + 1.0, 1.0 - length, 0.0),
                Vec3::new(diagonal, diagonal, 0.0),
                Vec3::new(diagonal, -diagonal, 0.0),
                [0.0, 1.0],
            ),
        ] {
            let [start, end] = parameters;
            let line = Line::bounded(
                origin,
                tangent,
                &Extent1d::from_min_max(start, end),
                &BoundedLineOptions::default(),
            );
            let plane = test_chart(origin, normal, tangent, end);
            let axis = Axis::new(normal).expect("finite cap normal");
            for (shift, contact) in [(-offset, false), (0.0, true), (offset, false)] {
                let ends = parameters.map(|v| [vec![shift], vec![v]]);
                let lifted = trim::projected_uv_ends(&plane, &ends, normal, origin)
                    .expect("affine trim within the chart");
                for (t, lifted) in parameters.into_iter().zip(lifted) {
                    let spatial = axis
                        .edge_residual(&line, t, origin)
                        .expect("finite line endpoint");
                    assert_eq!(reaches_cap(spatial, lifted), contact, "shift={shift}");
                }
            }
        }
    }

    #[test]
    fn a_nearly_tangential_spatial_edge_cannot_overrun_an_unchanged_uv_cap() {
        let length = det::powi(2.0_f64, 20);
        let normal = Vec3::new(0.6, 0.8, 0.0);
        let tangent = Vec3::new(-0.8, 0.6, 0.0);
        let line = Line::bounded(
            normal,
            Vec3::new(tangent.x, next_up(tangent.y), 0.0),
            &Extent1d::from_min_max(length, length + 1.0),
            &BoundedLineOptions::default(),
        );
        let plane = test_chart(normal, normal, tangent, length + 1.0);
        let axis = Axis::new(normal).expect("finite cap normal");
        let parameters = [length, length + 1.0];
        let ends = parameters.map(|v| [vec![0.0], vec![v]]);
        let lifted = trim::projected_uv_ends(&plane, &ends, normal, normal)
            .expect("affine trim within the chart");
        for (t, lifted) in parameters.into_iter().zip(lifted) {
            let spatial = axis
                .edge_residual(&line, t, normal)
                .expect("finite line endpoint");
            assert!(!reaches_cap(spatial, lifted));
        }
    }

    fn test_chart(origin: Point3, normal: Vec3, tangent: Vec3, end: f64) -> Plane {
        Plane::new(
            origin,
            normal,
            tangent,
            Vec2::new(1.0, 1.0),
            &Extent2d::from_bounds(-1.0, 0.0, 1.0, end + 1.0),
        )
    }

    #[test]
    fn a_clamped_trim_must_not_hide_a_bend_between_its_ends() {
        let plane = Plane::new(
            Point3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec2::new(1.0, 1.0),
            &Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0),
        );
        let epsilon = 0.125;
        let normal = Vec3::new(1.0, 1.0, 0.0);
        let anchor = Point3::new(epsilon, 0.0, 0.0);
        let bent = [
            [vec![-epsilon], vec![epsilon]],
            [vec![epsilon], vec![-epsilon]],
        ];
        assert!(trim::projected_uv_ends(&plane, &bent, normal, anchor).is_none());

        let straight = [
            [vec![-epsilon], vec![epsilon]],
            [vec![epsilon], vec![epsilon]],
        ];
        let [(first, first_error), (last, last_error)] =
            trim::projected_uv_ends(&plane, &straight, normal, anchor)
                .expect("a fixed UV coordinate only shortens the straight segment");
        assert!(reaches_level(first, first_error, 0.0));
        assert!(!reaches_level(last, last_error, 0.0));
    }

    #[test]
    fn either_cardinal_axis_sign_preserves_the_next_value_across_a_cap() {
        let at = 1.0_f64;
        for direction in [1.0, -1.0] {
            let axis = Axis::new(Vec3::new(direction, 0.0, 0.0)).expect("finite cap normal");
            let level = direction * at;
            let no_rounding = Ivl::from(0.0);
            let stored = cardinal_point_roundoff(&[level]).expect("finite stored coordinate");
            for (x, contact) in [(next_down(at), false), (at, true), (next_up(at), false)] {
                let point = [Ivl::from(x), Ivl::from(2.0), Ivl::from(3.0)];
                assert_eq!(
                    reaches_level(axis.coordinate_bounds(point), no_rounding, level),
                    contact,
                    "direction={direction}, x={x:?}"
                );
                let residual = Ivl::from(direction * x - level);
                assert_eq!(reaches_level(residual, stored, 0.0), contact);
            }
            let inside_rounding_cell = direction * (next_up(at) - at) * 0.25;
            assert!(reaches_level(Ivl::from(inside_rounding_cell), stored, 0.0));
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
