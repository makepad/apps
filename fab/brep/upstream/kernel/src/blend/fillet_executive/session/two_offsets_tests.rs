
    use super::*;

    /// The preparations' refusals of their values are typed, with the status of the bare
    /// `SM_ERR_INVALID_INPUT` they replaced (#13790).
    #[test]
    fn refused_values_are_typed_invalid_values() {
        use crate::error::blend::BlendFailure;
        let mut k = Kernel::default();
        let mut body = crate::topology::brep::p3::new_brep(
            &mut k,
            crate::geom::tol::USE_DEFAULT,
            crate::geom::tol::USE_DEFAULT,
        )
        .unwrap();
        let mut session = FilletSession::new(&mut k, &mut body).unwrap();
        let dead = EdgeId::from_index(7);
        let cases = [
            (
                session.prepare_per_edge_two_offsets(&k, &[], &[1.0], &[1.0], &[]),
                BlendFailure::NoEdgesGiven,
            ),
            (
                session.prepare_per_edge_two_offsets(
                    &k,
                    &[dead],
                    &[1.0],
                    &[1.0],
                    &[FilletSurfaceGenerator::Linear],
                ),
                BlendFailure::EdgeNotInTarget { index: 0 },
            ),
            (
                session
                    .prepare_chamfers_along(&k, &[], &[ChamferSize::Distances([1.0; 2])], &[])
                    .map(|_| ()),
                BlendFailure::NoEdgesGiven,
            ),
            (
                session.prepare_per_edge_two_offsets(
                    &k,
                    &[dead, dead, dead],
                    &[1.0],
                    &[1.0, 2.0],
                    &[FilletSurfaceGenerator::Linear],
                ),
                BlendFailure::PerEdgeListLength { edges: 3, given: 2 },
            ),
        ];
        for (result, cause) in cases {
            let e = result.unwrap_err();
            assert_eq!(e.blend_failure(), Some(&cause), "{e:?}");
            assert_eq!(e.kind(), crate::error::ErrorKind::InvalidInput, "{e:?}");
            assert_eq!(
                e.upstream_status(),
                Some(crate::error::SM_ERR_INVALID_INPUT)
            );
        }
    }

    /// A chamfer size an edge cannot take, and a face for the first size that is not one of
    /// the edge's, are the caller's input: named causes at the edge, status
    /// `SM_ERR_INVALID_INPUT` (#19824).
    #[test]
    fn a_bad_chamfer_size_or_face_is_named_at_its_edge() {
        use crate::error::blend::BlendFailure;
        let mut k = Kernel::default();
        let mut body = crate::primitive::api_primitives::create_box(
            &mut k,
            crate::math::Point3::new(0.0, 0.0, 0.0),
            1.0,
            1.0,
            1.0,
        )
        .unwrap();
        let e = crate::topology::brep::p1::edges(&body, None).unwrap()[0];
        let of_edge = edge::faces(&body, e, None).unwrap();
        let other = crate::topology::brep::p1::faces(&body, None)
            .unwrap()
            .into_iter()
            .find(|f| !of_edge.contains(f))
            .unwrap();
        let mut session = FilletSession::new(&mut k, &mut body).unwrap();
        let cases = [
            (
                session.prepare_chamfers(&k, &[e], &[ChamferSize::Distances([-1.0, 0.1])]),
                BlendFailure::ChamferSizeInvalid,
            ),
            (
                session
                    .prepare_chamfers_along(&k, &[e], &[ChamferSize::Distances([0.1; 2])], &[other])
                    .map(|_| ()),
                BlendFailure::ChamferFaceNotOfEdge,
            ),
        ];
        for (result, cause) in cases {
            let e_err = result.unwrap_err();
            assert_eq!(e_err.blend_failure(), Some(&cause), "{e_err:?}");
            assert_eq!(
                e_err.kind(),
                crate::error::ErrorKind::InvalidInput,
                "{e_err:?}"
            );
            assert_eq!(e_err.entity(), Some(EntityRef::Edge(e)), "{e_err:?}");
            assert_eq!(e_err.operation(), OP_ALONG, "{e_err:?}");
            assert_eq!(
                e_err.upstream_status(),
                Some(crate::error::SM_ERR_INVALID_INPUT)
            );
        }
    }

    /// A distance and an angle so small that the second setback underflows to 0 is a size
    /// the edge cannot take along either of its faces: the same named cause at the edge
    /// whichever face the first size is along, never a defect on the swap to support 2
    /// (review of #20927).
    #[test]
    fn a_size_whose_setback_underflows_is_refused_alike_along_either_face() {
        use crate::error::blend::BlendFailure;
        let size = ChamferSize::DistanceAngle {
            distance: 0.001,
            angle: 5e-324,
        };
        let mut k = Kernel::default();
        let mut body = crate::primitive::api_primitives::create_box(
            &mut k,
            crate::math::Point3::new(0.0, 0.0, 0.0),
            1.0,
            1.0,
            1.0,
        )
        .unwrap();
        let e = crate::topology::brep::p1::edges(&body, None).unwrap()[0];
        let of_edge = edge::faces(&body, e, None).unwrap();
        assert_eq!(of_edge.len(), 2);
        let mut session = FilletSession::new(&mut k, &mut body).unwrap();
        for face in of_edge {
            let err = session
                .prepare_chamfers_along(&k, &[e], &[size], &[face])
                .unwrap_err();
            assert_eq!(
                err.blend_failure(),
                Some(&BlendFailure::ChamferSizeInvalid),
                "along {face:?}: {err:?}"
            );
            assert_eq!(err.kind(), crate::error::ErrorKind::InvalidInput, "{err:?}");
            assert_eq!(err.entity(), Some(EntityRef::Edge(e)), "{err:?}");
            assert_eq!(err.operation(), OP_ALONG, "{err:?}");
            assert_eq!(
                err.upstream_status(),
                Some(crate::error::SM_ERR_INVALID_INPUT)
            );
        }
    }

    #[test]
    fn a_chain_is_measured_on_its_edges_between_planes_else_at_its_narrowest() {
        let all = |_: usize| Ok(true);
        // none between planes: the narrowest, whichever edge asks
        let w = [1.0, 1.5, 1.2];
        for i in 0..3 {
            assert_eq!(chain_wedge(&w, &[false; 3], i, all).unwrap(), (1.0, false));
        }
        // one between planes: its wedge on the others, narrower or wider than their own
        let planes = [false, false, true];
        assert_eq!(chain_wedge(&w, &planes, 0, all).unwrap(), (1.2, false));
        assert_eq!(chain_wedge(&w, &planes, 1, all).unwrap(), (1.2, false));
        assert_eq!(chain_wedge(&w, &planes, 2, all).unwrap(), (1.2, false));
        // two between planes of different wedges: no one pair, each keeps its own
        let planes = [false, true, true];
        assert_eq!(chain_wedge(&w, &planes, 0, all).unwrap(), (1.0, true));
        assert_eq!(chain_wedge(&w, &planes, 1, all).unwrap(), (1.5, false));
        assert_eq!(chain_wedge(&w, &planes, 2, all).unwrap(), (1.2, false));
        // an edge of another chain or size does not count
        let alone = |other: usize| Ok(other != 0);
        assert_eq!(
            chain_wedge(&w, &[false; 3], 1, alone).unwrap(),
            (1.2, false)
        );
    }

    /// The setback along a face at wedge `w` of a chamfer measured at `a`.
    fn setback(a: f64, [d1, d2]: [f64; 2], w: f64) -> f64 {
        let chamfer = ChamferDefinition::new(ChamferSize::Distances([d1, d2]), a).unwrap();
        let [r1, r2] = chamfer.offsets().unwrap();
        (r2 + r1 * det::cos(w)) / det::sin(w)
    }

    #[test]
    fn equal_sizes_take_the_narrowest_and_unequal_ones_stop_short_of_the_fold() {
        let tilt = det::atan(0.5_f64);
        let widest = 0.5 * crate::math::PI + tilt;
        // equal sizes do not fold: the narrowest, whatever the wedges
        assert_eq!(unfolded_wedge(1.0, [1.528; 2], widest, 0.01), 1.0);
        // the rim's 1 and 2 opening to 116.57 degrees: cos a = (1 + 2 cos w - m sin w)
        // / (2 + cos w), and the setback at the widest station is above the margin, not far
        let (s, c) = det::sin_cos(widest);
        let m = 0.01;
        let a = unfolded_wedge(1.37, [1.0, 2.0], widest, m);
        assert!((det::cos(a) - (1.0 + 2.0 * c - m * s) / (2.0 + c)).abs() < 1e-15);
        let least = setback(a, [1.0, 2.0], widest);
        assert!(least >= m && least < 1.01 * m, "{least}");
        // measured at the narrowest the same chamfer folds
        assert!(setback(1.37, [1.0, 2.0], widest) < 0.0);
        // already past the bound: the narrowest stands
        assert_eq!(unfolded_wedge(1.6, [1.0, 2.0], widest, m), 1.6);
    }

    /// The unit box with its corner at (1, 1) cut off from (1, 0.5) to (0.5, 1), from z = 0
    /// to 1, and its edge that is either the box's square edge on x = 1, y = 0 (a wedge of 90
    /// degrees) or the cut's obtuse edge on x = 1, y = 0.5 (135 degrees).
    fn cut_box(k: &mut Kernel, obtuse: bool) -> (crate::Brep, EdgeId) {
        use crate::curve::curve::Curve;
        let pts = [(0.0, 0.0), (1.0, 0.0), (1.0, 0.5), (0.5, 1.0), (0.0, 1.0)];
        let curves: Vec<Curve> = (0..pts.len())
            .map(|i| {
                let (a, b) = (pts[i], pts[(i + 1) % pts.len()]);
                Curve::from(
                    crate::primitive::api_curves::create_line_segment(
                        crate::math::Vec3::new(a.0, a.1, 0.0),
                        crate::math::Vec3::new(b.0, b.1, 0.0),
                    )
                    .unwrap(),
                )
            })
            .collect();
        let refs: Vec<Option<&Curve>> = curves.iter().map(Some).collect();
        let body =
            crate::sweep::api_brep::create_taper_extrude(k, &refs, 1.0, 0.0, 3, false).unwrap();
        let at = crate::math::Point3::new(1.0, if obtuse { 0.5 } else { 0.0 }, 0.5);
        let e = body
            .edge_list()
            .iter()
            .copied()
            .find(|&e| {
                crate::query::api_queries::edge_closest_point(k, &body, e, at)
                    .unwrap()
                    .closest
                    .distance
                    < 1e-9
            })
            .unwrap();
        (body, e)
    }

    /// #21004: a distance and an angle so small that the second setback, `distance sin(angle)
    /// / sin(wedge + angle)`, is far below the body's tolerance (0.001 and 1e-300: about
    /// 1.4e-303 on the obtuse 135-degree edge, 1e-303 on the square one) is refused as a
    /// distance that small is, `SizeBelowResolution` at the edge, alike along either face;
    /// the same distance at an angle of 22.5 degrees (setback 0.001 on the obtuse edge,
    /// 0.0004 on the square one) still prepares.
    #[test]
    fn a_setback_an_angle_gives_below_resolution_is_refused_alike_along_either_face() {
        use crate::error::blend::BlendFailure;
        let sliver = ChamferSize::DistanceAngle {
            distance: 0.001,
            angle: 1e-300,
        };
        let good = ChamferSize::DistanceAngle {
            distance: 0.001,
            angle: crate::math::PI / 8.0,
        };
        for obtuse in [true, false] {
            let mut k = Kernel::default();
            let (mut body, e) = cut_box(&mut k, obtuse);
            let tolerance = body.tolerance();
            let of_edge = edge::faces(&body, e, None).unwrap();
            assert_eq!(of_edge.len(), 2);
            for face in of_edge {
                let err = FilletSession::new(&mut k, &mut body)
                    .unwrap()
                    .prepare_chamfers_along(&k, &[e], &[sliver], &[face])
                    .unwrap_err();
                let Some(&BlendFailure::SizeBelowResolution { size, tolerance: t }) =
                    err.blend_failure()
                else {
                    panic!("obtuse {obtuse}, along {face:?}: {err:?}");
                };
                // the second setback, not the distance asked: positive, finite, a sliver
                assert!(size > 0.0 && size < 1e-302, "{size}");
                assert_eq!(t, tolerance);
                assert_eq!(err.kind(), crate::error::ErrorKind::InvalidInput, "{err:?}");
                assert_eq!(err.entity(), Some(EntityRef::Edge(e)), "{err:?}");
                assert_eq!(
                    err.operation(),
                    "blend::fillet_executive::session::prepare_chamfers_along"
                );
                assert_eq!(
                    err.upstream_status(),
                    Some(crate::error::SM_ERR_INVALID_INPUT)
                );
                FilletSession::new(&mut k, &mut body)
                    .unwrap()
                    .prepare_chamfers_along(&k, &[e], &[good], &[face])
                    .unwrap();
            }
        }
    }

    #[test]
    fn planar_wedge_noise_within_tolerance_keeps_the_constant_offset_anchor() {
        let all = |_: usize| Ok(true);
        let right = 0.5 * crate::math::PI;
        let size = ChamferSize::Distances([0.2, 0.2]);
        let planes = [false, true, true];

        // 2.5e-11 rad plane-normal noise exceeds chain_wedge's machine-epsilon check,
        // but shifts the chamfer offsets by ~5e-12, far below half a 1e-5 body tolerance.
        let noisy = [right, right, right + 2.5e-11];
        assert_eq!(chain_wedge(&noisy, &planes, 0, all).unwrap(), (right, true));
        assert_eq!(
            planar_anchor_within_tolerance(&noisy, &planes, size, 0.5e-5, all).unwrap(),
            Some(right)
        );

        // A genuine angled cut shifts offsets well past tolerance and stays station-wise.
        let slanted = [right, right, right + 0.075];
        assert_eq!(
            chain_wedge(&slanted, &planes, 0, all).unwrap(),
            (right, true)
        );
        assert_eq!(
            planar_anchor_within_tolerance(&slanted, &planes, size, 0.5e-5, all).unwrap(),
            None
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
