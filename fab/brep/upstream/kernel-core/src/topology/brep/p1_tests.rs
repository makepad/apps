
    use super::*;
    use crate::error::SM_ERR_INVALID_INPUT;
    use crate::geom::a_object;
    use crate::math::det;
    use crate::topology::Region;

    fn cross_body_face(k: &mut Kernel, surface: Surface) -> Brep {
        use crate::geom::tol;
        use crate::topology::brep::p2::ArenaNotifyState;
        use crate::topology::brep::p8::{create_face_from_surface, FaceBuildEnv};
        use crate::topology::brep_cache::{arena_identity, CacheObject};
        use crate::topology::topology_traverser::Marks;

        let mut b =
            crate::topology::brep::p3::new_brep(k, tol::USE_DEFAULT, tol::USE_DEFAULT).unwrap();
        let mut state = ArenaNotifyState::new(&b);
        let mut env = state.env(None);
        let mut marks = Marks::default();
        let key = |f| arena_identity(CacheObject::Face(f));
        let mut fenv = FaceBuildEnv {
            env: &mut env,
            marks: &mut marks,
            this_face: &key,
        };
        create_face_from_surface(
            k,
            &mut b,
            Some(surface),
            &Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0),
            &mut fenv,
        )
        .unwrap();
        assert_eq!(
            (b.faces().len(), b.edges().len(), b.vertices().len()),
            (1, 4, 4)
        );
        b
    }

    fn cross_body_pair(k: &mut Kernel, z: f64) -> (Brep, Brep) {
        use crate::math::Point2;
        use crate::nurbs::{math::CPoint, srf_basic::Surface as NurbSurface};
        use crate::surface::plane::Plane;

        let q = [0.25, -0.25, 0.25];
        let net = (0..3)
            .map(|i| {
                (0..3)
                    .map(|j| CPoint::new(i as f64 / 2.0, j as f64 / 2.0, q[i] + q[j], 1.0))
                    .collect()
            })
            .collect();
        let knots = vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
        let paraboloid = Surface::from(BSplineSurface::from_nurb(
            NurbSurface::new(net, 2, 2, knots.clone(), knots).unwrap(),
            false,
        ));
        let plane = Surface::from(Plane::new(
            Point3::new(0.0, 0.0, z),
            Point3::new(1.0, 0.0, 0.0),
            Point3::new(0.0, 1.0, 0.0),
            Point2::new(1.0, 1.0),
            &Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0),
        ));
        for (u, v) in [(0.0, 0.0), (0.5, 0.5), (1.0, 1.0), (0.25, 0.75)] {
            let uv = Point2::new(u, v);
            assert_eq!(
                paraboloid.evaluate_point(k, uv).unwrap(),
                Point3::new(u, v, (u - 0.5) * (u - 0.5) + (v - 0.5) * (v - 0.5))
            );
            assert_eq!(plane.evaluate_point(k, uv).unwrap(), Point3::new(u, v, z));
        }
        (cross_body_face(k, paraboloid), cross_body_face(k, plane))
    }

    #[test]
    fn brep_intersect_mut_empty_controls_and_point_options() {
        let mut k = Kernel::default();
        // At z = 0 the paraboloid z = (u - 1/2)^2 + (v - 1/2)^2 touches the plane at its
        // apex (1/2, 1/2, 0) only, with both normals along z: no curve, one touching point
        // (WR-74's contact point search). At z = -1/8 they do not meet.
        for z in [0.0, -0.125] {
            for reverse in [false, true] {
                for want_points in [false, true] {
                    let (mut b, mut other) = cross_body_pair(&mut k, z);
                    let (first, second) = if reverse {
                        (&mut other, &mut b)
                    } else {
                        (&mut b, &mut other)
                    };
                    let (curves, points) =
                        brep_intersect_mut(&k, first, second, 1e-6, 2.0, want_points).unwrap();
                    assert!(curves.is_empty());
                    let Some(points) = points else {
                        assert!(!want_points);
                        continue;
                    };
                    assert!(want_points);
                    if z == 0.0 {
                        assert_eq!(points.len(), 1, "{points:?}");
                        let apex = Point3::new(0.5, 0.5, 0.0);
                        assert!((points[0] - apex).length() <= 1e-12, "{points:?}");
                    } else {
                        assert!(points.is_empty(), "{points:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn brep_intersect_mut_transverse_geometry_and_reversal() {
        use crate::curve::curve::CurveKind;

        let mut k = Kernel::default();
        // Real native samples for the same +X/+Y finite-plane parameterization.
        let native_samples = [
            (0.0, Point3::new(0.25, 0.25, 0.12499999999999994)),
            (
                0.17,
                Point3::new(0.5986382760814888, 0.16048491945102275, 0.12500000000000014),
            ),
            (
                0.37,
                Point3::new(0.8533789339730656, 0.4888946399516082, 0.12500000000000017),
            ),
            (
                0.5,
                Point3::new(0.7499999845540126, 0.7500000141604762, 0.12500000000000014),
            ),
            (
                0.83,
                Point3::new(0.160484902323279, 0.5986382191973311, 0.1250000000000001),
            ),
            (1.0, Point3::new(0.25, 0.25, 0.12499999999999994)),
        ];
        for reverse in [false, true] {
            for want_points in [false, true] {
                let (mut b, mut other) = cross_body_pair(&mut k, 0.125);
                let (first, second) = if reverse {
                    (&mut other, &mut b)
                } else {
                    (&mut b, &mut other)
                };
                let (curves, points) =
                    brep_intersect_mut(&k, first, second, 1e-6, 2.0, want_points).unwrap();
                assert_eq!(points, want_points.then(Vec::new));
                assert_eq!(curves.len(), 1);
                let curve = &curves[0];
                assert!(matches!(curve.kind(), CurveKind::BSpline(_)));
                let domain = curve.natural_interval();
                assert_eq!(domain.min(), 0.0);
                assert!((domain.max() - 2.2213861199585656).abs() <= 1e-9 * domain.max());
                for (fraction, expected) in native_samples {
                    let t = domain.min() + (domain.max() - domain.min()) * fraction;
                    let p = curve.evaluate_point(&k, t).unwrap();
                    assert!((0.0..=1.0).contains(&p.x) && (0.0..=1.0).contains(&p.y));
                    assert!((p.z - 0.125).abs() <= 1e-9 * p.z.abs());
                    // The curve approximates the circle on the paraboloid to the
                    // requested 3D approximation tolerance, regardless of orientation.
                    assert!(
                        (det::powi(p.x - 0.5, 2) + det::powi(p.y - 0.5, 2) - 0.125).abs() <= 1e-6
                    );
                    if !reverse {
                        for (actual, expected) in
                            [(p.x, expected.x), (p.y, expected.y), (p.z, expected.z)]
                        {
                            assert!(
                                (actual - expected).abs()
                                    <= 1e-9 * actual.abs().max(expected.abs())
                            );
                        }
                    }
                }
                let start = curve.evaluate_point(&k, domain.min()).unwrap();
                let end = curve.evaluate_point(&k, domain.max()).unwrap();
                assert!((start - end).length() <= 1e-9);
            }
        }
    }

    fn seam_fixture() -> (Brep, EdgeId, [EdgeuseId; 4], [EdgeuseId; 2]) {
        use crate::curve::line::Line;
        use crate::surface::plane::Plane;
        use crate::topology::{Edgeuse, EdgeuseOwner, Faceuse, Loopuse};

        let trim = |x| {
            Curve::from(Line::from_points(
                Point3::new(x, 0.0, 0.0),
                Point3::new(x, 1.0, 0.0),
                2,
            ))
        };
        let mut b = Brep::new();
        let shell = b.add_shell().unwrap();
        let face = b.add_face(shell).unwrap();
        b.face_mut(face).unwrap().surface = Some(Surface::from(Plane::from_normal(
            Point3::ZERO,
            Point3::new(0.0, 0.0, 1.0),
        )));
        let fu = b
            .add_faceuse_record(Faceuse {
                face: Some(face),
                shell: Some(shell),
                ..Faceuse::default()
            })
            .unwrap();
        let lu = b
            .add_loopuse_record(Loopuse {
                faceuse: Some(fu),
                ..Loopuse::default()
            })
            .unwrap();
        let v = b.add_vertex(Point3::ZERO).unwrap();
        let edge = b.add_edge(v, v).unwrap();
        let uses = std::array::from_fn(|i| {
            b.add_edgeuse_record(Edgeuse {
                edge: Some(edge),
                owner: EdgeuseOwner::Loopuse(Some(lu)),
                orientation: if i % 2 == 0 {
                    OrientType::Same
                } else {
                    OrientType::Opposite
                },
                uv_trim_curve: (i % 2 == 0).then(|| trim((i / 2) as f64)),
                ..Edgeuse::default()
            })
            .unwrap()
        });
        b.edge_mut(edge).unwrap().edgeuses = uses.to_vec();
        let previous = std::array::from_fn(|i| {
            b.add_edgeuse_record(Edgeuse {
                orientation: OrientType::Same,
                uv_trim_curve: Some(trim((1 - i) as f64)),
                ..Edgeuse::default()
            })
            .unwrap()
        });
        b.edgeuse_mut(uses[0]).unwrap().cw = Some(previous[0]);
        b.edgeuse_mut(uses[3]).unwrap().cw = Some(previous[1]);
        (b, edge, uses, previous)
    }

    fn redistribute_fixture(b: &mut Brep, edge: EdgeId) -> Result<bool> {
        let trim = Curve::from(crate::curve::line::Line::from_points(
            Point3::ZERO,
            Point3::new(1.0, 0.0, 0.0),
            2,
        ));
        redistribute_seam_uv_trim_curves(
            &Kernel::default(),
            b,
            edge,
            Some(&trim),
            SurfParamType::U,
            &Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0),
        )
    }

    fn seam_sides(b: &Brep, uses: [EdgeuseId; 4]) -> [f64; 2] {
        [uses[0], uses[3]].map(|eu| {
            eu1::uv_trim_curve(b, eu)
                .unwrap()
                .0
                .unwrap()
                .evaluate_point(&Kernel::default(), 0.0)
                .unwrap()
                .x
        })
    }

    #[test]
    fn seam_redistribution_preserves_trims_after_failed_projection() {
        use crate::error::topology::DropStop;
        use crate::surface::surface::p2::{DropCurveFail, DropOutcome};

        for failed_previous in 0..2 {
            let (mut b, edge, uses, previous) = seam_fixture();
            b.edgeuse_mut(previous[failed_previous])
                .unwrap()
                .drop_curve_fail = Some(Box::new(DropCurveFail {
                outcome: DropOutcome::Stopped(DropStop::Step(SM_ERR_INVALID_INPUT)),
                ..DropCurveFail::default()
            }));
            // a neighbour whose trim curve cannot be created swaps nothing (fork 60a8a51)
            assert!(!redistribute_fixture(&mut b, edge).unwrap());
            assert_eq!(seam_sides(&b, uses), [0.0, 1.0]);
        }
    }

    #[test]
    fn an_edge_edge_blend_refuses_an_edge_use_without_edge_as_invalid_input() {
        let k = Kernel::default();
        for missing in 0..2 {
            let (mut b, _, uses, _) = seam_fixture();
            b.edgeuse_mut(uses[missing]).unwrap().edge = None;
            let e =
                create_edge_edge_blend(&k, 0, &mut b, Some(uses[0]), None, Some(uses[1]), 0, None)
                    .unwrap_err();
            assert_eq!(
                e.topology_failure(),
                Some(&TopologyFailure::EdgeuseWithoutEdge),
                "{e}"
            );
            assert_eq!(e.kind(), crate::error::ErrorKind::InvalidInput, "{e}");
            assert!(!e.is_defect(), "{e}");
            assert_eq!(e.sm_status(), Some(SM_ERR_INVALID_INPUT), "{e}");
        }
    }

    #[test]
    fn seam_redistribution_requires_four_uses_and_usable_trims() {
        let (b, edge, uses, previous) = seam_fixture();
        for count in [0, 2, 6] {
            let mut bad = b.clone_standing_for_self().unwrap();
            bad.edge_mut(edge).unwrap().edgeuses = uses.into_iter().cycle().take(count).collect();
            // without its four edge uses nothing is swapped (fork 60a8a51)
            assert!(
                !redistribute_fixture(&mut bad, edge).unwrap(),
                "{count} uses"
            );
        }
        for eu in [uses[0], uses[2], previous[0], previous[1]] {
            let mut bad = b.clone_standing_for_self().unwrap();
            bad.edgeuse_mut(eu).unwrap().uv_trim_curve = Some(Curve::from(BSplineCurve::default()));
            // an end point that cannot be evaluated swaps nothing (fork 60a8a51)
            let before = format!("{bad:?}");
            assert!(!redistribute_fixture(&mut bad, edge).unwrap(), "{eu:?}");
            assert_eq!(format!("{bad:?}"), before);
        }
        for eu in [uses[0], uses[2]] {
            let mut bad = b.clone_standing_for_self().unwrap();
            bad.edgeuse_mut(eu).unwrap().uv_trim_curve = None;
            let before = format!("{bad:?}");
            assert!(redistribute_fixture(&mut bad, edge).is_err());
            assert_eq!(format!("{bad:?}"), before);
        }
        let mut good = b;
        assert!(redistribute_fixture(&mut good, edge).unwrap());
        assert_eq!(seam_sides(&good, uses), [1.0, 0.0]);
        assert!(!redistribute_fixture(&mut good, edge).unwrap());
    }

    fn reflection_fixture() -> (Brep, FaceId, [crate::topology::FaceuseId; 2], [ShellId; 2]) {
        use crate::topology::shell::{ShellMembers, ShellType};
        use crate::topology::Faceuse;

        let mut b = Brep::new();
        let shells = [b.add_shell().unwrap(), b.add_shell().unwrap()];
        let face = b.add_face(shells[0]).unwrap();
        let uses = std::array::from_fn(|i| {
            b.add_faceuse_record(Faceuse {
                face: Some(face),
                shell: Some(shells[i]),
                ..Faceuse::default()
            })
            .unwrap()
        });
        for i in 0..2 {
            b.faceuse_mut(uses[i]).unwrap().mate = Some(uses[1 - i]);
            let shell = b.shell_mut(shells[i]).unwrap();
            shell.shell_type = ShellType::Faceuse;
            shell.members = ShellMembers::Faceuses(vec![uses[i]]);
        }
        b.face_mut(face).unwrap().faceuse = Some(uses[0]);
        (b, face, uses, shells)
    }

    #[test]
    fn reflection_updates_shell_members_and_links() {
        use crate::topology::shell::faceuse_sibling_links;

        let (mut b, face, uses, shells) = reflection_fixture();
        swap_reflection_shells(&mut b, face).unwrap();
        for i in 0..2 {
            assert_eq!(
                b.shell(shells[i]).unwrap().get_faceuses().unwrap(),
                vec![uses[1 - i]]
            );
            assert_eq!(b.faceuse(uses[i]).unwrap().shell, Some(shells[1 - i]));
            assert_eq!(
                faceuse_sibling_links(&b, uses[i]).unwrap(),
                (Some(uses[i]), Some(uses[i]))
            );
        }
        swap_reflection_shells(&mut b, face).unwrap();
        for i in 0..2 {
            assert_eq!(
                b.shell(shells[i]).unwrap().get_faceuses().unwrap(),
                vec![uses[i]]
            );
        }
    }

    #[test]
    fn reflection_rejects_bad_lists_before_mutation() {
        use crate::topology::shell::ShellMembers;

        for bad_member in 0..2 {
            let (mut b, face, uses, shells) = reflection_fixture();
            b.shell_mut(shells[bad_member]).unwrap().members = ShellMembers::Empty;
            let before = format!("{b:?}");
            assert!(swap_reflection_shells(&mut b, face).is_err());
            assert_eq!(format!("{b:?}"), before);
            assert_eq!(b.faceuse(uses[0]).unwrap().shell, Some(shells[0]));
        }
    }

    #[test]
    fn reflection_edgeuses_require_live_members_of_the_edge() {
        let (b, edge, uses, _) = seam_fixture();
        let mut good = b.clone_standing_for_self().unwrap();
        reverse_reflection_edgeuses(&mut good, edge).unwrap();
        assert_eq!(
            good.edge(edge).unwrap().edgeuses,
            [uses[1], uses[0], uses[3], uses[2]]
        );
        for bad_member in 0..4 {
            let mut bad = b.clone_standing_for_self().unwrap();
            bad.edgeuse_mut(uses[bad_member]).unwrap().edge = None;
            assert!(reverse_reflection_edgeuses(&mut bad, edge).is_err());
            assert_eq!(bad.edge(edge).unwrap().edgeuses, uses);
        }
        let mut bad = b;
        bad.edge_mut(edge).unwrap().edgeuses.pop();
        let before = bad.edge(edge).unwrap().edgeuses.clone();
        assert!(reverse_reflection_edgeuses(&mut bad, edge).is_err());
        assert_eq!(bad.edge(edge).unwrap().edgeuses, before);
    }

    #[test]
    fn type_queries() {
        assert!(is_kind_of(TYPE));
        assert!(is_kind_of(a_object::SAG_TYPE));
        assert!(is_kind_of(a_object::TYPE));
        assert!(!is_kind_of(16012));
        assert_eq!(CLASS_STRING, "SmBrep");
    }

    #[test]
    fn region_list_rotates_to_head() {
        let mut b = Brep::new();
        let r: Vec<RegionId> = (0..3)
            .map(|_| {
                b.add_region_record(Region {
                    in_brep: true,
                    ..Region::default()
                })
                .unwrap()
            })
            .collect();
        let off = b
            .add_region_record(Region {
                in_brep: false,
                ..Region::default()
            })
            .unwrap();
        assert_eq!(regions(&b, None).unwrap(), r);
        b.set_region_list_head(Some(r[1]));
        assert_eq!(regions(&b, None).unwrap(), vec![r[1], r[2], r[0]]);
        assert!(!regions(&b, None).unwrap().contains(&off));
        assert!(!is_live_topology_member(&b, None));
    }

    #[test]
    fn votes() {
        let mut rs = Vec::new();
        let mut vs = Vec::new();
        let (a, c) = (Some(RegionId::from_index(0)), Some(RegionId::from_index(1)));
        assert_eq!(find_highest_vote(&rs, &vs).unwrap(), None);
        vote_for_region(&mut rs, &mut vs, a);
        vote_for_region(&mut rs, &mut vs, c);
        vote_for_region(&mut rs, &mut vs, c);
        assert_eq!((rs.clone(), vs.clone()), (vec![a, c], vec![1, 2]));
        assert_eq!(find_highest_vote(&rs, &vs).unwrap(), c);
        vote_for_region(&mut rs, &mut vs, a);
        // ties keep the first
        assert_eq!(find_highest_vote(&rs, &vs).unwrap(), a);
        // the null region is a region of its own; a null winner reads None, as upstream
        vote_for_region(&mut rs, &mut vs, None);
        vote_for_region(&mut rs, &mut vs, None);
        vote_for_region(&mut rs, &mut vs, None);
        assert_eq!((rs.clone(), vs.clone()), (vec![a, c, None], vec![2, 2, 3]));
        assert_eq!(find_highest_vote(&rs, &vs).unwrap(), None);
        assert!(find_highest_vote(&rs, &[1]).is_err());
    }

    /// #13658: a point beside a line has a side; a point beyond either end of it has
    /// none, although the line's nearest point to it is now found (that end).
    #[test]
    fn a_point_beyond_the_end_of_a_curve_has_no_side() {
        use crate::nurbs::b_spline_curve::p1::BSplineCurve;
        let k = Kernel::default();
        let line = Curve::from(
            BSplineCurve::create_line_segment(3, Vec3::new(-1.0, 0.0, 0.0), Vec3::X).unwrap(),
        );
        let side =
            |x: f64, y: f64| find_side_of_curve(&k, &line, Vec3::new(x, y, 0.0), Vec3::Z, 1e-6);
        assert_eq!(side(0.25, 0.5), Ok(false));
        assert_eq!(side(0.25, -0.5), Ok(true));
        let not_once = SolidError::topology(
            OP,
            TopologyFailure::SideUndecided {
                why: SideOpen::BeyondEnd,
            },
        );
        for (x, y) in [(2.0, 0.5), (2.0, -0.5), (-3.0, 1.0), (1.5, 0.0)] {
            assert_eq!(side(x, y), Err(not_once.clone()), "({x}, {y})");
        }
    }

    /// The side of a point whose nearest point is a corner of a closed curve does not
    /// depend on where the curve's seam is. Before #13658 the projection found the
    /// corner when it was inside the curve and nothing when it was the seam.
    #[test]
    fn the_side_of_a_closed_curve_does_not_depend_on_its_seam() {
        use crate::nurbs::b_spline_curve::p1::BSplineCurve;
        use crate::nurbs::crv_basic::Curve as Net;
        use crate::nurbs::math::{CPoint, NOW};
        let k = Kernel::default();
        let square = |points: [(f64, f64); 5]| {
            let controls = points
                .iter()
                .map(|(x, y)| CPoint::new(*x, *y, 0.0, NOW))
                .collect();
            let knots = vec![0.0, 0.0, 1.0, 2.0, 3.0, 4.0, 4.0];
            Curve::from(BSplineCurve::from_nurb(
                Net::new(controls, 1, knots).unwrap(),
                3,
                false,
            ))
        };
        // the unit square, counter-clockwise: its seam at the corner (0, 0), then at (1, 0)
        let seam_at_corner = square([(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0), (0.0, 0.0)]);
        let corner_inside = square([(1.0, 0.0), (1.0, 1.0), (0.0, 1.0), (0.0, 0.0), (1.0, 0.0)]);
        // outside a counter-clockwise square is the right of the walk; (-1, -1) and
        // (-1, -0.5) are nearest the corner (0, 0), (0.5, -1) the bottom edge
        for (x, y) in [(-1.0, -1.0), (-1.0, -0.5), (0.5, -1.0), (2.0, 2.0)] {
            let point = Vec3::new(x, y, 0.0);
            for curve in [&seam_at_corner, &corner_inside] {
                assert_eq!(
                    find_side_of_curve(&k, curve, point, Vec3::Z, 1e-6),
                    Ok(true),
                    "({x}, {y})"
                );
            }
        }
    }

    #[test]
    fn size_estimates_follow_the_context() {
        let mut k = Kernel::default();
        let mut b = Brep::new();
        assert_eq!(b.this_model_size_estimate(&k, false), tol::USE_DEFAULT);
        assert_eq!(
            b.this_model_size_estimate(&k, true),
            tol::MODEL_SIZE_ESTIMATE
        );
        // a B-rep's own estimate and ratio stay off the context
        assert_eq!(b.set_this_model_size_estimate(1000.0), 1.0e-4);
        assert_eq!(b.tolerance(), 1.0e-4);
        assert_eq!(k.context.stored_model_size_estimate(), tol::USE_DEFAULT);
        assert_eq!(k.context.this_zone_tol_3d(), 1.0e-5);
        b.set_this_large_small_size_ratio(7.0);
        assert_eq!(b.this_large_small_size_ratio(&k, false), 7.0);
        assert_eq!(k.context.stored_large_small_size_ratio(), tol::USE_DEFAULT);
        // a B-rep that stores the default follows what the caller set on the context
        let defaulted = Brep::new();
        k.context.set_this_model_size_estimate(0.05);
        k.context.set_this_large_small_size_ratio(3.0);
        assert_eq!(defaulted.this_model_size_estimate(&k, true), 0.05);
        assert_eq!(defaulted.this_large_small_size_ratio(&k, true), 3.0);
        assert_eq!(b.this_model_size_estimate(&k, true), 1000.0);
        assert_eq!(b.this_large_small_size_ratio(&k, true), 7.0);
    }

    #[test]
    fn object_maps() {
        let (a, c) = (
            EntityRef::Face(FaceId::from_index(0)),
            EntityRef::Face(FaceId::from_index(1)),
        );
        let mut map = ObjectMap::new();
        let mut copy = CopyBrepMap::new();
        let mut rev = CopyBrepMap::new();
        set_object_map(a, Some(c), &mut map, Some(&mut copy), Some(&mut rev));
        set_object_map(c, None, &mut map, Some(&mut copy), None);
        assert_eq!(get_object_map(a, &map), Some(c));
        assert_eq!(get_object_map(c, &map), None);
        assert_eq!(copy.get_at(Some(c)).unwrap(), Some(a));
        assert_eq!(rev.get_at(Some(a)).unwrap(), Some(c));
        assert_eq!(copy.len(), 1);
    }

    /// A cylinder of radius 2 about z, periodic in `u`, and the degree 1 UV curve through
    /// `points` at the parameters `params` (clamped: the first and last twice).
    fn cylinder_and_uv_polyline(k: &Kernel, points: &[Point2], params: &[f64]) -> (Surface, Curve) {
        use crate::geom::axis2_placement::Axis2Placement;
        use crate::nurbs::math::{CPoint, NOW, NOZ};
        use crate::surface::cone::Cone;
        let surface = Surface::from(
            Cone::create_canonical_cylinder(k, &Axis2Placement::IDENTITY, 2.0).unwrap(),
        );
        let pw: Vec<CPoint> = points
            .iter()
            .map(|p| CPoint::new(p.x, p.y, NOZ, NOW))
            .collect();
        let mut u = vec![params[0]];
        u.extend_from_slice(params);
        u.push(params[params.len() - 1]);
        let n = pw.len() - 1;
        let c = BSplineCurve::from_data(2, n, n + 2, 1, &pw, &u).unwrap();
        (surface, Curve::from(c))
    }

    /// #21416 review: a split UV piece is moved a period back only where its control polygon
    /// proves it lies wholly past the seam. The reviewer's piece runs from the seam `hi` back
    /// into the domain to `hi - q` at t = 1/16, then out to `hi + q` from t = 1/8 to 1: every
    /// one of the nine samples at i/8 lies at or past `hi`, but the piece crosses the seam
    /// between the first two, so moved by the period its point at 1/16 would be at `lo - q`,
    /// outside the domain. It is left as it is. A piece wholly past the seam, from `hi` to
    /// `hi + q`, is moved back: from `lo` to `lo + q`.
    #[test]
    fn a_uv_piece_crossing_the_seam_between_samples_is_not_moved_a_period() {
        let k = Kernel::default();
        let probe = cylinder_and_uv_polyline(
            &k,
            &[Point2::new(0.0, 0.0), Point2::new(1.0, 0.0)],
            &[0.0, 1.0],
        )
        .0;
        let domain = probe.natural_uv_domain_with_nurb(&k).unwrap();
        assert!(probe.is_periodic(&k, &domain, SurfParamType::U).unwrap());
        let (lo, hi) = (domain.u_interval().min(), domain.u_interval().max());
        let q = (hi - lo) / 4.0;
        let v = 1.0;

        let mut points = vec![Point2::new(hi, v), Point2::new(hi - q, v)];
        let mut params = vec![0.0, 1.0 / 16.0];
        for i in 1..=8 {
            points.push(Point2::new(hi + q, v));
            params.push(f64::from(i) / 8.0);
        }
        let (surface, mut crossing) = cylinder_and_uv_polyline(&k, &points, &params);
        // the nine samples a sampled test reads all lie at or past the seam
        for i in 0..=8 {
            let p = crossing.evaluate_point(&k, f64::from(i) / 8.0).unwrap();
            assert!(p.x >= hi, "sample {i} at {}", p.x);
        }
        uv_into_period(&k, &surface, &mut crossing, None).unwrap();
        let p = crossing.evaluate_point(&k, 1.0 / 16.0).unwrap();
        assert_eq!((p.x, p.y), (hi - q, v));
        let p = crossing.evaluate_point(&k, 1.0).unwrap();
        assert_eq!((p.x, p.y), (hi + q, v));

        let (surface, mut past) = cylinder_and_uv_polyline(
            &k,
            &[Point2::new(hi, v), Point2::new(hi + q, v)],
            &[0.0, 1.0],
        );
        uv_into_period(&k, &surface, &mut past, None).unwrap();
        for (t, u) in [(0.0, lo), (1.0, lo + q)] {
            let p = past.evaluate_point(&k, t).unwrap();
            assert!((p.x - u).abs() <= 1e-12 * hi.abs(), "{t}: {} {u}", p.x);
            assert!((p.y - v).abs() <= 1e-12, "{t}: {}", p.y);
        }
    }

    /// solidcraft#36240: a UV piece cut at the seam whose cut lies a sliver inside the domain
    /// is moved into the period where the cut is within the edge's tolerance of the seam, on
    /// both sides of the domain: each of its points moves by exactly the period. It is left
    /// as it is where the cut is not that near the seam, where the piece reaches further
    /// inside the domain than its cut, and where nothing says it was cut.
    #[test]
    fn a_uv_piece_cut_a_sliver_inside_the_seam_is_moved_a_period() {
        let k = Kernel::default();
        let probe = cylinder_and_uv_polyline(
            &k,
            &[Point2::new(0.0, 0.0), Point2::new(1.0, 0.0)],
            &[0.0, 1.0],
        )
        .0;
        let domain = probe.natural_uv_domain_with_nurb(&k).unwrap();
        let (lo, hi) = (domain.u_interval().min(), domain.u_interval().max());
        let period = hi - lo;
        let (sliver, reach, q) = (2e-7, 1e-5, period / 8.0);
        for (side, out) in [(hi, 1.0), (lo, -1.0)] {
            let start = side - out * sliver;
            let end = side + out * q;
            let cut = Point2::new(start, 1.0);
            let dented = side - out * 3.0 * sliver;
            for (middle, split, moved) in [
                (side + out * q / 2.0, Some((cut, reach)), true),
                (side + out * q / 2.0, Some((cut, sliver / 2.0)), false),
                (dented, Some((cut, reach)), false),
                (side + out * q / 2.0, None, false),
            ] {
                let us = [start, middle, end];
                let (surface, mut piece) = cylinder_and_uv_polyline(
                    &k,
                    &us.map(|u| Point2::new(u, 1.0)),
                    &[0.0, 0.5, 1.0],
                );
                uv_into_period(&k, &surface, &mut piece, split).unwrap();
                let by = if moved { -out * period } else { 0.0 };
                for (t, u) in [0.0, 0.5, 1.0].into_iter().zip(us) {
                    let p = piece.evaluate_point(&k, t).unwrap();
                    assert!(
                        (p.x - (u + by)).abs() <= 1e-12 * hi.abs(),
                        "side {side}, {split:?}, {middle}, {t}: {} {}",
                        p.x,
                        u + by
                    );
                    assert!((p.y - 1.0).abs() <= 1e-12, "{t}: {}", p.y);
                }
            }
        }
    }

    #[test]
    fn actual_interval_extensions_report_unproved_history_without_changing_geometry() {
        use crate::geom::context::{Context, NotifyCallback};
        use crate::geom::object::BoundaryEdit;
        use crate::surface::plane::Plane;
        use crate::topology::brep::p2::ArenaNotifyState;
        use std::sync::{Arc, Mutex};

        type Legacy = (NotifyOperation, ObjectRef, [Option<ObjectRef>; 3]);
        #[derive(Debug)]
        struct Observer {
            opt_in: bool,
            legacy: Arc<Mutex<Vec<Legacy>>>,
            changed: Arc<Mutex<Vec<ObjectKey>>>,
        }
        impl NotifyCallback for Observer {
            fn execute(
                &mut self,
                operation: NotifyOperation,
                caller: ObjectRef,
                first: Option<ObjectRef>,
                second: Option<ObjectRef>,
                third: Option<ObjectRef>,
            ) -> Result<()> {
                self.legacy
                    .lock()
                    .unwrap()
                    .push((operation, caller, [first, second, third]));
                Ok(())
            }
            fn reserve_boundary_edit(&mut self, _work: usize) -> bool {
                self.opt_in
            }
            fn boundary_edit(&mut self, event: BoundaryEdit) {
                if let BoundaryEdit::UncertifiedExtentChanged { edge } = event {
                    self.changed.lock().unwrap().push(edge.key);
                }
            }
        }

        let fixture = |opt_in| {
            let mut k = Kernel::default();
            let mut b = cross_body_face(
                &mut k,
                Surface::from(Plane::new(
                    Point3::ZERO,
                    Vec3::X,
                    Vec3::Y,
                    Point2::new(1.0, 1.0),
                    &Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0),
                )),
            );
            let selected = b.edge_list()[0];
            let original = edge::interval(&b, selected).unwrap();
            let shortened =
                Extent1d::from_min_max(original.evaluate(0.25), original.evaluate(0.75));
            edge::set_interval(&mut b, selected, &shortened).unwrap();
            let (Some(start), Some(end)) = edge::start_end_vertices(&b, selected).unwrap() else {
                panic!("the square's edge has two end vertices");
            };
            let legacy = Arc::new(Mutex::new(Vec::new()));
            let changed = Arc::new(Mutex::new(Vec::new()));
            let mut context = Context::default();
            context.set_user_notify_callback(Some(Box::new(Observer {
                opt_in,
                legacy: legacy.clone(),
                changed: changed.clone(),
            })));
            let mut state = ArenaNotifyState::new(&b);
            let mut env = state.env(Some(&mut context));
            let selected_key = (env.key_of)(EntityRef::Edge(selected)).key;
            update_vertex_edge_intervals(&k, &mut b, &mut env, start).unwrap();
            update_vertex_edge_intervals(&k, &mut b, &mut env, end).unwrap();
            assert_eq!(
                edge::interval(&b, selected).unwrap(),
                original,
                "the existing line drop extends both ends back to the square vertices"
            );
            let mut bits = Vec::new();
            for current in b.edge_list() {
                let iv = edge::interval(&b, *current).unwrap();
                bits.extend([
                    iv.min().to_bits(),
                    iv.max().to_bits(),
                    edge::tolerance(&b, *current).unwrap().to_bits(),
                ]);
                let curve = edge::curve(&b, *current).unwrap().unwrap();
                for t in [iv.min(), iv.evaluate(0.5), iv.max()] {
                    let p = curve.evaluate_point(&k, t).unwrap();
                    bits.extend([p.x.to_bits(), p.y.to_bits(), p.z.to_bits()]);
                }
            }
            for current in b.vertex_list() {
                let p = vertex::point(&b, *current).unwrap();
                bits.extend([
                    p.x.to_bits(),
                    p.y.to_bits(),
                    p.z.to_bits(),
                    vertex::tolerance(&b, *current).unwrap().to_bits(),
                ]);
            }
            let legacy = legacy.lock().unwrap().clone();
            let changed = changed.lock().unwrap().clone();
            (bits, legacy, changed, selected_key)
        };
        let ordinary = fixture(false);
        let observed = fixture(true);
        assert_eq!(
            ordinary.0, observed.0,
            "optional history leaves all edge/vertex geometry bits unchanged"
        );
        assert_eq!(
            ordinary.1, observed.1,
            "old notifications retain the same identities, payloads and order"
        );
        assert!(
            ordinary.2.is_empty(),
            "an observer that opts out receives no new payload"
        );
        assert_eq!(
            observed.2,
            vec![observed.3, observed.3],
            "both actual endpoint extensions invalidate the selected edge"
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
