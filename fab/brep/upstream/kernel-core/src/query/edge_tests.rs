
    use super::*;
    use crate::curve::line::{BoundedLineOptions, Line};
    use crate::math::det;
    use crate::topology::{
        Edge, Edgeuse, EdgeuseOwner, Region, Shell, Vertex, Vertexuse, VertexuseOwner,
    };

    /// A wire edge along a line from `a` to `b` over `[0, 1]`, as
    /// `SmBrep::CreateWireEdgeFromCurve` links it (two shell edge uses, the first
    /// running with the curve).
    fn wire(a: Point3, b: Point3, with_curve: bool) -> (Brep, EdgeId) {
        let mut br = Brep::new();
        let r = br
            .add_region_record(Region {
                in_brep: true,
                ..Region::new()
            })
            .unwrap();
        let s = br
            .add_shell_record(Shell {
                faces: Vec::new(),
                region: Some(r),
                shell_type: crate::topology::shell::ShellType::Wire,
                members: crate::topology::shell::ShellMembers::Edgeuse(EdgeuseId::from_index(0)),
            })
            .unwrap();
        br.region_mut(r).unwrap().shells.push(s);
        let v0 = br
            .add_vertex_record(Vertex {
                point: a,
                tolerance: 1e-6,
                ..Vertex::default()
            })
            .unwrap();
        let v1 = br
            .add_vertex_record(Vertex {
                point: b,
                tolerance: 1e-6,
                ..Vertex::default()
            })
            .unwrap();
        let eu0 = EdgeuseId::from_index(0);
        let eu1_ = EdgeuseId::from_index(1);
        let line = Line::bounded(
            a,
            b - a,
            &Extent1d::from_min_max(0.0, 1.0),
            &BoundedLineOptions::default(),
        );
        let e = br
            .add_edge_record(Edge {
                vertices: [v0, v1],
                edgeuses: vec![eu0, eu1_],
                interval: Extent1d::from_min_max(0.0, 1.0),
                tolerance: 1e-6,
                curve: with_curve.then(|| Curve::from(line)),
            })
            .unwrap();
        for (i, v) in [v0, v1].into_iter().enumerate() {
            let eu = EdgeuseId::from_index(i as u32);
            let vu = br
                .add_vertexuse_record(Vertexuse {
                    vertex: Some(v),
                    owner: VertexuseOwner::Edgeuse(Some(eu)),
                    ..Vertexuse::default()
                })
                .unwrap();
            br.vertex_mut(v).unwrap().vertexuses.push(vu);
            br.add_edgeuse_record(Edgeuse {
                edge: Some(e),
                owner: EdgeuseOwner::Shell(Some(s)),
                vertexuse: Some(vu),
                orientation: if i == 0 {
                    OrientType::Same
                } else {
                    OrientType::Opposite
                },
                ..Edgeuse::default()
            })
            .unwrap();
        }
        (br, e)
    }

    /// A line edge from the origin to (1, 0, 0) (the helper's line runs one unit from its first
    /// point over `[0, 1]`) and a ray past it: nearest where the ray passes over the edge, at the
    /// ray's origin where it points away, and on the edge's end where the ray passes beyond it.
    #[test]
    fn a_line_edge_is_nearest_a_ray_where_the_ray_passes_it() {
        let k = Kernel::default();
        let (b, e) = wire(Vec3::ZERO, Vec3::new(1.0, 0.0, 0.0), true);
        let near = |o: Point3, d: Vec3| closest_point_to_ray(&k, &b, e, o, d).unwrap().unwrap();

        // down past the edge, 3 to its side: the edge's middle, under the ray
        let c = near(Point3::new(0.5, 3.0, 4.0), Vec3::new(0.0, 0.0, -1.0));
        assert!((c.parameter - 0.5).abs() < 1e-6, "{c:?}");
        assert!(c.point.distance(Point3::new(0.5, 0.0, 0.0)) < 1e-6, "{c:?}");
        assert!(
            c.on_ray.distance(Point3::new(0.5, 3.0, 0.0)) < 1e-6,
            "{c:?}"
        );
        assert!((c.distance - 3.0).abs() < 1e-6, "{c:?}");

        // the same line pointing up, away from the edge: nearest at the ray's origin
        let c = near(Point3::new(0.5, 3.0, 4.0), Vec3::new(0.0, 0.0, 1.0));
        assert!(
            c.on_ray.distance(Point3::new(0.5, 3.0, 4.0)) < 1e-6,
            "{c:?}"
        );
        assert!((c.distance - 5.0).abs() < 1e-6, "{c:?}");

        // a slanted ray crossing the edge's line past its end: nearest at the end
        let c = near(Point3::new(1.4, 0.0, 8.0), Vec3::new(0.0, 1.0, -2.0));
        assert!((c.parameter - 1.0).abs() < 1e-6, "{c:?}");

        // a direction of no length or not finite is refused
        for d in [Vec3::ZERO, Vec3::new(f64::NAN, 0.0, 1.0)] {
            assert!(matches!(
                closest_point_to_ray(&k, &b, e, Point3::ZERO, d),
                Err(SolidError::InvalidInput { .. })
            ));
        }
    }

    /// A cylinder's bottom circle (radius 5, at z = 0) and a ray down the line x = 20, y = 0:
    /// nearest at (5, 0, 0), 15 from the ray. A ray seen at a slant is nearest where its
    /// line passes, not at its hit on any one plane.
    #[test]
    fn a_circle_edge_is_nearest_a_ray_at_its_closest_approach() {
        let mut k = Kernel::default();
        let b = crate::primitive::api_primitives::create_cylinder(&mut k, Point3::ZERO, 5.0, 10.0)
            .unwrap();
        let bottom = b
            .edge_list()
            .iter()
            .copied()
            .find(|&e| {
                let edge = b.edge(e).unwrap();
                let c = edge.curve.as_ref().unwrap();
                let (lo, hi) = (edge.interval.min(), edge.interval.max());
                let mid = c.evaluate_point(&k, 0.5 * (lo + hi)).unwrap();
                mid.z.abs() < 1e-9
            })
            .expect("the bottom circle");
        let c = closest_point_to_ray(
            &k,
            &b,
            bottom,
            Point3::new(20.0, 0.0, 30.0),
            Vec3::new(0.0, 0.0, -1.0),
        )
        .unwrap()
        .unwrap();
        assert!(c.point.distance(Point3::new(5.0, 0.0, 0.0)) < 1e-6, "{c:?}");
        assert!((c.distance - 15.0).abs() < 1e-6, "{c:?}");

        // a ray through (0, 5, 3) along (1, 0, -1): its line meets z = 0 at (3, 5, 0), but the
        // circle point nearest it is the one its whole line passes closest to
        let (o, d) = (Point3::new(-3.0, 5.0, 6.0), Vec3::new(1.0, 0.0, -1.0));
        let c = closest_point_to_ray(&k, &b, bottom, o, d).unwrap().unwrap();
        let dir = d.unitize().unwrap();
        let foot = |p: Point3| o + dir * (p - o).dot(dir);
        let gap = |p: Point3| p.distance(foot(p));
        assert!((gap(c.point) - c.distance).abs() < 1e-6, "{c:?}");
        for i in 0..360 {
            let a = f64::from(i).to_radians();
            let p = Point3::new(5.0 * det::cos(a), 5.0 * det::sin(a), 0.0);
            assert!(c.distance <= gap(p) + 1e-6, "{p:?} is nearer than {c:?}");
        }
    }

    #[test]
    fn vertices_and_tight_box_of_a_line() {
        let k = Kernel::default();
        let (b, e) = wire(Vec3::ZERO, Vec3::new(1.0, 2.0, 3.0), true);
        assert_eq!(edge_vertices(&b, e).unwrap().len(), 2);
        assert!(edge_faces(&b, e).unwrap().is_empty());
        let bb = calculate_tight_bounding_box(&k, &b, e).unwrap().unwrap();
        assert_eq!(bb.min(), Vec3::ZERO);
        assert_eq!(bb.max(), Vec3::new(1.0, 2.0, 3.0));
        let req = BoundingBoxRequest {
            normal: true,
            pseudo: false,
            polar: false,
        };
        let tight = calculate_bounding_box(&k, &b, e, req, true).unwrap();
        assert_eq!(tight.normal, Some(bb));
    }

    #[test]
    fn edge_without_curve() {
        let k = Kernel::default();
        let (b, e) = wire(Vec3::ZERO, Vec3::X, false);
        assert_eq!(calculate_tight_bounding_box(&k, &b, e).unwrap(), None);
        let req = BoundingBoxRequest {
            normal: true,
            pseudo: true,
            polar: true,
        };
        let boxes = calculate_bounding_box(&k, &b, e, req, false).unwrap();
        assert_eq!(boxes.normal, Some(Extent3d::new()));
        assert!(matches!(
            closest_point(&k, &b, e, Vec3::ZERO),
            Err(SolidError::InvalidInput { .. })
        ));
    }

    #[test]
    fn closest_point_on_a_line() {
        let k = Kernel::default();
        let (b, e) = wire(Vec3::ZERO, Vec3::new(2.0, 0.0, 0.0), true);
        let cp = closest_point(&k, &b, e, Vec3::new(1.0, 1.0, 0.0))
            .unwrap()
            .unwrap();
        let at = b
            .edge(e)
            .unwrap()
            .curve
            .as_ref()
            .unwrap()
            .evaluate_point(&k, cp.parameter)
            .unwrap();
        assert!(at.distance(Vec3::X) < 1e-12);
        assert!((cp.distance - 1.0).abs() < 1e-12);
    }

    #[test]
    fn cross_brep_classification_does_not_alias_equal_local_ids() {
        let k = Kernel::default();
        let (mut b, e) = wire(Vec3::ZERO, Vec3::X, true);
        let mut other = Brep::new();
        let eu = EdgeuseId::from_index(0);
        // The primary has eu 0; the other operand does not. Reading the primary
        // for both operands would reach the plane check instead of rejecting it.
        assert!(matches!(
            radial_sector_classify_between(&k, &mut b, e, 0.5, eu, Some(&mut other), eu),
            Err(SolidError::NotFound { .. })
        ));
    }

    #[test]
    fn radial_classifications_reach_the_step_off() {
        let k = Kernel::default();
        let (mut b, e) = wire(Vec3::ZERO, Vec3::X, true);
        let eu = EdgeuseId::from_index(0);
        // a wire edge use has no face: upstream dereferences it
        assert!(matches!(
            radial_sector_classify(&k, &mut b, e, 0.5, eu, eu),
            Err(SolidError::InvalidInput { .. })
        ));
        let c = b.edge(e).unwrap().curve.clone().unwrap();
        let r = radial_sector_of_curve_classify(
            &k,
            &mut b,
            e,
            eu,
            0.5,
            &c,
            &Extent1d::from_min_max(0.0, 1.0),
            OrientType::Same,
            false,
        );
        // the step-off reaches `EvaluateBinormal`, which returns `SM_ERR_INVALID_INPUT`
        // for an edge use outside a loop (without dereferencing it)
        assert!(
            r.as_ref().is_err_and(|e| e.upstream_status() == Some(1007)),
            "{r:?}"
        );
        assert_eq!(RadialSectorClass::ZeroSectorMate.code(), 7);
        assert_eq!(CurveSectorClass::CoincidentRadial.code(), 3);
    }

    /// solidcraft#29915: a ball of radius R dipped d into a plane crosses it in a circle of
    /// radius a = √(d (2R + d)). At s inside the circle the two are |a − s| / R off parallel (the
    /// angle's sine) and s (2a − s) / (2R) apart, to second order: at the ball's lowest point,
    /// s = a, no angle and d apart; past it still nearly d apart, the binormals turned back.
    #[test]
    fn a_balls_side_of_a_plane_is_read_where_its_point_is() {
        let (r, d) = (40.0_f64, 2e-5);
        let a = (d * (2.0 * r + d)).sqrt();
        let angle = |s: f64| (a - s).abs() / r;
        let gap = |s: f64| s * (2.0 * a - s) / (2.0 * r);
        assert!((gap(a) - d).abs() < 1e-11);
        // two places within 1e-5 of each other are one
        for s in [0.02916, a, 1.1 * a, 1.5 * a] {
            assert!(side_by_points(angle(s), gap(s), 1e-5), "{s}");
        }
        // at the edge, and where the two are still one place, the points show no side
        assert!(!side_by_points(angle(0.0), 0.0, 1e-5));
        assert!(gap(0.2 * a) < 1e-5 && !side_by_points(angle(0.2 * a), gap(0.2 * a), 1e-5));
        // faces well apart in direction keep their binormals' reading
        assert!(!side_by_points(0.5, 1e-3, 1e-5));
    }

    /// A sector of 180° between the directions x and −x, its inside where y > 0, and a face that
    /// leaves x at a slope of 0.05: inside at +0.05 and outside at −0.05. Where the sector's face
    /// or its partner was left at the first step, that face's step is zero and shows no side.
    #[test]
    fn a_step_of_no_length_shows_no_side() {
        let normal = Vec3::Y;
        let (x, back) = (Vec3::X, Vec3::new(-1.0, 0.0, 0.0));
        let (step, reach) = (1e-2, 1e-5);
        for (slope, inside) in [(0.05, true), (-0.05, false)] {
            let face = Vec3::new(1.0, slope, 0.0);
            let binormals = [x, back, face];
            let read =
                |a: Vec3, b: Vec3, c: Vec3| inside_by_steps([a, b, c], binormals, normal, reach);
            assert_eq!(read(step * x, step * back, step * face), Some(inside));
            assert_eq!(read(Vec3::ZERO, step * back, step * face), None);
            assert_eq!(read(step * x, Vec3::ZERO, step * face), None);
            assert_eq!(read(step * x, step * back, Vec3::ZERO), None);
        }
    }

    /// Two faces that cross again where the steps end, one step 7e-5 longer than the other: the
    /// ends are farther apart than the reach, but along the faces, which shows no side. As far
    /// apart square to the face, they show one.
    #[test]
    fn a_longer_step_along_the_face_shows_no_side() {
        let (x, back) = (Vec3::X, Vec3::new(-1.0, 0.0, 0.0));
        let read = |across: f64| {
            let face = Vec3::new(3.554e-2, across, 0.0);
            let steps = [3.561e-2 * x, 3.561e-2 * back, face];
            inside_by_steps(steps, [x, back, face], Vec3::Y, 1e-5)
        };
        for across in [1e-8, -1e-8, 5e-6, -5e-6] {
            assert_eq!(read(across), None, "{across}");
        }
        assert_eq!((read(7e-5), read(-7e-5)), (Some(true), Some(false)));
    }

    /// solidcraft#38174: a face read inside the sector has crossed back only where it leaves the
    /// edge outside it, and is sure only where it leaves it into the sector and has parted. A face
    /// parallel to the sector's at the edge shows neither, nor does a coincidence.
    #[test]
    fn a_side_is_compared_with_the_one_at_the_edge() {
        use RadialSectorClass::{CoincidentSector, Inside, Outside, ZeroSector};
        let read = |at_edge, parted, class| side_read(Steps { at_edge, parted }, class);
        for parted in [true, false] {
            assert_eq!(read(Some(false), parted, Inside), SideRead::CrossedBack);
            assert_eq!(read(None, parted, Inside), SideRead::Other);
            for at_edge in [Some(true), Some(false), None] {
                for class in [Outside, CoincidentSector, ZeroSector] {
                    assert_eq!(read(at_edge, parted, class), SideRead::Other);
                }
            }
        }
        assert_eq!(read(Some(true), true, Inside), SideRead::Parted);
        assert_eq!(read(Some(true), false, Inside), SideRead::Other);
    }

    /// The parting is square to the nearer face's step: 0.001 across for steps of 0.1 along x, one
    /// of them 0.02 longer than the other, whichever way along x the face goes.
    #[test]
    fn a_parting_is_square_to_the_nearer_step() {
        let (x, back) = (Vec3::X, Vec3::new(-1.0, 0.0, 0.0));
        for along in [0.12, -0.12] {
            let gap = parting([0.1 * x, 0.1 * back, Vec3::new(along, 1e-3, 0.0)]);
            assert!((gap - 1e-3).abs() < 1e-15, "{gap}");
        }
        assert!(parting([Vec3::ZERO; 3]).is_nan());
    }

    #[test]
    fn a_vector_operations_error_stays_the_cause() {
        // a zero-length vector: the status `SER` passes on, over the operation's error
        let unit = Vec3::ZERO.unitize().unwrap_err();
        let e = vec_status(Vec3::ZERO.unitize(), OP_RADIAL).unwrap_err();
        assert_eq!(e.query_failure(), Some(&QueryFailure::ZeroLengthVector));
        assert_eq!(e.sm_status(), Some(crate::error::SM_ERR_INVALID_INPUT));
        assert_eq!(e.cause(), Some(&unit));
        assert!(e.is_status_answer(), "{e:?}");
        let angle = Vec3::X.angle_between(Vec3::ZERO).unwrap_err();
        let e = vec_status(Vec3::X.angle_between(Vec3::ZERO), OP_RADIAL_CURVE).unwrap_err();
        assert_eq!(e.cause(), Some(&angle));
        // a port invariant below keeps its class: the status is no answer
        let port = SolidError::port_invariant("inner", "an adapter failed");
        let e = vec_status::<f64>(Err(port.clone()), OP_RADIAL).unwrap_err();
        assert_eq!(e.cause(), Some(&port));
        assert!(e.is_port_failure() && !e.is_status_answer(), "{e:?}");
        // any other error passes through unchanged
        let other = SolidError::cancelled("inner");
        assert_eq!(vec_status::<f64>(Err(other.clone()), OP_RADIAL), Err(other));
    }

    #[test]
    fn parting_step_aims_before_the_peak_of_a_large_scale_shallow_lens() {
        // Two R = 5000 mm cylinders overlapping by d = 2.1e-5 mm have lens half-width
        // s_top = sqrt(2 * R * d) = 0.45826 mm, with parabolic gap d(s) = d * (2 s/s_top - (s/s_top)^2).
        let r: f64 = 5000.0;
        let d: f64 = 2.1e-5;
        let tol: f64 = 2.0e-5;
        let s_top = (2.0 * r * d).sqrt();
        let gap = |s: f64| {
            let u = s / s_top;
            d * (2.0 * u - u * u)
        };
        let s1 = 0.0824;
        let s2 = 0.2473;
        let next = parting_step((s1, gap(s1)), (s2, gap(s2)), tol).expect("aimed step");
        assert!(
            next > s2 && next < s_top,
            "step {next} must advance past {s2} and stay before the peak {s_top}"
        );
        assert!(
            gap(next) > tol,
            "gap {} at aimed step {next} must clear tolerance {tol}",
            gap(next)
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
