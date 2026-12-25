
    use super::*;
    use crate::surface::plane::Plane;

    fn curve(dim: u64, cps: &[Point3], knots: &[f64], mults: &[usize]) -> BSplineCurve {
        BSplineCurve::create_canonical(&CanonicalData {
            dim,
            degree: if cps.len() == 2 { 1 } else { 3 },
            control_points: cps,
            form: BSplineCurveForm::Unspecified,
            knot_multiplicities: mults,
            knots,
            knot_type: KnotType::Unspecified,
            weights: None,
            trim: None,
        })
        .unwrap()
    }

    /// A closed cubic profile (a rounded blob, counter-clockwise seen from +z, its seam a
    /// C0 joint) pushed from z = -5 to the plane z = 0, and the traced inputs the build reads:
    /// a ball of radius 1 inside it under the plane (the top edge of a boss rounded).
    #[allow(clippy::type_complexity)]
    fn blob_round() -> (Kernel, [Surface; 2], [BSplineCurve; 5]) {
        let k = Kernel::default();
        let pts = [
            (10.0, 0.0),
            (10.0, 6.0),
            (4.0, 9.0),
            (-6.0, 8.0),
            (-10.0, 0.0),
            (-7.0, -8.0),
            (3.0, -9.0),
            (10.0, -6.0),
            (10.0, 0.0),
        ];
        let knots = [0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0];
        let mults = [4, 1, 1, 1, 1, 1, 4];
        let mut cps = Vec::new();
        for &(x, y) in &pts {
            cps.push(Point3::new(x, y, -5.0));
            cps.push(Point3::new(x, y, 0.0));
        }
        let wall = BSplineSurface::create_canonical(&CanonicalSurfaceData {
            u_degree: 3,
            v_degree: 1,
            control_points: &cps,
            form: BSplineSurfaceForm::Unspecified,
            u_multiplicities: &mults,
            v_multiplicities: &[2, 2],
            u_knots: &knots,
            v_knots: &[0.0, 1.0],
            knot_type: KnotType::Unspecified,
            weights: None,
            uv_domain: None,
        })
        .unwrap();
        // (bounded round the blob: its NURBS form is what the station solves read)
        let plane = Surface::from(Plane::new(
            Point3::new(0.0, 0.0, 0.0),
            Vec3::X,
            Vec3::Y,
            crate::math::Vec2::new(1.0, 1.0),
            &crate::geom::extent2d::Extent2d::from_bounds(-30.0, -30.0, 30.0, 30.0),
        ));
        let at_z =
            |z: f64| -> Vec<Point3> { pts.iter().map(|&(x, y)| Point3::new(x, y, z)).collect() };
        // the traced rails on [0, 1]: the wall's at the centre's height, the plane's in it
        let unit_knots: Vec<f64> = knots.iter().map(|t| t / 6.0).collect();
        let rail_w = curve(3, &at_z(-1.0), &unit_knots, &mults);
        let rail_p = curve(3, &at_z(0.0), &unit_knots, &mults);
        // the centre at the start: inside, left of the profile's tangent (0, 1)
        let c0 = Point3::new(9.0, 0.0, -1.0);
        let center = curve(3, &[c0, Point3::new(9.0, 1.0, -1.0)], &[0.0, 1.0], &[2, 2]);
        let uv_w = curve(
            2,
            &[Point3::new(0.0, 0.8, 0.0), Point3::new(6.0, 0.8, 0.0)],
            &[0.0, 1.0],
            &[2, 2],
        );
        let uv_p = curve(
            2,
            &[Point3::new(0.0, 0.0, 0.0), Point3::new(1.0, 0.0, 0.0)],
            &[0.0, 1.0],
            &[2, 2],
        );
        (
            k,
            [Surface::from(wall), plane],
            [center, rail_w, rail_p, uv_w, uv_p],
        )
    }

    fn built(k: &Kernel, faces: &[Surface; 2], inputs: &[BSplineCurve; 5]) -> ProceduralBlend {
        let [mut center, mut rail_w, mut rail_p, mut uv_w, mut uv_p] = inputs.clone();
        let s = wall_and_plane_round(
            k,
            1.0e-3,
            &mut center,
            [&mut rail_w, &mut rail_p],
            [&faces[0], &faces[1]],
            [&mut uv_w, &mut uv_p],
            1.0,
        )
        .unwrap()
        .expect("the closed form takes a plane and a wall pushed out of it");
        match s.kind() {
            SurfaceKind::ProceduralBlend(pb) => pb.as_ref().clone(),
            _ => panic!("the closed form is a blend by its definition"),
        }
    }

    #[test]
    fn a_closed_form_round_is_proved_again_by_its_own_certificate() {
        let (k, faces, inputs) = blob_round();
        let pb = built(&k, &faces, &inputs);
        let bound = pb.bound();
        let proved = super::super::recertify::recertify(&k, &pb).expect("proved");
        assert!(proved <= bound, "proved {proved} over the bound {bound}");
        // the same round far from the origin (its own frame)
        let far = pb.translated(&k, Vec3::new(4.0e3, -2.5e3, 7.0e2)).unwrap();
        let proved_far = super::super::recertify::recertify(&k, &far).expect("proved far");
        assert!(proved_far <= far.bound());
    }

    #[test]
    fn small_closed_form_round_moved_far_from_origin_recertifies() {
        let (k, faces, inputs) = blob_round();
        let mut pb = built(&k, &faces, &inputs);
        // Scale to 0.2x (size ~2.0, radius 0.2) like #29322 so moving >= 9000 mm puts
        // world-coordinate rounding past LEADER_REL * local_size.
        pb.transform_at_depth(
            &k,
            &crate::geom::axis2_placement::Axis2Placement::default(),
            Some(Vec3::new(0.2, 0.2, 0.2)),
            0,
        )
        .unwrap();
        let rx = Vec3::new(0.6, 0.72, 0.348_711_915_483_253_86)
            .unitize()
            .unwrap();
        let ry = Vec3::new(-0.72, 0.6, 0.0).unitize().unwrap();
        for &(dx, dy, dz, rotated) in &[
            (9.0e3, 0.0, 0.0, false),
            (1.0e4, 0.0, 0.0, false),
            (-1.0e4, 0.0, 0.0, false),
            (0.0, 1.0e4, 0.0, false),
            (0.0, 0.0, 1.0e4, false),
            (1.0e5, 0.0, 0.0, false),
            (1.0e4, -5.0e3, 3.0e3, true),
            (1.0e5, -5.0e4, 3.0e4, true),
        ] {
            let mut moved = pb.clone();
            let (xd, yd) = if rotated {
                (rx, ry)
            } else {
                (Vec3::X, Vec3::Y)
            };
            let place = crate::geom::axis2_placement::Axis2Placement::from_stored(
                Vec3::new(dx, dy, dz),
                xd,
                yd,
            );
            moved.transform_at_depth(&k, &place, None, 0).unwrap();
            let proved = super::super::recertify::recertify(&k, &moved).unwrap_or_else(|e| {
                panic!("moved ({dx}, {dy}, {dz}, rotated={rotated}) should recertify: {e}")
            });
            assert!(
                proved <= moved.bound(),
                "moved ({dx}, {dy}, {dz}, rotated={rotated}): proved {proved} > bound {}",
                moved.bound()
            );
        }

        // A genuinely perturbed leader at 10 000 mm is still refused.
        let mut tampered = pb.clone();
        let place = crate::geom::axis2_placement::Axis2Placement::from_stored(
            Vec3::new(1.0e4, 0.0, 0.0),
            Vec3::X,
            Vec3::Y,
        );
        tampered.transform_at_depth(&k, &place, None, 0).unwrap();
        let lc = tampered.def.leader.canonical().unwrap();
        let mut pts = lc.control_points.clone();
        let mid = pts.len() / 2;
        pts[mid] += Vec3::new(1.0e-5, 0.0, 0.0);
        tampered
            .def
            .leader
            .set_canonical(&CanonicalData {
                dim: lc.dim,
                degree: lc.degree,
                control_points: &pts,
                form: lc.form,
                knot_multiplicities: &lc.knot_multiplicities,
                knots: &lc.knots,
                knot_type: lc.knot_type,
                weights: (!lc.weights.is_empty()).then_some(lc.weights.as_slice()),
                trim: None,
            })
            .unwrap();
        assert!(super::super::recertify::recertify(&k, &tampered).is_err());
    }

    #[test]
    fn a_closed_form_net_moved_off_its_definition_is_refused() {
        let (k, faces, inputs) = blob_round();
        let pb = built(&k, &faces, &inputs);
        let c = pb.net.canonical().unwrap();
        let mut moved = c.control_points.clone();
        // a control point of the plane's row, in the plane, by ten bounds
        let i = 3 * (moved.len() / 6) + 2;
        moved[i] += Vec3::new(10.0 * pb.bound(), 0.0, 0.0);
        let net = BSplineSurface::create_canonical(&CanonicalSurfaceData {
            u_degree: c.u_degree,
            v_degree: c.v_degree,
            control_points: &moved,
            form: c.form,
            u_multiplicities: &c.u_multiplicities,
            v_multiplicities: &c.v_multiplicities,
            u_knots: &c.u_knots,
            v_knots: &c.v_knots,
            knot_type: c.knot_type,
            weights: (!c.weights.is_empty()).then_some(c.weights.as_slice()),
            uv_domain: None,
        })
        .unwrap();
        let mut off = pb.clone();
        off.net = net;
        assert!(super::super::recertify::recertify(&k, &off).is_err());
    }

    #[test]
    fn a_closed_form_chamfer_is_proved_again_by_its_own_certificate() {
        let (k, faces, inputs) = blob_round();
        let [mut center, mut rail_w, mut rail_p, mut uv_w, mut uv_p] = inputs;
        let sizes = ChamferDefinition::of_offsets([1.0, 1.0], core::f64::consts::FRAC_PI_2).unwrap();
        let s = wall_and_plane_chamfer(
            &k,
            1.0e-3,
            &mut center,
            [&mut rail_w, &mut rail_p],
            [&faces[0], &faces[1]],
            [&mut uv_w, &mut uv_p],
            [1.0, 1.0],
            sizes,
        )
        .unwrap()
        .expect("the closed form takes a chord between a plane and a wall pushed out of it");
        let SurfaceKind::ProceduralBlend(pb) = s.kind() else {
            panic!("the closed form is a blend by its definition")
        };
        // a ruled net: two rows
        assert_eq!(pb.net().canonical().unwrap().v_degree, 1);
        let proved = super::super::recertify::recertify(&k, pb).expect("proved");
        assert!(proved <= pb.bound(), "proved {proved} over the bound {}", pb.bound());
    }

    #[test]
    fn the_direct_build_runs_on_the_profile_s_own_parameter() {
        let (k, faces, _) = blob_round();
        let sizes = ChamferDefinition::of_offsets([1.0, 1.0], core::f64::consts::FRAC_PI_2).unwrap();
        for chamfer in [None, Some(sizes)] {
            // the seam's station: the ball inside the wall and under the plane
            let direct = |centre: Point3| {
                wall_and_plane_direct(
                    &k,
                    1.0e-3,
                    [&faces[0], &faces[1]],
                    [-1.0, -1.0],
                    [1.0, 1.0],
                    chamfer,
                    centre,
                    [Point3::new(10.0, 0.0, -1.0), Point3::new(9.0, 0.0, 0.0)],
                    Vec3::Y,
                )
                .unwrap()
            };
            let built = direct(Point3::new(9.0, 0.0, -1.0)).expect("built without a trace");
            for c in built.rails.iter().chain(&built.uvs).chain([&built.center]) {
                let i = c.natural_interval();
                assert_eq!((i.min(), i.max()), (0.0, 6.0));
            }
            let SurfaceKind::ProceduralBlend(pb) = built.surface.kind() else {
                panic!("the direct build is a blend by its definition")
            };
            let proved = super::super::recertify::recertify(&k, pb).expect("proved");
            assert!(proved <= pb.bound());
            // a station that is not the closed form's is left to the trace
            assert!(direct(Point3::new(9.1, 0.0, -1.0)).is_none());
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
