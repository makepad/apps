
    use super::*;
    use crate::geom::extent2d::Extent2d;
    use crate::geom::vector2d::Point2;
    use crate::math::Vec2;
    use crate::surface::plane::Plane;
    use crate::surface::procedural_blend::chamfer::ChamferSize;
    use crate::surface::procedural_blend::convert::{exact_rebuild, exact_to_record};
    use crate::surface::procedural_blend::record::ChamferSizeRecord;

    /// check-once: a face keeping an exact round (here a chamfer's chord between two planes) has
    /// a content digest, so the body check keeps it clean: the same for its copy, another for
    /// other sizes, and another again for its bare net.
    #[test]
    fn a_face_keeping_an_exact_round_has_a_digest() {
        use crate::geom::content::{Content, Digest};
        let k = Kernel::default();
        let domain = Extent2d::from_points(Point2::new(-2.0, -2.0), Point2::new(2.0, 2.0));
        let plane = |origin, along| {
            let mut plane = Plane::new(origin, along, Vec3::Z, Vec2::new(1.0, 1.0), &domain);
            plane.make_nurb().unwrap();
            Surface::from(plane)
        };
        let ray = Vec3::new(0.6, 0.8, 0.0);
        let supports = [plane(Vec3::ZERO, Vec3::X), plane(Vec3::ZERO, ray)];
        let wedge = det::acos(0.6);
        let face = |[d0, d1]: [f64; 2]| {
            let foot0 = Vec3::X * d0;
            let foot1 = ray * d1;
            let centre = Point3::new(d0, (d1 - d0 * ray.x) / ray.y, 0.0);
            let mut net = plane(foot0, (foot1 - foot0).unitize().unwrap());
            let size = ChamferDefinition::new(ChamferSize::Distances([d0, d1]), wedge).unwrap();
            let inputs = ClassInputs {
                uv: [Point2::new(d0, 0.0), Point2::new(d1, 0.0)],
                offsets: [-centre.y, (centre - foot1).dot(ray.cross(Vec3::Z))],
                centre,
                tol: 1e-8,
                ball_on_collapsed: false,
                radii_can_change: false,
            };
            let bare = net.clone();
            let def =
                ExactRound::chord(&k, [&supports[0], &supports[1]], size, None, inputs).unwrap();
            net.set_exact_round(Some(def));
            (net, bare)
        };
        let digest = |s: &Surface| {
            let mut d = Digest::new();
            s.content(&mut d).map(|()| d.finish())
        };
        let (a, bare) = face([1.0, 0.25]);
        let id = digest(&a);
        assert!(id.is_some(), "a face keeping an exact round has a digest");
        assert_eq!(id, digest(&a.clone()), "its copy has the same");
        assert_ne!(
            id,
            digest(&face([1.0, 0.5]).0),
            "other sizes, another digest"
        );
        assert_ne!(id, digest(&bare), "the bare net is another content");
    }

    #[test]
    fn a_chamfer_record_retains_which_side_of_each_foot_its_centre_lies_on() {
        let k = Kernel::default();
        let domain = Extent2d::from_points(Point2::new(-2.0, -2.0), Point2::new(2.0, 2.0));
        let plane = |origin, along| {
            let mut plane = Plane::new(origin, along, Vec3::Z, Vec2::new(1.0, 1.0), &domain);
            plane.make_nurb().unwrap();
            Surface::from(plane)
        };
        // The setback rays enclose a 3:4:5 angle. Their UV normals point out of the
        // wedge on the first support and into it on the second.
        let ray = Vec3::new(0.6, 0.8, 0.0);
        let supports = [plane(Vec3::ZERO, Vec3::X), plane(Vec3::ZERO, ray)];
        let wedge = det::acos(0.6);
        let short = [1.0, 0.25];
        let long = [1.65625, 1.34375];
        // The short and long sections have the same normal offset lengths (7/16 and
        // 17/16), but their centres lie on opposite sides of the plane y=0. At its
        // crossing, a few ulps of rounding in the stored setback remain admissible.
        let below = [1.0, 0.6 - 2.0 * f64::EPSILON];
        let above = [1.0, 0.6 + 2.0 * f64::EPSILON];
        for (distances, replacement, should_rebuild) in [
            (short, long, false),
            (long, short, false),
            (below, above, true),
        ] {
            let [d0, d1] = distances;
            let foot0 = Vec3::X * d0;
            let foot1 = ray * d1;
            // The centre projects onto foot0 at x=d0 and onto foot1 at centre·ray=d1.
            let centre = Point3::new(d0, (d1 - d0 * ray.x) / ray.y, 0.0);
            let mut net = plane(foot0, (foot1 - foot0).unitize().unwrap());
            let size = ChamferDefinition::new(ChamferSize::Distances(distances), wedge).unwrap();
            let inputs = ClassInputs {
                uv: [Point2::new(d0, 0.0), Point2::new(d1, 0.0)],
                offsets: [-centre.y, (centre - foot1).dot(ray.cross(Vec3::Z))],
                centre,
                tol: 1e-8,
                ball_on_collapsed: false,
                radii_can_change: false,
            };
            let def =
                ExactRound::chord(&k, [&supports[0], &supports[1]], size, None, inputs).unwrap();
            net.set_exact_round(Some(def));
            let mut record = exact_to_record(&k, &net).unwrap();
            exact_rebuild(&Kernel::default(), &record).unwrap();
            record.chamfer.as_mut().unwrap().size = ChamferSizeRecord::Distances(replacement);
            assert_eq!(
                exact_rebuild(&Kernel::default(), &record).is_ok(),
                should_rebuild
            );
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
