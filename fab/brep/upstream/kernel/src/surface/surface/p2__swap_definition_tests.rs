
    use super::*;
    use crate::geom::axis2_placement::Axis2Placement;
    use crate::math::{Point3, Vec3};
    use crate::nurbs::b_spline_surface::p1::CanonicalSurfaceData;
    use crate::surface::torus::TorusOptions;

    /// `b`'s net with every control point moved onto its surface's axis (z through the
    /// origin), weights and knots kept: every sweep iso circle of the net is degenerate.
    fn collapse_onto_axis(b: &mut BSplineSurface) {
        let c = b.canonical().unwrap();
        let points: Vec<Point3> = c
            .control_points
            .iter()
            .map(|p| Point3::new(0.0, 0.0, p.z))
            .collect();
        b.set_canonical(&CanonicalSurfaceData {
            u_degree: c.u_degree,
            v_degree: c.v_degree,
            control_points: &points,
            form: c.form,
            u_multiplicities: &c.u_multiplicities,
            v_multiplicities: &c.v_multiplicities,
            u_knots: &c.u_knots,
            v_knots: &c.v_knots,
            knot_type: c.knot_type,
            weights: Some(&c.weights),
            uv_domain: None,
        })
        .unwrap();
    }

    /// WR-701: a swap keeps the surface as it was made, swapped: a torus made inside out
    /// (its generating circle inside out) is still inside out after the swap, which is made
    /// on a copy and taken back, and its generator still agrees with it (`SmSurfOfRevolution`
    /// Test #11).
    #[test]
    fn a_swap_keeps_an_inside_out_torus_inside_out() {
        let k = Kernel::default();
        let frame = Axis2Placement::default();
        let opts = TorusOptions {
            inside_out: true,
            ..TorusOptions::default()
        };
        let torus = Torus::create_canonical(&k, &frame, 4.0, 1.5, opts, None).unwrap();
        assert!(torus.inside_out, "made inside out");
        let mut s = Surface::from(torus);
        s.swap_uv(&k).unwrap();
        let SurfaceKind::Torus(t) = s.kind() else {
            panic!("a torus");
        };
        assert!(t.inside_out, "the swap dropped the torus's inside-out mark");
        let generator = t.base().gen_curve().unwrap();
        assert!(
            generator.inside_out_bit(),
            "the swap turned the generator over"
        );
        assert!(t.base().swap_uv());
    }

    /// WR-701: a swap whose polar converter cannot be made on the transposed net (every sweep
    /// iso circle degenerate) fails with nothing swapped and nothing notified: the cone,
    /// sphere, torus and surface of revolution are bit for bit as they were.
    #[test]
    fn a_swap_the_polar_converter_refuses_leaves_the_surface_as_it_was() {
        let k = Kernel::default();
        let frame = Axis2Placement::default();
        let mut cone = Cone::new_cylinder_bounded(
            Point3::ZERO,
            Vec3::X,
            Vec3::Y,
            2.0,
            0.0,
            360.0,
            3.0,
            false,
            false,
            false,
        );
        cone.make_nurb(&k).unwrap();
        collapse_onto_axis(cone.base_mut());
        let mut sphere = Sphere::create_canonical(&k, &frame, 2.0).unwrap();
        collapse_onto_axis(sphere.base.base_mut());
        let mut torus =
            Torus::create_canonical(&k, &frame, 4.0, 1.5, TorusOptions::default(), None).unwrap();
        collapse_onto_axis(torus.base.base_mut());
        let line = crate::primitive::api_curves::create_line_segment(
            Point3::new(2.0, 0.0, 0.0),
            Point3::new(2.0, 0.0, 3.0),
        )
        .unwrap();
        let mut revolution =
            SurfOfRevolution::create_canonical(&k, Curve::from(line), Point3::ZERO, Vec3::Z, false)
                .unwrap();
        collapse_onto_axis(revolution.base_mut());
        for (what, mut s) in [
            ("cone", Surface::from(cone)),
            ("sphere", Surface::from(sphere)),
            ("torus", Surface::from(torus)),
            ("surface of revolution", Surface::from(revolution)),
        ] {
            let before = format!("{s:?}");
            let mut events = 0;
            let r = s.swap_uv_notifying(&k, &mut |_, _, _| {
                events += 1;
                Ok(())
            });
            assert!(
                r.is_err(),
                "{what}: the converter accepts the collapsed net"
            );
            assert_eq!(events, 0, "{what}: notified a swap that failed");
            assert_eq!(format!("{s:?}"), before, "{what}: changed by a failed swap");
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
