
    use super::*;
    use crate::eval::SurfaceEval;

    fn std_frame() -> Frame {
        Frame {
            origin: [0.0, 0.0, 0.0],
            x_axis: [1.0, 0.0, 0.0],
            y_axis: [0.0, 1.0, 0.0],
        }
    }

    fn tilt() -> Frame {
        Frame {
            origin: [1.0, 2.0, 3.0],
            x_axis: [0.6, 0.8, 0.0],
            y_axis: [0.0, 0.0, 1.0],
        }
    }

    fn cyl_on(frame: Frame, radius: f64) -> Surface {
        Surface::Cylinder { frame, radius }
    }

    fn cone_on(frame: Frame, radius_at_origin: f64, half_angle: f64) -> Surface {
        Surface::Cone {
            frame,
            radius_at_origin,
            half_angle,
        }
    }

    fn plane() -> Surface {
        Surface::Plane {
            origin: [1.0, 2.0, 3.0],
            u_axis: [2.0, 1.0, 0.5],
            v_axis: [1.0, -1.0, 3.0],
        }
    }

    fn plane_through() -> Surface {
        Surface::PlaneThrough {
            origin: [1.0, 2.0, 3.0],
            u_point: [3.0, 3.0, 3.5],
            v_point: [2.0, 1.0, 6.0],
        }
    }

    /// The surfaces of tests 4 to 7: a plane, its three-point form, a cylinder, and cones of
    /// both signs of half angle.
    fn lying_surfaces() -> Vec<Surface> {
        vec![
            plane(),
            plane_through(),
            cyl_on(tilt(), 4.0),
            cone_on(tilt(), 2.0, 0.4),
            cone_on(tilt(), 2.0, -0.4),
        ]
    }

    const UVS: [[f64; 2]; 3] = [[0.3, 0.2], [1.9, 1.1], [-2.5, 0.7]];

    fn close(got: f64, want: f64) -> bool {
        (got - want).abs() <= 1e-12 * want.abs().max(1.0)
    }

    fn assert_close(got: f64, want: f64) {
        assert!(close(got, want), "got {got}, want {want}");
    }

    fn assert_vec2(got: Vec2, want: Vec2) {
        assert_close(got.x, want.x);
        assert_close(got.y, want.y);
    }

    fn assert_vec3(got: Vec3, want: Vec3) {
        assert_close(got.x, want.x);
        assert_close(got.y, want.y);
        assert_close(got.z, want.z);
    }

    fn dot2(a: Vec2, b: Vec2) -> f64 {
        a.x * b.x + a.y * b.y
    }

    fn cross2(a: Vec2, b: Vec2) -> f64 {
        a.x * b.y - a.y * b.x
    }

    fn refusal(r: Result<Chart>) -> DevelopFailure {
        match r {
            Ok(_) => panic!("the chart was built, not refused"),
            Err(e) => *e
                .develop_failure()
                .unwrap_or_else(|| panic!("not a development refusal: {e:?}")),
        }
    }

    #[test]
    fn a_cylinders_quarter_parallel_lies_flat_as_its_length() {
        let c0 = Chart::of(&cyl_on(std_frame(), 10.0), 0.0).unwrap();
        match c0.segment([0.0, 0.0], [HALF_PI, 0.0]).unwrap().0 {
            Seg2::Line { a, b } => {
                assert_vec2(a, Vec2::new(0.0, 0.0));
                assert_vec2(b, Vec2::new(5.0 * std::f64::consts::PI, 0.0));
            }
            other => panic!("not a line: {other:?}"),
        }
        let c1 = Chart::of(&cyl_on(std_frame(), 10.0), 1.0).unwrap();
        match c1.segment([0.0, 0.0], [HALF_PI, 0.0]).unwrap().0 {
            Seg2::Line { b, .. } => {
                assert_vec2(b, Vec2::new(11.0 * std::f64::consts::PI / 2.0, 0.0));
            }
            other => panic!("not a line: {other:?}"),
        }
    }

    #[test]
    fn a_cones_parallel_lies_flat_as_an_arc_about_the_apex() {
        let alpha = std::f64::consts::PI / 6.0;
        let v = 3.0_f64.sqrt();
        let c = Chart::of(&cone_on(std_frame(), 0.0, alpha), 0.0).unwrap();
        match c.segment([0.0, v], [TWO_PI, v]).unwrap().0 {
            Seg2::Arc {
                center,
                radius,
                start,
                sweep,
            } => {
                assert_vec2(center, Vec2::ZERO);
                assert_close(radius, 2.0);
                assert_close(start, 0.0);
                assert_close(sweep, -std::f64::consts::PI);
                assert_close(radius * sweep.abs(), TWO_PI);
            }
            other => panic!("not an arc: {other:?}"),
        }
        let c1 = Chart::of(&cone_on(std_frame(), 0.0, alpha), 0.1).unwrap();
        match c1.segment([0.0, v], [TWO_PI, v]).unwrap().0 {
            Seg2::Arc { radius, .. } => {
                assert_close(radius, (1.0 + 0.1 * det::cos(alpha)) / 0.5);
            }
            other => panic!("not an arc: {other:?}"),
        }
    }

    #[test]
    fn a_ruling_lies_flat_as_a_line_from_the_apex() {
        let c = Chart::of(&cone_on(tilt(), 1.0, 0.4), 0.0).unwrap();
        match c.segment([0.7, 0.0], [0.7, 5.0]).unwrap().0 {
            Seg2::Line { a, b } => {
                assert_close(a.distance(b), 5.0 / det::cos(0.4));
                assert!(cross2(a, b).abs() <= 1e-12 * a.length() * b.length());
            }
            other => panic!("not a line: {other:?}"),
        }
    }

    #[test]
    fn each_chart_keeps_the_first_fundamental_form() {
        for s in lying_surfaces() {
            let c = Chart::of(&s, 0.0).unwrap();
            let eval = SurfaceEval::new(&s).unwrap();
            for uv in UVS {
                let [j0, j1] = c.jacobian(uv).unwrap();
                let (_, su, sv) = eval.derivs(uv[0], uv[1]).unwrap();
                assert_close(dot2(j0, j0), su.dot(su));
                assert_close(dot2(j0, j1), su.dot(sv));
                assert_close(dot2(j1, j1), sv.dot(sv));
            }
        }
    }

    /// The neutral surface at `depth`, as a surface of its own with the same (u, v): the plane
    /// moved by `d n`; the cylinder of radius `R + d`; the cone of the same half angle whose
    /// origin moves by `-d sin α` along the axis and whose radius there grows by `d cos α`
    /// (`S + d n`, with `n = cos α (cos u x + sin u y) - sin α z`).
    fn neutral(s: &Surface, depth: f64) -> Surface {
        match s {
            Surface::Cylinder { frame, radius } => cyl_on(frame.clone(), radius + depth),
            Surface::Cone {
                frame,
                radius_at_origin,
                half_angle,
            } => {
                let z = Vec3::from_array(frame.x_axis).cross(Vec3::from_array(frame.y_axis));
                let o = Vec3::from_array(frame.origin) - z * (depth * det::sin(*half_angle));
                let moved = Frame {
                    origin: o.to_array(),
                    ..frame.clone()
                };
                cone_on(
                    moved,
                    radius_at_origin + depth * det::cos(*half_angle),
                    *half_angle,
                )
            }
            Surface::Plane {
                origin,
                u_axis,
                v_axis,
            } => {
                let n = Vec3::from_array(*u_axis).cross(Vec3::from_array(*v_axis));
                let o = Vec3::from_array(*origin) + n * (depth / n.length());
                Surface::Plane {
                    origin: o.to_array(),
                    u_axis: *u_axis,
                    v_axis: *v_axis,
                }
            }
            Surface::PlaneThrough {
                origin,
                u_point,
                v_point,
            } => {
                let o = Vec3::from_array(*origin);
                let (p, q) = (Vec3::from_array(*u_point), Vec3::from_array(*v_point));
                let n = (p - o).cross(q - o);
                let d = n * (depth / n.length());
                Surface::PlaneThrough {
                    origin: (o + d).to_array(),
                    u_point: (p + d).to_array(),
                    v_point: (q + d).to_array(),
                }
            }
            other => panic!("no neutral surface for {other:?}"),
        }
    }

    #[test]
    fn each_chart_keeps_the_first_fundamental_form_of_its_neutral_surface() {
        // At depth 0.5 the chart is an isometry of S + 0.5 n, read off that surface itself, and
        // the lift to the same depth is a point of it.
        for s in lying_surfaces() {
            let depth = 0.5;
            let c = Chart::of(&s, depth).unwrap();
            let n = neutral(&s, depth);
            let eval = SurfaceEval::new(&n).unwrap();
            for uv in UVS {
                let [j0, j1] = c.jacobian(uv).unwrap();
                let (p, su, sv) = eval.derivs(uv[0], uv[1]).unwrap();
                assert_close(dot2(j0, j0), su.dot(su));
                assert_close(dot2(j0, j1), su.dot(sv));
                assert_close(dot2(j1, j1), sv.dot(sv));
                assert_vec3(c.lift(uv, depth).unwrap(), p);
            }
        }
    }

    #[test]
    fn each_chart_keeps_its_orientation() {
        for s in lying_surfaces() {
            let c = Chart::of(&s, 0.0).unwrap();
            for uv in UVS {
                let [j0, j1] = c.jacobian(uv).unwrap();
                assert!(cross2(j0, j1) > 0.0, "{s:?} at {uv:?}");
            }
        }
    }

    #[test]
    fn the_chart_and_its_inverse_agree() {
        for depth in [0.0, 0.3] {
            for s in lying_surfaces() {
                let c = Chart::of(&s, depth).unwrap();
                for uv in UVS {
                    let p = c.point(uv).unwrap();
                    let back = c.param(p, uv[0]).unwrap();
                    for k in 0..2 {
                        let tol = 1e-12 * uv[k].abs().max(1.0);
                        assert!((back[k] - uv[k]).abs() <= tol, "{s:?} {uv:?}: {back:?}");
                    }
                }
            }
        }
    }

    /// A lift whose depth takes it past the cone's apex is refused at that depth; exactly on the
    /// apex it is accepted.
    #[test]
    fn a_lift_past_the_apex_at_its_depth_is_refused() {
        let c = Chart::of(&cone_on(std_frame(), 1.0, 0.4), 0.0).unwrap();
        match c.lift([0.0, 0.0], -10.0).unwrap_err().develop_failure() {
            Some(DevelopFailure::PastApex { radius }) => assert!(*radius < 0.0),
            other => panic!("not past the apex: {other:?}"),
        }
        let apex = Chart::of(&cone_on(std_frame(), 0.0, 0.4), 0.0).unwrap();
        assert!(apex.lift([0.0, 0.0], 0.0).is_ok());
    }

    #[test]
    fn a_lifted_point_lies_at_its_depth() {
        for s in lying_surfaces() {
            let c = Chart::of(&s, 0.0).unwrap();
            let eval = SurfaceEval::new(&s).unwrap();
            for uv in UVS {
                let want = eval.point(uv).unwrap();
                assert_vec3(c.lift(uv, 0.0).unwrap(), want);
            }
        }
        let cy = cyl_on(tilt(), 4.0);
        let c = Chart::of(&cy, 0.5).unwrap();
        let t = tilt();
        let axis_origin = Vec3::from_array(t.origin);
        let z = Vec3::from_array(t.x_axis).cross(Vec3::from_array(t.y_axis));
        for uv in UVS {
            let p = c.lift(uv, 0.5).unwrap();
            let w = p - axis_origin;
            let along = w.dot(z);
            let radial = w - z * along;
            assert_close(radial.length(), 4.5);
        }
        let co = cone_on(tilt(), 2.0, 0.4);
        let c = Chart::of(&co, 0.0).unwrap();
        let eval = SurfaceEval::new(&co).unwrap();
        for uv in UVS {
            let p0 = c.lift(uv, 0.0).unwrap();
            let p1 = c.lift(uv, 0.5).unwrap();
            let n = c.normal(uv).unwrap();
            assert_vec3(p1 - p0, n * 0.5);
            assert_close(n.length(), 1.0);
            let (_, su, sv) = eval.derivs(uv[0], uv[1]).unwrap();
            assert!(n.dot(su).abs() <= 1e-12 * su.length().max(1.0));
            assert!(n.dot(sv).abs() <= 1e-12 * sv.length().max(1.0));
        }
    }

    #[test]
    fn a_helix_pcurve_on_a_cylinder_lies_flat_as_a_line() {
        let c = Chart::of(&cyl_on(std_frame(), 5.0), 0.0).unwrap();
        let helix = Curve2::Spline {
            knots: vec![0.0, 0.0, 1.0, 1.0],
            points: vec![[0.0, 0.0], [TWO_PI, 30.0]],
        };
        match c.curve2(&helix).unwrap() {
            Curve2::Spline { knots, points } => {
                assert_eq!(knots, vec![0.0, 0.0, 1.0, 1.0]);
                assert_close(points[0][0], 0.0);
                assert_close(points[1][0], 10.0 * std::f64::consts::PI);
                assert_close(points[1][1], 30.0);
            }
            Curve2::RationalSpline { .. } => panic!("not a spline"),
        }
    }

    #[test]
    fn a_rational_pcurve_maps_by_its_weighted_controls() {
        let h = std::f64::consts::FRAC_1_SQRT_2;
        let c = Chart::of(&plane(), 0.0).unwrap();
        let arc = Curve2::RationalSpline {
            knots: vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            homogeneous: vec![[1.0, 0.0, 1.0], [h, h, h], [0.0, 1.0, 1.0]],
        };
        let mapped = c.curve2(&arc).unwrap();
        for i in 0..=8 {
            let t = f64::from(i) / 8.0;
            let got = mapped.eval(t).unwrap();
            let uv = arc.eval(t).unwrap();
            let want = c.point(uv).unwrap();
            assert_close(got[0], want.x);
            assert_close(got[1], want.y);
        }
    }

    #[test]
    fn the_surfaces_that_do_not_lie_flat_are_refused() {
        let sphere = Surface::Sphere {
            frame: std_frame(),
            radius: 2.0,
        };
        assert_eq!(
            refusal(Chart::of(&sphere, 0.0)),
            DevelopFailure::NotDevelopable { curvature: 0.25 }
        );
        let torus = Surface::Torus {
            frame: std_frame(),
            major_radius: 5.0,
            minor_radius: 1.0,
            tube_start: 0.0,
        };
        assert_eq!(
            refusal(Chart::of(&torus, 0.0)),
            DevelopFailure::NotDevelopable {
                curvature: 1.0 / (1.0 * 6.0)
            }
        );
        let ball = Surface::BallPatch {
            center: [0.0; 3],
            radius: 2.0,
        };
        assert_eq!(
            refusal(Chart::of(&ball, 0.0)),
            DevelopFailure::NotDevelopable { curvature: 0.25 }
        );
        let bilinear = Surface::Spline {
            u_knots: vec![0.0, 0.0, 1.0, 1.0],
            v_knots: vec![0.0, 0.0, 1.0, 1.0],
            points: vec![
                vec![[0.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
                vec![[1.0, 0.0, 0.0], [1.0, 1.0, 1.0]],
            ],
        };
        assert_eq!(
            refusal(Chart::of(&bilinear, 0.0)),
            DevelopFailure::NotExactClass
        );
    }

    #[test]
    fn out_of_range_input_is_refused_with_its_reason() {
        assert_eq!(
            refusal(Chart::of(&cyl_on(std_frame(), 1.0), -1.0)),
            DevelopFailure::NeutralRadius { radius: 0.0 }
        );
        assert_eq!(
            refusal(Chart::of(&cyl_on(std_frame(), -1.0), 0.0)),
            DevelopFailure::Radius { radius: -1.0 }
        );
        assert_eq!(
            refusal(Chart::of(&cone_on(std_frame(), 1.0, 0.0), 0.0)),
            DevelopFailure::HalfAngle { half_angle: 0.0 }
        );
        assert_eq!(
            refusal(Chart::of(&cone_on(std_frame(), 1.0, HALF_PI), 0.0)),
            DevelopFailure::HalfAngle {
                half_angle: HALF_PI
            }
        );
        let degenerate = Surface::Plane {
            origin: [0.0; 3],
            u_axis: [1.0, 0.0, 0.0],
            v_axis: [2.0, 0.0, 0.0],
        };
        assert_eq!(
            refusal(Chart::of(&degenerate, 0.0)),
            DevelopFailure::DegenerateAxes
        );
        assert_eq!(
            refusal(Chart::of(&cyl_on(std_frame(), 1.0), f64::NAN)),
            DevelopFailure::NotFinite
        );
        let skew = Frame {
            origin: [0.0; 3],
            x_axis: [1.0, 0.0, 0.0],
            y_axis: [1.0, 1.0, 0.0],
        };
        assert_eq!(
            refusal(Chart::of(&cyl_on(skew, 1.0), 0.0)),
            DevelopFailure::FrameNotOrthonormal
        );

        let past = Chart::of(&cone_on(std_frame(), 1.0, 0.4), -10.0).unwrap();
        match past.point([0.0, 0.0]).unwrap_err().develop_failure() {
            Some(DevelopFailure::PastApex { radius }) => {
                assert_close(*radius, 1.0 - 10.0 * det::cos(0.4));
            }
            other => panic!("not past the apex: {other:?}"),
        }
        // Behind the source's apex the point is off the cone, whatever the depth: r(v) < 0.
        let deep = Chart::of(&cone_on(std_frame(), 1.0, 0.4), 10.0).unwrap();
        let behind = 1.0 - 5.0 * det::tan(0.4);
        for refused in [
            deep.point([0.0, -5.0]),
            deep.jacobian([0.0, -5.0]).map(|[a, _]| a),
        ] {
            match refused.unwrap_err().develop_failure() {
                Some(DevelopFailure::BehindApex { radius }) => assert_close(*radius, behind),
                other => panic!("not behind the apex: {other:?}"),
            }
        }
        match deep.lift([0.0, -5.0], 0.0).unwrap_err().develop_failure() {
            Some(DevelopFailure::BehindApex { radius }) => assert_close(*radius, behind),
            other => panic!("not behind the apex: {other:?}"),
        }
        // A flat point whose source radius would be below 0: rho |sin a| - d cos a < 0.
        let shallow = Chart::of(&cone_on(std_frame(), 1.0, 0.4), 1.0).unwrap();
        match shallow
            .param(Vec2::new(0.1, 0.0), 0.0)
            .unwrap_err()
            .develop_failure()
        {
            Some(DevelopFailure::BehindApex { radius }) => {
                assert_close(*radius, 0.1 * det::sin(0.4) - det::cos(0.4));
            }
            other => panic!("not behind the apex: {other:?}"),
        }
        let at_apex = Chart::of(&cone_on(std_frame(), 0.0, 0.4), 0.0).unwrap();
        assert_eq!(
            at_apex
                .param(Vec2::ZERO, 0.0)
                .unwrap_err()
                .develop_failure(),
            Some(&DevelopFailure::AtApex)
        );
        let cone = Chart::of(&cone_on(std_frame(), 1.0, 0.4), 0.0).unwrap();
        assert_eq!(
            cone.segment([0.0, 1.0], [1.0, 2.0])
                .unwrap_err()
                .develop_failure(),
            Some(&DevelopFailure::NoExactImage)
        );
        let helix = Curve2::Spline {
            knots: vec![0.0, 0.0, 1.0, 1.0],
            points: vec![[0.0, 0.0], [TWO_PI, 30.0]],
        };
        assert_eq!(
            cone.curve2(&helix).unwrap_err().develop_failure(),
            Some(&DevelopFailure::NoExactImage)
        );
    }

    /// The apex of a cone at depth 0 is the flat's origin; at a depth that takes it past the apex it is refused.
    #[test]
    fn the_apex_lies_flat_at_the_origin() {
        let apex = Chart::of(&cone_on(std_frame(), 0.0, 0.4), 0.0).unwrap();
        assert_eq!(apex.point([0.7, 0.0]).unwrap(), Vec2::ZERO);
        let past = Chart::of(&cone_on(std_frame(), 0.0, 0.4), -0.1).unwrap();
        match past.point([0.7, 0.0]).unwrap_err().develop_failure() {
            Some(DevelopFailure::PastApex { .. }) => {}
            other => panic!("not past the apex: {other:?}"),
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
