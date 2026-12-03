
    use super::*;
    use crate::error::{SM_ERR, SM_ERR_NULL_POINTER};
    use crate::geom::attribute::AttributeStore;
    use crate::math::det;
    use crate::math::Point2;
    use crate::surface::plane::Plane;

    fn code(e: &SolidError) -> Option<i32> {
        e.upstream_status()
    }

    /// Runs `f` on a new B-rep (`new SmBrep()`) with an arena-only notification store.
    fn with_brep<R>(
        f: impl FnOnce(&mut Kernel, &mut Brep, &mut FaceBuildEnv<'_, '_>) -> R,
    ) -> (R, Brep) {
        let mut k = Kernel::default();
        let mut b = p3::new_brep(&mut k, tol::USE_DEFAULT, tol::USE_DEFAULT).unwrap();
        let mut records = crate::topology::topology::NotifyRecords::new();
        let mut attributes = AttributeStore::default();
        let mut env = NotifyEnv {
            records: &mut records,
            attributes: &mut attributes,
            context: None,
            key_of: &loopuse::notify_ref,
        };
        let mut marks = Marks::default();
        let this_face = |f: FaceId| loopuse::notify_ref(EntityRef::Face(f));
        let mut fenv = FaceBuildEnv {
            env: &mut env,
            marks: &mut marks,
            this_face: &this_face,
        };
        let r = f(&mut k, &mut b, &mut fenv);
        (r, b)
    }

    fn plane() -> Surface {
        Surface::from(Plane::from_normal(
            Point3::new(0.0, 0.0, 0.0),
            Vec3::new(0.0, 0.0, 1.0),
        ))
    }

    fn unit_box() -> Extent2d {
        Extent2d::from_points(Point2::new(0.0, 0.0), Point2::new(1.0, 1.0))
    }

    fn line(a: [f64; 3], b: [f64; 3]) -> Curve {
        Curve::from(
            Line::create_line_segment(
                3,
                Point3::new(a[0], a[1], a[2]),
                Point3::new(b[0], b[1], b[2]),
                None,
            )
            .unwrap(),
        )
    }

    #[test]
    fn horn_faces_keep_the_internal_pole_on_the_boundary() {
        use crate::geom::axis2_placement::Axis2Placement;
        use crate::nurbs::b_spline_curve::NurbCircleParam;
        use crate::surface::procedural_sweep::ProceduralSweep;

        with_brep(|k, b, fenv| {
            k.fixes.keep_exact_pcurves = true;
            let circle = |frame: Axis2Placement, start, end| {
                BSplineCurve::create_circle_segment(
                    3,
                    &frame,
                    2.0,
                    start,
                    end,
                    NurbCircleParam::Quadratic,
                )
                .unwrap()
            };
            let profile = circle(
                Axis2Placement::new(Vec3::ZERO, Vec3::Y, Vec3::Z),
                -270.0,
                90.0,
            );
            let path = circle(Axis2Placement::IDENTITY, -90.0, 0.0);
            let (definition, net) =
                ProceduralSweep::create_path_exact(&profile, &path, Vec3::Z).unwrap();
            let domain = net.natural_uv_domain();
            let mut surface = Surface::from(net);
            surface.set_sweep_definition(definition);
            let faces =
                create_faces_from_surface(k, b, Some(surface), &domain, ContinuityType::G1, fenv)
                    .unwrap();
            assert_eq!(faces.len(), 2);
            let mut area = 0.0;
            for face in faces {
                let wall = face2::surface(b, face).unwrap().unwrap();
                assert!(wall
                    .assert_valid(k, None, 0, crate::geom::assert_array::ObjectKey(0))
                    .unwrap());
                area += crate::mass::integrator::properties::face_area(k, b, face, 1e-6).unwrap();
            }
            let expected = 4.0 * det::powi(std::f64::consts::PI, 2);
            eprintln!("horn quarter area {area}, expected {expected}");
            assert!((area - expected).abs() < 1e-3, "{area}");
        });
    }

    #[test]
    fn null_surfaces_and_curves_are_null_pointer_statuses() {
        let (r, _) = with_brep(|k, b, fenv| {
            create_face_in_region_from_surface(k, b, None, None, &unit_box(), fenv)
        });
        let e = r.unwrap_err();
        assert_eq!(code(&e), Some(SM_ERR_NULL_POINTER));
        assert_eq!(e.topology_failure(), Some(&TopologyFailure::NoSurfaceGiven));
        let (r, _) = with_brep(|k, b, fenv| {
            create_faces_from_surface(k, b, None, &unit_box(), ContinuityType::C0, fenv)
        });
        let e = r.unwrap_err();
        assert_eq!(code(&e), Some(SM_ERR_NULL_POINTER));
        assert_eq!(e.topology_failure(), Some(&TopologyFailure::NoSurfaceGiven));
        let (r, _) = with_brep(|k, b, fenv| {
            create_faces_with_curves(k, b, None, &[4], None, &[], Some(plane()), fenv)
        });
        let e = r.unwrap_err();
        assert_eq!(code(&e), Some(SM_ERR_NULL_POINTER));
        assert_eq!(e.topology_failure(), Some(&TopologyFailure::NoCurveGiven));
    }

    #[test]
    fn domain_outside_the_natural_one_is_sm_err_and_editing_is_untouched() {
        // a bilinear patch over [0, 1]^2; [-0.5, 1] x [0, 1] is not contained
        let bs = crate::nurbs::b_spline_surface::BSplineSurface::create_bilinear_surface(
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(1.0, 0.0, 0.0),
            Point3::new(0.0, 1.0, 0.0),
            Point3::new(1.0, 1.0, 0.0),
        )
        .unwrap();
        let dom = Extent2d::from_points(Point2::new(-0.5, 0.0), Point2::new(1.0, 1.0));
        let (r, b) = with_brep(|k, b, fenv| {
            create_face_in_region_from_surface(k, b, None, Some(Surface::from(bs)), &dom, fenv)
        });
        let e = r.unwrap_err();
        assert_eq!(code(&e), Some(SM_ERR));
        assert_eq!(
            e.topology_failure(),
            Some(&TopologyFailure::UvDomainOutsideSurface)
        );
        assert!(!b.editing_enabled());
    }

    #[test]
    fn open_or_empty_curve_sets_make_no_plane() {
        let open = vec![
            line([0.0, 0.0, 0.0], [1.0, 0.0, 0.0]),
            line([1.0, 0.0, 0.0], [1.0, 1.0, 0.0]),
        ];
        for curves in [open, Vec::new()] {
            let (r, _) = with_brep(|k, b, fenv| {
                create_planar_face_with_3d_curves(k, b, None, &curves, 1e-6, fenv)
            });
            let e = r.unwrap_err();
            assert_eq!(code(&e), Some(SM_ERR));
            // the plane's failure is kept as the cause, and gives the class
            let cause = e.cause().expect("the plane's failure is the cause");
            assert_eq!(
                e.topology_failure(),
                Some(&TopologyFailure::NoPlaneThroughCurves {
                    class: cause.kind()
                })
            );
            assert_eq!(e.kind(), cause.kind());
            let (r, _) = with_brep(|k, b, fenv| {
                create_planar_faces_with_3d_curves(k, b, None, &curves, 1e-6, fenv)
            });
            let e = r.unwrap_err();
            assert_eq!(code(&e), Some(SM_ERR));
            let cause = e.cause().expect("the plane's failure is the cause");
            assert_eq!(
                e.topology_failure(),
                Some(&TopologyFailure::NoPlaneThroughCurves {
                    class: cause.kind()
                })
            );
            assert_eq!(e.kind(), cause.kind());
        }
    }

    /// A failure that chains a caught error takes its class from it and keeps `SM_ERR`
    /// (`docs/failure-codes-and-reproduction.md` rule 6; review of #21110): an
    /// unsupported or invalid-input error caught by the plane or the face construction is
    /// reported as unsupported or invalid input, not as `failed`.
    #[test]
    fn a_caught_error_gives_the_plane_and_face_failures_their_class() {
        let unsupported = SolidError::topology("caught", TopologyFailure::NoEdgeToAimAt);
        assert_eq!(unsupported.kind(), ErrorKind::Unsupported);
        let e = plane_failed(unsupported.clone());
        assert_eq!(
            e.topology_failure(),
            Some(&TopologyFailure::NoPlaneThroughCurves {
                class: ErrorKind::Unsupported
            })
        );
        assert_eq!(e.kind(), ErrorKind::Unsupported);
        assert_eq!(code(&e), Some(SM_ERR));
        assert_eq!(e.cause(), Some(&unsupported));

        let invalid = SolidError::topology("caught", TopologyFailure::NotASheet);
        for caught in [unsupported, invalid] {
            let e = caused(|class| TopologyFailure::FaceNotMade { class })(caught.clone());
            assert_eq!(
                e.topology_failure(),
                Some(&TopologyFailure::FaceNotMade {
                    class: caught.kind()
                })
            );
            assert_eq!(e.kind(), caught.kind(), "{caught:?}");
            assert_eq!(code(&e), Some(SM_ERR));
            assert_eq!(e.cause(), Some(&caught));
        }
    }

    #[test]
    fn a_square_reaches_the_face_construction_and_restores_editing() {
        let square = vec![
            line([0.0, 0.0, 0.0], [1.0, 0.0, 0.0]),
            line([1.0, 0.0, 0.0], [1.0, 1.0, 0.0]),
            line([1.0, 1.0, 0.0], [0.0, 1.0, 0.0]),
            line([0.0, 1.0, 0.0], [0.0, 0.0, 0.0]),
        ];
        // the wire edges are made; the face itself stops in MakeFaceTopology
        let (r, b) = with_brep(|k, b, fenv| {
            create_planar_face_with_3d_curves(k, b, None, &square, 1e-6, fenv)
        });
        match r {
            Ok(face) => assert!(face.is_some()),
            Err(e) => assert!(e.is_unported(), "{e}"),
        }
        assert!(!b.editing_enabled());
        let (r, b) = with_brep(|k, b, fenv| {
            create_face_in_region_from_surface(k, b, None, Some(plane()), &unit_box(), fenv)
        });
        match r {
            Ok(m) => assert_eq!(b.face(m.face).unwrap().rectangular_trim, 1),
            Err(e) => assert!(e.is_unported(), "{e}"),
        }
        assert!(!b.editing_enabled());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
