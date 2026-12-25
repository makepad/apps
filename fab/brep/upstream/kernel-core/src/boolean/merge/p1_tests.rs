

    use super::*;
    use crate::math::det;

    /// A 1 x 2 x 3 box's origin corner (three faces, none parallel), moved `d` along x,
    /// with vertex tolerance `tolerance`.
    fn box_corner_off(d: f64, tolerance: f64) -> (Kernel, Brep, VertexId) {
        let mut k = Kernel::default();
        let mut b = crate::primitive::api_primitives::create_box(&mut k, Vec3::ZERO, 1.0, 2.0, 3.0)
            .unwrap();
        let v = b
            .vertices()
            .ids()
            .find(|&v| b.vertex(v).unwrap().point.distance(Vec3::ZERO) == 0.0)
            .unwrap();
        let r = b.vertex_mut(v).unwrap();
        r.point = Vec3::new(d, 0.0, 0.0);
        r.tolerance = tolerance;
        (k, b, v)
    }

    // CodeRabbit on #16538: the midpoint of the nearest points to the corner is not the point
    // of least largest gap. A face y = x through the corner and one on y = 0 from x = d: the
    // midpoint (d / 2, 0) is d / 2 from the second, (3d / 4, d / 4) is d / (2 sqrt 2) from both.
    #[test]
    fn the_least_largest_gap_point_balances_the_faces() {
        let d = 5.0e-5;
        let nearest = |x: Point3| -> Result<Vec<Point3>> {
            let on_line = 0.5 * (x.x + x.y);
            Ok(vec![
                Vec3::new(on_line, on_line, x.z),
                Vec3::new(x.x.max(d), 0.0, x.z),
            ])
        };
        let at = minimax_centre(Vec3::ZERO, 1e-12, nearest).unwrap();
        let want = Vec3::new(0.75 * d, 0.25 * d, 0.0);
        assert!(at.distance(want) < 1e-12, "{at:?}");
        let gap = |p: Point3| {
            let to_line = (p.x - p.y).abs() / 2.0_f64.sqrt();
            let to_ray = Vec3::new(p.x - p.x.max(d), p.y, 0.0).length();
            to_line.max(to_ray)
        };
        assert!(gap(at) < 0.4 * d, "{}", gap(at));
        assert!(gap(at) < gap(Vec3::new(0.5 * d, 0.0, 0.0)));
        // a corner every face holds stays where it is
        let held = |x: Point3| -> Result<Vec<Point3>> { Ok(vec![x, x]) };
        assert_eq!(minimax_centre(Vec3::ZERO, 1e-12, held).unwrap(), Vec3::ZERO);
    }

    // CodeRabbit on #16538: three faces whose nearest points are the corners of an equilateral
    // triangle of side 3e-5: the midpoint of a side is 2.6e-5 from the third, the centroid
    // 1.73e-5 from each.
    #[test]
    fn the_least_largest_gap_point_of_three_faces_is_the_centroid() {
        let s = 3.0e-5;
        let corners = [
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(s, 0.0, 0.0),
            Vec3::new(0.5 * s, 0.5 * s * 3.0_f64.sqrt(), 0.0),
        ];
        let nearest = |_: Point3| -> Result<Vec<Point3>> { Ok(corners.to_vec()) };
        let at = minimax_centre(Vec3::ZERO, 1e-12, nearest).unwrap();
        let want = Vec3::new(0.5 * s, s / (2.0 * 3.0_f64.sqrt()), 0.0);
        assert!(at.distance(want) < 1e-12, "{at:?}");
        // an obtuse triangle: the midpoint of its longest side
        let flat = [
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(s, 0.0, 0.0),
            Vec3::new(0.5 * s, 0.1 * s, 0.0),
        ];
        let at = minimax_centre(Vec3::ZERO, 1e-12, |_| Ok(flat.to_vec())).unwrap();
        assert!(at.distance(Vec3::new(0.5 * s, 0.0, 0.0)) < 1e-12, "{at:?}");
    }

    // A vertex with many faces (a cone apex): more points than the exhaustive search takes go to
    // Welzl's algorithm, which gives the same ball. Twenty points on a circle of radius 2 about
    // (1, 2, 3), with interior points among them: the centre of the circle.
    #[test]
    fn the_smallest_ball_of_many_points_is_found_without_the_exhaustive_search() {
        let centre = Vec3::new(1.0, 2.0, 3.0);
        let mut points: Vec<Point3> = (0..20)
            .map(|i| {
                let a = f64::from(i) * std::f64::consts::TAU / 20.0;
                centre + Vec3::new(2.0 * det::cos(a), 2.0 * det::sin(a), 0.0)
            })
            .collect();
        points.push(centre + Vec3::new(0.3, -0.2, 0.0));
        points.push(centre + Vec3::new(-1.0, 0.5, 0.0));
        let at = enclosing_ball_centre(&points, 1e-12).unwrap();
        assert!(at.distance(centre) < 1e-9, "{at:?}");
    }

    // The case that broke the slab and ring-and-lip joins: each face's nearest point comes once
    // per vertex use, equal up to rounding. Repeating the points of a triangle 1e-5 across with
    // noise of 1e-15 gives the centre of the triangle's smallest ball.
    #[test]
    fn near_duplicate_points_give_the_ball_of_the_distinct_ones() {
        let s = 1.0e-5;
        let base = Vec3::new(10.0, 20.0, 30.0);
        let distinct = [
            base,
            base + Vec3::new(s, 0.0, 0.0),
            base + Vec3::new(0.5 * s, 0.5 * s * 3.0_f64.sqrt(), 0.0),
        ];
        let want = enclosing_ball_centre(&distinct, 1e-11).unwrap();
        let mut noisy = Vec::new();
        let mut count = 0.0;
        for _ in 0..6 {
            for p in &distinct {
                count += 1.0;
                let n = 1e-15 * count;
                noisy.push(*p + Vec3::new(n, -n, n));
            }
        }
        let at = enclosing_ball_centre(&noisy, 1e-11).unwrap();
        assert!(at.distance(want) < 1e-13, "{at:?} {want:?}");
        assert!(at.distance(base + Vec3::new(0.5 * s, s / (2.0 * 3.0_f64.sqrt()), 0.0)) < 1e-13);
    }

    #[test]
    fn issue_3090_a_corner_inside_half_the_tolerance_is_moved_to() {
        // 4e-4 off the x = 0 face: past XSectTol3d, within half of 1e-3
        let (k, mut b, v) = box_corner_off(4.0e-4, 1.0e-3);
        let xsect = vertex::corner::xsect_tol_3d_of_brep(&k, &b);
        assert!(xsect < 4.0e-4);
        let at = face_corner_to_move_to(&k, &mut b, v, xsect)
            .unwrap()
            .unwrap();
        assert!(at.distance(Vec3::ZERO) <= 1e-12, "{at:?}");
        // measuring leaves the vertex where it was
        assert_eq!(b.vertex(v).unwrap().point, Vec3::new(4.0e-4, 0.0, 0.0));
    }

    #[test]
    fn issue_3090_a_corner_past_half_the_tolerance_is_left() {
        // 6e-4 off the face, tolerance 1e-3: the corner is 6e-4 away, past half of it
        let (k, mut b, v) = box_corner_off(6.0e-4, 1.0e-3);
        let xsect = vertex::corner::xsect_tol_3d_of_brep(&k, &b);
        assert_eq!(face_corner_to_move_to(&k, &mut b, v, xsect).unwrap(), None);
    }

    #[test]
    fn issue_3090_a_vertex_within_the_intersection_tolerance_or_without_room_is_left() {
        let (k, mut b, v) = box_corner_off(1.0e-7, 1.0e-3);
        let xsect = vertex::corner::xsect_tol_3d_of_brep(&k, &b);
        assert_eq!(face_corner_to_move_to(&k, &mut b, v, xsect).unwrap(), None);
        // a tolerance not past XSectTol3d cannot hold the gap
        let (k, mut b, v) = box_corner_off(4.0e-4, xsect.min(1.0e-5));
        assert_eq!(face_corner_to_move_to(&k, &mut b, v, xsect).unwrap(), None);
    }

    /// The box corner's z = 0 face replaced by the plane x = -g with the x = 0 face's normal:
    /// two parallel faces `g` apart at the vertex, which stands at (0, 0, e) with `tolerance`
    /// while its edge curves still end at the origin.
    fn parallel_corner(g: f64, e: f64, tolerance: f64) -> (Kernel, Brep, VertexId) {
        use crate::geom::axis2_placement::Axis2Placement;
        use crate::math::Point2;
        use crate::nurbs::knots::Side;
        use crate::surface::{plane::Plane, surface::Surface};
        use crate::topology::{face::p2 as face, vertexuse};
        let (k, mut b, v) = box_corner_off(0.0, tolerance);
        let normal_of = |b: &Brep, f| {
            let s = face::surface(b, f).unwrap().unwrap();
            s.evaluate_normal(&k, Point2::new(0.0, 0.0), Side::Left, Side::Left)
                .unwrap()
        };
        let faces = vertex::faces(&b, v).unwrap();
        let along = |b: &Brep, axis: Vec3| {
            faces
                .iter()
                .copied()
                .find(|&f| normal_of(b, f).dot(axis).abs() > 0.5)
                .unwrap()
        };
        let (fx, fz) = (along(&b, Vec3::X), along(&b, Vec3::Z));
        // u along z and v along y: the normal is z x y = -x, the x = 0 face's, and a point
        // above the corner (0, 0, e) is at u = e, as it was at x = e on the replaced plane
        assert!(normal_of(&b, fx).distance(-Vec3::X) < 1e-12);
        let frame = Axis2Placement::new(Vec3::new(-g, 0.0, 0.0), Vec3::Z, Vec3::Y);
        b.face_mut(fz).unwrap().surface =
            Some(Surface::from(Plane::create_canonical(&frame).unwrap()));
        b.vertex_mut(v).unwrap().point = Vec3::new(0.0, 0.0, e);
        for vu in vertex::vertexuses(&b, v).unwrap() {
            vertexuse::init_vertex_face_gap(&mut b, vu).unwrap();
        }
        (k, b, v)
    }

    fn xsect_of(k: &Kernel, b: &Brep) -> f64 {
        vertex::corner::xsect_tol_3d_of_brep(k, b)
    }

    #[test]
    fn issue_3090_parallel_faces_a_corner_inside_the_bound_and_the_residual_is_moved_to() {
        let (k, b, _) = box_corner_off(0.0, 1.0);
        let g = 1.5 * xsect_of(&k, &b);
        // the midpoint of the faces: moves g / 2, leaves g / 2 (< XSectTol3d) to each face
        let (k, mut b, v) = parallel_corner(g, 0.0, 1.0e-3);
        let xsect = xsect_of(&k, &b);
        assert!(
            vertex::corner::has_parallel_faces(&k, &mut b, v, None)
                .unwrap()
                .parallel
        );
        let at = face_corner_to_move_to(&k, &mut b, v, xsect)
            .unwrap()
            .unwrap();
        assert!(at.distance(Vec3::new(-g / 2.0, 0.0, 0.0)) < 1e-12, "{at:?}");
    }

    #[test]
    fn issue_3090_parallel_faces_a_corner_past_half_the_tolerance_is_left() {
        let (k, b, _) = box_corner_off(0.0, 1.0);
        let xsect = xsect_of(&k, &b);
        let g = 1.5 * xsect;
        // tolerance 1.2 xsect: past XSectTol3d, but the move g / 2 = 0.75 xsect is past half of it
        // (the residual 0.75 xsect passes, so it is the bound that refuses)
        let (k, mut b, v) = parallel_corner(g, 0.0, 1.2 * xsect);
        assert!(
            vertex::corner::has_parallel_faces(&k, &mut b, v, None)
                .unwrap()
                .parallel
        );
        assert_eq!(face_corner_to_move_to(&k, &mut b, v, xsect).unwrap(), None);
    }

    #[test]
    fn issue_3090_parallel_faces_a_residual_past_the_intersection_tolerance_is_left() {
        let (k, b, _) = box_corner_off(0.0, 1.0);
        let xsect = xsect_of(&k, &b);
        // faces 3 xsect apart: the midpoint is 1.5 xsect from each, well inside half of 1e-3
        let (k, mut b, v) = parallel_corner(3.0 * xsect, 0.0, 1.0e-3);
        assert!(
            vertex::corner::has_parallel_faces(&k, &mut b, v, None)
                .unwrap()
                .parallel
        );
        assert_eq!(face_corner_to_move_to(&k, &mut b, v, xsect).unwrap(), None);
    }

    #[test]
    fn issue_3090_a_corner_far_from_the_end_of_an_incident_edge_is_left() {
        let (k, b, _) = box_corner_off(0.0, 1.0);
        let xsect = xsect_of(&k, &b);
        let g = 1.5 * xsect;
        // the vertex stands e along the faces from where its edge curves end; the corner is
        // g / 2 from it, inside half of 1e-3, and both face gaps pass, so only the edge gap
        // (about e from the y and x edges) decides: 4e-4 is inside half the tolerance, 6e-4 past it
        let (k, mut b, v) = parallel_corner(g, 4.0e-4, 1.0e-3);
        assert!(face_corner_to_move_to(&k, &mut b, v, xsect)
            .unwrap()
            .is_some());
        let (k, mut b, v) = parallel_corner(g, 6.0e-4, 1.0e-3);
        assert_eq!(face_corner_to_move_to(&k, &mut b, v, xsect).unwrap(), None);
    }
    #[test]
    fn cancellation_status_ignore_failure_preserves_control_errors() {
        for error in [
            SolidError::cancelled("cancelled-callee"),
            SolidError::unported("callee", "unit"),
            SolidError::FaceTrimsUnavailable {
                operation: "face-classification",
                entity: EntityRef::Face(FaceId::from_index(0)),
            },
        ] {
            assert_eq!(ignore_failure::<()>(Err(error.clone())), Err(error));
        }
    }

    #[test]
    fn cancellation_status_survives_ignored_merge_failure() {
        let cancelled = SolidError::cancelled("boolean-region-classification");
        assert_eq!(ignore_failure::<()>(Err(cancelled.clone())), Err(cancelled));
        assert_eq!(ignore_failure(Ok(7)), Ok(Some(7)));
        assert_eq!(
            ignore_failure::<()>(Err(SolidError::sm_err("ordinary-classification-failure"))),
            Ok(None)
        );
        let unported = SolidError::unported("callee", "unit");
        assert_eq!(ignore_failure::<()>(Err(unported.clone())), Err(unported));
    }

    #[test]
    fn audit_483_boxes_fail_before_temporary_translation() {
        let mut k = Kernel::default();
        let mut bad =
            crate::primitive::api_primitives::create_box(&mut k, Vec3::ZERO, 1.0, 1.0, 1.0)
                .unwrap();
        let edge = bad.edges().ids().next().unwrap();
        bad.edge_mut(edge).unwrap().curve = Some(crate::curve::curve::Curve::from(
            crate::nurbs::b_spline_curve::BSplineCurve::default(),
        ));
        let mut good = Brep::new();
        good.set_locked_bounding_box(Some(crate::geom::extent3d::Extent3d::from_point(
            Vec3::new(2000.0, 0.0, 0.0),
        )));
        let expected =
            qbrep::calculate_bounding_box(&k, &bad, BoundingBoxOptions::default()).unwrap_err();
        for (first, second) in [(&bad, &good), (&good, &bad)] {
            assert_eq!(
                temporary_brep_transform(&k, &k, first, second).unwrap_err(),
                expected
            );
        }
    }

    #[test]
    fn temporary_translation_reports_restore_failure() {
        let token = TemporaryBrepTransform {
            inverse: Some(Axis2Placement::IDENTITY),
        };
        let error = SolidError::sm_err("failed-inverse-transform");
        let mut restored = Vec::new();
        let result = token.restore(
            Some(&mut Brep::new()),
            Some(&mut Brep::new()),
            |_, is_other, _, _, _| {
                restored.push(is_other);
                if is_other {
                    Ok(())
                } else {
                    Err(error.clone())
                }
            },
        );
        assert_eq!(restored, [false, true]);
        assert_eq!(result, Err(error));
    }

    #[test]
    fn checked_temporary_translation_stops_on_failure_and_undoes_the_first_operand() {
        for failed_operand in [false, true] {
            let k = Kernel::default();
            let mut a = Brep::new();
            let mut b = Brep::new();
            let vertex = a
                .add_vertex_record(crate::topology::Vertex {
                    point: Vec3::new(2001.0, 2.0, 3.0),
                    ..crate::topology::Vertex::default()
                })
                .unwrap();
            let original = a.vertex(vertex).unwrap().point;
            // The locked boxes isolate the scope from the topology walk.
            let bounds =
                crate::geom::extent3d::Extent3d::from_bounds(2000.0, 0.0, 0.0, 2010.0, 10.0, 10.0);
            a.set_locked_bounding_box(Some(bounds));
            b.set_locked_bounding_box(Some(bounds));
            let shift = temporary_brep_transform(&k, &k, &a, &b).unwrap();
            let error = SolidError::Upstream {
                operation: "failed-forward-transform",
                code: 1027,
                entity: None,
            };
            let mut calls = Vec::new();
            let result = shift.apply(&mut a, &mut b, |brep, is_other, xfm, scale, scale_tol| {
                assert_eq!(scale, None);
                assert!(scale_tol);
                calls.push(is_other);
                if is_other == failed_operand {
                    return Err(error.clone());
                }
                if !is_other {
                    let old = brep.vertex(vertex)?.point;
                    brep.vertex_mut(vertex)?.point = xfm.transform_point(old);
                }
                Ok(())
            });
            assert_eq!(result.unwrap_err(), error);
            assert_eq!(
                calls,
                if failed_operand {
                    vec![false, true, false]
                } else {
                    vec![false]
                }
            );
            assert_eq!(a.vertex(vertex).unwrap().point, original);
        }
    }

    #[test]
    fn checked_temporary_translation_reports_a_failed_undo() {
        let shift = TemporaryBrepShift {
            shift: Some(Vec3::X),
        };
        let mut calls = 0;
        let error = SolidError::sm_err("failed-undo");
        let result = shift.apply(&mut Brep::new(), &mut Brep::new(), |_, _, _, _, _| {
            calls += 1;
            match calls {
                1 => Ok(()),
                2 => Err(SolidError::sm_err("failed-other-translation")),
                _ => Err(error.clone()),
            }
        });
        assert_eq!(calls, 3);
        assert_eq!(result.unwrap_err(), error);
    }

    #[test]
    fn checked_temporary_cleanup_attempts_every_survivor_and_returns_the_first_error() {
        for deleted in [(false, false), (false, true), (true, false), (true, true)] {
            for body_result in [Ok(7), Err(SolidError::sm_err("failed-boolean"))] {
                let token = TemporaryBrepTransform {
                    inverse: Some(Axis2Placement::IDENTITY),
                };
                let mut a = Some(Brep::new());
                let mut b = Some(Brep::new());
                let mut restored = Vec::new();
                let first_error = SolidError::sm_err("primary-inverse");
                let second_error = SolidError::sm_err("other-inverse");
                let result = token.run(
                    &mut a,
                    &mut b,
                    &mut (),
                    |(), a, b| {
                        if deleted.0 {
                            *a = None;
                        }
                        if deleted.1 {
                            *b = None;
                        }
                        body_result.clone()
                    },
                    |(), _, is_other, _, _, _| {
                        restored.push(is_other);
                        Err(if is_other {
                            second_error.clone()
                        } else {
                            first_error.clone()
                        })
                    },
                );
                let expected: Vec<_> =
                    [(!deleted.0).then_some(false), (!deleted.1).then_some(true)]
                        .into_iter()
                        .flatten()
                        .collect();
                assert_eq!(restored, expected);
                assert_eq!(
                    result,
                    if !deleted.0 {
                        Err(first_error)
                    } else if !deleted.1 {
                        Err(second_error)
                    } else {
                        body_result
                    }
                );
            }
        }
    }

    #[test]
    fn checked_temporary_translation_round_trips_real_boxes() {
        use crate::primitive::api_primitives::create_box;
        use crate::topology::brep::p5::transform;

        let mut k = Kernel::default();
        let mut a = create_box(&mut k, Vec3::new(4000.0, 2000.0, 1000.0), 10.0, 8.0, 6.0).unwrap();
        let mut b = create_box(&mut k, Vec3::new(4004.0, 2002.0, 1000.0), 10.0, 8.0, 6.0).unwrap();
        let points = |brep: &Brep| {
            brep.vertices()
                .iter()
                .map(|(_, v)| v.point)
                .collect::<Vec<_>>()
        };
        let original_a = points(&a);
        let original_b = points(&b);
        let box_of = |k: &Kernel, b: &Brep| {
            qbrep::calculate_bounding_box(k, b, BoundingBoxOptions::default()).unwrap()
        };
        let bounds_a = box_of(&k, &a);
        let bounds_b = box_of(&k, &b);
        let token = temporary_brep_transform(&k, &k, &a, &b)
            .unwrap()
            .apply(&mut a, &mut b, |b, _, xfm, scale, scale_tol| {
                transform(&mut k, b, xfm, scale, scale_tol)
            })
            .unwrap();
        assert!(box_of(&k, &a).union(&box_of(&k, &b)).mid().length_squared() < 1.0);
        token
            .restore(Some(&mut a), Some(&mut b), |b, _, xfm, scale, scale_tol| {
                transform(&mut k, b, xfm, scale, scale_tol)
            })
            .unwrap();
        assert_eq!(points(&a), original_a);
        assert_eq!(points(&b), original_b);
        assert_eq!(box_of(&k, &a), bounds_a);
        assert_eq!(box_of(&k, &b), bounds_b);
    }

    #[test]
    fn temporary_translation_restores_survivors_after_every_result_exit() {
        for deletes in [(false, false), (true, false), (false, true), (true, true)] {
            for result in [Ok(true), Ok(false), Err(SolidError::sm_err("scope-test"))] {
                let mut inverse = Axis2Placement::IDENTITY;
                inverse.translate(Vec3::new(2001.0, -3002.0, 4003.0));
                let token = TemporaryBrepTransform {
                    inverse: Some(inverse),
                };
                let mut a = Brep::new();
                let va = a
                    .add_vertex_record(crate::topology::Vertex {
                        point: Vec3::X,
                        ..crate::topology::Vertex::default()
                    })
                    .unwrap();
                let mut b = Brep::new();
                let vb = b
                    .add_vertex_record(crate::topology::Vertex {
                        point: Vec3::Y,
                        ..crate::topology::Vertex::default()
                    })
                    .unwrap();
                let mut primary = Some(a);
                let mut other = Some(b);
                let expected = result.clone();
                let mut restored = Vec::new();
                let actual = token.run(
                    &mut primary,
                    &mut other,
                    &mut Vec::new(),
                    |environment, a, b| {
                        environment.push("body");
                        // Represents inner editing-scope cleanup, before inverse.
                        a.as_mut().unwrap().set_editing_enabled(false);
                        b.as_mut().unwrap().set_editing_enabled(false);
                        if deletes.0 {
                            *a = None;
                        }
                        if deletes.1 {
                            *b = None;
                        }
                        result
                    },
                    |environment, brep, is_other, xfm, scale, scale_tol| {
                        assert_eq!(environment.first(), Some(&"body"));
                        assert_eq!(
                            is_other,
                            brep.vertex(brep.vertices().ids().next().unwrap())
                                .unwrap()
                                .point
                                == Vec3::Y
                        );
                        assert!(!brep.editing_enabled());
                        assert_eq!(scale, None);
                        assert!(scale_tol);
                        let id = brep.vertices().ids().next().unwrap();
                        let old = brep.vertex(id).unwrap().point;
                        restored.push(old);
                        brep.vertex_mut(id).unwrap().point = xfm.transform_point(old);
                        Ok(())
                    },
                );
                assert_eq!(actual, expected);
                let expected_order: Vec<_> = [
                    (!deletes.0).then_some(Vec3::X),
                    (!deletes.1).then_some(Vec3::Y),
                ]
                .into_iter()
                .flatten()
                .collect();
                assert_eq!(restored, expected_order);
                if let Some(a) = primary {
                    assert_eq!(
                        a.vertex(va).unwrap().point,
                        inverse.transform_point(Vec3::X)
                    );
                }
                if let Some(b) = other {
                    assert_eq!(
                        b.vertex(vb).unwrap().point,
                        inverse.transform_point(Vec3::Y)
                    );
                }
            }
        }
        TemporaryBrepTransform { inverse: None }
            .run(
                &mut Some(Brep::new()),
                &mut Some(Brep::new()),
                &mut (),
                |(), _, _| Ok(()),
                |(), _, _, _, _, _| panic!("identity scope must not transform"),
            )
            .unwrap();
    }

    #[test]
    fn unmatched_stale_intersections_are_skipped_before_dereferencing() {
        let mut b = Brep::new();
        let r = CleanupRelations {
            edges: vec![EdgeId::from_index(u32::MAX)],
            vertices: vec![VertexId::from_index(u32::MAX)],
            ..CleanupRelations::default()
        };
        // the stale ids are skipped and a B-rep without regions has no shells to count
        boolean_post_process(&mut Kernel::default(), &mut b, &r, false).unwrap();
    }

    #[test]
    fn one_region_fast_path_does_not_inspect_other_faceuse() {
        let mut b = Brep::new();
        let r = b
            .add_region_record(crate::topology::Region {
                in_brep: true,
                ..crate::topology::Region::default()
            })
            .unwrap();
        assert_eq!(
            find_brep_region_of_other_face(
                &Kernel::default(),
                &mut b,
                &mut Brep::new(),
                FaceuseId::from_index(u32::MAX),
                &BTreeMap::new()
            )
            .unwrap(),
            Some(r)
        );
    }

    #[test]
    fn region_lookup_intersects_mated_edge_regions_and_respects_void_side() {
        use crate::topology::{Edgeuse, EdgeuseOwner, Faceuse, Loopuse, LoopuseStart, Region};

        let mut b = Brep::new();
        let r_solid = b
            .add_region_record(Region {
                in_brep: true,
                ..Region::default()
            })
            .unwrap();
        b.region_mut(r_solid).unwrap().set_is_void(0);
        let r_void = b
            .add_region_record(Region {
                in_brep: true,
                ..Region::default()
            })
            .unwrap();
        b.region_mut(r_void).unwrap().set_is_void(1);
        let s_solid = b.add_shell().unwrap();
        b.shell_mut(s_solid).unwrap().region = Some(r_solid);
        let s_void = b.add_shell().unwrap();
        b.shell_mut(s_void).unwrap().region = Some(r_void);

        let v0 = b.add_vertex(Vec3::ZERO).unwrap();
        let v1 = b.add_vertex(Vec3::X).unwrap();
        // e1 borders both r_solid and r_void; e2 borders only r_void.
        let e1 = b.add_edge(v0, v1).unwrap();
        for s in [s_solid, s_void] {
            let eu_id = b
                .add_edgeuse_record(Edgeuse {
                    edge: Some(e1),
                    owner: EdgeuseOwner::Shell(Some(s)),
                    ..Edgeuse::default()
                })
                .unwrap();
            b.edge_mut(e1).unwrap().edgeuses.push(eu_id);
        }
        let e2 = b.add_edge(v1, v0).unwrap();
        let eu_void = b
            .add_edgeuse_record(Edgeuse {
                edge: Some(e2),
                owner: EdgeuseOwner::Shell(Some(s_void)),
                ..Edgeuse::default()
            })
            .unwrap();
        b.edge_mut(e2).unwrap().edgeuses.push(eu_void);

        let make_other_face = |two_edges: bool| {
            let mut other = Brep::new();
            let os = other.add_shell().unwrap();
            let of = other.add_face(os).unwrap();
            let ofu = other
                .add_faceuse_record(Faceuse {
                    face: Some(of),
                    shell: Some(os),
                    ..Faceuse::default()
                })
                .unwrap();
            let olu = other
                .add_loopuse_record(Loopuse {
                    faceuse: Some(ofu),
                    ..Loopuse::default()
                })
                .unwrap();
            other.faceuse_mut(ofu).unwrap().loopuses.push(olu);
            let ov0 = other.add_vertex(Vec3::ZERO).unwrap();
            let ov1 = other.add_vertex(Vec3::X).unwrap();
            let oe1 = other.add_edge(ov0, ov1).unwrap();
            let oeu1 = other
                .add_edgeuse_record(Edgeuse {
                    edge: Some(oe1),
                    owner: EdgeuseOwner::Loopuse(Some(olu)),
                    ..Edgeuse::default()
                })
                .unwrap();
            other.edge_mut(oe1).unwrap().edgeuses.push(oeu1);
            let oe2 = if two_edges {
                let oe2 = other.add_edge(ov1, ov0).unwrap();
                let oeu2 = other
                    .add_edgeuse_record(Edgeuse {
                        edge: Some(oe2),
                        owner: EdgeuseOwner::Loopuse(Some(olu)),
                        ccw: Some(oeu1),
                        cw: Some(oeu1),
                        ..Edgeuse::default()
                    })
                    .unwrap();
                other.edge_mut(oe2).unwrap().edgeuses.push(oeu2);
                other.edgeuse_mut(oeu1).unwrap().ccw = Some(oeu2);
                other.edgeuse_mut(oeu1).unwrap().cw = Some(oeu2);
                Some(oe2)
            } else {
                other.edgeuse_mut(oeu1).unwrap().ccw = Some(oeu1);
                other.edgeuse_mut(oeu1).unwrap().cw = Some(oeu1);
                None
            };
            other.loopuse_mut(olu).unwrap().start = LoopuseStart::Edgeuse(Some(oeu1));
            (other, ofu, oe1, oe2)
        };

        // 1. Two mated edges: intersection of bordered regions uniquely selects r_void.
        let (mut other_two, ofu_two, oe1, oe2) = make_other_face(true);
        let mut mates = BTreeMap::new();
        mates.insert(oe1, e1);
        mates.insert(oe2.unwrap(), e2);
        assert_eq!(
            find_brep_region_of_other_face_with_void(
                &Kernel::default(),
                &mut b,
                &mut other_two,
                ofu_two,
                &mates,
                None,
            )
            .unwrap(),
            Some(r_void)
        );

        // 2. Single mated edge bordering both r_solid and r_void: required_void selects side.
        let (mut other_one, ofu_one, oe_single, _) = make_other_face(false);
        let mut mates_one = BTreeMap::new();
        mates_one.insert(oe_single, e1);
        assert_eq!(
            find_brep_region_of_other_face_with_void(
                &Kernel::default(),
                &mut b,
                &mut other_one,
                ofu_one,
                &mates_one,
                Some(true),
            )
            .unwrap(),
            Some(r_void)
        );
        assert_eq!(
            find_brep_region_of_other_face_with_void(
                &Kernel::default(),
                &mut b,
                &mut other_one,
                ofu_one,
                &mates_one,
                Some(false),
            )
            .unwrap(),
            Some(r_solid)
        );
        // 3. `region_cannot_take_face` stays unconstrained by void/solid parity: a region
        //    shared by every mated edge can still hold the face (e.g. a void-space partition
        //    face), and only geometric confirmation in `recheck_wrong_void_region` switches it.
        let mut rel = Relations::default();
        rel.edges.record(e1, oe_single).unwrap();
        assert!(!region_cannot_take_face(&b, &other_one, ofu_one, &rel, r_void).unwrap());
        assert!(!region_cannot_take_face(&b, &other_one, ofu_one, &rel, r_solid).unwrap());
    }

    #[test]
    fn void_regions_remove_propagating_attributes_and_merge_bookkeeping() {
        let mut attrs = AttributeStore::new();
        let r = ObjectRef {
            key: ObjectKey(1),
            type_code: 16012,
        };
        let long = attrs
            .insert(crate::geom::attribute::Attribute::long(
                555,
                29,
                crate::geom::attribute::Behavior::Copy,
            ))
            .unwrap();
        let color = attrs
            .insert(crate::geom::attribute::Attribute::color(
                ids::COLOR,
                Vec3::X,
                crate::geom::attribute::Behavior::StandaloneCopy,
            ))
            .unwrap();
        let merge = attrs
            .insert(crate::geom::attribute::Attribute::merge_region(
                r.key,
                0,
                ObjectKey(2),
                1,
            ))
            .unwrap();
        for h in [long, color, merge] {
            attrs.add_attribute(r.key, h).unwrap();
        }
        propagate_other_src_region_attribs(
            &[RegionPropagation {
                region: r,
                is_void: true,
                source_lists: [r, r],
            }],
            &mut attrs,
            None,
            BooleanOperation::Union,
            None,
        )
        .unwrap();
        assert_eq!(attrs.attributes(r.key), vec![long]);
        assert!(attrs.is_live(color));
        assert!(!attrs.is_live(merge));
    }

    #[test]
    fn defaults_match_upstream() {
        let o = MergeOptions::default();
        assert!(!o.cookie_cutter);
        assert!(!o.imprinting);
        assert!(o.boolean_post_process);
        assert!(!o.imprint_and_classify_faces);
        assert!(!o.keep_other_brep);
        assert_eq!(
            MergeOptions::new(true, false, false, true, true),
            MergeOptions {
                cookie_cutter: true,
                imprinting: false,
                boolean_post_process: false,
                imprint_and_classify_faces: true,
                keep_other_brep: true,
            }
        );
    }

    /// #30925: cutting a torus whose top circle touches a cylinder's top line at (5, 10, 12.5)
    /// produces short near-tangent mated edges along the grazing neck alongside long transverse
    /// mated edges. Checking clear-angle (`find_radial_sector_at_edge`) mated edges before
    /// stepping off near-tangent edges keeps both cut pieces in the solid region rather than
    /// placing one torus cut face in the infinite region and inverting that piece.
    #[test]
    fn find_brep_region_prefers_clear_angle_mated_edge_over_tangent_neck() {
        use crate::boolean::api_brep::boolean;
        use crate::geom::axis2_placement::Axis2Placement;
        use crate::math::{det, Point3, Vec3};
        use crate::primitive::api_primitives::{create_cylinder_on, create_torus};
        use crate::topology::brep::p1::regions;
        use crate::topology::brep::p9::find_infinite_region;

        for seam in [0.6131_f64, 0.0_f64] {
            let mut k = Kernel::default();
            let x_dir = Vec3::new(-det::cos(seam), 0.0, det::sin(seam));
            let y_dir = Vec3::Y.cross(x_dir);
            let mut frame = Axis2Placement::IDENTITY;
            frame
                .set_canonical(Point3::new(5.0, 0.0, 10.0), x_dir, y_dir)
                .unwrap();
            let cyl = create_cylinder_on(&mut k, &frame, 2.5, 27.5).unwrap();
            let torus = create_torus(&mut k, Point3::new(15.0, 10.0, 7.5), 10.0, 5.0).unwrap();
            let mut cut = boolean(&mut k, cyl, torus, BooleanOperation::Difference)
                .unwrap()
                .result;
            let inf = cut.infinite_region().unwrap();
            let query = BrepQuery::of_brep(&cut);
            let found = find_infinite_region(&mut k, &mut cut, &query, None, None).unwrap();
            assert_eq!(found, Some(inf), "seam={seam}: wrong infinite region");
            let regs = regions(&cut, None).unwrap();
            let solids = regs
                .iter()
                .filter(|&&r| cut.region(r).unwrap().is_void() == 0)
                .count();
            assert_eq!(solids, 2, "seam={seam}: expected two solid pieces");
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
