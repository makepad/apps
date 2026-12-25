
    use super::*;
    use crate::math::det;

    fn o() -> Point3 {
        Point3::new(0.0, 0.0, 0.0)
    }

    #[test]
    fn validators_match_upstream() {
        assert!(is_positive_dim(1.0));
        assert!(!is_positive_dim(EFF_ZERO));
        assert!(!is_positive_dim(f64::NAN));
        assert!(!is_positive_dim(f64::INFINITY));
        assert!(sphere_radius_valid(OP_SPHERE, 5.0).is_ok());
        assert!(sphere_radius_valid(OP_SPHERE, -5.0).is_err());
        assert!(sphere_radius_valid(OP_SPHERE, 0.0).is_err());
        assert!(torus_radii_valid(OP_TORUS, 10.0, 2.0).is_ok());
        assert!(torus_radii_valid(OP_TORUS, 2.0, 2.0).is_ok());
        assert!(torus_radii_valid(OP_TORUS, 10.0, 0.0).is_err());
        assert!(torus_radii_valid(OP_TORUS, 0.0, 2.0).is_err());
        assert!(torus_radii_valid(OP_TORUS, 1.0, 2.0).is_err());
        assert!(cone_dims_valid(0.0, 1.0, 1.0));
        assert!(!cone_dims_valid(0.0, 0.0, 1.0));
        assert!(!cone_dims_valid(-1.0, 10.0, 20.0));
        assert!(!cone_dims_valid(5.0, 10.0, -20.0));
    }

    #[test]
    fn invalid_inputs_are_rejected_before_the_kernel() {
        let k = &mut Kernel::default();
        assert!(matches!(
            create_box(k, o(), 0.0, 10.0, 20.0),
            Err(SolidError::InvalidInput { .. })
        ));
        assert!(matches!(
            create_sphere(k, o(), 0.0),
            Err(SolidError::InvalidInput { .. })
        ));
        assert!(matches!(
            create_cylinder(k, o(), -1.0, 20.0),
            Err(SolidError::InvalidInput { .. })
        ));
        assert!(matches!(
            create_cylinder_surface(k, o(), 5.0, -20.0),
            Err(SolidError::InvalidInput { .. })
        ));
        assert!(matches!(
            create_cone_surface(k, o(), 5.0, 10.0, -20.0),
            Err(SolidError::InvalidInput { .. })
        ));
        assert!(matches!(
            create_pyramid(k, o(), 0.0, 1.0),
            Err(SolidError::InvalidInput { .. })
        ));
        for (a0, a1) in [(400.0, 450.0), (90.0, 10.0), (45.0, 45.0), (0.0, 400.0)] {
            assert!(matches!(
                create_cylindrical_box(k, o(), 10.0, 2.0, 5.0, a0, a1),
                Err(SolidError::InvalidInput { .. })
            ));
        }
        assert!(matches!(
            create_sphere_no_pole(k, o(), 0.0),
            Err(SolidError::InvalidInput { .. })
        ));
    }

    /// Every sphere builder refuses a radius that is not finite and above `SM_EFF_ZERO`,
    /// as invalid input naming the radius: a negative one too, for which the ordinary
    /// sphere of its magnitude used to be built.
    #[test]
    fn a_sphere_radius_not_above_zero_is_refused_naming_the_radius() {
        let k = &mut Kernel::default();
        for radius in [
            -3.0,
            -EFF_ZERO,
            0.0,
            EFF_ZERO,
            f64::NAN,
            f64::INFINITY,
            f64::NEG_INFINITY,
        ] {
            for built in [
                create_sphere(k, o(), radius),
                create_partial_sphere(k, o(), radius, 0.0, 90.0),
                create_sphere_no_pole(k, o(), radius),
                create_sphere_no_pole_with_tolerance(k, o(), radius, 1e-6),
            ] {
                match built {
                    Err(SolidError::InvalidInput { reason, .. }) => {
                        assert!(reason.contains("radius"), "{radius}: {reason}");
                    }
                    Err(other) => panic!("{radius}: refused as {other:?}"),
                    Ok(_) => panic!("{radius}: built a body"),
                }
            }
        }
        // the least radius above the limit is not refused for its radius
        let least = EFF_ZERO * (1.0 + 2.0 * f64::EPSILON);
        assert!(sphere_radius_valid(OP_SPHERE, least).is_ok());
    }

    /// The body a negative radius used to give is still what
    /// [`PrimitiveCreation::create_partial_sphere`] builds for it (the goldens of the
    /// booleans build such operands that way): the sphere of the radius's magnitude, with
    /// its positive volume, a manifold solid.
    #[test]
    fn the_primitive_creation_of_a_negative_radius_is_the_sphere_of_its_magnitude() {
        let k = &mut Kernel::default();
        let mut inside_out = partial_sphere(k, o(), -3.0, 0.0, 360.0).unwrap();
        assert!(crate::topology::brep::p2::is_manifold_solid(&inside_out).unwrap());
        let volume =
            crate::mass::integrator::properties::brep_volume_default(k, &mut inside_out, 1e-8)
                .unwrap();
        let exact = 4.0 / 3.0 * std::f64::consts::PI * 27.0;
        assert!((volume - exact).abs() <= 1e-6 * exact, "{volume} {exact}");
    }

    /// Both torus builders refuse a minor radius above the major radius (a spindle torus,
    /// whose tube crosses the axis), as invalid input naming both radii: the issue's
    /// (1, 2), the least step above the horn torus, a major radius just above the limit
    /// under an ordinary tube (the torus of the boolean golden's row
    /// `torus_guard_major_2x_eff_zero`, which used to be built), and a huge tube.
    #[test]
    fn a_torus_whose_tube_crosses_its_axis_is_refused_naming_the_radii() {
        let k = &mut Kernel::default();
        for (major, minor) in [
            (1.0, 2.0),
            (2.0, 2.0 + 4.0 * f64::EPSILON),
            (2.0e-12, 0.5),
            (1.0, 1.0e9),
        ] {
            for built in [
                create_torus(k, o(), major, minor),
                create_partial_torus(k, o(), major, minor, 0.0, 90.0),
            ] {
                match built {
                    Err(SolidError::InvalidInput { reason, .. }) => assert!(
                        reason.contains("radius_minor") && reason.contains("radius_major"),
                        "{major} {minor}: {reason}"
                    ),
                    Err(other) => panic!("{major} {minor}: refused as {other:?}"),
                    Ok(_) => panic!("{major} {minor}: built a body"),
                }
            }
        }
    }

    /// The horn torus (minor radius equal to the major radius) is still built, as before:
    /// its tube touches the axis at one point and does not cross it, and its volume is
    /// the closed form `2 pi^2 R r^2`.
    #[test]
    fn the_horn_torus_is_still_built() {
        let k = &mut Kernel::default();
        let mut whole = create_torus(k, o(), 2.0, 2.0).unwrap();
        let volume =
            crate::mass::integrator::properties::brep_volume_default(k, &mut whole, 1e-8).unwrap();
        let exact = 2.0 * det::powi(std::f64::consts::PI, 2) * 2.0 * 4.0;
        assert!((volume - exact).abs() <= 1e-6 * exact, "{volume} {exact}");
        let part = create_partial_torus(k, o(), 2.0, 2.0, 0.0, 90.0).unwrap();
        assert!(!part.face_list().is_empty());
    }

    /// Both torus builders refuse a major or minor radius that is not finite and above
    /// `SM_EFF_ZERO` as invalid input naming that radius, at the entry point: the
    /// issue's (5, 0), (5, -1), (-1, 0.5) and (0, 0.5), which the torus surface used to
    /// refuse with a status that named neither, the limit itself, and the non-finite
    /// values. When both are wrong the major radius is named.
    #[test]
    fn a_torus_radius_not_above_zero_is_refused_naming_the_radius() {
        let k = &mut Kernel::default();
        let major_wrong = [
            (-1.0, 0.5),
            (0.0, 0.5),
            (-EFF_ZERO, 0.5),
            (EFF_ZERO, 0.5),
            (f64::NAN, 0.5),
            (f64::INFINITY, 0.5),
            (f64::NEG_INFINITY, 0.5),
            (0.0, 0.0),
        ];
        let minor_wrong = [
            (5.0, 0.0),
            (5.0, -1.0),
            (5.0, -EFF_ZERO),
            (5.0, EFF_ZERO),
            (5.0, 0.5 * EFF_ZERO),
            (5.0, f64::NAN),
            (5.0, f64::INFINITY),
            (5.0, f64::NEG_INFINITY),
        ];
        for (cases, named, other) in [
            (&major_wrong[..], "radius_major", "radius_minor"),
            (&minor_wrong[..], "radius_minor", "radius_major"),
        ] {
            for &(major, minor) in cases {
                for built in [
                    create_torus(k, o(), major, minor),
                    create_partial_torus(k, o(), major, minor, 0.0, 90.0),
                ] {
                    match built {
                        Err(SolidError::InvalidInput { reason, .. }) => assert!(
                            reason.contains(named) && !reason.contains(other),
                            "{major} {minor}: {reason}"
                        ),
                        Err(other) => panic!("{major} {minor}: refused as {other:?}"),
                        Ok(_) => panic!("{major} {minor}: built a body"),
                    }
                }
            }
        }
        // the least radius above the limit is not refused for its radius
        let least = EFF_ZERO * (1.0 + 2.0 * f64::EPSILON);
        assert!(torus_radii_valid(OP_TORUS, 5.0, least).is_ok());
        assert!(torus_radii_valid(OP_TORUS, least, least).is_ok());
    }

    #[test]
    fn complete_solids_construct_and_partial_solids_report_dependencies() {
        let k = &mut Kernel::default();
        for (built, counts) in [
            (create_box(k, o(), 5.0, 10.0, 20.0), (6, 12, 8)),
            (create_pyramid(k, o(), 2.0, 3.0), (5, 8, 5)),
            (create_cylinder(k, o(), 5.0, 10.0), (3, 3, 2)),
            (create_cone(k, o(), 5.0, 2.0, 10.0), (3, 3, 2)),
            (create_sphere(k, o(), 5.0), (1, 1, 2)),
            (create_sphere_no_pole(k, o(), 5.0), (4, 6, 4)),
            (create_torus(k, o(), 10.0, 2.0), (1, 2, 1)),
            (
                create_cylindrical_box(k, o(), 10.0, 2.0, 5.0, 0.0, 90.0),
                (6, 12, 8),
            ),
        ] {
            let b = built.unwrap();
            let faces = crate::topology::brep::p1::faces(&b, None).unwrap().len();
            let edges = crate::topology::brep::p1::edges(&b, None).unwrap().len();
            let vertices = crate::topology::brep::p1::vertices(&b, None).unwrap().len();
            assert_eq!((faces, edges, vertices), counts);
            assert!(crate::topology::brep::p2::is_manifold_solid(&b).unwrap());
        }
        let sphere = create_partial_sphere(k, o(), 5.0, 0.0, 90.0).unwrap();
        assert!(crate::topology::brep::p2::is_manifold_solid(&sphere).unwrap());
        let cylinder = create_partial_cylinder(k, o(), 5.0, 10.0, 0.0, 90.0).unwrap();
        assert!(crate::topology::brep::p2::is_manifold_solid(&cylinder).unwrap());
        // the swept face is an analytic torus (WR-448, #545); upstream's is a B-spline
        // surface
        let torus = create_partial_torus(k, o(), 10.0, 2.0, 0.0, 90.0).unwrap();
        assert!(crate::topology::brep::p2::is_manifold_solid(&torus).unwrap());
        let tori = torus
            .face_list()
            .iter()
            .filter(|&&f| {
                let surface = torus.face(f).unwrap().surface.as_ref().unwrap();
                matches!(
                    surface.kind(),
                    crate::surface::surface::SurfaceKind::Torus(_)
                )
            })
            .count();
        assert_eq!(tori, 1);
        // edges without an edge use on their face
        let mut brep = Brep::new_with_infinite_region().unwrap();
        let (edge, face) = (EdgeId::from_index(0), FaceId::from_index(0));
        assert!(create_blend_primitive(k, &mut brep, edge, face, edge, face, true).is_err());
    }

    #[test]
    fn blend_returns_its_face_or_its_surface_failure() {
        let mut k = Kernel::default();
        // Two of the three pairs make no blend surface; both fail in the blend surface's
        // `GetSampleValues`:
        // - (3, 2): the boundary binormal projects to a zero direction in the surface's
        //   parameters, so its unitize fails (zero-length vector);
        // - (1, 1): edges 0 and 1 of face 1 meet at a corner, where the reference curve
        //   point lies on the boundary curve.
        // Upstream drops those statuses and skins samples the failure left unset; the
        // fork passes them on (`SER( pDSDef->GetSampleValues(..) )`, tangency-labs/smlib
        // 21dcf69, WR-663), so no blend surface is made and the call fails.
        let mut failures = Vec::new();
        for (edge2_index, face2_index, has_face) in [(3, 2, false), (2, 2, true), (1, 1, false)] {
            let mut brep = create_box(&mut k, Vec3::ZERO, 1.0, 1.0, 1.0).unwrap();
            let edges = crate::topology::brep::p1::edges(&brep, None).unwrap();
            let faces = crate::topology::brep::p1::faces(&brep, None).unwrap();
            let blend = create_blend_primitive(
                &mut k,
                &mut brep,
                edges[0],
                faces[1],
                edges[edge2_index],
                faces[face2_index],
                true,
            );
            if !has_face {
                // the blend surface cannot be made: upstream's face/edge
                // `CreateBlendPrimitive` drops the edge-use overload's status and returns
                // success with no face, the box unchanged; the fork returns the failure
                // (c8f6a31, `SER( CreateBlendPrimitive(pEdgeuse1, ..) )`)
                failures.push(blend.unwrap_err());
                assert_eq!(
                    crate::topology::brep::p1::faces(&brep, None).unwrap(),
                    faces,
                    "a failed blend leaves the box's faces"
                );
                continue;
            }
            let face = blend.unwrap().expect("a blend face");
            let after_faces = crate::topology::brep::p1::faces(&brep, None).unwrap();
            assert_eq!(after_faces.len(), faces.len() + 1);
            assert!(after_faces.contains(&face));
            assert!(brep.face(face).unwrap().surface.is_some());
        }
        // the typed causes, by kind, operation and reason: (3, 2), then (1, 1)
        assert_eq!(
            failures,
            [
                SolidError::invalid_input("geom::vector2d::Vec2::unitize", "zero-length vector"),
                SolidError::surface(
                    "surface::surface::p6::DerivSurfDefinition::sample_values",
                    crate::error::surface::SurfaceFailure::ReferencePointOnBoundary
                ),
            ]
        );
        assert_eq!(
            failures.iter().map(SolidError::kind).collect::<Vec<_>>(),
            [
                crate::error::ErrorKind::InvalidInput,
                crate::error::ErrorKind::Degenerate
            ]
        );

        // Missing edge/face association remains an error, not success/None.
        let mut brep = create_box(&mut k, Vec3::ZERO, 1.0, 1.0, 1.0).unwrap();
        let edges = crate::topology::brep::p1::edges(&brep, None).unwrap();
        let faces = crate::topology::brep::p1::faces(&brep, None).unwrap();
        assert!(create_blend_primitive(
            &mut k, &mut brep, edges[0], faces[0], edges[1], faces[1], true,
        )
        .is_err());
        assert_eq!(
            crate::topology::brep::p1::faces(&brep, None).unwrap(),
            faces
        );
    }

    #[test]
    fn pole_free_sphere_translates_geometry_with_its_vertices() {
        let mut k = Kernel::default();
        let center = Vec3::new(1.0, -2.0, 0.5);
        let source = create_sphere_no_pole(&mut k, Vec3::ZERO, 3.0).unwrap();
        let moved = create_sphere_no_pole(&mut k, center, 3.0).unwrap();
        for (a, b) in crate::topology::brep::p1::faces(&source, None)
            .unwrap()
            .into_iter()
            .zip(crate::topology::brep::p1::faces(&moved, None).unwrap())
        {
            let before = source.face(a).unwrap();
            let after = moved.face(b).unwrap();
            let uv = before.uv_domain.evaluate(0.37, 0.61);
            let before = before
                .surface
                .as_ref()
                .unwrap()
                .evaluate_point(&k, uv)
                .unwrap();
            let after = after
                .surface
                .as_ref()
                .unwrap()
                .evaluate_point(&k, uv)
                .unwrap();
            assert!(after.distance(before + center) < 1e-12);
        }
        for (a, b) in crate::topology::brep::p1::edges(&source, None)
            .unwrap()
            .into_iter()
            .zip(crate::topology::brep::p1::edges(&moved, None).unwrap())
        {
            let before = source.edge(a).unwrap();
            let after = moved.edge(b).unwrap();
            let t = before.interval.evaluate(0.37);
            let before = before
                .curve
                .as_ref()
                .unwrap()
                .evaluate_point(&k, t)
                .unwrap();
            let after = after.curve.as_ref().unwrap().evaluate_point(&k, t).unwrap();
            assert!(after.distance(before + center) < 1e-12);
        }
    }

    #[test]
    fn pyramid_ray_fire_preserves_lazy_trim_creation() {
        use crate::intersect::point_class::PointClassType;
        use crate::query::brep::{BrepIdentity, BrepQuery};
        use crate::topology::brep::{p1 as bp1, p2 as bp2};
        use crate::topology::shell::{ray_fire, ShellRayInput, ShellRayState};
        use crate::topology::BrepId;

        let mut k = Kernel::default();
        let mut b = create_pyramid(&mut k, o(), 5.0, 20.0).unwrap();
        let trims = |b: &Brep| {
            b.edgeuses()
                .iter()
                .filter(|(_, eu)| eu.uv_trim_curve.is_some())
                .count()
        };
        // The native constructor leaves two of the sixteen face trims uncreated.
        // Preparing every face before the solve would create all sixteen.
        assert_eq!(trims(&b), 14);
        assert!(crate::topology::brep::p2::is_manifold_solid(&b).unwrap());

        let keys = |object| bp2::caller_cache_key(&crate::topology::loopuse::notify_ref, object);
        let brep_id = BrepId::from_index(0);
        let world = BrepQuery::new(BrepIdentity {
            brep_id,
            keys: &keys,
            owner_of: &|_| None,
        });
        let shell = bp1::shells(&mut k, &b, None).unwrap()[0];
        // A miss and side hit leave the trims lazy; the apex needs the last two.
        for (start, direction, class, count) in [
            (
                Vec3::new(1000.0, 1000.0, 1000.0),
                Vec3::X,
                PointClassType::Unknown,
                14,
            ),
            (Vec3::new(0.0, 0.0, 5.0), Vec3::X, PointClassType::Face, 14),
            (
                Vec3::new(0.0, 0.0, 40.0),
                -Vec3::Z,
                PointClassType::Vertex,
                16,
            ),
        ] {
            let result = ray_fire(
                &mut k,
                &mut b,
                brep_id,
                shell,
                &world,
                ShellRayInput {
                    start,
                    direction,
                    zone_tolerance: 1e-5,
                    sphere_bound: None,
                    state: ShellRayState {
                        region: None,
                        classification: crate::intersect::point_class::PointClassification::new(
                            1e-5,
                        ),
                    },
                },
            );
            result.status.unwrap();
            assert_eq!(result.state.classification.point_class(), class);
            assert_eq!(
                result.state.region.is_some(),
                class != PointClassType::Unknown
            );
            assert_eq!(trims(&b), count);
        }
    }

    #[test]
    fn static_sheets_build_one_face() {
        let k = &mut Kernel::default();
        for r in [
            create_plane(k, o(), 2.0, 3.0),
            create_planar_circle(k, o(), 2.0),
        ] {
            assert_eq!(r.map(|b| b.face_list().len()).ok(), Some(1));
        }
    }

    #[test]
    fn surfaces_are_bounded_as_upstream() {
        let k = Kernel::default();
        let plane = create_plane_surface(o(), 10.0, 15.0).unwrap();
        let d = plane.step_uv_domain();
        assert_eq!((d.max().x, d.max().y), (10.0, 15.0));
        assert!(create_plane_surface(o(), 0.0, 0.0).is_err());

        let cyl = create_cylinder_surface(&k, o(), 5.0, 20.0).unwrap();
        assert!(cyl.is_cylinder_class());
        let d = cyl.rev().step_uv_domain();
        assert_eq!((d.max().x, d.max().y), (360.0, 20.0));

        let cone = create_cone_surface(&k, o(), 5.0, 10.0, 20.0).unwrap();
        assert!((cone.top_radius() - 10.0).abs() < 1e-12);

        let torus = create_torus_surface(&k, o(), 10.0, 2.0).unwrap();
        assert_eq!(torus.major_radius(), 10.0);
        assert!(create_torus_surface(&k, o(), 5.0, 0.0).is_err());
    }

    #[test]
    fn extreme_inputs_do_not_panic() {
        // Inputs the difftest fences off on the C++ side (upstream crashes there).
        let k = Kernel::default();
        let nan = f64::NAN;
        let inf = f64::INFINITY;
        let _ = create_plane_surface(o(), nan, 1.0);
        let _ = create_plane_surface(o(), 1.0, nan);
        let _ = create_torus_surface(&k, o(), inf, 1.0);
        let _ = create_torus_surface(&k, o(), 1.0, inf);
        let _ = create_torus_surface(&k, o(), 5.0, f64::MAX);
        let _ = create_torus_surface(&k, o(), f64::MAX, f64::MAX);
        let _ = create_torus_surface(&k, Point3::new(nan, 0.0, inf), 3.0, 1.0);
        let _ = create_cylinder_surface(&k, Point3::new(nan, inf, 0.0), 1.0, 1.0e17);
        let _ = create_cone_surface(&k, Point3::new(1.0e300, 0.0, 0.0), 1.0e17, 0.0, 1.0e-11);
        let _ = create_pyramid(&mut Kernel::default(), Point3::new(nan, 0.0, 0.0), nan, 1.0);
        let _ = create_pyramid(
            &mut Kernel::default(),
            Point3::new(1.0e17, 0.0, 0.0),
            1.0,
            1.0,
        );
        let _ = create_cylindrical_box(&mut Kernel::default(), o(), 1.0, 1.0, 2.0, 0.0, 360.0);
        let _ = create_sphere_no_pole(&mut Kernel::default(), o(), 1.0e18);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
