
    use super::*;
    use crate::geom::extent2d::Extent2d;
    use crate::math::det;
    use crate::nurbs::b_spline_curve::BSplineCurve;
    use crate::nurbs::b_spline_surface::BSplineSurface;
    use crate::nurbs::crv_basic::Curve as NlCurve;
    use crate::nurbs::math::CPoint;
    use crate::nurbs::srf_basic::Surface as NlSurface;

    /// [`normals_cross`]: at right angles, and 2° apart either way round (2° and 178°), they
    /// cross past 1° (cos 1° = 0.99984769515639); the same or opposite normals, and 0.5° apart,
    /// do not.
    /// [`face_reach_box_least_side`]: each face of the 1 × 2 × 3 block is flat across its plane,
    /// so its least side is the tolerance its reach box is grown by, far under the block's
    /// sides.
    #[test]
    fn normals_cross_past_the_angle_and_a_face_box_s_least_side_is_its_thinnest() {
        let cos = 0.999_847_695_156_391;
        let (x, z) = (Vec3::new(1.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 1.0));
        // (sin, 0, cos) of 2°, 178° and 0.5° from +Z.
        let two = Vec3::new(0.034_899_496_702_500_97, 0.0, 0.999_390_827_019_095_8);
        let back = Vec3::new(0.034_899_496_702_500_97, 0.0, -0.999_390_827_019_095_8);
        let half = Vec3::new(0.008_726_535_498_373_935, 0.0, 0.999_961_923_064_171_3);
        assert!(normals_cross(x, z, cos));
        assert!(normals_cross(z, two, cos));
        assert!(normals_cross(z, back, cos));
        assert!(!normals_cross(z, z, cos));
        assert!(!normals_cross(z, Vec3::new(0.0, 0.0, -1.0), cos));
        assert!(!normals_cross(z, half, cos));
        let mut k = Kernel::default();
        let b = crate::primitive::api_primitives::create_box(&mut k, Point3::ZERO, 1.0, 2.0, 3.0)
            .unwrap();
        for f in get_faces(&b).unwrap() {
            let least = face_reach_box_least_side(&k, &b, f).unwrap();
            assert!((0.0..0.01).contains(&least), "face {f:?}: {least}");
        }
    }

    /// Opposite faces of a 1 × 2 × 3 block are 3 apart. Adjacent faces meet on their
    /// shared boundary; reversing the selected sets preserves the distance and ownership.
    #[test]
    fn closest_between_faces_respects_selected_faces_and_their_boundaries() {
        let mut k = Kernel::default();
        let mut b =
            crate::primitive::api_primitives::create_box(&mut k, Point3::ZERO, 1.0, 2.0, 3.0)
                .unwrap();
        let faces = get_faces(&b).unwrap();
        let at_z = |z: f64| {
            *faces
                .iter()
                .find(|&&f| {
                    let box_ = face_bounding_box(&k, &b, f, true).unwrap();
                    (box_.min().z - z).abs() <= 1e-9 && (box_.max().z - z).abs() <= 1e-9
                })
                .unwrap()
        };
        let (bottom, top) = (at_z(0.0), at_z(3.0));
        let side = *faces.iter().find(|&&f| f != bottom && f != top).unwrap();
        let id = BrepId::from_index(0);
        for (first, second, distance) in [(bottom, top, 3.0), (top, bottom, 3.0), (top, side, 0.0)]
        {
            let c = closest_between_faces(&mut k, &mut b, id, &[first], &[second]).unwrap();
            assert!((c.distance - distance).abs() <= 1e-9, "{c:?}");
            assert!(
                (c.on_probe.distance(c.on_members) - distance).abs() <= 1e-9,
                "{c:?}"
            );
            for (f, p) in [(first, c.on_probe), (second, c.on_members)] {
                let near =
                    closest_to_members(&mut k, &mut b, id, &[f], &[], Probe::Point(p)).unwrap();
                assert!(near.distance <= 1e-9, "{c:?}: {near:?}");
            }
        }
    }

    /// A 1 × 2 × 3 block measured from several points at once: off a face, an edge and a vertex,
    /// and from inside, each in its own place and as the one-point query answers it.
    #[test]
    fn closest_to_points_answers_each_point_as_its_own_query() {
        let mut k = Kernel::default();
        let mut b =
            crate::primitive::api_primitives::create_box(&mut k, Point3::ZERO, 1.0, 2.0, 3.0)
                .unwrap();
        let faces = get_faces(&b).unwrap();
        let id = BrepId::from_index(0);
        let cases = [
            (Point3::new(0.5, 1.0, 7.0), Point3::new(0.5, 1.0, 3.0), 4.0),
            (Point3::new(4.0, 6.0, 1.5), Point3::new(1.0, 2.0, 1.5), 5.0),
            (Point3::new(-1.0, -2.0, -2.0), Point3::ZERO, 3.0),
            (Point3::new(0.9, 1.0, 1.5), Point3::new(1.0, 1.0, 1.5), 0.1),
        ];
        let points: Vec<Point3> = cases.iter().map(|c| c.0).collect();
        let found = closest_to_points(&mut k, &mut b, id, &faces, &points).unwrap();
        assert_eq!(found.len(), cases.len());
        for ((point, foot, distance), found) in cases.into_iter().zip(found) {
            let found = found.unwrap();
            assert!((found.distance - distance).abs() <= 1e-9, "{found:?}");
            assert!(found.on_members.distance(foot) <= 1e-9, "{found:?}");
            let alone =
                closest_to_members(&mut k, &mut b, id, &faces, &[], Probe::Point(point)).unwrap();
            assert_eq!(found, alone);
        }
    }

    /// Each point is measured against its own face alone, all in one call; a stop is the call's
    /// error, never one pair's.
    #[test]
    fn closest_on_faces_measures_each_point_against_its_own_face() {
        use crate::kernel::CancelToken;
        let mut k = Kernel::default();
        let mut b =
            crate::primitive::api_primitives::create_box(&mut k, Point3::ZERO, 1.0, 2.0, 3.0)
                .unwrap();
        let faces = get_faces(&b).unwrap();
        let id = BrepId::from_index(0);
        // From (4, 6, 7) the six faces of the 1 x 2 x 3 box are nearest at the corner (1, 2, 3)
        // or, on the three faces through the origin, at the corner of that face nearest it.
        let far = Point3::new(4.0, 6.0, 7.0);
        let pairs: Vec<_> = faces.iter().map(|f| (*f, far)).collect();
        let count = CancelToken::after_polls(u64::MAX);
        k.set_cancel_token(count.clone());
        let found = closest_on_faces(&mut k, &mut b, id, &pairs).unwrap();
        let polls = count.polls().unwrap();
        assert_eq!(found.len(), 6);
        let mut squared: Vec<f64> = Vec::new();
        for (face, found) in faces.iter().zip(found) {
            let found = found.unwrap();
            let alone =
                closest_to_members(&mut k, &mut b, id, &[*face], &[], Probe::Point(far)).unwrap();
            assert_eq!(found, alone);
            squared.push(found.distance * found.distance);
        }
        // 9 + 16 + 16 at the corner; the far faces add 4^2 - 3^2, 6^2 - 4^2 and 7^2 - 4^2.
        squared.sort_by(f64::total_cmp);
        for (got, want) in squared.iter().zip([41.0, 41.0, 41.0, 48.0, 61.0, 74.0]) {
            assert!((got - want).abs() <= 1e-8, "{squared:?}");
        }
        // A stop is the call's error, never one pair's.
        for n in 1..=polls {
            k.set_cancel_token(CancelToken::after_polls(n));
            match closest_on_faces(&mut k, &mut b, id, &pairs) {
                Err(e) => assert!(e.is_cancelled(), "poll {n}: {e}"),
                Ok(found) => assert!(found.iter().all(Result::is_ok), "poll {n}: {found:?}"),
            }
        }
    }

    /// A stop that comes while a point is solved ends the call with the stop: it is never one
    /// point's error beside measured points, at whichever of the call's polls it comes.
    #[test]
    fn closest_to_points_stopped_at_a_point_is_the_calls_error() {
        use crate::kernel::CancelToken;
        let mut k = Kernel::default();
        let mut b =
            crate::primitive::api_primitives::create_box(&mut k, Point3::ZERO, 1.0, 2.0, 3.0)
                .unwrap();
        let faces = get_faces(&b).unwrap();
        let id = BrepId::from_index(0);
        let points = [
            Point3::new(0.5, 1.0, 7.0),
            Point3::new(4.0, 6.0, 1.5),
            Point3::new(-1.0, -2.0, -2.0),
        ];
        // (a token that only counts: how often the whole call polls)
        let count = CancelToken::after_polls(u64::MAX);
        k.set_cancel_token(count.clone());
        let whole = closest_to_points(&mut k, &mut b, id, &faces, &points).unwrap();
        assert!(whole.iter().all(Result::is_ok), "{whole:?}");
        let polls = count.polls().unwrap();
        assert!(polls >= 3, "{polls}");
        let mut stopped = 0;
        for n in 1..=polls {
            k.set_cancel_token(CancelToken::after_polls(n));
            match closest_to_points(&mut k, &mut b, id, &faces, &points) {
                Err(e) => {
                    assert!(e.is_cancelled(), "poll {n}: {e}");
                    stopped += 1;
                }
                // (a poll that only skips optional work stops nothing: every point is measured)
                Ok(found) => assert!(found.iter().all(Result::is_ok), "poll {n}: {found:?}"),
            }
        }
        assert!(stopped >= 3, "{stopped} of {polls}");
    }

    /// The caller's argument and body, named at their sites with the status upstream returns:
    /// a reach that is not a distance, an edge without a curve (`SM_ERR` where upstream checks
    /// it, the null pointer where it is a missing pointer) and a face without a surface.
    #[test]
    fn the_callers_argument_and_body_are_named_with_their_status() {
        use crate::error::{ErrorKind, SM_ERR, SM_ERR_NULL_POINTER};
        let named = |e: SolidError, cause: QueryFailure, status: i32| {
            assert_eq!(e.query_failure(), Some(&cause), "{e}");
            assert_eq!(e.sm_status(), Some(status), "{e}");
            assert_eq!(e.kind(), ErrorKind::InvalidInput, "{e}");
        };
        let mut k = Kernel::default();
        let mut b =
            crate::primitive::api_primitives::create_box(&mut k, Point3::ZERO, 1.0, 2.0, 3.0)
                .unwrap();
        let faces = get_faces(&b).unwrap();
        let id = BrepId::from_index(0);
        for reach in [-1.0, f64::NAN, f64::INFINITY] {
            let e =
                faces_closest_distances_within(&mut k, &mut b, id, &faces, &[], reach).unwrap_err();
            named(e, QueryFailure::InvalidReach, SM_ERR);
        }
        let edge = get_edges(&b).unwrap()[0];
        let face = faces[0];
        let (o, x) = (Point3::ZERO, Point3::new(1.0, 0.0, 0.0));
        let line = Curve::from(crate::primitive::api_curves::create_line_segment(o, x).unwrap());
        let ivl = line.natural_interval();
        b.face_mut(face).unwrap().surface = None;
        let e = edge_crossing_on_face(&k, &b, edge, face, &line, &ivl, 0.5).unwrap_err();
        named(e, QueryFailure::FaceWithoutSurface, SM_ERR_NULL_POINTER);
        b.edge_mut(edge).unwrap().curve = None;
        named(
            edge_tangent(&k, &b, edge, 0.5).unwrap_err(),
            QueryFailure::EdgeWithoutCurve,
            SM_ERR,
        );
        named(
            edge_curve_copy(&k, &b, edge).unwrap_err(),
            QueryFailure::EdgeWithoutCurve,
            SM_ERR,
        );
        named(
            edge_classify_parameter(&k, &b, edge, 0.5).unwrap_err(),
            QueryFailure::EdgeWithoutCurve,
            SM_ERR,
        );
    }

    /// Both call sites of [`faces_closest_distances_within`] read a kernel status as no answer
    /// about that one pair, and keep every other pair's answer. The status paths are not
    /// reachable from geometry these tests can build, so the step is made to fail
    /// ([`forced`]). With `?` at either call site the pass would fail instead, and a revolve
    /// or sweep that used to finish would fail with it.
    #[test]
    fn a_forced_status_loses_only_its_own_pair_and_a_cancellation_fails_the_pass() {
        let mut k = Kernel::default();
        let mut b =
            crate::primitive::api_primitives::create_box(&mut k, Point3::ZERO, 1.0, 2.0, 3.0)
                .unwrap();
        let faces = get_faces(&b).unwrap();
        let points = [
            Point3::new(0.5, 1.0, 5.0),
            Point3::new(0.5, 1.0, -2.0),
            Point3::new(4.0, 1.0, 1.5),
        ];
        let id = BrepId::from_index(0);
        // every pair answers: the reach is past the box, so nothing is skipped
        let base =
            faces_closest_distances_within(&mut k, &mut b, id, &faces, &points, 1e3).unwrap();
        assert_eq!(base.len(), faces.len());
        assert!(
            base.iter().flatten().all(Option::is_some),
            "the box should answer every pair: {base:?}"
        );

        // a status from the solve costs that pair alone
        for (fi, pi) in [(0, 0), (2, 1), (faces.len() - 1, points.len() - 1)] {
            let _clear = forced::solve(fi, pi, SolidError::sm_err("forced"));
            let got = faces_closest_distances_within(&mut k, &mut b, id, &faces, &points, 1e3)
                .expect("a status is no failure of the pass");
            for (f, row) in got.iter().enumerate() {
                for (j, d) in row.iter().enumerate() {
                    if (f, j) == (fi, pi) {
                        assert_eq!(*d, None, "pair ({f}, {j}) should lose its answer");
                    } else {
                        assert_eq!(*d, base[f][j], "pair ({f}, {j}) should be unchanged");
                    }
                }
            }
        }

        // a status from the shape costs that face's row, and no other
        let fi = 1;
        {
            let _clear = forced::shape(fi, SolidError::null_pointer("forced"));
            let got = faces_closest_distances_within(&mut k, &mut b, id, &faces, &points, 1e3)
                .expect("a status is no failure of the pass");
            assert!(
                got[fi].iter().all(Option::is_none),
                "face {fi}'s row should lose its answers: {:?}",
                got[fi]
            );
            for (f, row) in got.iter().enumerate() {
                if f != fi {
                    assert_eq!(*row, base[f], "face {f}'s row should be unchanged");
                }
            }
        }

        // a cancellation at either call site fails the pass, not read as a missing distance
        for which in ["solve", "shape"] {
            let _clear = if which == "solve" {
                forced::solve(0, 0, SolidError::cancelled("forced"))
            } else {
                forced::shape(0, SolidError::cancelled("forced"))
            };
            let e = faces_closest_distances_within(&mut k, &mut b, id, &faces, &points, 1e3)
                .expect_err("a cancellation must fail the pass");
            assert!(e.is_cancelled(), "{which}: {e:?}");
        }

        // the forced failures are cleared with their guards
        assert_eq!(
            faces_closest_distances_within(&mut k, &mut b, id, &faces, &points, 1e3).unwrap(),
            base
        );
    }

    /// Each pair of [`faces_closest_distances_within`] answers as
    /// `solidcore_ops::Body::face_distances` does: a bare kernel status is no answer about that
    /// pair (`None`), and a cancellation or an unported stage fails the call rather than passing
    /// for a missing distance. Without that rule a status aborts the whole naming pass, and a
    /// revolve or sweep that used to finish fails instead.
    #[test]
    fn a_status_is_no_answer_for_its_pair_and_a_cancellation_still_fails() {
        // success keeps its value
        assert_eq!(
            status_is_no_answer(Ok::<i32, SolidError>(7)).unwrap(),
            Some(7)
        );
        // a bare status is no answer about the pair
        for e in [
            SolidError::sm_err("op"),
            SolidError::null_pointer("op"),
            SolidError::query(OP, QueryFailure::NoClosestPoint),
        ] {
            assert!(e.is_status_answer(), "{e:?} should be a status answer");
            assert_eq!(status_is_no_answer::<i32>(Err(e)).unwrap(), None);
        }
        // a cancellation, an unported stage and a status caused by one of them all fail the call
        for e in [
            SolidError::cancelled("op"),
            SolidError::unported("SmApiX", "query"),
            match SolidError::query(OP, QueryFailure::NoClosestPoint) {
                SolidError::Failed(f) => {
                    (*f).caused_by(SolidError::cancelled("inner")).into_error()
                }
                e => e,
            },
        ] {
            assert!(
                status_is_no_answer::<i32>(Err(e.clone())).is_err(),
                "{e:?} must fail the call, not answer None"
            );
        }
    }

    /// A B-rep without edges or faces is an `SM_ERR` that says so.
    #[test]
    fn an_empty_brep_lists_are_typed_failures() {
        use crate::error::query::QueryFailure;
        let b = Brep::new();
        for (e, cause) in [
            (get_edges(&b).unwrap_err(), QueryFailure::BrepWithoutEdges),
            (get_faces(&b).unwrap_err(), QueryFailure::BrepWithoutFaces),
        ] {
            assert_eq!(e.upstream_status(), Some(crate::error::SM_ERR), "{e:?}");
            assert_eq!(e.operation(), OP);
            assert_eq!(e.query_failure(), Some(&cause));
        }
    }

    /// The true distance is in `[value - bound, value + bound]` and the value is
    /// `Vec3::distance`'s, bit for bit.
    fn encloses(d: Distance, a: Point3, b: Point3, exact: f64) {
        assert_eq!(d.value.to_bits(), a.distance(b).to_bits());
        assert!(d.bound >= 0.0 && d.bound.is_finite(), "{d:?}");
        assert!((d.value - exact).abs() <= d.bound, "{d:?} vs {exact}");
    }

    #[test]
    fn point_distance_closed_forms_and_their_bounds() {
        // 3-4-12-13: every step exact, the bound only the interval's widening
        let (a, b) = (Point3::new(1.0, 2.0, 3.0), Point3::new(4.0, 6.0, 15.0));
        let d = point_distance(a, b).unwrap();
        encloses(d, a, b, 13.0);
        // a few ulps of 13 (the interval's outward widening at each of its 9 steps)
        assert!(d.bound <= 16.0 * f64::EPSILON * 13.0, "{d:?}");
        assert_eq!(point_distance(b, a).unwrap(), d);
        // sqrt 2 is not a double: the bound covers its rounding (about 1e-16)
        let (a, b) = (Point3::ZERO, Point3::new(1.0, 1.0, 0.0));
        let d = point_distance(a, b).unwrap();
        let sqrt2_error = 9.667e-17; // 1.4142135623730950488... - fl(sqrt 2)
        assert!(
            d.bound >= sqrt2_error && d.bound <= 16.0 * f64::EPSILON * d.value,
            "{d:?}"
        );
        // equal points: zero, and a bound at the underflow floor
        let d = point_distance(a, a).unwrap();
        assert_eq!(d.value, 0.0);
        assert!(d.bound <= 1e-149, "{d:?}");
    }

    #[test]
    fn point_distance_is_proved_where_the_squares_underflow() {
        // 3e-170, 4e-170: the squares underflow to zero, so the value is 0 while the
        // exact distance is 5e-170; the bound still covers it
        let (a, b) = (Point3::ZERO, Point3::new(3e-170, 4e-170, 0.0));
        let d = point_distance(a, b).unwrap();
        assert_eq!(d.value, 0.0);
        encloses(d, a, b, 5e-170);
    }

    #[test]
    fn point_distance_refuses_non_finite_and_overflowing_input() {
        let far = Point3::new(1e200, 0.0, 0.0);
        assert!(point_distance(Point3::ZERO, far).is_err());
        let nan = Point3::new(f64::NAN, 0.0, 0.0);
        assert!(point_distance(Point3::ZERO, nan).is_err());
        let inf = Point3::new(0.0, f64::INFINITY, 0.0);
        assert!(point_distance(inf, Point3::ZERO).is_err());
    }

    #[test]
    fn point_displacement_is_from_first_point_to_second_and_refuses_bad_values() {
        assert_eq!(
            point_displacement(Point2::new(2.0, 2.0), Point2::new(5.0, 6.0)).unwrap(),
            Vec2::new(3.0, 4.0)
        );
        assert!(point_displacement(Point2::new(f64::NAN, 0.0), Point2::ZERO).is_err());
        assert!(
            point_displacement(Point2::new(-f64::MAX, 0.0), Point2::new(f64::MAX, 0.0),).is_err()
        );
    }

    #[test]
    fn vertex_distance_is_the_point_distance_to_the_vertex() {
        let mut k = Kernel::default();
        let b = crate::primitive::api_primitives::create_box(&mut k, Point3::ZERO, 1.0, 2.0, 3.0)
            .unwrap();
        let p = Point3::new(4.0, 6.0, 15.0);
        for (v, vertex) in b.vertices().iter() {
            let d = vertex_distance(&b, v, p).unwrap();
            assert_eq!(d, point_distance(vertex.point, p).unwrap());
        }
        let far = Point3::new(1.0, 2.0, 3.0);
        let corner = b
            .vertices()
            .ids()
            .find(|&v| b.vertex(v).unwrap().point == far)
            .unwrap();
        encloses(vertex_distance(&b, corner, p).unwrap(), far, p, 13.0);
    }

    #[test]
    fn edge_face_gap_samples_of_a_box_edge_on_its_own_and_a_far_face() {
        // A box edge on its own face's plane: every sample's gap is 0. On the opposite
        // face's plane (z = 3 against z = 0): every sample's gap is 3.
        let mut k = Kernel::default();
        let b = crate::primitive::api_primitives::create_box(&mut k, Point3::ZERO, 1.0, 2.0, 3.0)
            .unwrap();
        let faces = get_faces(&b).unwrap();
        let plane_z = |f: FaceId, z: f64| {
            let bx = face_bounding_box(&k, &b, f, true).unwrap();
            (bx.min().z - z).abs() < 1e-12 && (bx.max().z - z).abs() < 1e-12
        };
        let top = *faces.iter().find(|&&f| plane_z(f, 3.0)).unwrap();
        let bottom = *faces.iter().find(|&&f| plane_z(f, 0.0)).unwrap();
        let bottom_edge = get_edges(&b)
            .unwrap()
            .into_iter()
            .find(|&e| {
                let x = edge_bounding_box(&k, &b, e, true).unwrap();
                x.max().z.abs() < 1e-12
            })
            .unwrap();
        let own = edge_face_gap_samples(&k, &b, bottom_edge, bottom).unwrap();
        assert!(!own.is_empty());
        for s in &own {
            assert!(s.distance.value <= 1e-12, "{s:?}");
            encloses(
                s.distance,
                s.edge_point,
                s.face_point,
                s.edge_point.distance(s.face_point),
            );
        }
        let far = edge_face_gap_samples(&k, &b, bottom_edge, top).unwrap();
        assert_eq!(far.len(), own.len());
        for s in &far {
            assert!((s.distance.value - 3.0).abs() <= 1e-12, "{s:?}");
            assert!(s.distance.bound <= 1e-14, "{s:?}");
            // the plane z = 3 is 3 from a point at z = 0: the proved bound holds it
            let sb = s.surface_bound.unwrap();
            assert!((3.0..=3.0 + 1e-12).contains(&sb), "{s:?}");
        }
        for s in &own {
            let sb = s.surface_bound.unwrap();
            assert!(sb >= s.edge_point.z.abs() && sb <= 1e-12, "{s:?}");
        }
    }

    #[test]
    fn a_gap_sample_s_surface_bound_covers_the_exact_surface() {
        // a sphere's seam edge against its own face: the exact distance from each sample's
        // edge point to the sphere, | |p - c| - r |, is within the proved bound, which a
        // rounded face point alone does not give (it is off the sphere by its rounding)
        let mut k = Kernel::default();
        let c = Point3::new(0.3, -0.7, 0.1);
        let r = 1.0 / 3.0;
        let b = crate::primitive::api_primitives::create_sphere(&mut k, c, r).unwrap();
        let f = get_faces(&b).unwrap()[0];
        let mut n = 0;
        for e in get_edges(&b).unwrap() {
            for s in edge_face_gap_samples(&k, &b, e, f).unwrap() {
                let sb = s.surface_bound.unwrap();
                let exact = (point_distance(s.edge_point, c).unwrap().value - r).abs();
                assert!(sb + 1e-15 >= exact, "{s:?}");
                assert!(sb <= 1e-12, "{s:?}");
                n += 1;
            }
        }
        assert!(n > 0);
        // an offset surface is not enclosed: its samples are samples only
        let sphere = b.face(f).unwrap().surface.clone().unwrap();
        let off = Surface::from(
            crate::surface::offset_surface::OffsetSurface::new(&k, 0.1, sphere, true, 0).unwrap(),
        );
        assert_eq!(
            surface_bound(&k, &off, Point3::ZERO, Point2::new(10.0, 5.0)).unwrap(),
            None
        );
    }

    #[test]
    fn a_sample_where_the_weight_is_not_proved_positive_has_no_bound() {
        // a bilinear patch whose weight is 0 at its corner (0, 0): S is not enclosed there
        // (surface_point's Degenerate), so that sample has no bound, and the query goes on;
        // inside the patch the weight is positive and the bound is given
        let k = Kernel::default();
        let knots = vec![0., 0., 1., 1.];
        let s = Surface::from(BSplineSurface::from_nurb(
            NlSurface::new(
                vec![
                    vec![CPoint::new(0., 0., 0., 0.), CPoint::new(0., 1., 0., 1.)],
                    vec![CPoint::new(1., 0., 0., 1.), CPoint::new(1., 1., 0., 1.)],
                ],
                1,
                1,
                knots.clone(),
                knots,
            )
            .unwrap(),
            false,
        ));
        assert!(matches!(
            crate::query::normal::surface_point(&k, &s, Point2::new(0.0, 0.0)),
            Err(SolidError::Degenerate { .. })
        ));
        let p = Point3::new(0.5, 0.5, 1.0);
        assert_eq!(
            surface_bound(&k, &s, p, Point2::new(0.0, 0.0)).unwrap(),
            None
        );
        assert!(surface_bound(&k, &s, p, Point2::new(0.5, 0.5))
            .unwrap()
            .is_some());
    }

    #[test]
    fn face_point_candidates_preserve_order_tolerance_and_selection() {
        let mut k = Kernel::default();
        let b = crate::primitive::api_primitives::create_box(&mut k, Point3::ZERO, 1.0, 2.0, 3.0)
            .unwrap();
        let mut faces = get_faces(&b).unwrap();
        faces.reverse();
        let candidates = FacePointCandidates::new(&k, &b, &faces, None).unwrap();
        let p = Point3::new(0.0, 1.0, 1.5);
        let on = candidates
            .at_point(p, 0.0, None)
            .unwrap()
            .collect::<Vec<_>>();
        // Only the x=0 face's box contains the middle of that face. The other five
        // boxes are confined to the planes x=1, y=0, y=2, z=0 and z=3.
        assert_eq!(on.len(), 1);
        let (index, face) = on[0];
        assert_eq!(faces[index], face);
        // Kernel boxes already include their own face/edge tolerance bands. Test
        // the requested extra tolerance from the actual cached box's lower bound.
        let bounds = face_bounding_box(&k, &b, face, false).unwrap();
        let near = Point3::new(bounds.min().x - 0.5e-6, 1.0, 1.5);
        assert_eq!(
            candidates
                .at_point(near, 1e-6, None)
                .unwrap()
                .collect::<Vec<_>>(),
            on
        );
        assert!(candidates
            .at_point(near, 0.0, None)
            .unwrap()
            .next()
            .is_none());
        for p in [Point3::new(-1.0, 1.0, 1.5), Point3::new(0.5, 1.0, 1.5)] {
            assert!(candidates.at_point(p, 0.0, None).unwrap().next().is_none());
        }
        // The middle of the edge x=y=0 lies in two face boxes. Cache filtering
        // retains their supplied order and a selected index chooses either one.
        let edge = Point3::new(0.0, 0.0, 1.5);
        let incident = candidates
            .at_point(edge, 0.0, None)
            .unwrap()
            .collect::<Vec<_>>();
        assert_eq!(incident.len(), 2);
        assert!(incident[0].0 < incident[1].0);
        for (index, face) in incident {
            assert_eq!(
                candidates
                    .at_point(edge, 0.0, Some(index))
                    .unwrap()
                    .collect::<Vec<_>>(),
                [(index, face)]
            );
            let selected = FacePointCandidates::new(&k, &b, &faces, Some(index)).unwrap();
            assert_eq!(
                selected
                    .at_point(edge, 0.0, None)
                    .unwrap()
                    .collect::<Vec<_>>(),
                [(index, face)]
            );
        }
        assert!(FacePointCandidates::new(&k, &b, &faces, Some(faces.len())).is_err());
        assert!(candidates
            .at_point(Point3::new(f64::NAN, 0.0, 0.0), 0.0, None)
            .is_err());
        assert!(candidates.at_point(p, -1.0, None).is_err());
        assert!(candidates.at_point(p, f64::INFINITY, None).is_err());
        assert!(FacePointCandidates::default()
            .at_point(p, 0.0, None)
            .unwrap()
            .next()
            .is_none());
    }

    #[test]
    fn point_normals_use_trim_and_the_chosen_face_sense() {
        let mut k = Kernel::default();
        let mut b =
            crate::primitive::api_primitives::create_box(&mut k, Point3::ZERO, 1.0, 2.0, 3.0)
                .unwrap();
        let p = Point3::new(0.0, 1.0, 1.5);
        let mut found = 0;
        for f in get_faces(&b).unwrap() {
            let (a, c) = face::faceuses(&b, f).unwrap();
            let (a, c) = (a.unwrap(), c.unwrap());
            if let Some(n) = face_normal_at_point(&k, &mut b, f, p, 1e-6, a).unwrap() {
                let reversed = face_normal_at_point(&k, &mut b, f, p, 1e-6, c)
                    .unwrap()
                    .unwrap();
                // The x=0 plane's unit normal has only an x component. Turning the
                // chosen face use reverses it, regardless of the surface's parameters.
                assert_eq!(n.value.x.abs(), 1.0);
                assert_eq!((n.value.y, n.value.z), (0.0, 0.0));
                assert_eq!(n.value, -reversed.value);
                assert!(n.bound < 1e-12);
                let off_trim = Point3::new(0.0, 3.0, 1.5);
                assert_eq!(
                    face_normal_at_point(&k, &mut b, f, off_trim, 1e-6, a).unwrap(),
                    None
                );
                assert!(face_normal_at_point(&k, &mut b, f, p, -1.0, a).is_err());
                let nonfinite = Point3::new(f64::NAN, 1.0, 1.5);
                assert!(face_normal_at_point(&k, &mut b, f, nonfinite, 1e-6, a).is_err());
                found += 1;
            }
        }
        assert_eq!(found, 1);
    }

    #[test]
    fn face_normal_at_vertex_and_clamped_uv_match_face_sense() {
        let mut k = Kernel::default();
        let mut b =
            crate::primitive::api_primitives::create_box(&mut k, Point3::ZERO, 1.0, 2.0, 3.0)
                .unwrap();
        let faces = get_faces(&b).unwrap();
        let vertices: Vec<VertexId> = b.vertices().ids().collect();
        let (mut on_count, mut off_count) = (0usize, 0usize);
        for &f in &faces {
            let (a, c) = face::faceuses(&b, f).unwrap();
            let (a, c) = (a.unwrap(), c.unwrap());
            for &v in &vertices {
                if crate::topology::vertex::vertexuse_of_face(&b, v, Some(f))
                    .unwrap()
                    .is_some()
                {
                    let n = face_normal_at_vertex(&k, &mut b, v, f, a).unwrap();
                    let rev = face_normal_at_vertex(&k, &mut b, v, f, c).unwrap();
                    assert_eq!(n.value, -rev.value);
                    assert!(n.bound <= 1e-12, "{n:?}");
                    on_count += 1;
                } else {
                    assert!(face_normal_at_vertex(&k, &mut b, v, f, a).is_err());
                    off_count += 1;
                }
            }
        }
        assert_eq!((on_count, off_count), (24, 24));

        let f0 = faces[0];
        let (a, _) = face::faceuses(&b, f0).unwrap();
        let a = a.unwrap();
        let domain = b
            .face(f0)
            .unwrap()
            .surface
            .as_ref()
            .unwrap()
            .natural_uv_domain_with_nurb(&k)
            .unwrap();
        let n_max = face_normal_at_uv(&k, &b, f0, domain.max(), a).unwrap();
        let overshoot = Point2::new(domain.max().x + 1e-12, domain.max().y + 1e-12);
        let n_clamped = face_normal_at_clamped_uv(&k, &b, f0, overshoot, a).unwrap();
        assert_eq!(n_clamped.value, n_max.value);
        assert!(face_normal_at_clamped_uv(&k, &b, f0, Point2::UNDEF, a).is_err());
        assert!(face_normal_at_clamped_uv(&k, &b, f0, Point2::new(f64::NAN, 0.0), a).is_err());
    }

    #[test]
    fn edgeuse_face_frame_normals_of_a_box_edge() {
        // every edge use of a box: its face's normal there is that face's axis, the two
        // uses of the face give opposite senses, each proved to rounding; a cylinder's
        // side at an edge of its cap: radial
        let mut k = Kernel::default();
        let mut b =
            crate::primitive::api_primitives::create_box(&mut k, Point3::ZERO, 1.0, 2.0, 3.0)
                .unwrap();
        let uses: Vec<EdgeuseId> = b.edgeuses().ids().collect();
        let mut checked = 0;
        for u in uses {
            let Some(f) = eu::face(&b, u).unwrap() else {
                continue;
            };
            let e = b.edgeuse(u).unwrap().edge.unwrap();
            let ivl = b.edge(e).unwrap().interval;
            let t = 0.5 * (ivl.min() + ivl.max());
            let (x, y) = face::faceuses(&b, f).unwrap();
            let (x, y) = (x.unwrap(), y.unwrap());
            let a = edgeuse_face_frame(&k, &mut b, u, t, x).unwrap();
            let c = edgeuse_face_frame(&k, &mut b, u, t, y).unwrap();
            assert_eq!(a.normal.value, -c.normal.value);
            let n = a.normal.value;
            let axis = [n.x.abs(), n.y.abs(), n.z.abs()];
            assert_eq!(axis.iter().filter(|&&v| v == 1.0).count(), 1, "{n:?}");
            // (the net's enclosure widened at each of its few dozen operations)
            assert!(a.normal.bound <= 1e-13, "{:?}", a.normal);
            checked += 1;
        }
        // 12 edges, each in 2 faces, each face with a loop use on each of its 2 face uses
        assert_eq!(checked, 48);
        // another face's faceuse is refused
        let u = b.edgeuses().ids().next().unwrap();
        let f = eu::face(&b, u).unwrap().unwrap();
        let other = get_faces(&b)
            .unwrap()
            .into_iter()
            .find(|&g| g != f)
            .unwrap();
        let (x, _) = face::faceuses(&b, other).unwrap();
        assert!(edgeuse_face_frame(&k, &mut b, u, 0.5, x.unwrap()).is_err());
        // a faceuse whose orientation is unknown has no proved sense: refused, not taken as
        // reversed
        let (x, _) = face::faceuses(&b, f).unwrap();
        let x = x.unwrap();
        b.faceuse_mut(x).unwrap().orientation = OrientType::Unknown;
        assert!(matches!(
            edgeuse_face_frame(&k, &mut b, u, 0.5, x),
            Err(SolidError::Unsupported { .. })
        ));
    }

    #[test]
    fn closed_touching_solids_of_a_box_a_sheet_and_two_boxes_on_an_edge() {
        use crate::geom::a_object::BooleanOperation;
        use crate::primitive::api_primitives::{create_box, create_plane};
        let mut k = Kernel {
            fixes: crate::kernel::UpstreamFixes::all(),
            ..Kernel::default()
        };
        let a = create_box(&mut k, Point3::ZERO, 1.0, 1.0, 1.0).unwrap();
        assert!(brep_is_closed_touching_solids(&a).unwrap());
        let sheet = create_plane(&mut k, Point3::ZERO, 1.0, 1.0).unwrap();
        assert!(!brep_is_closed_touching_solids(&sheet).unwrap());
        // two unit boxes meeting along the edge x = y = 1: closed, not a manifold solid
        let b = create_box(&mut k, Point3::new(1.0, 1.0, 0.0), 1.0, 1.0, 1.0).unwrap();
        let u = crate::boolean::api_brep::boolean(&mut k, a, b, BooleanOperation::Union)
            .unwrap()
            .result;
        assert!(!brep_is_manifold_solid(&u).unwrap());
        assert!(brep_is_closed_touching_solids(&u).unwrap());
    }

    /// A square tube, 20 x 20 outside and 16 x 16 inside, 40 long: every material point lies in
    /// its 2 mm walls, where its box's centre and quarter points all fall in the hole. A plate
    /// 0.01 thick, thinner than the first step, still gives a point under each face.
    #[test]
    fn material_points_lie_in_a_tubes_walls_and_in_a_thin_plate() {
        use crate::geom::a_object::BooleanOperation;
        use crate::primitive::api_primitives::create_box;
        let mut k = Kernel {
            fixes: crate::kernel::UpstreamFixes::all(),
            ..Kernel::default()
        };
        let outer = create_box(&mut k, Point3::ZERO, 20.0, 20.0, 40.0).unwrap();
        let hole = create_box(&mut k, Point3::new(2.0, 2.0, -1.0), 16.0, 16.0, 42.0).unwrap();
        let mut tube =
            crate::boolean::api_brep::boolean(&mut k, outer, hole, BooleanOperation::Difference)
                .unwrap()
                .result;
        let faces = get_faces(&tube).unwrap().len();
        let points = material_points(&k, &mut tube, 64).unwrap();
        assert_eq!(points.len(), faces, "{points:?}");
        let tol = brep_zone_tol_3d(&k, &tube, SmallTopoType::NormalSize);
        let mut classifier = BrepClassifier::of_brep(&tube);
        for p in &points {
            let in_box = p.x > 0.0 && p.x < 20.0 && p.y > 0.0 && p.y < 20.0;
            let in_wall = p.x < 2.0 || p.x > 18.0 || p.y < 2.0 || p.y > 18.0;
            assert!(in_box && in_wall && p.z > 0.0 && p.z < 40.0, "{p:?}");
            let pc = classifier.point_3d_classify(&k, *p, tol, true).unwrap();
            assert_eq!(pc.point_class(), PointClassType::Region, "{p:?}");
        }
        // no more points than asked for, spread over the faces
        assert_eq!(material_points(&k, &mut tube, 3).unwrap().len(), 3);
        assert!(material_points(&k, &mut tube, 0).unwrap().is_empty());

        let mut plate = create_box(&mut k, Point3::ZERO, 2.0, 2.0, 0.01).unwrap();
        let points = material_points(&k, &mut plate, 64).unwrap();
        assert_eq!(points.len(), 6, "{points:?}");
        assert!(points.iter().all(|p| p.z > 0.0 && p.z < 0.01), "{points:?}");
    }

    /// A small body with a large tolerance (box diagonal under `1e4 * tol`) still tries a step at
    /// `4 * tol` and returns material points; a degenerate sub-tolerance body returns empty cleanly.
    #[test]
    fn material_points_of_small_high_tolerance_body_tries_tolerance_step() {
        use crate::primitive::api_primitives::create_box;
        let mut k = Kernel {
            fixes: crate::kernel::UpstreamFixes::all(),
            ..Kernel::default()
        };
        let mut small = create_box(&mut k, Point3::ZERO, 1.0, 1.0, 1.0).unwrap();
        small.set_tolerance(1e-2);
        let points = material_points(&k, &mut small, 64).unwrap();
        assert_eq!(points.len(), 6, "{points:?}");
        let tol = brep_zone_tol_3d(&k, &small, SmallTopoType::NormalSize);
        let mut classifier = BrepClassifier::of_brep(&small);
        for p in &points {
            assert!(
                p.x > 0.0 && p.x < 1.0 && p.y > 0.0 && p.y < 1.0 && p.z > 0.0 && p.z < 1.0,
                "{p:?}"
            );
            let pc = classifier.point_3d_classify(&k, *p, tol, true).unwrap();
            assert_eq!(pc.point_class(), PointClassType::Region, "{p:?}");
        }

        let mut tiny = create_box(&mut k, Point3::ZERO, 0.005, 0.005, 0.005).unwrap();
        tiny.set_tolerance(1e-2);
        assert!(material_points(&k, &mut tiny, 64).unwrap().is_empty());
    }

    #[test]
    fn material_census_of_a_box_and_an_empty_brep() {
        // the repro of issue 1436: one material region, the infinite region is no void
        let mut k = Kernel::default();
        let b = crate::primitive::api_primitives::create_box(
            &mut k,
            Vec3::new(1.0, -2.0, 3.0),
            10.0,
            20.0,
            30.0,
        )
        .unwrap();
        assert_eq!(brep_material_census(&b).unwrap(), (1, 0));
        assert_eq!(brep_material_census(&Brep::new()).unwrap(), (0, 0));
    }

    #[derive(Clone, Copy, PartialEq)]
    struct Object(ObjectKind);
    impl SolutionObject for Object {
        fn kind(&self) -> ObjectKind {
            self.0
        }
    }

    struct Geometry {
        curve: Curve,
        surface: Surface,
    }
    impl Geometry {
        fn new() -> Self {
            let knots = vec![0., 0., 1., 1.];
            Self {
                curve: Curve::from(BSplineCurve::from_nurb(
                    NlCurve::new(
                        vec![CPoint::new(0., 0., 0., 1.), CPoint::new(10., 0., 0., 1.)],
                        1,
                        knots.clone(),
                    )
                    .unwrap(),
                    3,
                    false,
                )),
                surface: Surface::from(BSplineSurface::from_nurb(
                    NlSurface::new(
                        vec![
                            vec![CPoint::new(0., 0., 0., 1.), CPoint::new(0., 1., 0., 1.)],
                            vec![CPoint::new(1., 0., 0., 1.), CPoint::new(1., 1., 0., 1.)],
                        ],
                        1,
                        1,
                        knots.clone(),
                        knots,
                    )
                    .unwrap(),
                    false,
                )),
            }
        }
    }
    impl TopologyObjects<Object> for Geometry {
        fn curve(&self, _: Object) -> Result<&Curve> {
            Ok(&self.curve)
        }
        fn analytic_curve_handle(&self, _: Object) -> Option<Object> {
            None
        }
        fn vertex_point(&self, _: Object) -> Result<Point3> {
            Ok(Point3::ZERO)
        }
        fn vertex_tolerance(&self, _: Object) -> Result<f64> {
            Ok(1e-5)
        }
        fn curve_edge(&self, _: Object) -> Result<Option<Object>> {
            Ok(None)
        }
        fn edge_curve(&self, _: Object) -> Result<Option<Object>> {
            Ok(Some(Object(ObjectKind::Curve)))
        }
        fn edge_interval(&self, _: Object) -> Result<Extent1d> {
            Ok(self.curve.natural_interval())
        }
        fn edge_tolerance(&self, _: Object) -> Result<f64> {
            Ok(1e-5)
        }
        fn surface_face(&self, _: Object) -> Result<Option<Object>> {
            Ok(None)
        }
        fn face_surface(&self, _: Object) -> Result<Object> {
            Ok(Object(ObjectKind::Surface))
        }
        fn surface(&self, _: Object) -> Result<&Surface> {
            Ok(&self.surface)
        }
        fn face_uv_domain(&self, _: Object) -> Result<Extent2d> {
            Ok(self.surface.natural_uv_domain_if_built())
        }
        fn face_tolerance(&self, _: Object) -> Result<f64> {
            Ok(1e-5)
        }
        fn surface_owner(&self, _: Object) -> Result<Option<Object>> {
            Ok(None)
        }
        fn shape_member(&self, _: Object) -> ShapeMember {
            ShapeMember::Other
        }
    }

    #[test]
    fn solution_point_preserves_upstream_parameter_advances() {
        let k = &Kernel::default();
        let objects = Geometry::new();
        for (preceding, expected_x) in [
            (ObjectKind::Surface, 2.5),
            (ObjectKind::Curve, 5.),
            (ObjectKind::Edge, 5.),
            (ObjectKind::Face, 7.5),
        ] {
            let mut solution = Solution::new();
            solution.num_objects = 2;
            solution.objects[0] = Some(Object(preceding));
            solution.objects[1] = Some(Object(ObjectKind::Curve));
            for (i, t) in [0.25, 0.5, 0.75].into_iter().enumerate() {
                *solution.start.param_mut(i).unwrap() = t;
            }
            assert_eq!(
                solution_point(k, &objects, &solution, 1).unwrap(),
                Point3::new(expected_x, 0., 0.),
                "preceding {preceding:?}"
            );
        }
    }

    #[test]
    fn solution_point_ignores_ordinary_evaluation_failures() {
        let k = &Kernel::default();
        let objects = Geometry {
            curve: Curve::from(BSplineCurve::new(3)),
            surface: Surface::from(BSplineSurface::new()),
        };
        assert!(objects.curve.evaluate_point(k, 2.).is_err());
        assert!(objects
            .surface
            .evaluate_point(k, Point2::new(2., 2.))
            .is_err());
        for kind in [
            ObjectKind::Curve,
            ObjectKind::Edge,
            ObjectKind::Surface,
            ObjectKind::Face,
        ] {
            let mut solution = Solution::new();
            solution.num_objects = 1;
            solution.objects[0] = Some(Object(kind));
            *solution.start.param_mut(0).unwrap() = 2.;
            *solution.start.param_mut(1).unwrap() = 2.;
            assert_eq!(
                solution_point(k, &objects, &solution, 0).unwrap(),
                Point3::UNDEF
            );
        }
    }

    #[test]
    fn target_classifier_resolves_notify_named_primitive_box() {
        let mut k = Kernel::default();
        let box_brep =
            crate::primitive::api_primitives::create_box(&mut k, Point3::ZERO, 1.0, 1.0, 1.0)
                .unwrap();
        let mut target = Target::new(&box_brep);
        assert_eq!(
            target
                .classify(&k, Point3::new(0.5, 0.5, 0.5), 1e-5, false)
                .unwrap(),
            (PointClassType::Region, true)
        );
        assert_eq!(
            target
                .classify(&k, Point3::new(2.0, 2.0, 2.0), 1e-5, false)
                .unwrap(),
            (PointClassType::Region, false)
        );
    }

    /// A wire B-rep of one edge over `interval` of `curve`: the edge.
    fn wire(k: &mut Kernel, curve: Curve, interval: Extent1d) -> (Brep, EdgeId) {
        let mut b = Brep::new_with_infinite_region().unwrap();
        let e = crate::topology::brep::p5::create_wire_edge_from_curve(k, &mut b, curve, interval)
            .unwrap();
        (b, e)
    }

    /// A wire edge over the whole of `curve`.
    fn whole(k: &mut Kernel, curve: Curve) -> (Brep, EdgeId) {
        let interval = curve.natural_interval();
        wire(k, curve, interval)
    }

    /// The closest points of the arc of `radius` about `center` over the angles `from..to`
    /// (degrees from +X, counterclockwise; the kernel's exact circle segment, over its whole
    /// interval) and a whole analytic circle of `whole_radius` about (0, 0, `z`), both in XY
    /// planes ([`closest_to_members`]).
    fn arc_to_circle(
        center: Point3,
        radius: f64,
        [from, to]: [f64; 2],
        whole_radius: f64,
        z: f64,
    ) -> MembersClosest {
        let mut k = Kernel::default();
        let circle = crate::primitive::api_curves::create_analytic_circle(
            &k,
            Point3::new(0.0, 0.0, z),
            whole_radius,
        )
        .unwrap();
        let (mut b, e) = whole(&mut k, Curve::from(circle));
        let probe = Curve::from(
            crate::primitive::api_curves::create_arc(center, radius, from, to).unwrap(),
        );
        let interval = probe.natural_interval();
        // the arc runs from its `from` end to its `to` end
        for (t, deg) in [(interval.min(), from), (interval.max(), to)] {
            let end = probe.evaluate_point(&k, t).unwrap();
            let (cos, sin) = (det::cos(deg.to_radians()), det::sin(deg.to_radians()));
            let want = center + Vec3::new(radius * cos, radius * sin, 0.0);
            assert!(end.distance(want) <= 1e-9, "{end:?} {want:?}");
        }
        closest_to_members(
            &mut k,
            &mut b,
            BrepId::from_index(0),
            &[],
            &[e],
            Probe::Curve {
                curve: &probe,
                interval,
            },
        )
        .unwrap()
    }

    /// A half circle of radius 35 about the centre of a circle of radius 20 is 15 from it,
    /// at points on both.
    #[test]
    fn closest_to_members_of_concentric_circles_is_their_radii_apart() {
        let c = arc_to_circle(Point3::new(0.0, 0.0, 5.0), 35.0, [0.0, 180.0], 20.0, 5.0);
        assert!((c.distance - 15.0).abs() <= 1e-9, "{c:?}");
        let radius = |p: Point3| det::hypot(p.x, p.y);
        assert!((radius(c.on_probe) - 35.0).abs() <= 1e-9, "{c:?}");
        assert!((radius(c.on_members) - 20.0).abs() <= 1e-9, "{c:?}");
        assert!(c.on_probe.y >= -1e-9, "{c:?}");
    }

    /// The radius 35 arc moved 2 up, over its lower left quarter, against the radius 20 circle:
    /// a point P of the circle is 35 - |P - C| from the arc's circle, largest |P - C| at
    /// P = (0, -20), whose nearest arc point is the arc's end (0, -33): 13 apart.
    #[test]
    fn closest_to_members_of_shifted_circles_is_at_their_lowest_points() {
        let c = arc_to_circle(Point3::new(0.0, 2.0, 0.0), 35.0, [180.0, 270.0], 20.0, 0.0);
        assert!((c.distance - 13.0).abs() <= 1e-9, "{c:?}");
        assert!(
            c.on_members.distance(Point3::new(0.0, -20.0, 0.0)) <= 1e-9,
            "{c:?}"
        );
        assert!(
            c.on_probe.distance(Point3::new(0.0, -33.0, 0.0)) <= 1e-9,
            "{c:?}"
        );
    }

    /// A radius 10 arc about (40, 0) over 0°..170° against the radius 10 circle about the
    /// origin: the circles come nearest at 180° on the arc's circle, past its end, and a point
    /// at angle t of the arc is sqrt(1700 + 800 cos t) - 10 from the circle, least at the end
    /// E (t = 170°), with the circle's point 10 E / |E|.
    #[test]
    fn closest_to_members_of_an_arc_past_its_end_is_at_the_end() {
        let end = 170f64.to_radians();
        let c = arc_to_circle(Point3::new(40.0, 0.0, 0.0), 10.0, [0.0, 170.0], 10.0, 0.0);
        let e = Point3::new(40.0 + 10.0 * det::cos(end), 10.0 * det::sin(end), 0.0);
        let reach = (1700.0 + 800.0 * det::cos(end)).sqrt();
        assert!((c.distance - (reach - 10.0)).abs() <= 1e-9, "{c:?}");
        assert!(c.on_probe.distance(e) <= 1e-9, "{c:?}");
        let near = Point3::new(e.x * 10.0 / reach, e.y * 10.0 / reach, 0.0);
        assert!(c.on_members.distance(near) <= 1e-9, "{c:?}");
    }

    /// Each crossing's point is on its edge at its parameter, to 1e-9.
    fn on_the_edge(k: &Kernel, b: &Brep, e: EdgeId, crossings: &[PlaneCrossing]) {
        let curve = b.edge(e).unwrap().curve.clone().unwrap();
        for c in crossings {
            let ends = match c {
                PlaneCrossing::Point(p) => vec![*p],
                PlaneCrossing::Along { start, end } => vec![*start, *end],
            };
            for end in ends {
                let at = curve.evaluate_point(k, end.parameter).unwrap();
                assert!(at.distance(end.point) <= 1e-9, "{c:?}");
            }
        }
    }

    /// The crossings are points, at `expected` in this order, to 1e-9.
    fn points_at(crossings: &[PlaneCrossing], expected: &[Point3]) {
        assert_eq!(crossings.len(), expected.len(), "{crossings:?}");
        for (c, want) in crossings.iter().zip(expected) {
            let PlaneCrossing::Point(p) = c else {
                panic!("not a point: {c:?}")
            };
            assert!(p.point.distance(*want) <= 1e-9, "{c:?} against {want:?}");
        }
    }

    /// The crossings are one stretch from `a` to `b`, to 1e-9.
    fn along(crossings: &[PlaneCrossing], a: Point3, b: Point3) {
        let [PlaneCrossing::Along { start, end }] = crossings else {
            panic!("not one stretch: {crossings:?}")
        };
        assert!(
            start.point.distance(a) <= 1e-9 && end.point.distance(b) <= 1e-9,
            "{crossings:?}"
        );
    }

    #[test]
    fn edge_plane_crossings_of_a_straight_edge() {
        // the segment (0,0,0)-(10,0,0) against x = 2.5: one point; against y = 0 (the
        // normal not of unit length): the whole edge; against z = 1: none
        let mut k = Kernel::default();
        let line = |a: Point3, b: Point3| {
            Curve::from(crate::primitive::api_curves::create_line_segment(a, b).unwrap())
        };
        let (b, e) = whole(&mut k, line(Point3::ZERO, Point3::new(10.0, 0.0, 0.0)));
        let across = edge_plane_crossings(&k, &b, e, Point3::new(2.5, 0.0, 0.0), Vec3::X).unwrap();
        points_at(&across, &[Point3::new(2.5, 0.0, 0.0)]);
        on_the_edge(&k, &b, e, &across);
        let PlaneCrossing::Point(p) = across[0] else {
            panic!("not a point")
        };
        assert_eq!(p.vertex, None, "inside the edge");
        let lying =
            edge_plane_crossings(&k, &b, e, Point3::ZERO, Vec3::new(0.0, 2.0, 0.0)).unwrap();
        along(&lying, Point3::ZERO, Point3::new(10.0, 0.0, 0.0));
        on_the_edge(&k, &b, e, &lying);
        assert!(
            edge_plane_crossings(&k, &b, e, Point3::new(0.0, 0.0, 1.0), Vec3::Z)
                .unwrap()
                .is_empty()
        );
        // the same line over the stretch from 4 to 10 of the segment's 0 to 1: its curve
        // crosses x = 2.5, the edge doesn't
        let (b, e) = wire(
            &mut k,
            line(Point3::ZERO, Point3::new(10.0, 0.0, 0.0)),
            Extent1d::from_min_max(0.4, 1.0),
        );
        assert!(
            edge_plane_crossings(&k, &b, e, Point3::new(2.5, 0.0, 0.0), Vec3::X)
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn edge_plane_crossings_of_a_circular_edge() {
        // a circle of radius 5 about the origin in z = 0: x = 3 meets it at (3, -4) and
        // (3, 4); y = 5 touches it at (0, 5) inside the edge; z = 0 holds all of it
        let mut k = Kernel::default();
        let circle =
            crate::primitive::api_curves::create_analytic_circle(&k, Point3::ZERO, 5.0).unwrap();
        let (b, e) = whole(&mut k, Curve::from(circle));
        let mut two = edge_plane_crossings(&k, &b, e, Point3::new(3.0, 0.0, 0.0), Vec3::X).unwrap();
        on_the_edge(&k, &b, e, &two);
        two.sort_by(|a, c| match (a, c) {
            (PlaneCrossing::Point(a), PlaneCrossing::Point(c)) => a.point.y.total_cmp(&c.point.y),
            _ => std::cmp::Ordering::Equal,
        });
        points_at(
            &two,
            &[Point3::new(3.0, -4.0, 0.0), Point3::new(3.0, 4.0, 0.0)],
        );
        let touch = edge_plane_crossings(&k, &b, e, Point3::new(0.0, 5.0, 0.0), Vec3::Y).unwrap();
        points_at(&touch, &[Point3::new(0.0, 5.0, 0.0)]);
        let PlaneCrossing::Point(p) = touch[0] else {
            panic!("not a point")
        };
        assert_eq!(p.vertex, None, "a touch inside the edge has no vertex");
        let lying = edge_plane_crossings(&k, &b, e, Point3::ZERO, Vec3::Z).unwrap();
        assert_eq!(lying.len(), 1, "{lying:?}");
        assert!(matches!(lying[0], PlaneCrossing::Along { .. }), "{lying:?}");
        on_the_edge(&k, &b, e, &lying);
    }

    #[test]
    fn edge_plane_crossings_of_an_elliptical_edge() {
        // the ellipse x^2/36 + y^2/16 = 1 in z = 0 against x = 3: y = +-4 sqrt(3)/2
        let mut k = Kernel::default();
        let ellipse =
            crate::primitive::api_curves::create_ellipse(&k, Point3::ZERO, 6.0, 4.0).unwrap();
        let (b, e) = whole(&mut k, Curve::from(ellipse));
        let mut two = edge_plane_crossings(&k, &b, e, Point3::new(3.0, 0.0, 0.0), Vec3::X).unwrap();
        on_the_edge(&k, &b, e, &two);
        two.sort_by(|a, c| match (a, c) {
            (PlaneCrossing::Point(a), PlaneCrossing::Point(c)) => a.point.y.total_cmp(&c.point.y),
            _ => std::cmp::Ordering::Equal,
        });
        let y = 2.0 * 3.0_f64.sqrt();
        points_at(&two, &[Point3::new(3.0, -y, 0.0), Point3::new(3.0, y, 0.0)]);
    }

    /// A cubic B-spline of three spans that is one polynomial curve: x = t, y =
    /// 10 (t - 0.2)(t - 0.5)(t - 0.8), z = 0 on [0, 1], each span's control points the
    /// cubic's blossom values at its ends, so it meets y = 0 at x = 0.2, 0.5 and 0.8.
    fn three_span_cubic() -> Curve {
        let c = [-0.8, 6.6, -15.0, 10.0];
        let blossom = |u: [f64; 3]| {
            let sum = u[0] + u[1] + u[2];
            let pairs = u[0] * u[1] + u[0] * u[2] + u[1] * u[2];
            let x = sum / 3.0;
            let y = c[0] + c[1] * sum / 3.0 + c[2] * pairs / 3.0 + c[3] * u[0] * u[1] * u[2];
            CPoint::from_point(Point3::new(x, y, 0.0))
        };
        let (a, b) = (1.0 / 3.0, 2.0 / 3.0);
        let mut pw = Vec::new();
        for (l, r) in [(0.0, a), (a, b), (b, 1.0)] {
            if pw.is_empty() {
                pw.push(blossom([l, l, l]));
            }
            pw.extend([blossom([l, l, r]), blossom([l, r, r]), blossom([r, r, r])]);
        }
        let knots = [0.0, 0.0, 0.0, 0.0, a, a, a, b, b, b, 1.0, 1.0, 1.0, 1.0];
        Curve::from(BSplineCurve::from_data(3, 9, 13, 3, &pw, &knots).unwrap())
    }

    #[test]
    fn edge_plane_crossings_of_a_b_spline_edge_of_three_spans() {
        let mut k = Kernel::default();
        let (b, e) = whole(&mut k, three_span_cubic());
        let three = edge_plane_crossings(&k, &b, e, Point3::ZERO, Vec3::Y).unwrap();
        on_the_edge(&k, &b, e, &three);
        points_at(&three, &[0.2, 0.5, 0.8].map(|x| Point3::new(x, 0.0, 0.0)));
        // over [0, 0.6] the edge holds the first two; its curve's third is past its end
        let (b, e) = wire(&mut k, three_span_cubic(), Extent1d::from_min_max(0.0, 0.6));
        let two = edge_plane_crossings(&k, &b, e, Point3::ZERO, Vec3::Y).unwrap();
        points_at(&two, &[0.2, 0.5].map(|x| Point3::new(x, 0.0, 0.0)));
    }

    /// The edge's own tolerance is the tube the solve finds a touch in. The three-span cubic
    /// peaks at x* = 0.5 - 0.3 / sqrt(3), y* = 20 (0.3)^3 / (3 sqrt(3)), with |y''| = 60 (0.3) /
    /// sqrt(3) there, so the plane y = y* + 5e-4 passes within 1e-3 of it only for
    /// |x - x*| <= sqrt(1e-3 / |y''|), under 0.01. An edge of tolerance 1e-3 touches that plane
    /// there; one of 1e-5 (the default zone tolerance) doesn't, nor does the 1e-3 edge a plane
    /// 2e-3 above the peak. The edge runs over [0, 0.6], where the peak is the curve's highest
    /// point: past x = 0.8 the curve rises to 0.8 and crosses every plane above the peak.
    #[test]
    fn edge_plane_crossings_follow_the_edge_s_own_tolerance() {
        let h = 0.3_f64;
        let (x_peak, y_peak) = (
            0.5 - h / 3.0_f64.sqrt(),
            20.0 * det::powi(h, 3) / (3.0 * 3.0_f64.sqrt()),
        );
        let mut k = Kernel::default();
        let crossings = |k: &mut Kernel, tolerance: f64, above: f64| {
            let (mut b, e) = wire(k, three_span_cubic(), Extent1d::from_min_max(0.0, 0.6));
            b.edge_mut(e).unwrap().tolerance = tolerance;
            let plane = Point3::new(0.0, y_peak + above, 0.0);
            let found = edge_plane_crossings(k, &b, e, plane, Vec3::Y).unwrap();
            on_the_edge(k, &b, e, &found);
            found
        };
        let touch = crossings(&mut k, 1e-3, 5e-4);
        assert!(!touch.is_empty(), "within the edge's tolerance of the peak");
        for c in &touch {
            let ends = match c {
                PlaneCrossing::Point(p) => vec![*p],
                PlaneCrossing::Along { start, end } => vec![*start, *end],
            };
            assert!(
                ends.iter().all(|end| (end.point.x - x_peak).abs() <= 0.01),
                "{c:?}"
            );
        }
        assert!(
            crossings(&mut k, 1e-3, 2e-3).is_empty(),
            "beyond its tolerance"
        );
        assert!(crossings(&mut k, 1e-5, 5e-4).is_empty(), "a tighter edge");
    }

    #[test]
    fn edge_plane_crossings_of_a_rational_quarter_circle() {
        // the NURBS quarter circle of radius 5 from (5, 0) to (0, 5) in z = 0 (weights 1,
        // sqrt(2)/2, 1) against x = 3: at (3, 4)
        let mut k = Kernel::default();
        let w = 0.5_f64.sqrt();
        let pw = [
            CPoint::new(5.0, 0.0, 0.0, 1.0),
            CPoint::new(5.0 * w, 5.0 * w, 0.0, w),
            CPoint::new(0.0, 5.0, 0.0, 1.0),
        ];
        let quarter = Curve::from(
            BSplineCurve::from_data(3, 2, 5, 2, &pw, &[0.0, 0.0, 0.0, 1.0, 1.0, 1.0]).unwrap(),
        );
        let (b, e) = whole(&mut k, quarter);
        let one = edge_plane_crossings(&k, &b, e, Point3::new(3.0, 0.0, 0.0), Vec3::X).unwrap();
        on_the_edge(&k, &b, e, &one);
        points_at(&one, &[Point3::new(3.0, 4.0, 0.0)]);
    }

    #[test]
    fn edge_plane_crossings_refuses_what_has_no_plane_or_edge() {
        let mut k = Kernel::default();
        let b = crate::primitive::api_primitives::create_box(&mut k, Point3::ZERO, 1.0, 2.0, 3.0)
            .unwrap();
        let e = get_edges(&b).unwrap()[0];
        let bad = [f64::NAN, f64::INFINITY, f64::NEG_INFINITY];
        for x in bad {
            for (point, normal) in [
                (Point3::new(x, 0.0, 0.0), Vec3::Z),
                (Point3::ZERO, Vec3::new(0.0, x, 1.0)),
            ] {
                let refused = edge_plane_crossings(&k, &b, e, point, normal);
                assert!(
                    matches!(refused, Err(SolidError::InvalidInput { .. })),
                    "{point:?} {normal:?}: {refused:?}"
                );
            }
        }
        let zero = edge_plane_crossings(&k, &b, e, Point3::ZERO, Vec3::ZERO);
        assert!(
            matches!(zero, Err(SolidError::InvalidInput { .. })),
            "{zero:?}"
        );
        let dangling = edge_plane_crossings(&k, &b, EdgeId::from_index(999), Point3::ZERO, Vec3::Z);
        assert!(
            matches!(dangling, Err(SolidError::NotFound { .. })),
            "{dangling:?}"
        );
    }

    #[test]
    fn edge_plane_crossings_of_an_edge_that_misses_the_plane_is_empty() {
        let mut k = Kernel::default();
        let circle =
            crate::primitive::api_curves::create_analytic_circle(&k, Point3::ZERO, 5.0).unwrap();
        let (b, e) = whole(&mut k, Curve::from(circle));
        assert_eq!(
            edge_plane_crossings(&k, &b, e, Point3::new(0.0, 0.0, 1.0), Vec3::Z).unwrap(),
            Vec::new()
        );
        assert_eq!(
            edge_plane_crossings(&k, &b, e, Point3::new(5.5, 0.0, 0.0), Vec3::X).unwrap(),
            Vec::new()
        );
    }

    #[test]
    fn edge_plane_crossings_at_a_vertex_name_it() {
        // the plane x + y + z = 0 meets the box [0,1]x[0,2]x[0,3] at its corner (0,0,0)
        // alone: each of the three edges there crosses at that corner, at its interval's
        // end, and names the same vertex; the other nine edges miss it
        let mut k = Kernel::default();
        let b = crate::primitive::api_primitives::create_box(&mut k, Point3::ZERO, 1.0, 2.0, 3.0)
            .unwrap();
        let corner = b
            .vertices()
            .ids()
            .find(|&v| b.vertex(v).unwrap().point == Point3::ZERO)
            .unwrap();
        let normal = Vec3::new(1.0, 1.0, 1.0);
        let mut at_corner = 0;
        for e in get_edges(&b).unwrap() {
            let crossings = edge_plane_crossings(&k, &b, e, Point3::ZERO, normal).unwrap();
            on_the_edge(&k, &b, e, &crossings);
            match crossings.as_slice() {
                [] => {}
                [PlaneCrossing::Point(p)] => {
                    assert_eq!(p.vertex, Some(corner), "{p:?}");
                    assert!(p.point.distance(Point3::ZERO) <= 1e-12, "{p:?}");
                    let ivl = b.edge(e).unwrap().interval;
                    assert!(
                        p.parameter == ivl.min() || p.parameter == ivl.max(),
                        "at its interval's end: {p:?} {ivl:?}"
                    );
                    at_corner += 1;
                }
                other => panic!("{other:?}"),
            }
        }
        assert_eq!(at_corner, 3);
        // the box's bottom, z = 0: its four bottom edges lie in it, each from vertex to
        // vertex; the four upright edges meet it at their bottom vertex
        let (mut lying, mut ends) = (0, 0);
        for e in get_edges(&b).unwrap() {
            let crossings = edge_plane_crossings(&k, &b, e, Point3::ZERO, Vec3::Z).unwrap();
            match crossings.as_slice() {
                [] => {}
                [PlaneCrossing::Along { start, end }] => {
                    assert!(
                        start.vertex.is_some()
                            && end.vertex.is_some()
                            && start.vertex != end.vertex,
                        "{crossings:?}"
                    );
                    lying += 1;
                }
                [PlaneCrossing::Point(p)] => {
                    assert!(p.vertex.is_some() && p.point.z.abs() <= 1e-12, "{p:?}");
                    ends += 1;
                }
                other => panic!("{other:?}"),
            }
        }
        assert_eq!((lying, ends), (4, 4));
    }

    #[test]
    fn edge_crossing_on_face_solves_on_the_face_and_refuses_what_it_cannot() {
        // the box [0,1]x[0,2]x[0,3]: its upright edge at x = 1, y = 0 and its face x = 1. The line
        // from (0, 0, 1.5) to (2, 0, 1.5), on the face y = 0, guessed at 0.49, meets x = 1 at 0.5
        let mut k = Kernel::default();
        let b = crate::primitive::api_primitives::create_box(&mut k, Point3::ZERO, 1.0, 2.0, 3.0)
            .unwrap();
        let at =
            |lo: f64, hi: f64, want: f64| (lo - want).abs() < 1e-12 && (hi - want).abs() < 1e-12;
        let upright = get_edges(&b)
            .unwrap()
            .into_iter()
            .find(|&e| {
                let x = edge_bounding_box(&k, &b, e, true).unwrap();
                at(x.min().x, x.max().x, 1.0) && at(x.min().y, x.max().y, 0.0)
            })
            .unwrap();
        let side = get_faces(&b)
            .unwrap()
            .into_iter()
            .find(|&f| {
                let x = face_bounding_box(&k, &b, f, true).unwrap();
                at(x.min().x, x.max().x, 1.0)
            })
            .unwrap();
        let line = |a: Point3, c: Point3| {
            Curve::from(crate::primitive::api_curves::create_line_segment(a, c).unwrap())
        };
        let front = line(Point3::new(0.0, 0.0, 1.5), Point3::new(2.0, 0.0, 1.5));
        let ivl = front.natural_interval();
        let t = edge_crossing_on_face(&k, &b, upright, side, &front, &ivl, 0.49).unwrap();
        assert!((t - 0.5).abs() <= 1e-12, "{t}");
        // at y = 1 the line meets x = 1 a whole unit off the edge
        let off = line(Point3::new(0.0, 1.0, 1.5), Point3::new(2.0, 1.0, 1.5));
        let refused = edge_crossing_on_face(&k, &b, upright, side, &off, &ivl, 0.49).unwrap_err();
        assert_eq!(
            refused.query_failure(),
            Some(&QueryFailure::CrossingOffEdge),
            "{refused}"
        );
        assert_eq!(refused.sm_status(), Some(crate::error::SM_ERR));
        // in x = 0.5, along z, the line never meets x = 1
        let apart = line(Point3::new(0.5, 0.0, 0.0), Point3::new(0.5, 0.0, 3.0));
        let refused = edge_crossing_on_face(&k, &b, upright, side, &apart, &ivl, 0.5);
        assert!(
            matches!(refused, Err(SolidError::NotConverged { .. })),
            "{refused:?}"
        );
        let refused = edge_crossing_on_face(&k, &b, upright, side, &front, &ivl, f64::NAN);
        assert!(
            matches!(refused, Err(SolidError::InvalidInput { .. })),
            "{refused:?}"
        );
        let dangling = FaceId::from_index(999);
        let refused = edge_crossing_on_face(&k, &b, upright, dangling, &front, &ivl, 0.49);
        assert!(
            matches!(refused, Err(SolidError::NotFound { .. })),
            "{refused:?}"
        );
    }

    #[test]
    fn curve_arc_length_and_point_at_arc_length_work_on_lines_arcs_and_polylines() {
        let k = Kernel::default();
        // Straight line of length 10 along +X
        let line = Curve::from(
            crate::primitive::api_curves::create_line_segment(
                Point3::new(0.0, 0.0, 0.0),
                Point3::new(10.0, 0.0, 0.0),
            )
            .unwrap(),
        );
        let ivl = line.natural_interval();
        let len = curve_arc_length(&k, &line, &ivl).unwrap();
        assert!((len - 10.0).abs() < 1e-9, "{len}");
        let s = curve_point_at_arc_length(&k, &line, &ivl, false, 3.0).unwrap();
        assert!(!s.past_end);
        assert!(s.point.distance(Point3::new(3.0, 0.0, 0.0)) < 1e-9);
        assert!(s.tangent.unwrap().distance(Vec3::X) < 1e-9);
        let from_end = curve_point_at_arc_length(&k, &line, &ivl, true, 2.5).unwrap();
        assert!(!from_end.past_end);
        assert!(from_end.point.distance(Point3::new(7.5, 0.0, 0.0)) < 1e-9);

        // Quarter circle of radius 4: arc length = 2*pi, halfway is at 45 degrees.
        let arc_record = crate::eval::Curve::Circle {
            frame: crate::eval::Frame {
                origin: [0.0, 0.0, 0.0],
                x_axis: [1.0, 0.0, 0.0],
                y_axis: [0.0, 1.0, 0.0],
            },
            radius: 4.0,
        };
        let made_arc = crate::curve::from_parameters::from_parameters(
            &k,
            &arc_record,
            [0.0, core::f64::consts::FRAC_PI_2],
        )
        .unwrap();
        let arc_len = curve_arc_length(&k, &made_arc.curve, &made_arc.interval).unwrap();
        assert!(
            (arc_len - 2.0 * core::f64::consts::PI).abs() < 1e-6,
            "{arc_len}"
        );
        let mid_arc = curve_point_at_arc_length(
            &k,
            &made_arc.curve,
            &made_arc.interval,
            false,
            arc_len * 0.5,
        )
        .unwrap();
        let want = Point3::new(
            4.0 * core::f64::consts::FRAC_1_SQRT_2,
            4.0 * core::f64::consts::FRAC_1_SQRT_2,
            0.0,
        );
        assert!(mid_arc.point.distance(want) < 1e-5, "{:?}", mid_arc.point);

        // Right-angle polyline of total length 3 + 4 = 7.
        let poly_record = crate::eval::Curve::Polyline {
            points: vec![[0.0, 0.0, 0.0], [3.0, 0.0, 0.0], [3.0, 4.0, 0.0]],
        };
        let made_poly =
            crate::curve::from_parameters::from_parameters(&k, &poly_record, [0.0, 2.0]).unwrap();
        let poly_len = curve_arc_length(&k, &made_poly.curve, &made_poly.interval).unwrap();
        assert!((poly_len - 7.0).abs() < 1e-9, "{poly_len}");
        let p5 = curve_point_at_arc_length(&k, &made_poly.curve, &made_poly.interval, false, 5.0)
            .unwrap();
        assert!(
            p5.point.distance(Point3::new(3.0, 2.0, 0.0)) < 1e-6,
            "{:?}",
            p5.point
        );
        assert!(p5.tangent.unwrap().distance(Vec3::Y) < 1e-6);

        // Invalid inputs are refused cleanly.
        assert!(curve_point_at_arc_length(&k, &line, &ivl, false, -1.0).is_err());
        assert!(curve_point_at_arc_length(&k, &line, &ivl, false, f64::NAN).is_err());
    }

    /// `curve_length_and_midpoint` gives, to the bit, what `curve_arc_length` and then
    /// `curve_point_at_arc_length` at half that length give, each on a kernel of its own, on a
    /// line, an arc, a polyline and a cubic B-spline; `None` for an interval of no length.
    #[test]
    fn curve_length_and_midpoint_is_the_two_queries_in_turn() {
        let frame = crate::eval::Frame {
            origin: [1.0, 2.0, 3.0],
            x_axis: [1.0, 0.0, 0.0],
            y_axis: [0.0, 1.0, 0.0],
        };
        let cases = [
            (
                crate::eval::Curve::Line {
                    start: [0.0, 0.0, 0.0],
                    end: [40.0, 3.0, 1.0],
                },
                [0.0, 1.0],
            ),
            (
                crate::eval::Curve::Circle { frame, radius: 4.0 },
                [0.3, core::f64::consts::PI],
            ),
            (
                crate::eval::Curve::Polyline {
                    points: vec![[0.0, 0.0, 0.0], [3.0, 0.0, 0.0], [3.0, 4.0, 0.0]],
                },
                [0.0, 2.0],
            ),
            (
                crate::eval::Curve::Spline {
                    knots: vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
                    points: vec![
                        [0.0, 0.0, 0.0],
                        [10.0, 5.0, 0.0],
                        [20.0, -3.0, 2.0],
                        [30.0, 4.0, 1.0],
                    ],
                },
                [0.0, 1.0],
            ),
        ];
        let bits = |l: f64, p: Point3| (l.to_bits(), [p.x.to_bits(), p.y.to_bits(), p.z.to_bits()]);
        for (case, (record, range)) in cases.iter().enumerate() {
            let made = |k: &Kernel| {
                crate::curve::from_parameters::from_parameters(k, record, *range).unwrap()
            };
            let (k1, k2, k3) = (Kernel::default(), Kernel::default(), Kernel::default());
            let (m1, m2, m3) = (made(&k1), made(&k2), made(&k3));
            let length = curve_arc_length(&k1, &m1.curve, &m1.interval).unwrap();
            let mid = curve_point_at_arc_length(&k2, &m2.curve, &m2.interval, false, length * 0.5)
                .unwrap()
                .point;
            let (l, p) = curve_length_and_midpoint(&k3, &m3.curve, &m3.interval)
                .unwrap()
                .unwrap();
            assert_eq!(bits(l, p), bits(length, mid), "case {case}");
        }
        let k = Kernel::default();
        let line = Curve::from(
            crate::primitive::api_curves::create_line_segment(
                Point3::new(0.0, 0.0, 0.0),
                Point3::new(10.0, 0.0, 0.0),
            )
            .unwrap(),
        );
        let none = Extent1d::from_min_max(0.5, 0.5);
        assert!(curve_length_and_midpoint(&k, &line, &none)
            .unwrap()
            .is_none());
    }

    #[test]
    fn polyline_2d_queries_and_tangent_contacts_match_exact_geometry() {
        let poly = [
            Point2::new(0.0, 0.0),
            Point2::new(10.0, 0.0),
            Point2::new(10.0, 10.0),
        ];
        assert_eq!(
            polyline_2d_bounds(&poly).unwrap(),
            Some((Point2::new(0.0, 0.0), Point2::new(10.0, 10.0)))
        );
        assert_eq!(polyline_2d_bounds(&[]).unwrap(), None);
        assert!(polyline_2d_bounds(&[Point2::new(f64::NAN, 0.0)]).is_err());

        let (d, closest) = polyline_2d_closest_point(Point2::new(4.0, 3.0), &poly)
            .unwrap()
            .unwrap();
        assert!((d - 3.0).abs() < 1e-12 && closest.distance(Point2::new(4.0, 0.0)) < 1e-12);
        assert!(polyline_2d_closest_point(Point2::new(f64::INFINITY, 0.0), &poly).is_err());

        let hit = segment_2d_intersection(
            Point2::new(0.0, 0.0),
            Point2::new(10.0, 10.0),
            Point2::new(0.0, 10.0),
            Point2::new(10.0, 0.0),
            1e-6,
        )
        .unwrap()
        .unwrap();
        assert!(hit.distance(Point2::new(5.0, 5.0)) < 1e-9);
        assert!(segment_2d_intersection(
            Point2::new(0.0, 0.0),
            Point2::new(10.0, 0.0),
            Point2::new(0.0, 5.0),
            Point2::new(10.0, 5.0),
            1e-6,
        )
        .unwrap()
        .is_none());

        let cross = [
            Point2::new(5.0, -2.0),
            Point2::new(5.0, 6.0),
            Point2::new(12.0, 6.0),
        ];
        let hits = polyline_2d_crossings(&poly, &cross, 1e-6).unwrap();
        assert_eq!(hits.len(), 2, "{hits:?}");
        assert!(hits
            .iter()
            .any(|p| p.distance(Point2::new(5.0, 0.0)) < 1e-9));
        assert!(hits
            .iter()
            .any(|p| p.distance(Point2::new(10.0, 6.0)) < 1e-9));

        // Line tangent to circle (0, 5), r = 5 along y = 0.
        let lc = tangent_contact_line_circle_2d(
            Point2::new(-10.0, 0.0),
            Point2::new(10.0, 0.0),
            Point2::new(0.0, 5.0),
            5.0,
            1e-6,
        )
        .unwrap()
        .unwrap();
        assert!(lc.distance(Point2::new(0.0, 0.0)) < 1e-9);
        assert!(tangent_contact_line_circle_2d(
            Point2::new(-10.0, 0.0),
            Point2::new(10.0, 0.0),
            Point2::new(0.0, 6.0),
            5.0,
            1e-6,
        )
        .unwrap()
        .is_none());

        // Externally and internally tangent circles.
        let ext = tangent_contact_circle_circle_2d(
            Point2::new(0.0, 0.0),
            3.0,
            Point2::new(8.0, 0.0),
            5.0,
            1e-6,
        )
        .unwrap()
        .unwrap();
        assert!(ext.distance(Point2::new(3.0, 0.0)) < 1e-9);
        let int = tangent_contact_circle_circle_2d(
            Point2::new(0.0, 0.0),
            10.0,
            Point2::new(6.0, 0.0),
            4.0,
            1e-6,
        )
        .unwrap()
        .unwrap();
        assert!(int.distance(Point2::new(10.0, 0.0)) < 1e-9);
        assert!(tangent_contact_circle_circle_2d(
            Point2::new(0.0, 0.0),
            3.0,
            Point2::new(4.0, 0.0),
            3.0,
            1e-6,
        )
        .unwrap()
        .is_none());
    }

    /// (#28826) No point is nearer a face than the face's reach box: on a plate and a cylinder,
    /// from points inside, on and around them, the box's distance never exceeds the one the
    /// closest-point solve measures, and each box is the face's own, grown past its loose box.
    #[test]
    fn face_reach_box_is_never_further_than_the_face() {
        let mut k = Kernel::default();
        let id = BrepId::from_index(0);
        let plate = crate::primitive::api_primitives::create_box(
            &mut k,
            Point3::new(-5.0, -5.0, 0.0),
            10.0,
            10.0,
            1.0,
        )
        .unwrap();
        let rod = crate::primitive::api_primitives::create_cylinder(
            &mut k,
            Point3::new(0.0, 0.0, -1.0),
            2.0,
            3.0,
        )
        .unwrap();
        let probes = [
            Point3::new(0.0, 0.0, 0.5),
            Point3::new(3.0, 1.0, 1.0),
            Point3::new(-7.0, 2.0, 4.0),
            Point3::new(0.5, -9.0, -2.0),
            Point3::new(1.5, 1.5, -1.0),
        ];
        for (mut b, half) in [(plate, 5.0), (rod, 2.0)] {
            for f in get_faces(&b).unwrap() {
                let x = face_reach_box(&k, &b, f).unwrap();
                let loose = face_bounding_box(&k, &b, f, false).unwrap();
                assert!(
                    x.min().x < loose.min().x && x.max().z > loose.max().z,
                    "{x:?} {loose:?}"
                );
                assert!(x.min().x > -half - 0.1 && x.max().y < half + 0.1, "{x:?}");
                for p in probes {
                    let d =
                        closest_to_members(&mut k, &mut b, id, &[f], &[], Probe::Point(p)).unwrap();
                    let gap = x.min_distance(&Extent3d::from_point(p));
                    assert!(gap <= d.distance, "{f:?} {x:?} {p:?}: {d:?}");
                }
            }
        }
    }

    /// Three points off the plane x = 2 (normal given 3 long), the farthest 5 from it; off the box
    /// [0, 1]³, the farthest the corner point (4, 5, 1), 5 from (1, 1, 1); a point inside is 0.
    #[test]
    fn the_farthest_point_from_a_plane_or_a_box() {
        let pts = [
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(7.0, 1.0, 1.0),
            Point3::new(3.0, 9.0, -9.0),
        ];
        let d = farthest_from_plane(&pts, Point3::new(2.0, 4.0, 4.0), Vec3::new(3.0, 0.0, 0.0))
            .unwrap();
        assert!((d - 5.0).abs() < 1e-15, "{d}");
        let lo = Point3::new(0.0, 0.0, 0.0);
        let hi = Point3::new(1.0, 1.0, 1.0);
        let off = [
            Point3::new(0.5, 0.5, 0.5),
            Point3::new(4.0, 5.0, 1.0),
            Point3::new(1.0, 2.0, 1.0),
        ];
        let d = farthest_from_box(&off, hi, lo).unwrap();
        assert!((d - 5.0).abs() < 1e-15, "{d}");
        assert_eq!(farthest_from_box(&off[..1], lo, hi).unwrap(), 0.0);
        assert_eq!(
            farthest_from_plane(&[], lo, Vec3::new(0.0, 0.0, 1.0)).unwrap(),
            0.0
        );
        assert!(farthest_from_plane(&pts, lo, Vec3::ZERO).is_err());
        assert!(farthest_from_box(&[Point3::new(f64::NAN, 0.0, 0.0)], lo, hi).is_err());
    }

    /// A distance that is itself a double is given though its square or the dot product with a
    /// long normal is not: 1e200 from the plane x = 0 with a normal 1e150 long, and 1e200 past
    /// the box [0, 1]³ along x (its gaps 1e200 - 1, which rounds to 1e200); a distance past the
    /// largest double is refused.
    #[test]
    fn a_far_distance_does_not_overflow() {
        let far = [Point3::new(1e200, 0.0, 0.0)];
        let lo = Point3::new(0.0, 0.0, 0.0);
        let d = farthest_from_plane(&far, lo, Vec3::new(1e150, 0.0, 0.0)).unwrap();
        // the unit normal within a rounding or two of (1, 0, 0)
        assert!((d / 1e200 - 1.0).abs() < 1e-15, "{d}");
        let hi = Point3::new(1.0, 1.0, 1.0);
        assert_eq!(farthest_from_box(&far, lo, hi).unwrap(), 1e200 - 1.0);
        let corner = [Point3::new(1e200, 1e200, 0.0)];
        let d = farthest_from_box(&corner, lo, hi).unwrap();
        assert!((d / 1e200 - std::f64::consts::SQRT_2).abs() < 1e-15, "{d}");
        // a normal 1e200 or 1e-200 long: its square passes the doubles, its direction does not
        let one = [Point3::new(1.0, 0.0, 0.0)];
        for n in [1e200, 1e-200] {
            let d = farthest_from_plane(&one, lo, Vec3::new(n, 0.0, 0.0)).unwrap();
            assert_eq!(d, 1.0, "normal {n} long");
        }
        // coordinates the largest double apart along x, 1 apart along the normal: 1
        let wide = [Point3::new(f64::MAX, 1.0, 0.0)];
        let d = farthest_from_plane(&wide, Point3::new(-f64::MAX, 0.0, 0.0), Vec3::Y).unwrap();
        assert_eq!(d, 1.0);
        let apart = [Point3::new(f64::MAX, 0.0, 0.0)];
        assert!(farthest_from_plane(&apart, Point3::new(-f64::MAX, 0.0, 0.0), Vec3::X).is_err());
        assert!(farthest_from_box(
            &apart,
            Point3::new(-f64::MAX, 0.0, 0.0),
            Point3::new(-f64::MAX, 1.0, 1.0)
        )
        .is_err());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
