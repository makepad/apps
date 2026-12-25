
    use super::*;
    use crate::{make_box, session};
    use solidcore::surface::surface::SurfaceKind;

    /// A diagonal starts at the top corner. Its perpendicular run goes toward
    /// negative X, where a second plate can support the end of the run.
    #[test]
    fn a_run_leaves_a_plate_corner_unless_another_solid_supports_it() {
        use cad_geom::plane_geom::EdgeRunProbes;
        use solidcore_record::{Plane, Vec2, Vec3 as Point};

        let plate = make_box([0.0; 3], [8.0, 8.0, 1.0]).unwrap();
        let beside = make_box([-1.0, 0.0, 0.0], [1.0, 8.0, 1.0]).unwrap();
        let plane = Plane {
            origin: Point::Z,
            x: Point::Y,
            y: -Point::X,
        };
        let probes = EdgeRunProbes::new(
            &plane,
            Vec2::ZERO,
            Vec2::new(3.0, -4.0),
            Vec2::new(0.8, 0.6),
            0.5,
            0.125,
        );
        let class = |body: &Body, p: Point| body.classify_point(p.into());
        assert!(leaves_support_edge([&plate], probes, class).unwrap());
        for solids in [[&plate, &beside], [&beside, &plate]] {
            assert!(!leaves_support_edge(solids, probes, class).unwrap());
        }
    }

    /// The points' farthest reach to the plane x = 2 (normal 3 long) and to the box [0, 1]³
    /// reaches the kernel: 5 each; a normal of no length or a coordinate not finite is refused.
    #[test]
    fn reach_to_a_plane_or_a_box_is_the_farthest_point() {
        let pts = [[0.0, 0.0, 0.0], [7.0, 1.0, 1.0], [3.0, 9.0, -9.0]];
        let plane = Toward::Plane {
            origin: [2.0, 4.0, 4.0],
            normal: [3.0, 0.0, 0.0],
        };
        assert_eq!(reach_to(&pts, plane), Ok(5.0));
        let cube = Toward::Box {
            lo: [0.0; 3],
            hi: [1.0; 3],
        };
        assert_eq!(reach_to(&[[0.5; 3], [4.0, 5.0, 1.0]], cube), Ok(5.0));
        assert!(reach_to(
            &pts,
            Toward::Plane {
                origin: [0.0; 3],
                normal: [0.0; 3]
            }
        )
        .is_err());
        assert_eq!(
            reach_to(&[[f64::NAN, 0.0, 0.0]], cube),
            Err(Error::Argument)
        );
    }

    fn all_fixes() {
        session::set_thread_fixes(solidcore::kernel::UpstreamFixes::NAMES.iter().copied()).unwrap();
    }

    #[test]
    fn short_curve_is_on_a_trimmed_open_edge() {
        use solidcore_record::brep::Curve;

        all_fixes();
        let body = make_box([0.0, 0.0, 0.0], [1.0, 1.0, 1.0]).unwrap();
        let order = kernel_order(&body);
        let edge = (0..order.edges.len())
            .find(|&i| body.edge_middle(&order, i).unwrap() == [0.5, 0.0, 1.0])
            .expect("open unit edge along x at y = 0, z = 1");
        let tol = 1e-5;
        let interval = [0.25, 0.250_005];
        for (start, end) in [
            ([0.0, 2e-5, 1.0], [1.0, 2e-5, 1.0]),
            ([1.0, 0.0, 1.0], [2.0, 0.0, 1.0]),
        ] {
            let curve = Curve::Line { start, end };
            assert_eq!(
                body.curve_on_edges(&order, &[edge], &curve, interval, tol),
                Ok(false)
            );
        }
        // The quadratic's ends lie on the edge, but at t = 0.5 its y is 2e-5 mm.
        let bowed = Curve::Spline {
            knots: vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            points: vec![
                [interval[0], 0.0, 1.0],
                [0.250_002_5, 4e-5, 1.0],
                [interval[1], 0.0, 1.0],
            ],
        };
        assert_eq!(
            body.curve_on_edges(&order, &[edge], &bowed, [0.0, 1.0], tol),
            Ok(false)
        );
        let on_edge = Curve::Line {
            start: [0.0, 0.0, 1.0],
            end: [1.0, 0.0, 1.0],
        };
        // Every point of the 5e-6 mm trim lies on the box edge, with both ends inside it.
        assert_eq!(
            body.curve_on_edges(&order, &[edge], &on_edge, interval, tol),
            Ok(true)
        );

        // Both ends drop onto x = 0, and the farthest point is 8e-6 mm from it.
        let start = [-8e-6, 0.0, 1.0];
        let end = [-3e-6, 0.0, 1.0];
        let near_vertex = Curve::Line { start, end };
        assert_eq!(
            body.curve_on_edges(&order, &[edge], &near_vertex, [0.0, 1.0], tol),
            Ok(true)
        );
        // The same ends do not cover the quadratic, whose midpoint is 2e-5 mm off the line.
        let bowed_away = Curve::Spline {
            knots: vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            points: vec![start, [-5.5e-6, 4e-5, 1.0], end],
        };
        assert_eq!(
            body.curve_on_edges(&order, &[edge], &bowed_away, [0.0, 1.0], tol),
            Ok(false)
        );
    }

    /// Two stretches of one line overlap by their common length, whichever way each axis runs;
    /// off the line, tilted or apart, by nothing.
    #[test]
    fn coaxial_stretches_overlap_by_their_common_length() {
        let a = ([0.0, 0.0, 0.0], [0.0, 0.0, 1.0], (-10.0, 0.0));
        let b = ([0.0, 0.0, 5.0], [0.0, 0.0, -1.0], (2.0, 12.0));
        assert!((coaxial_overlap(a, b, 1e-6, 1e-9) - 7.0).abs() < 1e-9);
        let off = ([1.0, 0.0, 5.0], [0.0, 0.0, -1.0], (2.0, 12.0));
        let tilted = ([0.0, 0.0, 5.0], [0.01, 0.0, -1.0], (2.0, 12.0));
        let apart = ([0.0, 0.0, 5.0], [0.0, 0.0, -1.0], (2.0, 4.0));
        for other in [off, tilted, apart] {
            assert_eq!(coaxial_overlap(a, other, 1e-6, 1e-9), 0.0);
        }
    }

    /// The selected walls of nested cylinders are 35 - 20 = 15 apart, even though their
    /// solids overlap. Preparing their common measurement B-rep must preserve both orders.
    #[test]
    fn closest_faces_of_nested_cylinders_are_their_radii_apart() {
        all_fixes();
        let a = crate::make_cylinder([0.0, 0.0, 0.0], 20.0, 5.0).unwrap();
        let b = crate::make_cylinder([0.0, 0.0, 0.0], 35.0, 5.0).unwrap();
        let (ao, bo) = (kernel_order(&a), kernel_order(&b));
        let af = faces_on(&a, &ao, |s| matches!(s, SurfaceKind::Cone(_)));
        let bf = faces_on(&b, &bo, |s| matches!(s, SurfaceKind::Cone(_)));
        assert!(!af.is_empty() && !bf.is_empty());
        for (a, ao, af, b, bo, bf, ra, rb) in [
            (&a, &ao, &af, &b, &bo, &bf, 20.0, 35.0),
            (&b, &bo, &bf, &a, &ao, &af, 35.0, 20.0),
        ] {
            let c = a.closest_faces(ao, af, b, bo, bf).unwrap();
            assert!((c.distance - 15.0).abs() <= 1e-9, "{c:?}");
            for (p, r) in [(c.from, ra), (c.to, rb)] {
                assert!(
                    (p[0] * p[0] + p[1] * p[1] - r * r).abs() <= 1e-9
                        && p[2] >= -1e-9
                        && p[2] <= 5.0 + 1e-9,
                    "{c:?}"
                );
            }
        }
        assert_eq!(
            a.closest_faces(&ao, &[], &b, &bo, &bf),
            Err(Error::Argument)
        );
        assert_eq!(
            a.closest_faces(&ao, &[usize::MAX], &b, &bo, &bf),
            Err(Error::Argument)
        );
        assert_eq!(kernel_order(&a).faces, ao.faces);
        assert_eq!(kernel_order(&b).faces, bo.faces);
    }

    /// Sphere centres (0, 0, 0) and (12, 16, 0) are 20 apart. Radii 5 and 8 leave
    /// a gap of 7, at (3, 4, 0) and (7.2, 9.6, 0), inside the surfaces, away from the seams.
    #[test]
    fn closest_faces_include_surface_interior_minima() {
        all_fixes();
        let a = crate::make_sphere([0.0, 0.0, 0.0], 5.0).unwrap();
        let b = crate::make_sphere([12.0, 16.0, 0.0], 8.0).unwrap();
        let (ao, bo) = (kernel_order(&a), kernel_order(&b));
        let af = faces_on(&a, &ao, |s| matches!(s, SurfaceKind::Sphere(_)));
        let bf = faces_on(&b, &bo, |s| matches!(s, SurfaceKind::Sphere(_)));
        let c = a.closest_faces(&ao, &af, &b, &bo, &bf).unwrap();
        assert!((c.distance - 7.0).abs() <= 1e-9, "{c:?}");
        assert!(
            close(&c.from, &[3.0, 4.0, 0.0]) && close(&c.to, &[7.2, 9.6, 0.0]),
            "{c:?}"
        );
    }

    /// Separated unit boxes: the selected top at z = 1 and bottom at z = 4 come nearest
    /// at corners (1, 1, 1) and (3, 4, 4), sqrt(2² + 3² + 3²) = sqrt(22) apart.
    #[test]
    fn closest_faces_keep_their_trimmed_boundaries() {
        all_fixes();
        let a = make_box([0.0, 0.0, 0.0], [1.0, 1.0, 1.0]).unwrap();
        let b = make_box([3.0, 4.0, 4.0], [1.0, 1.0, 1.0]).unwrap();
        let (ao, bo) = (kernel_order(&a), kernel_order(&b));
        let af = faces_at(&a, &ao, |p| (p[2] - 1.0).abs() < 1e-9);
        let bf = faces_at(&b, &bo, |p| (p[2] - 4.0).abs() < 1e-9);
        let c = a.closest_faces(&ao, &af, &b, &bo, &bf).unwrap();
        assert!((c.distance * c.distance - 22.0).abs() <= 1e-9, "{c:?}");
        assert_eq!(c.from, [1.0, 1.0, 1.0]);
        assert_eq!(c.to, [3.0, 4.0, 4.0]);
        let c = a.closest_faces(&ao, &af, &a, &ao, &af).unwrap();
        assert!(c.distance <= 1e-9, "{c:?}");
    }

    /// The order of a body made in the kernel with no record between: the kernel's own lists.
    pub(crate) fn kernel_order(b: &Body) -> Order {
        let k = b.lock();
        Order {
            split_edges: 0,
            faces: k.face_list().to_vec(),
            edges: k.edge_list().to_vec(),
            vertices: k.vertex_list().to_vec(),
        }
    }

    #[test]
    fn centroid_and_mean_radius_and_displacement_adapt_kernel_results() {
        let summary = centroid_and_mean_radius(&[[0.0, 0.0], [6.0, 0.0], [0.0, 6.0]]).unwrap();
        assert_eq!(summary.centroid, [2.0, 2.0]);
        // (2√2 + 4√5) / 3, evaluated independently.
        let expected = 3.924_233_011_581_783;
        assert!((summary.mean_distance - expected).abs() <= 2.0 * f64::EPSILON * expected);
        assert_eq!(
            point_displacement([2.0, 2.0], [5.0, 6.0]).unwrap(),
            [3.0, 4.0]
        );
        assert_eq!(
            centroid_and_mean_radius(&[[f64::NAN, 0.0]]),
            Err(Error::Argument)
        );
        assert_eq!(
            point_displacement([0.0, 0.0], [f64::INFINITY, 0.0]),
            Err(Error::Argument)
        );
        assert!(centroid_and_mean_radius(&[]).is_err());
    }

    #[test]
    fn a_box_edge_gap_samples_distances_and_normals() {
        all_fixes();
        let b = make_box([0.0, 0.0, 0.0], [1.0, 2.0, 3.0]).unwrap();
        let index = kernel_order(&b);
        // every edge against every face: each sample's distance at most the box's diagonal (3.74), and an
        // edge on a face's plane sampled at 0
        let mut on = 0;
        for e in 0..index.edges.len() {
            for f in 0..index.faces.len() {
                let samples = b.edge_face_gap_samples(&index, e, f).unwrap();
                assert!(!samples.is_empty());
                for s in &samples {
                    assert!(
                        s.distance.value <= 3.75 && s.distance.bound < 1e-13,
                        "{s:?}"
                    );
                }
                on += usize::from(samples.iter().all(|s| s.distance.value <= 1e-12));
            }
        }
        // each edge lies on the planes of its two faces (and of no other)
        assert_eq!(on, 24);
        assert!(b
            .edge_face_gap_samples(&index, index.edges.len(), 0)
            .is_err());
        // the nearest point of each edge to a far point, and the vertex distances
        for e in 0..index.edges.len() {
            let c = b
                .edge_closest_point(&index, e, [0.5, 1.0, 10.0])
                .unwrap()
                .unwrap();
            assert!(c.distance >= 7.0 - 1e-12, "{c:?}");
        }
        for v in 0..index.vertices.len() {
            let d = b.vertex_distance(&index, v, [4.0, 6.0, 15.0]).unwrap();
            assert!(d.value >= 12.0 && d.bound < 1e-13, "{d:?}");
        }
        let d = point_distance([1.0, 2.0, 3.0], [4.0, 6.0, 15.0]).unwrap();
        assert_eq!(d.value, 13.0);
        assert!(points_meet([1.0, 2.0, 3.0], [4.0, 6.0, 15.0], 13.0).unwrap());
        assert!(!points_meet([1.0, 2.0, 3.0], [4.0, 6.0, 15.0], 12.9).unwrap());
        assert!(points_meet([f64::NAN, 0.0, 0.0], [0.0; 3], 1.0).is_err());
        // A line through the box, along its side or a share of its size off meets it; a line
        // farther off does not, and a coordinate that is not finite is refused.
        let (lo, hi, up) = ([0.0, 0.0, 0.0], [20.0, 20.0, 10.0], [0.0, 0.0, 1.0]);
        assert!(line_meets_box(lo, hi, [10.0, 10.0, -5.0], up, 1e-6).unwrap());
        assert!(line_meets_box(lo, hi, [20.0, 10.0, 0.0], up, 1e-6).unwrap());
        assert!(!line_meets_box(lo, hi, [20.1, 10.0, 0.0], up, 1e-6).unwrap());
        assert!(line_meets_box(lo, hi, [f64::NAN, 10.0, 0.0], up, 1e-6).is_err());
        // the outward normal of each face at each of its edges is an axis, pointing away from the
        // box's middle
        let mut normals = 0;
        for e in 0..index.edges.len() {
            for f in 0..index.faces.len() {
                let Ok(n) = b.face_normal_at_edge(&index, e, f) else {
                    continue;
                };
                let c = b
                    .edge_closest_point(&index, e, [0.5, 1.0, 1.5])
                    .unwrap()
                    .unwrap();
                let out = [c.point[0] - 0.5, c.point[1] - 1.0, c.point[2] - 1.5];
                let along: f64 = n.value.iter().zip(out).map(|(a, b)| a * b).sum();
                assert!(along > 0.0 && n.bound < 1e-12, "{n:?}");
                assert_eq!(
                    n.value.iter().filter(|v| v.abs() == 1.0).count(),
                    1,
                    "{n:?}"
                );
                normals += 1;
            }
        }
        assert_eq!(normals, 24);
    }

    /// A face's distance is to the face as trimmed, not to its whole surface: from above the
    /// middle of a 1 x 2 x 3 box's top, the top is 7 away and each side face reaches only to the
    /// top's edge.
    #[test]
    fn a_face_distance_is_to_the_trimmed_face() {
        all_fixes();
        let b = make_box([0.0, 0.0, 0.0], [1.0, 2.0, 3.0]).unwrap();
        let index = kernel_order(&b);
        let above = [0.5, 1.0, 10.0];
        let mut got: Vec<f64> = (0..index.faces.len())
            .map(|f| b.face_distances(&index, f, &[above]).unwrap()[0].unwrap())
            .collect();
        got.sort_by(f64::total_cmp);
        // squared: 7 x 7, then 0.5 or 1 across with 7 up, then 10 x 10
        let want = [49.0, 49.25, 49.25, 50.0, 50.0, 100.0];
        for (g, w) in got.iter().zip(want) {
            assert!((g * g - w).abs() <= 1e-9 * w, "{got:?}");
        }
        assert!(b
            .face_distances(&index, index.faces.len(), &[above])
            .is_err());
        assert!(b
            .face_distances(&index, 0, &[[f64::NAN, 0.0, 0.0]])
            .is_err());
    }

    /// Picks are record indices: the same face and edge named through an order that is not the
    /// kernel's give the same answer, and the kernel's index of another entity a different one.
    #[test]
    fn a_pick_names_the_record_s_entity() {
        all_fixes();
        let b = make_box([0.0, 0.0, 0.0], [1.0, 2.0, 3.0]).unwrap();
        let kernel = kernel_order(&b);
        let mut record = kernel.clone();
        record.faces.reverse();
        record.edges.reverse();
        let (nf, ne) = (record.faces.len(), record.edges.len());
        let mut same = 0;
        for e in 0..ne {
            for f in 0..nf {
                let k = b.face_normal_at_edge(&kernel, e, f);
                let r = b.face_normal_at_edge(&record, ne - 1 - e, nf - 1 - f);
                assert_eq!(k.is_ok(), r.is_ok());
                if let (Ok(k), Ok(r)) = (k, r) {
                    assert_eq!(k, r);
                    same += 1;
                }
            }
        }
        assert_eq!(same, 24);
        let first = b.vertex_distance(&kernel, 0, [9.0, 9.0, 9.0]).unwrap();
        let mut reversed = kernel.clone();
        reversed.vertices.reverse();
        let last = b.vertex_distance(&reversed, 0, [9.0, 9.0, 9.0]).unwrap();
        assert_ne!(first, last);
    }

    /// A region the kernel is unsure of is refused by name, for the point class as for the
    /// mass properties: never read as outside, nor as a box of volume 0.
    #[test]
    fn an_unsure_region_is_refused_by_name() {
        all_fixes();
        let b = make_box([0.0, 0.0, 0.0], [1.0, 2.0, 3.0]).unwrap();
        let inner = {
            let mut k = b.lock();
            let infinite = k.infinite_region();
            let inner: Vec<_> = solidcore::topology::brep::p1::regions(&k, None)
                .unwrap()
                .into_iter()
                .filter(|&r| Some(r) != infinite)
                .collect();
            assert_eq!(inner.len(), 1);
            k.region_mut(inner[0]).unwrap().set_is_void(2);
            inner[0].index()
        };
        let unsure = Error::UnsureRegion { region: inner };
        assert_eq!(b.classify_point([0.5, 1.0, 1.5]), Err(unsure.clone()));
        assert_eq!(b.mass_properties(1e-8), Err(unsure.clone()));
        // the volume, and the result contract's solid test (through an operation that
        // derives its expectation from its input), refuse it too: not 0, not NotSolid
        assert_eq!(b.volume(1e-8), Err(unsure.clone()));
        let order = kernel_order(&b);
        assert_eq!(
            crate::stitch::merge_faces(b, &order, &[]).map(|_| ()),
            Err(unsure)
        );
    }

    /// A batch reads an unsure region as the one-point call does: `classify_points` refuses that
    /// point by name and classifies the others; `locate_points` hands the kernel's answer on as
    /// it is, for a caller with a rule of its own.
    #[test]
    fn a_batch_refuses_an_unsure_region_point_by_point() {
        all_fixes();
        let b = make_box([0.0, 0.0, 0.0], [1.0, 2.0, 3.0]).unwrap();
        let inner = {
            let mut k = b.lock();
            let infinite = k.infinite_region();
            let inner: Vec<_> = solidcore::topology::brep::p1::regions(&k, None)
                .unwrap()
                .into_iter()
                .filter(|&r| Some(r) != infinite)
                .collect();
            assert_eq!(inner.len(), 1);
            k.region_mut(inner[0]).unwrap().set_is_void(2);
            inner[0]
        };
        let points = [
            [0.5, 1.0, 1.5],
            [5.0, 1.0, 1.5],
            [1.0, 1.0, 1.5],
            [f64::NAN, 0.0, 0.0],
        ];
        let unsure = Error::UnsureRegion {
            region: inner.index(),
        };
        assert_eq!(
            b.classify_points(&points).unwrap(),
            vec![
                Err(unsure.clone()),
                Ok(PointClass::Outside),
                Ok(PointClass::OnBoundary),
                Err(Error::Argument)
            ]
        );
        assert_eq!(b.classify_point(points[0]), Err(unsure));
        let located = session::run("locate", |k| Ok(Some(locate_points(k, &b.lock(), &points))))
            .unwrap()
            .unwrap();
        assert_eq!(
            located[0],
            Ok(Located::InRegion {
                region: inner,
                material: None
            })
        );
        assert!(matches!(
            located[1],
            Ok(Located::InRegion {
                material: Some(false),
                ..
            })
        ));
        assert_eq!(located[2], Ok(Located::OnBoundary));
        assert_eq!(located[3], Err(LocateFailure::NotFinite));
    }

    /// A 20 x 20 x 10 block with a hole r 3 through it at (6, 6) and a boss r 2, 5 high, on its
    /// top at (14, 14): a pick on a rim or at its centre takes that rim, and its axis points out
    /// of the block's top or bottom there (up at the hole's top and on the boss's top, down at
    /// the hole's bottom); a point far from every circle, or a box's edge, takes none.
    #[test]
    fn a_rim_is_picked_on_it_or_at_its_centre_and_points_out_of_its_cap() {
        all_fixes();
        let block = make_box([0.0, 0.0, 0.0], [20.0, 20.0, 10.0]).unwrap();
        let hole = crate::make_cylinder([6.0, 6.0, -1.0], 3.0, 12.0).unwrap();
        let boss = crate::make_cylinder([14.0, 14.0, 10.0], 2.0, 5.0).unwrap();
        let b = crate::boolean::boolean(block, hole, crate::BooleanOp::Subtract)
            .unwrap()
            .unwrap();
        let b = crate::boolean::boolean(b, boss, crate::BooleanOp::Union)
            .unwrap()
            .unwrap();
        let o = kernel_order(&b);
        let rim = |p: [f64; 3]| {
            let (e, d) = b.circle_edge_at(&o, p, 0.1, &[]).unwrap().expect("a rim");
            (b.rim_circle(&o, e).unwrap().expect("faces a way"), d)
        };
        let near = |a: [f64; 3], b: [f64; 3]| a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-7);
        for (pick, centre, up, gap) in [
            ([9.0, 6.0, 10.0], [6.0, 6.0, 10.0], 1.0, 0.0),
            ([6.0, 6.0, 10.05], [6.0, 6.0, 10.0], 1.0, 0.05),
            ([6.0, 3.0, 0.0], [6.0, 6.0, 0.0], -1.0, 0.0),
            ([14.0, 14.0, 15.0], [14.0, 14.0, 15.0], 1.0, 0.0),
            ([14.0, 16.0, 10.0], [14.0, 14.0, 10.0], 1.0, 0.0),
        ] {
            let (c, d) = rim(pick);
            assert!(near(c.center, centre), "{pick:?}: {c:?}");
            assert!(near(c.axis, [0.0, 0.0, up]), "{pick:?}: {c:?}");
            assert!((d - gap).abs() < 1e-7, "{pick:?}: {d}");
        }
        assert_eq!(
            b.circle_edge_at(&o, [10.0, 0.0, 0.0], 0.1, &[]).unwrap(),
            None
        );
        assert_eq!(
            b.circle_edge_at(&o, [6.0, 6.0, 5.0], 0.1, &[]).unwrap(),
            None
        );
        // among some edges only: the nearer of the hole's two rims to a point on its wall
        let rims: Vec<usize> = [[9.0, 6.0, 10.0], [9.0, 6.0, 0.0]]
            .iter()
            .map(|&p| b.circle_edge_at(&o, p, 0.1, &[]).unwrap().unwrap().0)
            .collect();
        let (e, d) = b
            .circle_edge_at(&o, [9.0, 6.0, 2.0], 100.0, &rims)
            .unwrap()
            .unwrap();
        assert_eq!((e, (d - 2.0).abs() < 1e-7), (rims[1], true));
        assert_eq!(
            b.circle_edge_at(&o, [0.0; 3], 0.1, &[o.edges.len()]),
            Err(Error::Argument)
        );
    }

    /// Two 10 mm cubes and the cube [3, 7]^3 inside the first, its faces turned
    /// (`SwapUV`: each surface's normal reversed, the face's other use made upward) so that
    /// they point into the cavity, as an import or `OrientTrimmedSurfaces` may leave them.
    fn cavity(turned: bool) -> Body {
        let b = make_box([0.0, 0.0, 0.0], [10.0, 10.0, 10.0]).unwrap();
        let c = make_box([3.0, 3.0, 3.0], [4.0, 4.0, 4.0]).unwrap();
        let b = crate::boolean::boolean(b, c, crate::boolean::BooleanOp::Subtract)
            .unwrap()
            .unwrap();
        if turned {
            session::run("turn", |k| {
                let mut g = b.lock();
                for f in g.face_list().to_vec() {
                    let x = solidcore::query::api_queries::face_bounding_box(k, &g, f, true)?;
                    if x.min().x > 2.0 && x.max().x < 8.0 {
                        face::p1::swap_uv(k, &mut g, f)?;
                    }
                }
                g.refresh_cached_topology();
                Ok(())
            })
            .unwrap();
        }
        b
    }

    /// The outward normal at a cavity's face points into the cavity (out of the material),
    /// whichever way the cavity's surfaces are parameterised; at the outer faces, away from
    /// the middle.
    #[test]
    fn a_cavity_s_normals_point_into_the_cavity_whatever_its_surfaces() {
        all_fixes();
        for turned in [false, true] {
            let b = cavity(turned);
            let o = kernel_order(&b);
            let (mut inner, mut outer) = (0, 0);
            for e in 0..o.edges.len() {
                for f in 0..o.faces.len() {
                    let Ok(n) = b.face_normal_at_edge(&o, e, f) else {
                        continue;
                    };
                    let p = b
                        .edge_closest_point(&o, e, [5.0, 5.0, 5.0])
                        .unwrap()
                        .unwrap()
                        .point;
                    let to_middle = [5.0 - p[0], 5.0 - p[1], 5.0 - p[2]];
                    let d: f64 = n.value.iter().zip(to_middle).map(|(a, b)| a * b).sum();
                    if p.iter().all(|x| (2.9..=7.1).contains(x)) {
                        assert!(
                            d > 0.0,
                            "turned {turned}: a cavity normal into the material"
                        );
                        inner += 1;
                    } else {
                        assert!(d < 0.0, "turned {turned}: an outer normal inwards");
                        outer += 1;
                    }
                }
            }
            assert_eq!((inner, outer), (24, 24), "turned {turned}");
        }
    }

    /// The cavity wall at x=3 faces +X into void; the outside wall at x=0 faces -X.
    /// This is independent of the surfaces' parameterisation and record face order.
    #[test]
    fn point_normals_face_out_of_material_in_record_order() {
        all_fixes();
        for turned in [false, true] {
            let b = cavity(turned);
            let mut order = kernel_order(&b);
            order.faces.reverse();
            for (p, want) in [([3., 5., 5.], [1., 0., 0.]), ([0., 5., 5.], [-1., 0., 0.])] {
                let normals: Vec<_> = (0..order.faces.len())
                    .filter_map(|f| b.face_normal_at_point(&order, f, p).unwrap())
                    .collect();
                assert_eq!(normals.len(), 1);
                for n in normals {
                    for (value, expected) in n.value.into_iter().zip(want) {
                        assert!((value - expected).abs() < 1e-12, "{n:?}");
                    }
                }
            }
            assert!(b
                .face_normal_at_point(&order, usize::MAX, [0., 0., 0.])
                .is_err());
            assert!(b
                .face_normal_at_point(&order, 0, [f64::NAN, 0., 0.])
                .is_err());
        }
    }

    /// [`Body::faces_cross_at`]: the top of the cube [0, 10]^3 (z = 10, normal +Z) and the side
    /// x = 5 of the box [5, 15] x [0, 10] x [5, 15] (normal -X) meet along x = 5, z = 10 at a
    /// right angle: at (5, 5, 10) they cross, the cube's point being that one. The bottom of the
    /// box [0, 10] x [0, 10] x [10, 20] (z = 10, normal -Z) lies on the cube's top: there they
    /// touch, no crossing. A point off either face is no crossing, a cosine past 1 a refused
    /// argument. A flat face's box has a least side of about nothing.
    #[test]
    fn faces_cross_where_they_meet_at_an_angle_not_where_they_touch() {
        all_fixes();
        let face_with = |b: &Body, o: &Order, p: [f64; 3], want: [f64; 3]| {
            (0..o.faces.len())
                .find(|f| {
                    b.face_normal_at_point(o, *f, p)
                        .ok()
                        .flatten()
                        .is_some_and(|n| {
                            n.value.iter().zip(want).all(|(v, w)| (v - w).abs() < 1e-9)
                        })
                })
                .unwrap()
        };
        let cube = make_box([0.0, 0.0, 0.0], [10.0, 10.0, 10.0]).unwrap();
        let wall = make_box([5.0, 0.0, 5.0], [10.0, 10.0, 10.0]).unwrap();
        let lid = make_box([0.0, 0.0, 10.0], [10.0, 10.0, 10.0]).unwrap();
        let (co, wo, lo) = (kernel_order(&cube), kernel_order(&wall), kernel_order(&lid));
        let p = [5.0, 5.0, 10.0];
        let top = FaceIn {
            body: &cube,
            order: &co,
            face: face_with(&cube, &co, p, [0.0, 0.0, 1.0]),
        };
        let side = FaceIn {
            body: &wall,
            order: &wo,
            face: face_with(&wall, &wo, p, [-1.0, 0.0, 0.0]),
        };
        let under = FaceIn {
            body: &lid,
            order: &lo,
            face: face_with(&lid, &lo, p, [0.0, 0.0, -1.0]),
        };
        let cos = 0.999_847_695_156_391;
        let at = Body::faces_cross_at(top, side, p, 1e-6, cos)
            .unwrap()
            .unwrap();
        assert!(
            at.iter().zip(p).all(|(a, b)| (a - b).abs() < 1e-9),
            "{at:?}"
        );
        assert_eq!(
            Body::faces_cross_at(top, under, p, 1e-6, cos).unwrap(),
            None
        );
        assert_eq!(
            Body::faces_cross_at(top, side, [5.0, 5.0, 12.0], 1e-6, cos).unwrap(),
            None
        );
        assert!(Body::faces_cross_at(top, side, p, 1e-6, 1.5).is_err());
        // The top's loose box is flat but for the tolerance it is grown by; the side's is 10 x 10.
        let least = cube.face_box_least_side(&co, top.face).unwrap();
        assert!(
            (0.0..1e-3).contains(&least),
            "a flat face's least side: {least}"
        );
        let least = wall.face_box_least_side(&wo, side.face).unwrap();
        assert!(least < 1e-3, "the side x = 5 is flat in x: {least}");
        assert!(cube.face_box_least_side(&co, usize::MAX).is_err());
    }

    /// [`Body::edge_crosses_face_at_middle`]: the cube [0, 10]^3's top (normal +Z) along its
    /// edge x = 10, z = 10 (middle (10, 5, 10)). The side x = 10 of the box [10, 20] x [0, 10] x
    /// [5, 15] (normal -X) passes through that middle at a right angle: a crossing, at the
    /// middle. The bottom of the box [0, 10] x [0, 10] x [10, 20] lies on the top there: no
    /// crossing. An edge that does not bound the top, and a cosine past 1, are refused arguments.
    #[test]
    fn an_edge_crosses_a_face_at_its_middle_read_along_the_edge() {
        all_fixes();
        let face_with = |b: &Body, o: &Order, p: [f64; 3], want: [f64; 3]| {
            (0..o.faces.len())
                .find(|f| {
                    b.face_normal_at_point(o, *f, p)
                        .ok()
                        .flatten()
                        .is_some_and(|n| {
                            n.value.iter().zip(want).all(|(v, w)| (v - w).abs() < 1e-9)
                        })
                })
                .unwrap()
        };
        let near = |a: [f64; 3], b: [f64; 3]| a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-9);
        let cube = make_box([0.0, 0.0, 0.0], [10.0, 10.0, 10.0]).unwrap();
        let wall = make_box([10.0, 0.0, 5.0], [10.0, 10.0, 10.0]).unwrap();
        let lid = make_box([0.0, 0.0, 10.0], [10.0, 10.0, 10.0]).unwrap();
        let (co, wo, lo) = (kernel_order(&cube), kernel_order(&wall), kernel_order(&lid));
        let p = [10.0, 5.0, 10.0];
        let top = FaceIn {
            body: &cube,
            order: &co,
            face: face_with(&cube, &co, [5.0, 5.0, 10.0], [0.0, 0.0, 1.0]),
        };
        let side = FaceIn {
            body: &wall,
            order: &wo,
            face: face_with(&wall, &wo, p, [-1.0, 0.0, 0.0]),
        };
        let under = FaceIn {
            body: &lid,
            order: &lo,
            face: face_with(&lid, &lo, [5.0, 5.0, 10.0], [0.0, 0.0, -1.0]),
        };
        let edge = (0..co.edges.len())
            .find(|e| cube.edge_middle(&co, *e).is_ok_and(|m| near(m, p)))
            .unwrap();
        let other = (0..co.edges.len())
            .find(|e| {
                cube.edge_middle(&co, *e)
                    .is_ok_and(|m| near(m, [10.0, 5.0, 0.0]))
            })
            .unwrap();
        let cos = 0.999_847_695_156_391;
        let at = Body::edge_crosses_face_at_middle(top, edge, side, 1e-6, cos)
            .unwrap()
            .unwrap();
        assert!(near(at, p), "{at:?}");
        assert_eq!(
            Body::edge_crosses_face_at_middle(top, edge, under, 1e-6, cos).unwrap(),
            None
        );
        assert!(Body::edge_crosses_face_at_middle(top, other, side, 1e-6, cos).is_err());
        assert!(Body::edge_crosses_face_at_middle(top, edge, side, 1e-6, 1.5).is_err());
    }

    /// Principal curvatures are signed convex positive against the outward normal: a
    /// cylinder of radius 5 reads (1/5, 0) on its side, a bore of radius 5 through a block
    /// (0, -1/5), a torus R20 r5 (1/5, 1/25) on its outer side and the saddle (1/5, -1/15) on
    /// its inner side; a plane (0, 0). Off every face, none.
    #[test]
    fn principal_curvatures_are_convex_positive_against_the_outward_normal() {
        all_fixes();
        let at = |b: &Body, p: [f64; 3]| -> Vec<[f64; 2]> {
            let order = kernel_order(b);
            (0..order.faces.len())
                .filter_map(|f| b.face_principal_curvatures_at(&order, f, p).unwrap())
                .map(|pr| [pr.k1, pr.k2])
                .collect()
        };
        let near = |got: Vec<[f64; 2]>, want: [f64; 2]| {
            assert_eq!(got.len(), 1, "{got:?} for {want:?}");
            for (g, w) in got[0].into_iter().zip(want) {
                assert!((g - w).abs() < 1e-12, "{got:?} for {want:?}");
            }
        };
        let rod = || crate::make_cylinder([0.0, 0.0, -20.0], 5.0, 40.0).unwrap();
        near(at(&rod(), [5.0, 0.0, 0.0]), [0.2, 0.0]);
        let block = make_box([-10.0, -10.0, -10.0], [20.0, 20.0, 20.0]).unwrap();
        let bored = crate::boolean::boolean(block, rod(), crate::boolean::BooleanOp::Subtract)
            .unwrap()
            .unwrap();
        near(at(&bored, [0.0, 5.0, 0.0]), [0.0, -0.2]);
        near(at(&bored, [7.0, 7.0, 10.0]), [0.0, 0.0]);
        let ring = crate::make_torus([0.0, 0.0, 0.0], 20.0, 5.0).unwrap();
        near(at(&ring, [25.0, 0.0, 0.0]), [0.2, 1.0 / 25.0]);
        near(at(&ring, [-15.0, 0.0, 0.0]), [0.2, -1.0 / 15.0]);
        assert!(at(&ring, [26.0, 0.0, 0.0]).is_empty());
    }

    /// A merged inner cube leaves six material/material partitions. Put them first in
    /// record order: off-partition points must still reach the two outer x faces,
    /// while a point actually on a partition still has no outward normal.
    #[test]
    fn batched_point_normals_skip_unrelated_partitions() {
        all_fixes();
        let b = make_box([0., 0., 0.], [10., 10., 10.]).unwrap();
        let inner = make_box([3., 3., 3.], [4., 4., 4.]).unwrap();
        session::run("merge", |k| {
            let mut g = b.lock();
            let outer = std::mem::replace(&mut *g, Brep::new());
            *g = solidcore::boolean::api_brep::boolean_merge(k, outer, inner.into_inner())?;
            Ok(())
        })
        .unwrap();
        let mut order = kernel_order(&b);
        let partitions: Vec<_> = {
            let g = b.lock();
            order
                .faces
                .iter()
                .copied()
                .filter(|&f| matches!(outer_faceuse(&g, f), Ok(Err(Error::Unsupported(_)))))
                .collect()
        };
        assert_eq!(partitions.len(), 6);
        order.faces.sort_by_key(|f| !partitions.contains(f));
        let mut refused = 0;
        for i in 0..6 {
            assert_eq!(
                b.face_normal_at_point(&order, i, [0., 5., 5.]).unwrap(),
                None
            );
            match b.face_normal_at_point(&order, i, [3., 5., 5.]) {
                Ok(None) => {}
                Err(Error::Unsupported(_)) => refused += 1,
                other => panic!("unexpected partition normal: {other:?}"),
            }
        }
        assert_eq!(refused, 1, "only the x=3 partition contains this point");

        let points = [[0., 5., 5.], [10., 5., 5.], [1., 1., 1.], [20., 5., 5.]];
        let results = b
            .classify_points_with_normals(&order, &points, None)
            .unwrap();
        #[cfg(feature = "profile")]
        {
            let many = vec![points[0]; 256];
            let (batch, calls) =
                session::profiled(|| b.classify_points_with_normals(&order, &many, None).unwrap());
            assert_eq!(batch.len(), many.len());
            assert_eq!(
                calls.iter().map(|c| c.call).collect::<Vec<_>>(),
                ["classify_points_with_normals"]
            );
        }
        assert_eq!(results.len(), points.len());
        for (result, want) in results.iter().zip([[-1., 0., 0.], [1., 0., 0.]]) {
            let ClassifiedPoint::On { face, normal } = result else {
                panic!("expected an exterior face: {result:?}");
            };
            assert!(*face >= 6, "the first six faces are internal partitions");
            for (value, expected) in normal.value.into_iter().zip(want) {
                assert!((value - expected).abs() < 1e-12, "{normal:?}");
            }
        }
        assert_eq!(results[2], ClassifiedPoint::Inside);
        assert_eq!(results[3], ClassifiedPoint::Outside);
        let ClassifiedPoint::On { face, .. } = results[0] else {
            panic!("the x=0 point is on the exterior");
        };
        for selected in [
            PointNormalFace::Index(face),
            PointNormalFace::Point([0., 4., 5.]),
        ] {
            assert_eq!(
                b.classify_points_with_normals(&order, &points[..1], Some(selected))
                    .unwrap(),
                results[..1]
            );
        }
        assert!(matches!(
            b.classify_points_with_normals(&order, &[[3., 5., 5.]], None),
            Err(Error::Unsupported(_))
        ));
        assert_eq!(
            b.classify_points_with_normals(&order, &points[..1], Some(PointNormalFace::Index(0))),
            Err(Error::Argument)
        );
        assert_eq!(
            b.classify_points_with_normals(&order, &[[f64::NAN, 0., 0.]], None),
            Err(Error::Argument)
        );
    }

    /// `BrepQuery::point_3d_classify` classifies a point as `OnBoundary` up to
    /// `tol + entity_tol` (and up to `tol + vertex.tolerance` per axis near a vertex),
    /// where membership at strict `tol` misses it. Face membership is tested in the same
    /// band (`face_point_tol`), so a batch resolves the face, edge or vertex point on the
    /// face it lies on (including a selected face adjacent to the entity classification
    /// located), while preserving `Error::Argument` when an unrelated `face` is selected.
    #[test]
    fn classify_points_with_normals_resolves_boundary_hits_beyond_strict_zone_tol() {
        all_fixes();
        let b = make_box([0.0, 0.0, 0.0], [10.0, 10.0, 10.0]).unwrap();
        let order = kernel_order(&b);
        let tol = read_body("zone_tol", &b, |k, g| {
            Ok(brep_zone_tol_3d(k, g, SmallTopoType::NormalSize))
        })
        .unwrap();

        // Each point lies inside `tol + entity_tol` (so B-rep classification reports it on
        // the boundary) yet outside strict `tol` from every face.
        let face_pt = [-1.5 * tol, 5.0, 5.0];
        let edge_pt = [-1.2 * tol, -1.2 * tol, 5.0];
        let vertex_pt = [-1.2 * tol, -1.2 * tol, -1.2 * tol];
        let strict_hits = with_body("strict_tol", &b, |k, g| {
            let mut hits = 0usize;
            for p in [face_pt, edge_pt, vertex_pt] {
                let p = Point3::new(p[0], p[1], p[2]);
                for &f in &order.faces {
                    if q::face_parameters_at_point(k, g, f, p, tol)?.is_some() {
                        hits += 1;
                    }
                }
            }
            Ok(hits)
        })
        .unwrap();
        assert_eq!(strict_hits, 0);

        let batch = [
            face_pt,
            edge_pt,
            vertex_pt,
            [5.0, 5.0, 5.0],
            [20.0, 5.0, 5.0],
        ];
        let results = b
            .classify_points_with_normals(&order, &batch, None)
            .unwrap();
        assert_eq!(results.len(), batch.len());

        let ClassifiedPoint::On {
            face: x0_face,
            normal: face_normal,
        } = results[0]
        else {
            panic!("expected face boundary hit: {:?}", results[0]);
        };
        for (value, expected) in face_normal.value.into_iter().zip([-1.0, 0.0, 0.0]) {
            assert!((value - expected).abs() < 1e-12, "{face_normal:?}");
        }

        // `Body::face_normal_at_point` tests membership in the Euclidean `face_point_tol` band
        // (2 * tol here): `face_pt` (1.5 * tol) and `edge_pt` (sqrt(2) * 1.2 * tol ≈ 1.70 * tol)
        // lie within it, whereas `vertex_pt` (sqrt(3) * 1.2 * tol ≈ 2.08 * tol) lies outside it
        // and proves `classify_points_with_normals` falls back to the located vertex hit.
        for p in [face_pt, edge_pt] {
            let Some(normal) = b.face_normal_at_point(&order, x0_face, p).unwrap() else {
                panic!("expected {p:?} on the x=0 face");
            };
            for (value, expected) in normal.value.into_iter().zip([-1.0, 0.0, 0.0]) {
                assert!((value - expected).abs() < 1e-12, "{normal:?}");
            }
        }
        assert_eq!(
            b.face_normal_at_point(&order, x0_face, vertex_pt).unwrap(),
            None
        );

        for (result, allowed) in [
            (results[1], [[-1.0, 0.0, 0.0], [0.0, -1.0, 0.0]].as_slice()),
            (
                results[2],
                [[-1.0, 0.0, 0.0], [0.0, -1.0, 0.0], [0.0, 0.0, -1.0]].as_slice(),
            ),
        ] {
            let ClassifiedPoint::On { normal, .. } = result else {
                panic!("expected boundary hit: {result:?}");
            };
            let matches_any = allowed.iter().any(|want| {
                normal
                    .value
                    .into_iter()
                    .zip(*want)
                    .all(|(v, e)| (v - e).abs() < 1e-12)
            });
            assert!(matches_any, "unexpected normal {normal:?}");
        }
        assert_eq!(results[3], ClassifiedPoint::Inside);
        assert_eq!(results[4], ClassifiedPoint::Outside);

        // Selecting the incident face (by index or by a point in the tolerance band)
        // resolves cleanly for the face, edge and vertex hits.
        for selected in [
            PointNormalFace::Index(x0_face),
            PointNormalFace::Point(face_pt),
        ] {
            let on_x0 = b
                .classify_points_with_normals(
                    &order,
                    &[face_pt, edge_pt, vertex_pt],
                    Some(selected),
                )
                .unwrap();
            for item in on_x0 {
                let ClassifiedPoint::On { face, normal } = item else {
                    panic!("expected on x=0 face: {item:?}");
                };
                assert_eq!(face, x0_face);
                for (value, expected) in normal.value.into_iter().zip([-1.0, 0.0, 0.0]) {
                    assert!((value - expected).abs() < 1e-12, "{normal:?}");
                }
            }
        }

        // Selecting an unrelated face (x = 10) still rejects boundary points off that face.
        let ClassifiedPoint::On { face: x10_face, .. } = b
            .classify_points_with_normals(&order, &[[10.0, 5.0, 5.0]], None)
            .unwrap()[0]
        else {
            panic!("expected x=10 face");
        };
        assert_ne!(x10_face, x0_face);
        for p in [face_pt, edge_pt, vertex_pt] {
            assert_eq!(b.face_normal_at_point(&order, x10_face, p).unwrap(), None);
            assert_eq!(
                b.classify_points_with_normals(
                    &order,
                    &[p],
                    Some(PointNormalFace::Index(x10_face))
                ),
                Err(Error::Argument)
            );
        }
    }

    #[test]
    fn material_sides_at_uses_exact_boundary_normals_and_probes() {
        all_fixes();
        let b = make_box([0., 0., 0.], [10., 10., 10.]).unwrap();
        let order = kernel_order(&b);
        let tol = read_body("zone_tol", &b, |k, g| {
            Ok(brep_zone_tol_3d(k, g, SmallTopoType::NormalSize))
        })
        .unwrap();

        // Interior enters both sides; exterior enters neither.
        assert_eq!(
            b.material_sides_at(&order, [5.0, 5.0, 5.0], [1.0, 0.0, 0.0])
                .unwrap(),
            MaterialSides {
                negative: true,
                positive: true,
            }
        );
        assert_eq!(
            b.material_sides_at(&order, [20.0, 5.0, 5.0], [1.0, 0.0, 0.0])
                .unwrap(),
            MaterialSides {
                negative: false,
                positive: false,
            }
        );

        // Opposite planar faces with the same plane normal +X enter opposite sides.
        assert_eq!(
            b.material_sides_at(&order, [0.0, 5.0, 5.0], [1.0, 0.0, 0.0])
                .unwrap(),
            MaterialSides {
                negative: false,
                positive: true,
            }
        );
        assert_eq!(
            b.material_sides_at(&order, [10.0, 5.0, 5.0], [1.0, 0.0, 0.0])
                .unwrap(),
            MaterialSides {
                negative: true,
                positive: false,
            }
        );

        // Face, edge, and vertex points in the boundary tolerance band resolve via exact normals.
        for p in [
            [-1.5 * tol, 5.0, 5.0],
            [-1.2 * tol, -1.2 * tol, 5.0],
            [-1.2 * tol, -1.2 * tol, -1.2 * tol],
        ] {
            assert_eq!(
                b.material_sides_at(&order, p, [1.0, 0.0, 0.0]).unwrap(),
                MaterialSides {
                    negative: false,
                    positive: true,
                },
                "boundary point {p:?}"
            );
        }

        // Grazing side wall (face normal perpendicular to plane normal +Z) enters both sides.
        assert_eq!(
            b.material_sides_at(&order, [0.0, 5.0, 5.0], [0.0, 0.0, 1.0])
                .unwrap(),
            MaterialSides {
                negative: true,
                positive: true,
            }
        );

        // Non-finite inputs and zero normals are rejected with Error::Argument.
        assert_eq!(
            b.material_sides_at(&order, [f64::NAN, 0.0, 0.0], [1.0, 0.0, 0.0]),
            Err(Error::Argument)
        );
        assert_eq!(
            b.material_sides_at(&order, [5.0, 5.0, 5.0], [0.0, 0.0, 0.0]),
            Err(Error::Argument)
        );
    }

    /// A partition meeting the exterior along an edge, first in record order, does not
    /// refuse a point on that edge: the exterior face sharing the edge answers it. A point
    /// on the partition alone is still refused.
    #[test]
    fn boundary_points_on_a_partition_edge_reach_the_exterior_face() {
        all_fixes();
        let b = make_box([0., 0., 0.], [10., 10., 10.]).unwrap();
        let corner = make_box([0., 0., 0.], [4., 4., 4.]).unwrap();
        session::run("merge", |k| {
            let mut g = b.lock();
            let outer = std::mem::replace(&mut *g, Brep::new());
            *g = solidcore::boolean::api_brep::boolean_merge(k, outer, corner.into_inner())?;
            Ok(())
        })
        .unwrap();
        let mut order = kernel_order(&b);
        let partitions: Vec<_> = {
            let g = b.lock();
            order
                .faces
                .iter()
                .copied()
                .filter(|&f| matches!(outer_faceuse(&g, f), Ok(Err(Error::Unsupported(_)))))
                .collect()
        };
        assert!(!partitions.is_empty());
        order.faces.sort_by_key(|f| !partitions.contains(f));

        // On the edge x = 4, y = 0 where the x = 4 partition meets the y = 0 exterior.
        let results = b
            .classify_points_with_normals(&order, &[[4., 0., 2.]], None)
            .unwrap();
        let ClassifiedPoint::On { face, normal } = results[0] else {
            panic!("expected the y=0 exterior face: {:?}", results[0]);
        };
        assert!(face >= partitions.len(), "a partition answered: {face}");
        for (value, expected) in normal.value.into_iter().zip([0., -1., 0.]) {
            assert!((value - expected).abs() < 1e-12, "{normal:?}");
        }
        assert!(matches!(
            b.classify_points_with_normals(&order, &[[4., 2., 2.]], None),
            Err(Error::Unsupported(_))
        ));
    }

    /// The kernel's `Degenerate` (a normal at a pole or an apex) and `UnsureRegion` are typed
    /// at the ops boundary, not a plain status.
    #[test]
    fn degenerate_and_unsure_are_typed() {
        use solidcore::SolidError;
        let d = SolidError::Degenerate {
            operation: "x",
            entity: None,
        };
        assert_eq!(status(d), Error::Degenerate);
        let b = make_box([0.0, 0.0, 0.0], [1.0, 1.0, 1.0]).unwrap();
        let r = solidcore::topology::brep::p1::regions(&b.lock(), None).unwrap()[0];
        let u = SolidError::UnsureRegion {
            operation: "x",
            region: r,
        };
        assert_eq!(status(u), Error::UnsureRegion { region: r.index() });
    }

    /// A face with material on both sides (the partition of two merged boxes) has no side
    /// that faces out: refused, not given a sense.
    #[test]
    fn a_partition_has_no_outward_normal() {
        all_fixes();
        let a = make_box([0.0, 0.0, 0.0], [10.0, 10.0, 10.0]).unwrap();
        let c = make_box([3.0, 3.0, 3.0], [4.0, 4.0, 4.0]).unwrap();
        session::run("merge", |k| {
            let mut g = a.lock();
            let x = std::mem::replace(&mut *g, Brep::new());
            *g = solidcore::boolean::api_brep::boolean_merge(k, x, c.into_inner())?;
            Ok(())
        })
        .unwrap();
        let o = kernel_order(&a);
        let mut refused = 0;
        for e in 0..o.edges.len() {
            for f in 0..o.faces.len() {
                if let Err(Error::Unsupported(_)) = a.face_normal_at_edge(&o, e, f) {
                    refused += 1;
                }
            }
        }
        // the inner cube's 6 faces at their 4 edges each
        assert_eq!(refused, 24);
    }

    /// A box's faces and edges against their closed forms: each face's area is the product of
    /// the box's other two sizes, its centroid the middle of those two and 0 or the size along
    /// its own axis, its normal that axis, pointing away from the box; each edge's length is
    /// one size, its middle half way along it.
    #[test]
    fn a_box_faces_and_edges_measure_their_closed_forms() {
        all_fixes();
        let size = [1.0, 2.0, 3.0];
        let b = make_box([0.0, 0.0, 0.0], size).unwrap();
        let o = kernel_order(&b);
        assert_eq!(o.faces.len(), 6);
        let mut total = 0.0;
        for f in 0..o.faces.len() {
            let a = b.face_area(&o, f, 1e-8).unwrap();
            let c = b.face_centroid(&o, f, 1e-8).unwrap();
            assert!((c.area - a).abs() <= 1e-12 * a, "{a} {c:?}");
            let n = b
                .face_plane_normal(&o, f)
                .unwrap()
                .expect("a box face is planar");
            let axis = n.value.iter().position(|x| x.abs() > 0.5).unwrap();
            assert!(
                (n.value[axis].abs() - 1.0).abs() <= n.bound + 1e-15,
                "{n:?}"
            );
            let [u, v] = [(axis + 1) % 3, (axis + 2) % 3];
            assert!(
                n.value[u].abs() <= n.bound && n.value[v].abs() <= n.bound,
                "{n:?}"
            );
            assert!((a - size[u] * size[v]).abs() < 1e-12, "face {f}: {a}");
            assert!((c.centroid[u] - 0.5 * size[u]).abs() < 1e-12, "{c:?}");
            assert!((c.centroid[v] - 0.5 * size[v]).abs() < 1e-12, "{c:?}");
            let at = c.centroid[axis];
            let far = (at - size[axis]).abs() < 1e-12;
            assert!(far || at.abs() < 1e-12, "{c:?}");
            // outward: along +axis on the far face, -axis on the near one
            assert_eq!(n.value[axis] > 0.0, far, "face {f}: {n:?} {c:?}");
            total += a;
        }
        assert!((total - 22.0).abs() < 1e-12, "{total}");
        let mut lengths = [0usize; 3];
        for e in 0..o.edges.len() {
            let l = b.edge_length(&o, e, 1e-8).unwrap();
            let axis = size.iter().position(|s| (l - s).abs() < 1e-12).unwrap();
            lengths[axis] += 1;
            let m = b.edge_middle(&o, e).unwrap();
            assert!(
                (m[axis] - 0.5 * size[axis]).abs() < 1e-12,
                "edge {e}: {m:?}"
            );
            for i in [(axis + 1) % 3, (axis + 2) % 3] {
                assert!(
                    m[i].abs() < 1e-12 || (m[i] - size[i]).abs() < 1e-12,
                    "{m:?}"
                );
            }
        }
        assert_eq!(lengths, [4, 4, 4]);
    }

    #[test]
    fn a_prepared_flat_spline_face_normal_does_not_snapshot_the_body() {
        use solidcore_record::brep::Surface;

        all_fixes();
        let (mut record, _) = make_box([0.0; 3], [1.0, 2.0, 3.0])
            .unwrap()
            .to_record()
            .unwrap();
        let top = record
            .faces
            .iter()
            .position(|f| {
                matches!(f.surface, Surface::Plane { origin, u_axis, v_axis }
                    if origin[2] == 3.0 && u_axis[2] == 0.0 && v_axis[2] == 0.0)
            })
            .unwrap();
        let face = &mut record.faces[top];
        let Surface::Plane {
            origin,
            u_axis,
            v_axis,
        } = face.surface
        else {
            panic!("the box top is a plane");
        };
        let [[u0, u1], [v0, v1]] = face.domain;
        let at = |u: f64, v: f64| [0, 1, 2].map(|i| origin[i] + u * u_axis[i] + v * v_axis[i]);
        face.surface = Surface::Spline {
            u_knots: vec![u0, u0, u1, u1],
            v_knots: vec![v0, v0, v1, v1],
            points: vec![vec![at(u0, v0), at(u0, v1)], vec![at(u1, v0), at(u1, v1)]],
        };
        face.nurbs = None;
        let (b, order) = Body::from_record(&record, true).unwrap();

        // A snapshot is refused while any surface owner is cleared. Use another face so
        // the queried face, including its existing UV trims, is exactly as imported.
        let other = order.faces[usize::from(top == 0)];
        b.lock().begin_surface_owner_cleared(other);
        let normal = b.face_plane_normal(&order, top);
        b.lock().end_surface_owner_cleared(other);

        let n = normal.unwrap().expect("the bilinear box top is planar");
        for (actual, expected) in n.value.into_iter().zip([0.0, 0.0, 1.0]) {
            assert!((actual - expected).abs() <= n.bound + 1e-15, "{n:?}");
        }
    }

    /// A cylinder r 2, h 5 and a ball r 3: the side's area 2πrh and centroid on the axis at mid
    /// height, a cap's area πr² and its normal ∓z, the rims' length 2πr with their middles on
    /// the rim circles, a seam's length h; the ball's area 4πr², not planar.
    #[test]
    fn curved_faces_and_edges_measure_their_closed_forms() {
        use std::f64::consts::PI;
        all_fixes();
        let (r, h) = (2.0, 5.0);
        let b = crate::make_cylinder([0.0, 0.0, 0.0], r, h).unwrap();
        let o = kernel_order(&b);
        let rel = |x: f64, y: f64| (x - y).abs() <= 1e-7 * y.abs().max(1.0);
        let (mut side, mut caps, mut sides) = (0.0, 0.0, 0);
        for f in 0..o.faces.len() {
            let c = b.face_centroid(&o, f, 1e-8).unwrap();
            assert!(rel(b.face_area(&o, f, 1e-8).unwrap(), c.area), "{c:?}");
            if let Some(n) = b.face_plane_normal(&o, f).unwrap() {
                // a cap: on the axis at z = 0 (normal -z) or z = h (normal +z)
                assert!(rel(c.area, PI * r * r), "{c:?}");
                assert!(
                    c.centroid[0].abs() < 1e-9 && c.centroid[1].abs() < 1e-9,
                    "{c:?}"
                );
                let top = (c.centroid[2] - h).abs() < 1e-9;
                assert!(top || c.centroid[2].abs() < 1e-9, "{c:?}");
                let want = if top { 1.0 } else { -1.0 };
                assert!((n.value[2] - want).abs() <= n.bound + 1e-15, "{n:?}");
                caps += c.area;
            } else {
                sides += 1;
                side += c.area;
                if o.faces.len() == 3 {
                    assert!(
                        c.centroid[0].abs() < 1e-7 && c.centroid[1].abs() < 1e-7,
                        "{c:?}"
                    );
                    assert!(rel(c.centroid[2], 0.5 * h), "{c:?}");
                }
            }
        }
        assert!(sides >= 1);
        assert!(rel(side, 2.0 * PI * r * h), "{side}");
        assert!(rel(caps, 2.0 * PI * r * r), "{caps}");
        for e in 0..o.edges.len() {
            let l = b.edge_length(&o, e, 1e-8).unwrap();
            let m = b.edge_middle(&o, e).unwrap();
            // every edge of the cylinder lies on its side: r from the axis
            assert!(rel(m[0] * m[0] + m[1] * m[1], r * r), "edge {e}: {m:?}");
            if rel(l, h) {
                assert!(rel(m[2], 0.5 * h), "seam {e}: {m:?}");
            } else {
                assert!(l <= 2.0 * PI * r * (1.0 + 1e-7), "edge {e}: {l}");
                assert!(
                    m[2].abs() < 1e-9 || (m[2] - h).abs() < 1e-9,
                    "rim {e}: {m:?}"
                );
            }
        }
        let ball = crate::make_sphere([0.0, 0.0, 0.0], 3.0).unwrap();
        let o = kernel_order(&ball);
        let mut area = 0.0;
        for f in 0..o.faces.len() {
            assert_eq!(ball.face_plane_normal(&o, f).unwrap(), None);
            area += ball.face_area(&o, f, 1e-8).unwrap();
        }
        assert!(rel(area, 36.0 * PI), "{area}");
    }

    /// A box's reach along a plane's normal, from the plane: away from the origin, and on a
    /// plane whose normal is not a world axis's direction (its world box would overstate it).
    /// The box itself does not move; axes that make no plane are refused.
    /// A box faces out by a ray from outside its loose box, which holds it.
    #[test]
    fn a_box_faces_out_by_a_ray() {
        all_fixes();
        let b = make_box([1.0, 2.0, 3.0], [10.0, 20.0, 30.0]).unwrap();
        let (lo, hi) = b.loose_bounds().unwrap();
        assert!(
            lo.iter().zip([1.0, 2.0, 3.0]).all(|(l, c)| *l <= c),
            "{lo:?}"
        );
        assert!(
            hi.iter().zip([11.0, 22.0, 33.0]).all(|(h, c)| *h >= c),
            "{hi:?}"
        );
        assert_eq!(b.faces_out_by_ray(&b.own_order()).unwrap(), Some(true));
    }

    #[test]
    fn levels_along_a_plane_are_the_bodys_own() {
        all_fixes();
        let b = make_box([0.0, 0.0, 0.0], [10.0, 10.0, 10.0]).unwrap();
        let [lo, hi] = b
            .levels_along([3.0, 4.0, 5.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0])
            .unwrap();
        assert!(
            (lo + 5.0).abs() < 1e-9 && (hi - 5.0).abs() < 1e-9,
            "{lo} {hi}"
        );
        // x = Z and y = (1, -1, 0)/√2 make the normal x × y = (1, 1, 0)/√2: the box's corners
        // reach from 0 to 20/√2 along it.
        let s = std::f64::consts::FRAC_1_SQRT_2;
        let [lo, hi] = b
            .levels_along([0.0; 3], [0.0, 0.0, 1.0], [s, -s, 0.0])
            .unwrap();
        assert!(lo.abs() < 1e-9 && (hi - 20.0 * s).abs() < 1e-9, "{lo} {hi}");
        let (min, max) = b.bounds().unwrap();
        assert!(
            min.iter().all(|v| v.abs() < 1e-9) && max.iter().all(|v| (v - 10.0).abs() < 1e-9),
            "{min:?} {max:?}"
        );
        for (x, y) in [
            ([0.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
            ([1.0, 0.0, 0.0], [-2.0, 0.0, 0.0]),
            ([f64::NAN, 0.0, 0.0], [0.0, 1.0, 0.0]),
        ] {
            assert_eq!(b.levels_along([0.0; 3], x, y), Err(Error::Argument));
        }
    }

    /// A box's faces square to +Z: the top and the bottom, at their closed-form levels measured
    /// from an origin off the box; the four sides are not square to it, and nor is a direction
    /// tilted past the model tolerance; a sphere has no planar face.
    #[test]
    fn a_box_face_square_to_a_direction_is_found_at_its_level() {
        all_fixes();
        let b = make_box([0.0, 0.0, 1.0], [2.0, 3.0, 4.0]).unwrap();
        let o = kernel_order(&b);
        let mut levels = Vec::new();
        for f in 0..o.faces.len() {
            if let Some(s) = b
                .face_square_level(&o, f, [0.0, 0.0, 2.0], [5.0, 5.0, 0.5])
                .unwrap()
            {
                assert!(s.tolerance > 0.0 && s.tolerance < 1e-3, "{s:?}");
                levels.push(s.level);
            }
        }
        levels.sort_by(f64::total_cmp);
        assert_eq!(levels.len(), 2, "{levels:?}");
        assert!(
            (levels[0] - 0.5).abs() < 1e-9 && (levels[1] - 4.5).abs() < 1e-9,
            "{levels:?}"
        );
        for f in 0..o.faces.len() {
            assert_eq!(
                b.face_square_level(&o, f, [0.0, 0.01, 1.0], [0.0; 3])
                    .unwrap(),
                None
            );
        }
        let ball = crate::make_sphere([0.0, 0.0, 0.0], 3.0).unwrap();
        let ob = kernel_order(&ball);
        assert_eq!(
            ball.face_square_level(&ob, 0, [0.0, 0.0, 1.0], [0.0; 3])
                .unwrap(),
            None
        );
        assert!(matches!(
            b.face_square_level(&o, 0, [0.0; 3], [0.0; 3]),
            Err(Error::Argument)
        ));
    }

    #[test]
    fn trimmed_face_spans_keep_both_sides_of_a_round_hole() {
        all_fixes();
        let plate = make_box([-5.0, -5.0, 0.0], [10.0, 10.0, 1.0]).unwrap();
        let hole = crate::make_cylinder([0.0, 0.0, -1.0], 2.0, 3.0).unwrap();
        let body = crate::boolean::boolean(plate, hole, crate::BooleanOp::Subtract)
            .unwrap()
            .unwrap();
        let order = kernel_order(&body);
        let top = (0..order.faces.len())
            .find(|&i| {
                body.face_square_level(&order, i, [0.0, 0.0, 1.0], [0.0; 3])
                    .unwrap()
                    .is_some_and(|level| (level.level - 1.0).abs() < 1e-10)
            })
            .unwrap();
        body.with_trimmed_face(&order, top, |face| {
            let [[umin, umax], _] = face.uv_bounds();
            let u = umin.midpoint(umax);
            let spans = face.v_spans(u).unwrap();
            let [[low, near_hole], [far_hole, high]] = spans.as_slice() else {
                panic!("expected two spans, got {spans:?}");
            };
            for v in [*near_hole, *far_hole] {
                let s = face.sample([u, v]).unwrap();
                assert!((s.point[0] * s.point[0] + s.point[1] * s.point[1] - 4.0).abs() < 4e-6);
                assert!((s.point[2] - 1.0).abs() < 1e-9);
                assert!((s.jacobian - 1.0).abs() < 1e-9);
                assert!(s.normal[2] > 1.0 - 1e-9);
            }
            assert!((*near_hole - *low - 3.0).abs() < 1e-6);
            assert!((*high - *far_hole - 3.0).abs() < 1e-6);
            assert!(!face.boundary_samples(3).unwrap().is_empty());
        })
        .unwrap()
        .unwrap();
    }

    /// The boxes are the kernel's (`face_reach_box`, tested there), one per record face in record
    /// order: each holds the point the kernel finds nearest on its own face, and the hole's wall
    /// is boxed on its own, not as the plate (#28826).
    #[test]
    fn face_boxes_forward_the_kernels_box_of_each_record_face() {
        all_fixes();
        let plate = make_box([-5.0, -5.0, 0.0], [10.0, 10.0, 1.0]).unwrap();
        let hole = crate::make_cylinder([0.0, 0.0, -1.0], 2.0, 3.0).unwrap();
        let body = crate::boolean::boolean(plate, hole, crate::BooleanOp::Subtract)
            .unwrap()
            .unwrap();
        let order = kernel_order(&body);
        let boxes = body.face_boxes(&order).unwrap();
        assert_eq!(boxes.len(), order.faces.len());
        let holds =
            |[lo, hi]: [[f64; 3]; 2], p: [f64; 3]| (0..3).all(|i| lo[i] <= p[i] && p[i] <= hi[i]);
        let mut walls = 0;
        for (f, &b) in boxes.iter().enumerate() {
            for p in [
                [0.0, 0.0, 0.5],
                [3.0, 1.0, 1.0],
                [-7.0, 2.0, 4.0],
                [0.5, -9.0, -2.0],
            ] {
                let d = body
                    .closest_to_point(&order, &[f], &[], p)
                    .unwrap()
                    .unwrap();
                assert!(holds(b, d.to), "face {f} {b:?} {p:?}: {d:?}");
            }
            if body.face_plane_normal(&order, f).unwrap().is_none() {
                walls += 1;
                assert!(b[0][0] > -2.001 && b[1][0] < 2.001, "{b:?}");
            }
        }
        assert!(walls > 0);
    }

    #[test]
    fn trimmed_face_samples_curvature_and_outward_normal_on_a_cylinder() {
        all_fixes();
        let body = crate::make_cylinder([0.0; 3], 6.0, 4.0).unwrap();
        let order = kernel_order(&body);
        let side = (0..order.faces.len())
            .find(|&i| body.face_plane_normal(&order, i).unwrap().is_none())
            .unwrap();
        body.with_trimmed_face(&order, side, |face| {
            let [[umin, umax], _] = face.uv_bounds();
            for fraction in [0.2, 0.4, 0.6] {
                let u = umin + fraction * (umax - umin);
                let spans = face.v_spans(u).unwrap();
                let [[lo, hi]] = spans.as_slice() else {
                    panic!("expected a single span, got {spans:?}");
                };
                let s = face.sample([u, lo.midpoint(*hi)]).unwrap();
                assert!((s.point[0] * s.point[0] + s.point[1] * s.point[1] - 36.0).abs() < 1.2e-8);
                assert!((s.point[2] - 2.0).abs() < 1e-9);
                assert!((s.normal[0] - s.point[0] / 6.0).abs() < 1e-9);
                assert!((s.normal[1] - s.point[1] / 6.0).abs() < 1e-9);
                assert!(s.normal[2].abs() < 1e-9);
                assert!(s.jacobian > 0.0);
            }
        })
        .unwrap()
        .unwrap();
    }

    /// Each face's points of a 2 × 3 × 4 box, 0.45 apart: a face a × b is cut into
    /// ⌈a / 0.45⌉ × ⌈b / 0.45⌉ pieces (the sides 2, 3 and 4 into 5, 7 and 9), so the box has
    /// 2 (5·7 + 5·9 + 7·9) = 286 points with an area, face by face in record order. Each lies
    /// inside its face, a side of the box (one coordinate at 0 or at the box's size, the other two
    /// strictly between), and a face's points stand for its area a·b and centre exactly: the
    /// midpoint rule on a plane (constant area element) with equal pieces gives both. The points
    /// of its edges stand for no area, lie on the face's sides and take in its four corners.
    #[test]
    fn area_samples_cover_each_face_of_a_box_with_its_area() {
        all_fixes();
        let size = [2.0, 3.0, 4.0];
        let b = make_box([0.0; 3], size).unwrap();
        let o = kernel_order(&b);
        let s = b.area_samples(&o, 0.45, 1_000_000).unwrap();
        assert_eq!(s.spacing, 0.45);
        assert!(s.unsampled.is_empty(), "{:?}", s.unsampled);
        assert_eq!(s.points.iter().filter(|p| p.area > 0.0).count(), 286);
        assert!(s.points.windows(2).all(|w| w[0].face <= w[1].face));
        for f in 0..o.faces.len() {
            let (on, edge): (Vec<&AreaSample>, Vec<&AreaSample>) = s
                .points
                .iter()
                .filter(|p| p.face == f)
                .partition(|p| p.area > 0.0);
            let first = on[0].point;
            let k = (0..3)
                .find(|&i| first[i].abs() < 1e-12 || (first[i] - size[i]).abs() < 1e-12)
                .unwrap();
            let (side, level) = (k, first[k]);
            let [i, j] = [(k + 1) % 3, (k + 2) % 3];
            for p in &on {
                assert!((p.point[side] - level).abs() < 1e-12, "face {f}: {p:?}");
                for m in [i, j] {
                    assert!(p.point[m] > 0.0 && p.point[m] < size[m], "face {f}: {p:?}");
                }
            }
            for p in &edge {
                assert!((p.point[side] - level).abs() < 1e-12, "face {f}: {p:?}");
                let at_side =
                    |m: usize| p.point[m].abs() < 1e-12 || (p.point[m] - size[m]).abs() < 1e-12;
                assert!(at_side(i) || at_side(j), "face {f}: {p:?}");
            }
            for corner in [
                [0.0, 0.0],
                [size[i], 0.0],
                [0.0, size[j]],
                [size[i], size[j]],
            ] {
                let found = edge.iter().any(|p| {
                    (p.point[i] - corner[0]).abs() < 1e-12 && (p.point[j] - corner[1]).abs() < 1e-12
                });
                assert!(found, "face {f}: no point at its corner {corner:?}");
            }
            let area: f64 = on.iter().map(|p| p.area).sum();
            let want = size[i] * size[j];
            assert!(
                (area - want).abs() <= 1e-12 * want,
                "face {f}: {area} against {want}"
            );
            for m in [i, j] {
                let moment: f64 = on.iter().map(|p| p.area * p.point[m]).sum();
                let centre = moment / area;
                assert!((centre - size[m] / 2.0).abs() < 1e-12, "face {f}: {centre}");
            }
        }
    }

    /// A spacing that is not a length above zero, or room for no point, is refused.
    #[test]
    fn area_samples_refuse_a_spacing_or_count_that_is_no_size() {
        all_fixes();
        let b = make_box([0.0; 3], [2.0, 3.0, 4.0]).unwrap();
        let o = kernel_order(&b);
        for spacing in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            assert!(b.area_samples(&o, spacing, 1000).is_err(), "{spacing}");
        }
        assert!(b.area_samples(&o, 0.5, 0).is_err());
        // The smallest spacing there is starts at the one the points asked for allow.
        let s = b.area_samples(&o, f64::MIN_POSITIVE, 1000).unwrap();
        assert!(
            s.points.iter().filter(|p| p.area > 0.0).count() <= 1000 && s.spacing > 0.1,
            "{} at {}",
            s.points.len(),
            s.spacing
        );
    }

    /// An order that does not list one of the body's faces is refused: the answer would leave
    /// that face out without saying so.
    #[test]
    fn area_samples_refuse_an_order_that_misses_a_face() {
        all_fixes();
        let b = make_box([0.0; 3], [2.0, 3.0, 4.0]).unwrap();
        let mut o = kernel_order(&b);
        o.faces.pop();
        assert!(matches!(
            b.area_samples(&o, 0.5, 1000),
            Err(Error::Argument)
        ));
    }

    /// The sampling asks whether it is cancelled at least once a point, so a stop is heard
    /// within one point's work however long a line across a face is.
    #[test]
    fn area_samples_poll_for_a_stop_at_every_point() {
        all_fixes();
        let b = make_box([0.0; 3], [2.0, 3.0, 4.0]).unwrap();
        let o = kernel_order(&b);
        let token = crate::cancel::CancelToken::after_polls(u64::MAX);
        let s = crate::cancel::within(&token, || b.area_samples(&o, 0.1, 1_000_000)).unwrap();
        // a × b into ⌈a / 0.1⌉ × ⌈b / 0.1⌉ pieces, give or take one a side by rounding
        let inside = s.points.iter().filter(|p| p.area > 0.0).count();
        assert!(inside >= 2 * (20 * 30 + 20 * 40 + 30 * 40), "{inside}");
        let polls = token.polls().unwrap();
        assert!(
            polls >= s.points.len() as u64,
            "{polls} polls for {} points",
            s.points.len()
        );
    }

    /// A cylinder of radius 6 and height 4: its wall's points lie on it and stand for its
    /// area 2π·6·4 = 48π up to the midpoint rule's error, which is of second order in the
    /// spacing (its wall's area element varies along the arcs of its rational parametrisation): at
    /// half the spacing the error is at most half the error at the spacing (a quarter, by the
    /// rule's order). Each end's points lie in its disc and stand for its area 36π up to what the
    /// midpoint rule across the strips misses, at most a strip's width (the spacing) times the
    /// total change of the chord's length across the disc (twice the diameter, 24).
    #[test]
    fn area_samples_of_a_cylinder_lie_on_its_wall_and_ends() {
        all_fixes();
        let body = crate::make_cylinder([0.0; 3], 6.0, 4.0).unwrap();
        let o = kernel_order(&body);
        let pi = std::f64::consts::PI;
        let wall_at = |h: f64| -> f64 {
            let s = body.area_samples(&o, h, 1_000_000).unwrap();
            s.points
                .iter()
                .filter(|p| body.face_plane_normal(&o, p.face).unwrap().is_none())
                .map(|p| p.area)
                .sum()
        };
        let (coarse, fine) = (
            (wall_at(0.9) - 48.0 * pi).abs(),
            (wall_at(0.45) - 48.0 * pi).abs(),
        );
        assert!(fine <= 0.5 * coarse, "{coarse} at 0.9, {fine} at 0.45");
        let h = 0.45;
        let s = body.area_samples(&o, h, 1_000_000).unwrap();
        assert!(s.unsampled.is_empty(), "{:?}", s.unsampled);
        let mut ends = [0.0; 2];
        for p in &s.points {
            let [x, y, z] = p.point;
            let r2 = x * x + y * y;
            if body.face_plane_normal(&o, p.face).unwrap().is_none() {
                assert!(
                    (r2 - 36.0).abs() < 1e-9 && (0.0..=4.0).contains(&z),
                    "{p:?}"
                );
            } else {
                assert!(
                    r2 < 36.0 + 1e-9 && (z.abs() < 1e-12 || (z - 4.0).abs() < 1e-12),
                    "{p:?}"
                );
                ends[usize::from(z > 2.0)] += p.area;
            }
        }
        for end in ends {
            assert!((end - 36.0 * pi).abs() <= h * 24.0, "{end}");
        }
    }

    /// A 10 × 10 plate 1 thick with a hole of radius 2 through it: no point of its top lies in the
    /// hole, and the top's points stand for 100 − 4π up to the midpoint rule's miss across the
    /// strips (the spacing times the hole's chord's total change, 8). Asked for at most 60 points,
    /// the spacing grows until the faces' pieces number 60 at most; a line gives at most one
    /// piece more than its share for each span it has, two where it crosses the hole, so there
    /// are at most twice 60 points. They still stand for each flat side's area.
    #[test]
    fn area_samples_skip_a_hole_and_coarsen_to_the_most_asked_for() {
        all_fixes();
        let plate = make_box([-5.0, -5.0, 0.0], [10.0, 10.0, 1.0]).unwrap();
        let hole = crate::make_cylinder([0.0, 0.0, -1.0], 2.0, 3.0).unwrap();
        let body = crate::boolean::boolean(plate, hole, crate::BooleanOp::Subtract)
            .unwrap()
            .unwrap();
        let o = kernel_order(&body);
        let h = 0.3;
        let s = body.area_samples(&o, h, 1_000_000).unwrap();
        assert!(s.unsampled.is_empty(), "{:?}", s.unsampled);
        let top: Vec<_> = s
            .points
            .iter()
            .filter(|p| (p.point[2] - 1.0).abs() < 1e-12)
            .collect();
        assert!(
            top.iter()
                .all(|p| p.point[0] * p.point[0] + p.point[1] * p.point[1] > 4.0 - 1e-9),
            "{top:?}"
        );
        let area: f64 = top.iter().map(|p| p.area).sum();
        let want = 100.0 - 4.0 * std::f64::consts::PI;
        assert!((area - want).abs() <= h * 8.0, "{area} against {want}");

        let few = body.area_samples(&o, h, 60).unwrap();
        assert!(few.spacing > h, "{}", few.spacing);
        let pieces = few.points.iter().filter(|p| p.area > 0.0).count();
        assert!(pieces <= 120, "{pieces}");
        let sides: Vec<usize> = (0..o.faces.len())
            .filter(|&f| {
                body.face_plane_normal(&o, f)
                    .unwrap()
                    .is_some_and(|n| n.value[2].abs() < 1e-12)
            })
            .collect();
        assert_eq!(sides.len(), 4);
        for f in sides {
            let area: f64 = few
                .points
                .iter()
                .filter(|p| p.face == f)
                .map(|p| p.area)
                .sum();
            assert!((area - 10.0).abs() < 1e-12, "face {f}: {area}");
        }
    }

    /// The partition of two merged boxes: its plane normal refused (no side faces out), as
    /// [`Body::face_normal_at_edge`] refuses it, while the outer box's faces have theirs.
    #[test]
    fn a_partition_has_no_plane_normal() {
        all_fixes();
        let a = make_box([0.0, 0.0, 0.0], [10.0, 10.0, 10.0]).unwrap();
        let c = make_box([3.0, 3.0, 3.0], [4.0, 4.0, 4.0]).unwrap();
        session::run("merge", |k| {
            let mut g = a.lock();
            let x = std::mem::replace(&mut *g, Brep::new());
            *g = solidcore::boolean::api_brep::boolean_merge(k, x, c.into_inner())?;
            Ok(())
        })
        .unwrap();
        let o = kernel_order(&a);
        let (mut refused, mut normals) = (0, 0);
        for f in 0..o.faces.len() {
            match a.face_plane_normal(&o, f) {
                Err(Error::Unsupported(_)) => refused += 1,
                Ok(Some(_)) => normals += 1,
                other => panic!("face {f}: {other:?}"),
            }
        }
        assert_eq!((refused, normals), (6, 6));
    }

    /// Indices past the lists are the caller's error, not the kernel's.
    #[test]
    fn face_and_edge_measures_refuse_an_index_past_the_lists() {
        all_fixes();
        let b = make_box([0.0, 0.0, 0.0], [1.0, 1.0, 1.0]).unwrap();
        let o = kernel_order(&b);
        assert_eq!(b.face_area(&o, 6, 1e-8), Err(Error::Argument));
        assert_eq!(b.face_centroid(&o, 6, 1e-8), Err(Error::Argument));
        assert_eq!(b.face_plane_normal(&o, 6), Err(Error::Argument));
        assert_eq!(b.edge_length(&o, 12, 1e-8), Err(Error::Argument));
        assert_eq!(b.edge_middle(&o, 12), Err(Error::Argument));
    }

    /// Each edge of a box is as far from a box beside it as its middle is: the gap, plus the box's
    /// width for the edges on its far side. Nothing within a reach shorter than the gap; an edge
    /// past the list is the caller's error.
    #[test]
    fn an_edge_middle_distance_is_the_exact_distance_from_its_middle() {
        all_fixes();
        let near = make_box([0.0, 0.0, 0.0], [10.0, 10.0, 10.0]).unwrap();
        let beside = make_box([20.0, 0.0, 0.0], [30.0, 10.0, 10.0]).unwrap();
        let (o, bo) = (kernel_order(&near), kernel_order(&beside));
        assert_eq!(o.edges.len(), 12);
        let mut distances = Vec::new();
        for e in 0..12 {
            let m = near.edge_middle(&o, e).unwrap();
            let d = near
                .edge_middle_distance(&o, e, &beside, &bo, 100.0)
                .unwrap()
                .unwrap();
            assert!((d - (20.0 - m[0])).abs() < 1e-9, "edge {e}: {d} from {m:?}");
            distances.push(d);
        }
        distances.sort_by(f64::total_cmp);
        assert!((distances[0] - 10.0).abs() < 1e-9, "{distances:?}");
        assert!((distances[11] - 20.0).abs() < 1e-9, "{distances:?}");
        for e in 0..12 {
            assert_eq!(
                near.edge_middle_distance(&o, e, &beside, &bo, 5.0),
                Ok(None)
            );
        }
        let past = near.edge_middle_distance(&o, 12, &beside, &bo, 100.0);
        assert_eq!(past, Err(Error::Argument));
    }

    /// With no reach, an edge far from a unit box still has its nearest face's distance: a box
    /// 1000 mm along x is 999 to 1000 mm from it, where a reach of 100 times the box finds none.
    #[test]
    fn an_edge_middle_nearest_distance_answers_however_far_the_edge_lies() {
        all_fixes();
        let unit = make_box([0.0, 0.0, 0.0], [1.0, 1.0, 1.0]).unwrap();
        let far = make_box([1000.0, 0.0, 0.0], [1001.0, 1.0, 1.0]).unwrap();
        let (uo, fo) = (kernel_order(&unit), kernel_order(&far));
        // a unit box's reach as the kernel's nearest_face takes it: its diagonal times 100
        let reach = 173.2;
        for e in 0..12 {
            let m = far.edge_middle(&fo, e).unwrap();
            let d = far
                .edge_middle_nearest_distance(&fo, e, &unit, &uo)
                .unwrap()
                .unwrap();
            assert!((d - (m[0] - 1.0)).abs() < 1e-9, "edge {e}: {d} from {m:?}");
            assert_eq!(
                far.edge_middle_distance(&fo, e, &unit, &uo, reach),
                Ok(None)
            );
        }
        let past = far.edge_middle_nearest_distance(&fo, 12, &unit, &uo);
        assert_eq!(past, Err(Error::Argument));
    }

    /// An L-block (the boxes [0,2]×[0,1]×[0,1] and [0,1]×[1,2]×[0,1]): volume 3, centroid
    /// (5/6, 5/6, 1/2), ∫xy dV about it 7/4 − 3·(5/6)² = −1/3 and the other products 0, so
    /// its tensor's xy terms are +1/3 (the negated product) and the rest of it off the diagonal 0.
    #[test]
    fn an_l_block_tensor_holds_its_negated_product() {
        all_fixes();
        let a = make_box([0.0, 0.0, 0.0], [2.0, 1.0, 1.0]).unwrap();
        let c = make_box([0.0, 0.0, 0.0], [1.0, 2.0, 1.0]).unwrap();
        let l = crate::boolean::boolean(a, c, crate::BooleanOp::Union)
            .unwrap()
            .unwrap();
        let m = l.mass_properties(1e-8).unwrap();
        assert!((m.volume - 3.0).abs() < 1e-9, "{m:?}");
        assert!((m.products[2] + 1.0 / 3.0).abs() < 1e-8, "{m:?}");
        let t = m.inertia_tensor();
        assert!(
            (t[0][1] - 1.0 / 3.0).abs() < 1e-8 && (t[1][0] - 1.0 / 3.0).abs() < 1e-8,
            "{t:?}"
        );
        for (i, j) in [(0, 2), (2, 0), (1, 2), (2, 1)] {
            assert!(t[i][j].abs() < 1e-8, "{t:?}");
        }
        for (i, row) in t.iter().enumerate() {
            assert_eq!(row[i], m.moments[i], "{t:?}");
        }
    }

    /// The faces of `b` (in its kernel order `o`) whose surface `is` picks.
    fn faces_on(b: &Body, o: &Order, is: fn(&SurfaceKind) -> bool) -> Vec<usize> {
        let brep = b.lock();
        (0..o.faces.len())
            .filter(|&i| is(face::surface(&brep, o.faces[i]).unwrap().unwrap().kind()))
            .collect()
    }

    /// The faces of `b` (in its kernel order `o`) whose area centroid `at` picks.
    fn faces_at(b: &Body, o: &Order, at: impl Fn([f64; 3]) -> bool) -> Vec<usize> {
        (0..o.faces.len())
            .filter(|&i| at(b.face_centroid(o, i, 1e-8).unwrap().centroid))
            .collect()
    }

    fn close(cuts: &[f64], want: &[f64]) -> bool {
        cuts.len() == want.len() && cuts.iter().zip(want).all(|(a, b)| (a - b).abs() <= 1e-9)
    }

    #[test]
    fn outline_cuts_of_a_sphere_with_a_hole_are_the_contour_s_closed_form_angles() {
        // a sphere of radius 5 less a cylinder of radius 1 about x = 3, y = 0: seen along y, its
        // contour is the circle x^2 + z^2 = 25 in y = 0, which the hole's rims cross where
        // x = 2 (z = +-sqrt 21) and x = 4 (z = +-3). The face set is the sphere's: its rim is the
        // hole's two rims; its seam, which lies on the contour, is on the sphere on both sides
        all_fixes();
        let sphere = crate::make_sphere([0.0, 0.0, 0.0], 5.0).unwrap();
        let hole = crate::make_cylinder([3.0, 0.0, -10.0], 1.0, 20.0).unwrap();
        let b = crate::boolean::boolean(sphere, hole, crate::BooleanOp::Subtract)
            .unwrap()
            .unwrap();
        let o = kernel_order(&b);
        let contour = solidcore_record::brep::Curve::Circle {
            frame: solidcore_record::brep::Frame {
                origin: [0.0, 0.0, 0.0],
                x_axis: [1.0, 0.0, 0.0],
                y_axis: [0.0, 0.0, 1.0],
            },
            radius: 5.0,
        };
        let turn = std::f64::consts::TAU;
        let cuts = b
            .outline_cuts(
                &o,
                &faces_on(&b, &o, |s| matches!(s, SurfaceKind::Sphere(_))),
                &contour,
                [0.0, turn],
                [0.0, 0.0, 0.0],
                [0.0, 1.0, 0.0],
            )
            .unwrap();
        // atan2(3, 4) and atan2(sqrt 21, 2)
        let (near, far) = (0.643_501_108_793_284_4, 1.159_279_480_727_408_5);
        assert!(
            close(&cuts, &[near, far, turn - far, turn - near]),
            "{cuts:?}"
        );
    }

    #[test]
    fn outline_cuts_of_a_hole_seen_off_axis_are_exact_inside_its_rims() {
        // the sphere with the hole above, seen along (7, -24, 0) / 25: its contour is the circle of
        // radius 5 in the plane of the z axis and d = (24, 7, 0) / 25, at angle t from d towards
        // +z. A point s along d is on the hole where s^2 - 6 s (24 / 25) + 8 = 0, so at
        // s = (72 -+ sqrt 184) / 25, and the hole's rims cut the contour at acos(s / 5) and at
        // their mirrors. They cross the contour's plane at the hole's angles 73.4 and 139.1
        // degrees, away from its seam and the sphere's (in y = 0): inside the rim edges, whose
        // curves the boolean traced
        all_fixes();
        let sphere = crate::make_sphere([0.0, 0.0, 0.0], 5.0).unwrap();
        let hole = crate::make_cylinder([3.0, 0.0, -10.0], 1.0, 20.0).unwrap();
        let b = crate::boolean::boolean(sphere, hole, crate::BooleanOp::Subtract)
            .unwrap()
            .unwrap();
        let o = kernel_order(&b);
        let contour = solidcore_record::brep::Curve::Circle {
            frame: solidcore_record::brep::Frame {
                origin: [0.0, 0.0, 0.0],
                x_axis: [0.96, 0.28, 0.0],
                y_axis: [0.0, 0.0, 1.0],
            },
            radius: 5.0,
        };
        let turn = std::f64::consts::TAU;
        let cuts = b
            .outline_cuts(
                &o,
                &faces_on(&b, &o, |s| matches!(s, SurfaceKind::Sphere(_))),
                &contour,
                [0.0, turn],
                [0.0, 0.0, 0.0],
                [0.28, -0.96, 0.0],
            )
            .unwrap();
        // acos((72 + sqrt 184) / 125) and acos((72 - sqrt 184) / 125)
        let (near, far) = (0.816_855_004_760_949_2, 1.084_355_294_332_124_4);
        assert!(
            close(&cuts, &[near, far, turn - far, turn - near]),
            "{cuts:?}"
        );
    }

    #[test]
    fn outline_cuts_of_a_cut_cone_keep_only_its_own_silhouette() {
        // a frustum of base radius 4 and top radius 1, 6 high: its apex would be at z = 8, and its
        // right silhouette seen along y runs from the apex to (4, 0, 0), x = 4 - z / 2. Less the
        // part past x = 2, its cut edge (a hyperbola) crosses that silhouette at (2, 0, 4), a
        // half of the way; the top circle meets it at (1, 0, 6), a quarter of the way. The face set
        // is the cone's; its seam lies on that silhouette and is on the cone on both sides
        all_fixes();
        let silhouette = solidcore_record::brep::Curve::Line {
            start: [0.0, 0.0, 8.0],
            end: [4.0, 0.0, 0.0],
        };
        // less the box from x = from_x, 10 wide
        let cut = |from_x: f64| {
            let cone = crate::make_cone([0.0, 0.0, 0.0], 4.0, 1.0, 6.0).unwrap();
            let past = make_box([from_x, -10.0, -1.0], [10.0, 20.0, 10.0]).unwrap();
            let b = crate::boolean::boolean(cone, past, crate::BooleanOp::Subtract)
                .unwrap()
                .unwrap();
            let o = kernel_order(&b);
            b.outline_cuts(
                &o,
                &faces_on(&b, &o, |s| matches!(s, SurfaceKind::Cone(_))),
                &silhouette,
                [0.0, 1.0],
                [0.0, 0.0, 0.0],
                [0.0, 1.0, 0.0],
            )
            .unwrap()
        };
        let cuts = cut(2.0);
        assert!(close(&cuts, &[0.25, 0.5]), "{cuts:?}");
        // less the part where x < -2 instead: its hyperbola crosses the mirror silhouette at
        // (-2, 0, 4), which is no cut of this one; the base circle's (4, 0, 0) is its end
        let other = cut(-12.0);
        assert!(close(&other, &[0.25, 1.0]), "{other:?}");
    }

    #[test]
    fn outline_cuts_at_a_vertex_cut_once() {
        // the unit box's front face, y = 0, and the line through (-1, 0, 0) and (2, 0, 0) in z = 0:
        // the face's bottom edge lies on it from (0, 0, 0) to (1, 0, 0), and its two upright edges
        // end at those corners; each corner is one cut, a third and two thirds along
        all_fixes();
        let b = make_box([0.0, 0.0, 0.0], [1.0, 1.0, 1.0]).unwrap();
        let o = kernel_order(&b);
        let line = solidcore_record::brep::Curve::Line {
            start: [-1.0, 0.0, 0.0],
            end: [2.0, 0.0, 0.0],
        };
        let cuts = b
            .outline_cuts(
                &o,
                &faces_at(&b, &o, |c| c[1].abs() <= 1e-9),
                &line,
                [0.0, 1.0],
                [0.0, 0.0, 0.0],
                [0.0, 0.0, 1.0],
            )
            .unwrap();
        assert!(close(&cuts, &[1.0 / 3.0, 2.0 / 3.0]), "{cuts:?}");
    }

    #[test]
    fn outline_cuts_keep_a_rim_where_the_faces_meet_smoothly() {
        // a hemisphere of radius 5 below z = 0 and a cylinder of radius 5 from z = 0 to 5 above it,
        // one revolved solid: they meet smoothly on the circle of radius 5 in z = 0. Seen along y,
        // the hemisphere's contour is the circle of radius 5 in y = 0, at angle t from -z towards
        // +x; that rim crosses it at (5, 0, 0) and (-5, 0, 0), t = pi / 2 and -pi / 2
        all_fixes();
        let arc = crate::sweep::Curve::Arc {
            center: [0.0; 3],
            axis: [0.0, 1.0, 0.0],
            reference: [1.0, 0.0, 0.0],
            radius: 5.0,
            start: 0.0,
            end: std::f64::consts::FRAC_PI_2,
        };
        let line = |start: [f64; 3], end: [f64; 3]| crate::sweep::Curve::Line { start, end };
        let profile = [
            arc,
            line([0.0, 0.0, -5.0], [0.0, 0.0, 5.0]),
            line([0.0, 0.0, 5.0], [5.0, 0.0, 5.0]),
            line([5.0, 0.0, 5.0], [5.0, 0.0, 0.0]),
        ];
        let turn = std::f64::consts::TAU;
        let b = crate::sweep::revolve(&profile, [0.0; 3], [0.0, 0.0, 1.0], turn, true).unwrap();
        let o = kernel_order(&b);
        let below = faces_at(&b, &o, |c| c[2] < 0.0);
        assert_eq!(below.len(), 1, "{below:?}");
        let contour = solidcore_record::brep::Curve::Circle {
            frame: solidcore_record::brep::Frame {
                origin: [0.0, 0.0, 0.0],
                x_axis: [0.0, 0.0, -1.0],
                y_axis: [1.0, 0.0, 0.0],
            },
            radius: 5.0,
        };
        let half = std::f64::consts::PI;
        let cuts = b
            .outline_cuts(
                &o,
                &below,
                &contour,
                [-half, half],
                [0.0, 0.0, 0.0],
                [0.0, 1.0, 0.0],
            )
            .unwrap();
        let quarter = std::f64::consts::FRAC_PI_2;
        assert!(close(&cuts, &[-quarter, quarter]), "{cuts:?}");
    }

    #[test]
    fn outline_cuts_refuse_what_they_cannot_read() {
        all_fixes();
        let b = make_box([0.0, 0.0, 0.0], [1.0, 1.0, 1.0]).unwrap();
        let o = kernel_order(&b);
        let line = solidcore_record::brep::Curve::Line {
            start: [-1.0, 0.0, 0.0],
            end: [2.0, 0.0, 0.0],
        };
        let past = b.outline_cuts(
            &o,
            &[o.faces.len()],
            &line,
            [0.0, 1.0],
            [0.0; 3],
            [0.0, 0.0, 1.0],
        );
        assert!(matches!(past, Err(Error::Argument)), "{past:?}");
        for bad in [f64::NAN, f64::INFINITY] {
            let point = b.outline_cuts(
                &o,
                &[0],
                &line,
                [0.0, 1.0],
                [bad, 0.0, 0.0],
                [0.0, 0.0, 1.0],
            );
            assert!(matches!(point, Err(Error::Argument)), "{point:?}");
            let normal = b.outline_cuts(&o, &[0], &line, [0.0, 1.0], [0.0; 3], [0.0, bad, 1.0]);
            assert!(matches!(normal, Err(Error::Argument)), "{normal:?}");
        }
        // a normal of no direction is the kernel's refusal
        assert!(b
            .outline_cuts(&o, &[0], &line, [0.0, 1.0], [0.0; 3], [0.0; 3])
            .is_err());
    }

    #[test]
    fn adjacency_is_a_boxs_topology() {
        // a box: six faces of four edges, each edge between two faces and two corners
        all_fixes();
        let b = make_box([0.0, 0.0, 0.0], [1.0, 2.0, 3.0]).unwrap();
        let o = kernel_order(&b);
        let a = b.adjacency(&o).unwrap();
        assert_eq!(
            (
                a.face_edges.len(),
                a.edge_faces.len(),
                a.vertex_points.len()
            ),
            (6, 12, 8)
        );
        for (f, edges) in a.face_edges.iter().enumerate() {
            assert_eq!(edges.len(), 4, "face {f}");
            for &e in edges {
                assert!(a.edge_faces[e].contains(&f), "edge {e} of face {f}");
            }
        }
        for (e, faces) in a.edge_faces.iter().enumerate() {
            assert_eq!(faces.len(), 2, "edge {e}");
            let [s, t] = a.edge_vertices[e].unwrap();
            assert_ne!(s, t);
            // the corners are the box's
            for p in [a.vertex_points[s], a.vertex_points[t]] {
                assert!(
                    p.iter()
                        .zip([1.0, 2.0, 3.0])
                        .all(|(x, m)| *x == 0.0 || *x == m),
                    "{p:?}"
                );
            }
        }
        // an order that does not hold the body's edges
        let short = Order {
            edges: Vec::new(),
            ..o.clone()
        };
        assert_eq!(b.adjacency(&short), Err(Error::Argument));
    }

    /// An order with its lists reversed numbers every face, edge and vertex from the other
    /// end: the adjacency in it is the adjacency in the first order, renumbered.
    #[test]
    fn adjacency_follows_the_orders_numbering() {
        all_fixes();
        let b = make_box([0.0, 0.0, 0.0], [1.0, 2.0, 3.0]).unwrap();
        let o = kernel_order(&b);
        let a = b.adjacency(&o).unwrap();
        let mut r = o.clone();
        r.faces.reverse();
        r.edges.reverse();
        r.vertices.reverse();
        let ar = b.adjacency(&r).unwrap();
        let (nf, ne, nv) = (o.faces.len(), o.edges.len(), o.vertices.len());
        for f in 0..nf {
            let want: Vec<usize> = a.face_edges[nf - 1 - f]
                .iter()
                .map(|e| ne - 1 - e)
                .collect();
            assert_eq!(ar.face_edges[f], want, "face {f}");
        }
        for e in 0..ne {
            let want: Vec<usize> = a.edge_faces[ne - 1 - e]
                .iter()
                .map(|f| nf - 1 - f)
                .collect();
            assert_eq!(ar.edge_faces[e], want, "edge {e}");
            let want = a.edge_vertices[ne - 1 - e].map(|[s, t]| [nv - 1 - s, nv - 1 - t]);
            assert_eq!(ar.edge_vertices[e], want, "edge {e}");
        }
        for v in 0..nv {
            assert_eq!(
                ar.vertex_points[v],
                a.vertex_points[nv - 1 - v],
                "vertex {v}"
            );
        }
    }

    #[test]
    fn edge_samples_run_from_start_to_end() {
        // a box's edges are lines: the samples at 0 and 1 are its corners, the one at a half
        // its middle
        all_fixes();
        let b = make_box([0.0, 0.0, 0.0], [1.0, 2.0, 3.0]).unwrap();
        let o = kernel_order(&b);
        let a = b.adjacency(&o).unwrap();
        let samples = b.edge_samples(&o, &[0.0, 1.0, 0.5]).unwrap();
        assert_eq!(samples.len(), 12);
        let near = |p: [f64; 3], q: [f64; 3]| p.iter().zip(q).all(|(x, y)| (x - y).abs() <= 1e-12);
        for (e, s) in samples.iter().enumerate() {
            let [v0, v1] = a.edge_vertices[e].unwrap();
            assert_eq!(s.len(), 3, "edge {e}");
            assert!(near(s[0], a.vertex_points[v0]), "edge {e} start {:?}", s[0]);
            assert!(near(s[1], a.vertex_points[v1]), "edge {e} end {:?}", s[1]);
            assert!(near(s[2], b.edge_middle(&o, e).unwrap()), "edge {e} middle");
        }
        assert_eq!(b.edge_samples(&o, &[f64::NAN]), Err(Error::Argument));
        assert_eq!(
            b.edge_samples(&o, &[]).unwrap(),
            vec![Vec::<[f64; 3]>::new(); 12]
        );
    }

    

    #[test]
    fn rim_edges_are_the_edges_with_the_set_on_one_side() {
        // a box's top face: its four edges, in record order; all six faces, and a whole sphere's
        // faces (whose seam has the sphere on both sides), close up and have none
        all_fixes();
        let b = make_box([0.0, 0.0, 0.0], [1.0, 1.0, 1.0]).unwrap();
        let o = kernel_order(&b);
        let top = faces_at(&b, &o, |c| (c[2] - 1.0).abs() <= 1e-9);
        let on_top: Vec<usize> = (0..o.edges.len())
            .filter(|&i| (b.edge_middle(&o, i).unwrap()[2] - 1.0).abs() <= 1e-9)
            .collect();
        assert_eq!(on_top.len(), 4, "{on_top:?}");
        assert_eq!(b.rim_edges(&o, &top), Ok(on_top));
        let all: Vec<usize> = (0..o.faces.len()).collect();
        assert_eq!(b.rim_edges(&o, &all), Ok(Vec::new()));
        assert_eq!(b.rim_edges(&o, &[o.faces.len()]), Err(Error::Argument));
        let ball = crate::make_sphere([0.0, 0.0, 0.0], 5.0).unwrap();
        let ball_order = kernel_order(&ball);
        let whole = faces_on(&ball, &ball_order, |s| matches!(s, SurfaceKind::Sphere(_)));
        assert_eq!(ball.rim_edges(&ball_order, &whole), Ok(Vec::new()));
    }

    #[test]
    fn curve_arc_length_and_2d_polyline_ops_wrappers_round_trip() {
        let line = solidcore_record::brep::Curve::Line {
            start: [0.0, 0.0, 0.0],
            end: [6.0, 8.0, 0.0],
        };
        let len = crate::curve::arc_length(&line, None).unwrap();
        assert!((len - 10.0).abs() < 1e-9, "{len}");
        let mid = crate::curve::point_at_arc_length(&line, None, false, 5.0).unwrap();
        assert!((mid.point[0] - 3.0).abs() < 1e-9 && (mid.point[1] - 4.0).abs() < 1e-9);
        let from_end = crate::curve::point_at_arc_length(&line, None, true, 2.0).unwrap();
        assert!((from_end.point[0] - 4.8).abs() < 1e-9 && (from_end.point[1] - 6.4).abs() < 1e-9);

        let poly = solidcore_record::brep::Curve::Polyline {
            points: vec![[0.0, 0.0, 0.0], [3.0, 0.0, 0.0], [3.0, 4.0, 0.0]],
        };
        let (total, samples) =
            crate::curve::samples_at_fractions(&poly, None, &[0.0, 0.5, 1.0]).unwrap();
        assert!((total - 7.0).abs() < 1e-9);
        assert_eq!(samples.len(), 3);
        assert!(
            (samples[1].point[0] - 3.0).abs() < 1e-6 && (samples[1].point[1] - 0.5).abs() < 1e-6
        );

        let b = polyline_2d_bounds(&[[1.0, 2.0], [4.0, -1.0]])
            .unwrap()
            .unwrap();
        assert_eq!(b, ([1.0, -1.0], [4.0, 2.0]));
        let (d, p) = polyline_2d_closest_point([2.0, 3.0], &[[0.0, 0.0], [4.0, 0.0]])
            .unwrap()
            .unwrap();
        assert!((d - 3.0).abs() < 1e-9 && (p[0] - 2.0).abs() < 1e-9);
        let cross =
            polyline_2d_crossings(&[[0.0, 0.0], [10.0, 0.0]], &[[5.0, -2.0], [5.0, 2.0]], 1e-6)
                .unwrap();
        assert_eq!(cross.len(), 1);
        assert!((cross[0][0] - 5.0).abs() < 1e-9 && cross[0][1].abs() < 1e-9);
        let lc = tangent_contact_line_circle_2d([0.0, 0.0], [10.0, 0.0], [4.0, 3.0], 3.0, 1e-6)
            .unwrap()
            .unwrap();
        assert!((lc[0] - 4.0).abs() < 1e-9 && lc[1].abs() < 1e-9);
        let cc = tangent_contact_circle_circle_2d([0.0, 0.0], 2.0, [5.0, 0.0], 3.0, 1e-6)
            .unwrap()
            .unwrap();
        assert!((cc[0] - 2.0).abs() < 1e-9 && cc[1].abs() < 1e-9);
    }

    #[test]
    fn turn_to_parallel_cases() {
        use core::f64::consts::PI;
        let z = [0.0, 0.0, 1.0];
        let x = [1.0, 0.0, 0.0];
        let ok = |l: [f64; 3], want: f64| {
            let got = turn_to_parallel(z, x, l).unwrap();
            assert!((got - want).abs() < 1e-12, "{l:?}: {got} vs {want}");
        };
        ok([0.0, 1.0, 0.0], 0.0);
        ok([1.0, 1.0, 0.0], -PI / 4.0);
        ok([1.0, 1.0, 5.0], -PI / 4.0);
        ok([1.0, 0.0, 0.0], PI / 2.0);
        assert_eq!(turn_to_parallel(z, x, z), Err(ParallelTurnError::AlongAxis));
        assert_eq!(
            turn_to_parallel(z, z, [0.0, 1.0, 0.0]),
            Err(ParallelTurnError::NotASide)
        );
        assert_eq!(
            turn_to_parallel(z, x, [f64::NAN, 0.0, 0.0]),
            Err(ParallelTurnError::NotALine)
        );
        assert_eq!(
            turn_to_parallel(z, x, [0.0; 3]),
            Err(ParallelTurnError::NotALine)
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
