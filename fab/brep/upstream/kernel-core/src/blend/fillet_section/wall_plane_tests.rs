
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

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
