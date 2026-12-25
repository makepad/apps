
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
            Point3::new(0.0, 0.0, 0.0),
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
            Point3::new(0.0, 0.0, 0.0),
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
                        Vec3::new(a.0, a.1, 0.0),
                        Vec3::new(b.0, b.1, 0.0),
                    )
                    .unwrap(),
                )
            })
            .collect();
        let refs: Vec<Option<&Curve>> = curves.iter().map(Some).collect();
        let body =
            crate::sweep::api_brep::create_taper_extrude(k, &refs, 1.0, 0.0, 3, false).unwrap();
        let at = Point3::new(1.0, if obtuse { 0.5 } else { 0.0 }, 0.5);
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

    #[test]
    fn unanchored_chain_wedge_variation_triggers_stationwise_past_tolerance() {
        let right = 0.5 * crate::math::PI;
        let size = ChamferSize::Distances([0.2, 0.2]);
        let tol = 0.5e-5;

        // Constant wedge (or tiny fitting noise well below tolerance) stays constant-offset.
        let uniform = [right, right + 1e-8, right];
        assert!(!unanchored_chain_offsets_vary(&uniform, &[0, 1, 2], size, tol).unwrap());

        // Rim crossing from a flat top (90 deg) onto cylindrical rounds (~31.8 deg) varies
        // far past tolerance and triggers station-wise equal-setback solving (#30528).
        let rim = [right, right, 31.79_f64.to_radians()];
        assert!(unanchored_chain_offsets_vary(&rim, &[0, 1, 2], size, tol).unwrap());
    }

    /// A chain's offsets on curves are one decision for all its edges: offsets of 1, 1 + 2^-16
    /// and 1 + 2 * 2^-16 spread 2^-15 = 3.1e-5, past a 2e-5 tolerance, so no edge takes them,
    /// though the middle one is within the tolerance of each of the others (and was taken from
    /// there before); the first two spread 2^-16 = 1.5e-5, so both take them, whichever comes
    /// first. An edge with none keeps the whole chain straight.
    #[test]
    fn a_chain_s_offsets_on_curves_are_one_decision_for_all_its_edges() {
        // 2^-16, exactly
        let step = 1.0 / 65536.0;
        let r = |x: f64| Some([x, x + 1.0]);
        let three = [r(1.0), r(1.0 + step), r(1.0 + 2.0 * step)];
        for turn in 0..3 {
            let mut order = three;
            order.rotate_left(turn);
            assert!(!chain_takes_curved(order, 2e-5), "{order:?}");
        }
        assert!(chain_takes_curved([r(1.0), r(1.0 + step)], 2e-5));
        assert!(chain_takes_curved([r(1.0 + step), r(1.0)], 2e-5));
        assert!(!chain_takes_curved([r(1.0), None], 2e-5));
    }

    /// The section is exact where both faces turn about one axis or slide along one line, from
    /// their kinds: a cylinder r 2 about z with a plane square to it, a cone, a torus or a
    /// sphere about the same axis, or a plane along it at a line edge; not a slanted plane
    /// (an ellipse), a sphere off the axis, a cone at a line edge, or an axis tilted by 1e-3.
    #[test]
    fn the_section_is_exact_where_both_faces_share_a_turn_or_a_slide() {
        let tol = 1e-6;
        let z = Vec3::new(0.0, 0.0, 1.0);
        let origin = Vec3::new(0.0, 0.0, 0.0);
        let cylinder = Symmetry::Axis {
            origin,
            axis: z,
            cylinder: true,
        };
        let about_z = |origin: Point3, cylinder: bool| Symmetry::Axis {
            origin,
            axis: z,
            cylinder,
        };
        let plane = |x: f64, y: f64, z: f64| Symmetry::Plane {
            normal: Vec3::new(x, y, z).unitize().unwrap(),
        };
        // a circle edge r 2 at z 5
        let rim = Vec3::new(2.0, 0.0, 5.0);
        let span = 4.0;
        assert!(exact_section(
            [cylinder, plane(0.0, 0.0, 1.0)],
            rim,
            span,
            tol
        ));
        assert!(exact_section(
            [
                about_z(Vec3::new(0.0, 0.0, -3.0), false),
                plane(0.0, 0.0, -1.0)
            ],
            rim,
            span,
            tol
        ));
        assert!(exact_section(
            [
                cylinder,
                Symmetry::Sphere {
                    centre: Vec3::new(0.0, 0.0, 7.0)
                }
            ],
            rim,
            span,
            tol
        ));
        assert!(exact_section(
            [
                Symmetry::Sphere {
                    centre: Vec3::new(1.0, 1.0, 1.0)
                },
                plane(1.0, 2.0, 3.0)
            ],
            rim,
            span,
            tol
        ));
        assert!(!exact_section(
            [cylinder, plane(0.0, 0.6, 0.8)],
            rim,
            span,
            tol
        ));
        assert!(!exact_section(
            [
                cylinder,
                Symmetry::Sphere {
                    centre: Vec3::new(0.1, 0.0, 7.0)
                }
            ],
            rim,
            span,
            tol
        ));
        let tilted = Symmetry::Axis {
            origin,
            axis: Vec3::new(1e-3, 0.0, 1.0).unitize().unwrap(),
            cylinder: true,
        };
        assert!(!exact_section([cylinder, tilted], rim, span, tol));
        // a line edge along z at x 2, 10 long, on a plane along z (a flat on a shaft)
        let line = Vec3::new(2.0, 0.0, 5.0);
        assert!(exact_section(
            [cylinder, plane(1.0, 0.0, 0.0)],
            line,
            10.0,
            tol
        ));
        assert!(exact_section(
            [plane(0.0, 1.0, 0.0), cylinder],
            line,
            10.0,
            tol
        ));
        assert!(!exact_section(
            [about_z(origin, false), plane(1.0, 0.0, 0.0)],
            line,
            10.0,
            tol
        ));
        assert!(!exact_section(
            [cylinder, plane(1.0, 0.0, 1e-3)],
            line,
            10.0,
            tol
        ));
    }

    /// A cylinder of radius 1 under a cone falling 0.625 out per 1 up: the wedge at the rim is
    /// `w` with `tan(pi - w) = 0.625`. Setbacks 0.25 and 0.00125 have the offsets
    /// `[(d2 - d1 cos w) / sin w, (d1 - d2 cos w) / sin w]`, about `[0.402, 0.474]`, which
    /// move by less than 1 per radian of `w`. So a wedge 1e-12 off (two arcs of one rim
    /// measured apart) keeps them within 5e-7, and the wedge of a cone falling 0.375 per 1
    /// up, 0.2 rad away, does not.
    #[test]
    fn a_rim_s_arcs_share_offsets_only_where_their_wedges_give_the_same() {
        let size = ChamferSize::Distances([0.25, 0.00125]);
        let w = crate::math::PI - det::atan(0.625);
        assert!(offsets_agree(size, w + 1e-12, w, 0.5e-6));
        let other = crate::math::PI - det::atan(0.375);
        assert!(!offsets_agree(size, other, w, 0.5e-6));
        assert!(!offsets_agree(size, w, other, 0.5e-6));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
