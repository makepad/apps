
    use super::*;

    #[test]
    fn boolean_live_faces_receive_decisions_on_both_operands() {
        use crate::primitive::api_primitives::create_box;
        let mut k = Kernel::default();
        let mut outer = create_box(&mut k, Point3::ZERO, 10.0, 10.0, 10.0).unwrap();
        let mut inner = create_box(&mut k, Point3::new(2.0, 2.0, 2.0), 2.0, 2.0, 2.0).unwrap();
        let kernels = BooleanKernels {
            primary: &mut k,
            other: None,
        };
        let candidates = [
            bp::faces(&outer, None).unwrap(),
            bp::faces(&inner, None).unwrap(),
        ];
        let mut faces = Faces::default();
        decide_live_faces(
            &kernels,
            &mut outer,
            &mut inner,
            BooleanOperation::Difference,
            &mut faces,
            &candidates,
        )
        .unwrap();
        assert_eq!(faces.keep.len(), outer.face_list().len());
        assert_eq!(faces.other_keep.len(), inner.face_list().len());
        assert!(faces.delete.is_empty());
        assert!(faces.other_delete.is_empty());
        // A second completion pass preserves every existing decision.
        let before = (faces.keep.clone(), faces.other_keep.clone());
        decide_live_faces(
            &kernels,
            &mut outer,
            &mut inner,
            BooleanOperation::Difference,
            &mut faces,
            &candidates,
        )
        .unwrap();
        assert_eq!((faces.keep, faces.other_keep), before);
    }

    /// #38338: two boxes that share a face, both faces undecided. Cut from each other they face
    /// opposite ways, so the difference keeps one copy: the primary's, whether it was decided or
    /// left undecided (it then stays), and the other's only where the primary's is deleted. With
    /// both kept the wall would be there twice. Two that face the same way both go.
    #[test]
    fn a_coincident_pair_left_undecided_keeps_one_copy() {
        use crate::primitive::api_primitives::create_box;
        // the face of `b` in the plane x = 10
        let at_ten = |k: &Kernel, b: &Brep| -> FaceId {
            let faces = bp::faces(b, None).unwrap();
            let on = |f: &FaceId| {
                let points = face_boundary_points(k, b, *f).unwrap();
                points.iter().all(|p| (p.x - 10.0).abs() < 1e-9)
            };
            faces.into_iter().find(on).unwrap()
        };
        let mut k = Kernel::default();
        let mut a = create_box(&mut k, Point3::ZERO, 10.0, 10.0, 10.0).unwrap();
        let mut beside = create_box(&mut k, Point3::new(10.0, 0.0, 0.0), 10.0, 10.0, 10.0).unwrap();
        let mut inside = create_box(&mut k, Point3::new(5.0, 0.0, 0.0), 5.0, 10.0, 10.0).unwrap();
        let (fa, fb, fi) = (at_ten(&k, &a), at_ten(&k, &beside), at_ten(&k, &inside));
        let kernels = BooleanKernels {
            primary: &mut k,
            other: None,
        };
        let mut decided = |other: &mut Brep, candidates: [Vec<FaceId>; 2], mut faces: Faces| {
            decide_live_faces(
                &kernels,
                &mut a,
                other,
                BooleanOperation::Difference,
                &mut faces,
                &candidates,
            )
            .unwrap();
            faces
        };

        let both = decided(&mut beside, [vec![fa], vec![fb]], Faces::default());
        assert_eq!(both.keep, vec![fa]);
        assert!(both.delete.is_empty() && both.other_keep.is_empty());
        assert_eq!(both.other_delete, vec![fb]);

        let left = decided(&mut beside, [Vec::new(), vec![fb]], Faces::default());
        assert!(left.keep.is_empty() && left.other_keep.is_empty());
        assert_eq!(left.other_delete, vec![fb]);

        let deleted = Faces {
            delete: vec![fa],
            ..Faces::default()
        };
        let made = decided(&mut beside, [vec![fa], vec![fb]], deleted);
        assert_eq!((made.delete, made.other_keep), (vec![fa], vec![fb]));
        assert!(made.keep.is_empty() && made.other_delete.is_empty());

        let same = decided(&mut inside, [vec![fa], vec![fi]], Faces::default());
        assert!(same.keep.is_empty() && same.other_keep.is_empty());
        assert_eq!((same.delete, same.other_delete), (vec![fa], vec![fi]));
    }

    #[test]
    fn live_face_completion_only_visits_candidates_and_preserves_inconclusive_faces() {
        use crate::primitive::api_primitives::create_box;
        let mut k = Kernel::default();
        let mut outer = create_box(&mut k, Point3::ZERO, 10.0, 10.0, 10.0).unwrap();
        let mut inner = create_box(&mut k, Point3::new(2.0, 2.0, 2.0), 2.0, 2.0, 2.0).unwrap();
        let selected = outer.face_list()[0];
        let inconclusive = outer.face_list()[1];
        // A face whose interior cannot be computed supplies no additional proof.
        outer.face_mut(inconclusive).unwrap().surface = None;
        let kernels = BooleanKernels {
            primary: &mut k,
            other: None,
        };
        let candidates = [vec![selected, inconclusive], Vec::new()];
        let mut faces = Faces::default();
        decide_live_faces(
            &kernels,
            &mut outer,
            &mut inner,
            BooleanOperation::Difference,
            &mut faces,
            &candidates,
        )
        .unwrap();
        assert_eq!(faces.keep, vec![selected]);
        assert!(faces.delete.is_empty());
        assert!(faces.other_keep.is_empty());
        assert!(faces.other_delete.is_empty());
        // Construction merges keep their existing policy, even with candidates.
        let mut construction = Faces::default();
        for operation in [
            BooleanOperation::Union,
            BooleanOperation::Intersection,
            BooleanOperation::Merge,
            BooleanOperation::PartialMerge,
            BooleanOperation::Slice,
            BooleanOperation::ExclusiveOr,
        ] {
            decide_live_faces(
                &kernels,
                &mut outer,
                &mut inner,
                operation,
                &mut construction,
                &candidates,
            )
            .unwrap();
        }
        assert!(construction.keep.is_empty());
        assert!(construction.delete.is_empty());
        assert!(construction.other_keep.is_empty());
        assert!(construction.other_delete.is_empty());
    }

    #[test]
    fn paired_mark_contexts_survive_a_failing_action() {
        {
            let mut first = Kernel::default();
            let mut second = Kernel::default();
            first.context.set_doing_boolean(true);
            let mut kernels = BooleanKernels {
                primary: &mut first,
                other: Some(&mut second),
            };
            let mut lock = kernels
                .mark_action(|contexts| MarkLock::new_pair(contexts, 0, 1))
                .unwrap();
            let marks = (lock.mark_type1(), lock.mark_type2());
            let before = (
                kernels.primary.context.current_mark(marks.0),
                kernels.other().context.current_mark(marks.1),
            );
            let result: Result<()> = kernels.mark_action(|contexts| {
                lock.new_mark(contexts)?;
                Err(SolidError::sm_err("test"))
            });
            assert!(result.is_err());
            assert!(kernels.primary.context.doing_boolean());
            assert!(!kernels.other().context.doing_boolean());
            assert_ne!(kernels.primary.context.current_mark(marks.0), before.0);
            assert_ne!(kernels.other().context.current_mark(marks.1), before.1);
            kernels
                .mark_action(|contexts| lock.release(contexts))
                .unwrap();
            assert!(!kernels.primary.context.is_mark_locked(marks.0));
            assert!(!kernels.other().context.is_mark_locked(marks.1));
        }
    }

    #[test]
    fn completion_reports_actual_consumption_before_late_cache_failure() {
        for operation in [BooleanOperation::Difference, BooleanOperation::PartialMerge] {
            for keep in [false, true] {
                for late in [0, 1, 2] {
                    let mut kernel = Kernel::default();
                    kernel.context.set_doing_boolean(true);
                    let mut kernels = BooleanKernels {
                        primary: &mut kernel,
                        other: None,
                    };
                    let mut primary = Some(Brep::new());
                    let mut other = Some(Brep::new());
                    let options = MergeOptions {
                        keep_other_brep: keep,
                        ..MergeOptions::default()
                    };
                    let mut called = false;
                    let result = finish_boolean(
                        &mut kernels,
                        &mut primary,
                        &mut other,
                        options,
                        operation,
                        |_| {
                            called = true;
                            match late {
                                0 => Ok(()),
                                1 => Err(SolidError::sm_err("test::cache")),
                                _ => Err(SolidError::unported(
                                    "topology::brep::p2::delete_stale_caches",
                                    "topology.brep_p2",
                                )),
                            }
                        },
                    );
                    assert!(called);
                    assert!(primary.is_some());
                    assert_eq!(
                        other.is_none(),
                        !keep && operation != BooleanOperation::PartialMerge
                    );
                    // DeleteStaleCaches' ordinary failure is passed on too (WR-658,
                    // tangency-labs/smlib e7ebc8d), before the boolean flag is cleared
                    assert_eq!(result.is_err(), late != 0);
                    assert_eq!(kernels.primary.context.doing_boolean(), late != 0);
                }
            }
        }
    }

    /// #17118: the bound on how far a cylinder or cone face strays from a plane covers the
    /// whole face, not only its boundary points. `on` gives points of the cone over a box of
    /// angles (radians from the x axis) and heights; `exact` is the largest distance from the
    /// plane over that box.
    #[test]
    fn a_cone_face_bound_covers_the_face_between_its_boundary_points() {
        let z = Vec3::new(0.0, 0.0, 1.0);
        let on = |r: f64, tan: f64, ts: &[f64], hs: &[f64]| -> Vec<Vec3> {
            let mut out = Vec::new();
            for &t in ts {
                for &h in hs {
                    let rh = r + tan * h;
                    out.push(Vec3::new(rh * det::cos(t), rh * det::sin(t), h));
                }
            }
            out
        };
        let x = Vec3::new(1.0, 0.0, 0.0);
        // a sliver of a cylinder of radius 5 beside the plane x = 5, tangent along y = 0
        let sliver = on(5.0, 0.0, &[0.0, 1e-3], &[0.0, 10.0]);
        let cylinder = (Vec3::new(0.0, 0.0, 0.0), z, 5.0, 0.0);
        let tangent = (Vec3::new(5.0, 0.0, 0.0), x);
        let exact = 5.0 * (1.0 - det::cos(1e-3_f64));
        let bound = cone_box_gap(cylinder, tangent, &sliver, 0.0).unwrap();
        assert!(bound >= exact && bound < exact + 1e-12, "{bound} {exact}");
        // the plane x = 4.99 cuts into the cylinder: the face's corners lie on it, but the
        // face's middle, at y = 0, lies 0.01 beyond it
        let t = det::acos(4.99_f64 / 5.0);
        let chord = on(5.0, 0.0, &[-t, t], &[0.0, 10.0]);
        let cutting = (Vec3::new(4.99, 0.0, 0.0), x);
        assert!(chord
            .iter()
            .all(|&p| (p - cutting.0).dot(cutting.1).abs() < 1e-12));
        let bound = cone_box_gap(cylinder, cutting, &chord, 0.0).unwrap();
        assert!(bound >= 0.01 - 1e-12, "{bound}");
        // the edges' tolerance widens the box
        let widened = cone_box_gap(cylinder, tangent, &sliver, 1e-5).unwrap();
        assert!(widened > exact, "{widened}");
        // a cone of radius 5 + h / 2 beside its tangent plane along y = 0
        let cone = (Vec3::new(0.0, 0.0, 0.0), z, 5.0, 0.5);
        let normal = Vec3::new(1.0, 0.0, -0.5) * (1.0 / 1.25_f64.sqrt());
        let sliver = on(5.0, 0.5, &[0.0, 1e-3], &[0.0, 4.0]);
        let exact = 7.0 * (1.0 - det::cos(1e-3_f64)) / 1.25_f64.sqrt();
        let bound = cone_box_gap(cone, (Vec3::new(5.0, 0.0, 0.0), normal), &sliver, 0.0).unwrap();
        assert!(bound >= exact && bound < exact + 1e-12, "{bound} {exact}");
        // a boundary that reaches a quarter turn from its mean direction is not bounded
        let wide = on(5.0, 0.0, &[-1.6, 0.0, 1.6], &[0.0, 10.0]);
        assert_eq!(cone_box_gap(cylinder, tangent, &wide, 0.0), None);
    }

    /// The interior of a cubic with both ends on a plane need not lie on it. A
    /// patch's certificate must enclose that bow, and must restrict the net to the
    /// face's UV domain rather than bounding the whole parent surface.
    #[test]
    fn a_spline_patch_plane_bound_covers_the_interior_and_uses_the_face_domain() {
        use crate::geom::extent2d::Extent2d;
        use crate::nurbs::b_spline_curve::KnotType;
        use crate::nurbs::b_spline_surface::p1::{BSplineSurfaceForm, CanonicalSurfaceData};
        use crate::nurbs::b_spline_surface::BSplineSurface;
        use crate::surface::surface::Surface;

        let k = Kernel::default();
        let make = |heights: [f64; 4]| {
            let mut points = Vec::new();
            for x in [0.0, 1.0] {
                for (i, &z) in heights.iter().enumerate() {
                    points.push(Point3::new(x, i as f64 / 3.0, z));
                }
            }
            Surface::from(
                BSplineSurface::create_canonical(&CanonicalSurfaceData {
                    u_degree: 1,
                    v_degree: 3,
                    control_points: &points,
                    form: BSplineSurfaceForm::Unspecified,
                    u_multiplicities: &[2, 2],
                    v_multiplicities: &[4, 4],
                    u_knots: &[0.0, 1.0],
                    v_knots: &[0.0, 1.0],
                    knot_type: KnotType::PiecewiseBezierKnots,
                    weights: None,
                    uv_domain: None,
                })
                .unwrap(),
            )
        };
        let full = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        // z(v) = 12e-6 v(1-v), whose maximum is 3e-6, not zero.
        let bow = make([0.0, 4e-6, 4e-6, 0.0]);
        let gap = spline_patch_gap_to_plane(&k, &bow, &full, Vec3::ZERO, Vec3::Z)
            .unwrap()
            .unwrap();
        assert!((3e-6..5e-6).contains(&gap), "{gap}");
        // z(v) = v^3; only the face v in [0, .01] lies within 1.01e-6.
        let cubic = make([0.0, 0.0, 0.0, 1.0]);
        let thin = Extent2d::from_bounds(0.0, 0.0, 1.0, 0.01);
        let gap = spline_patch_gap_to_plane(&k, &cubic, &thin, Vec3::ZERO, Vec3::Z)
            .unwrap()
            .unwrap();
        assert!((1e-6..1.01e-6).contains(&gap), "{gap}");
        let whole = spline_patch_gap_to_plane(&k, &cubic, &full, Vec3::ZERO, Vec3::Z)
            .unwrap()
            .unwrap();
        assert!(whole >= 1.0, "{whole}");
    }

    /// The profile has z(t) = 12e-6 t(1-t). Sweeping it through a full
    /// turn leaves its interior maximum at 3e-6 although both rims have z = 0.
    #[test]
    fn a_revolution_face_gap_covers_the_spline_profile_between_its_rims() {
        use crate::curve::curve::Curve;
        use crate::nurbs::b_spline_curve::{
            BSplineCurve, BSplineCurveForm, CanonicalData, KnotType,
        };
        use crate::surface::surf_of_revolution::SurfOfRevolution;
        use crate::surface::surface::{Surface, SurfaceKind};

        let k = Kernel::default();
        let points = [
            Point3::new(1.0, 0.0, 0.0),
            Point3::new(2.0, 0.0, 4e-6),
            Point3::new(3.0, 0.0, 4e-6),
            Point3::new(4.0, 0.0, 0.0),
        ];
        let profile = Curve::from(
            BSplineCurve::create_canonical(&CanonicalData {
                dim: 3,
                degree: 3,
                control_points: &points,
                form: BSplineCurveForm::Unspecified,
                knot_multiplicities: &[4, 4],
                knots: &[0.0, 1.0],
                knot_type: KnotType::PiecewiseBezierKnots,
                weights: None,
                trim: None,
            })
            .unwrap(),
        );
        for swap in [false, true] {
            let surface = Surface::from(
                SurfOfRevolution::create_canonical(&k, profile.clone(), Vec3::ZERO, Vec3::Z, swap)
                    .unwrap(),
            );
            assert!(matches!(surface.kind(), SurfaceKind::SurfOfRevolution(_)));
            let domain = surface.natural_uv_domain_with_nurb(&k).unwrap();
            let gap = spline_patch_gap_to_plane(&k, &surface, &domain, Vec3::ZERO, Vec3::Z)
                .unwrap()
                .unwrap();
            assert!((3e-6..5e-6).contains(&gap), "{gap}");
            // A full revolution reaches x = -4 too, not only the profile at x > 0.
            let radial = spline_patch_gap_to_plane(&k, &surface, &domain, Vec3::ZERO, Vec3::X)
                .unwrap()
                .unwrap();
            assert!(radial >= 4.0, "{radial}");
        }
    }

    /// #17118: a face counts as a copy of part of its partner only when its boundary lies within
    /// the partner face's edges, not only on its plane. The partner here is the top face of a
    /// 10 mm cube; a strip whose points run 2 mm past its edge, still on its plane, is refused.
    #[test]
    fn a_tangent_patch_must_lie_within_its_partner_faces_edges() {
        use crate::math::Point3;
        use crate::primitive::api_primitives::create_box;
        let mut k = Kernel::default();
        let b = create_box(&mut k, Point3::new(0.0, 0.0, 0.0), 10.0, 10.0, 10.0).unwrap();
        let top = b
            .faces()
            .ids()
            .find(|&f| {
                crate::topology::face::p4::vertices(&b, f, None, false, None)
                    .unwrap()
                    .iter()
                    .all(|&v| (vertex::point(&b, v).unwrap().z - 10.0).abs() < 1e-9)
            })
            .unwrap();
        let tol = face::tolerance(&b, top).unwrap();
        let at = |x: f64, y: f64| Vec3::new(x, y, 10.0);
        // inside, on an edge and at a corner
        let within = [at(5.0, 5.0), at(10.0, 5.0), at(10.0, 10.0), at(1.0, 9.0)];
        assert!(points_in_face(&k, &b, top, &within, tol).unwrap());
        // the same strip running on past the edge at x = 10
        let past = [at(5.0, 5.0), at(10.0, 5.0), at(12.0, 5.0)];
        assert!(!points_in_face(&k, &b, top, &past, tol).unwrap());
    }

    /// #17118: a tangent patch waiting for its partner is revisited once a later patch
    /// classifies that partner. `P1` waits for `Q`; the next patch deletes `Q`, because its
    /// partner `P2` is kept; on the second pass `P1` is kept, as the copy of a deleted face.
    /// A single pass in list order would leave `P1` to the ray.
    #[test]
    fn a_tangent_patch_waiting_for_its_partner_is_resolved_on_a_later_pass() {
        let mut first = Kernel::default();
        let mut second = Kernel::default();
        first.context.set_doing_boolean(true);
        let mut kernels = BooleanKernels {
            primary: &mut first,
            other: Some(&mut second),
        };
        let mut lock = kernels
            .mark_action(|contexts| MarkLock::new_pair(contexts, 0, 1))
            .unwrap();
        kernels
            .mark_action(|contexts| lock.new_mark(contexts))
            .unwrap();
        let marks = (lock.mark_type1(), lock.mark_type2());
        let (p1, p2, q) = (
            FaceId::from_index(1),
            FaceId::from_index(2),
            FaceId::from_index(3),
        );
        let mut state = ManifoldState::default();
        state
            .primary_marks
            .mark(kernels.primary, Entity::Face(p2), marks.0);
        let mut faces = Faces {
            keep: vec![p2],
            tangent_patches: vec![
                TangentPatch {
                    reverse: false,
                    pf: p1,
                    of: q,
                    keep: Some(true),
                },
                TangentPatch {
                    reverse: true,
                    pf: p2,
                    of: q,
                    keep: Some(true),
                },
            ],
            ..Faces::default()
        };
        resolve_tangent_patches(&kernels, &mut state, &mut faces, marks);
        assert!(state
            .primary_marks
            .is_marked(kernels.primary, Entity::Face(p1), marks.0));
        assert!(state
            .other_marks
            .is_marked(kernels.other(), Entity::Face(q), marks.1));
        assert_eq!(faces.keep, [p2, p1]);
        assert_eq!(faces.other_delete, [q]);
        assert!(faces.delete.is_empty() && faces.other_keep.is_empty());
        assert!(faces.tangent_patches.is_empty());
        kernels
            .mark_action(|contexts| lock.release(contexts))
            .unwrap();
    }

    /// #21931: where the operation keeps no copy of coincident faces, a patch whose partner is
    /// kept stays (it bounds the film between them), one whose partner is deleted goes, and a
    /// patch of the other body that stays is recorded with its partner.
    #[test]
    fn a_tangent_patch_with_no_copy_kept_stays_beside_a_kept_partner_only() {
        let mut first = Kernel::default();
        let mut second = Kernel::default();
        first.context.set_doing_boolean(true);
        let mut kernels = BooleanKernels {
            primary: &mut first,
            other: Some(&mut second),
        };
        let mut lock = kernels
            .mark_action(|contexts| MarkLock::new_pair(contexts, 0, 1))
            .unwrap();
        kernels
            .mark_action(|contexts| lock.new_mark(contexts))
            .unwrap();
        let marks = (lock.mark_type1(), lock.mark_type2());
        let (kept, deleted, q1, q2) = (
            FaceId::from_index(1),
            FaceId::from_index(2),
            FaceId::from_index(3),
            FaceId::from_index(4),
        );
        let mut state = ManifoldState::default();
        let patch = |pf, of| TangentPatch {
            reverse: true,
            pf,
            of,
            keep: Some(false),
        };
        let mut faces = Faces {
            keep: vec![kept],
            delete: vec![deleted],
            tangent_patches: vec![patch(kept, q1), patch(deleted, q2)],
            ..Faces::default()
        };
        resolve_tangent_patches(&kernels, &mut state, &mut faces, marks);
        assert_eq!(faces.other_keep, [q1]);
        assert_eq!(faces.other_delete, [q2]);
        assert_eq!(faces.kept_patches, [(q1, kept)]);
        assert!(faces.tangent_patches.is_empty());
        kernels
            .mark_action(|contexts| lock.release(contexts))
            .unwrap();
    }

    /// Reverse-order dependency chain and mixed forward/backward wakes match pass-by-pass
    /// fixed-point order while resolving in O((P + F) log(P + F)) time (#35730).
    #[test]
    fn resolve_tangent_patches_matches_pass_order_on_reverse_chain() {
        let mut first = Kernel::default();
        let mut second = Kernel::default();
        first.context.set_doing_boolean(true);
        let mut kernels = BooleanKernels {
            primary: &mut first,
            other: Some(&mut second),
        };
        let mut lock = kernels
            .mark_action(|contexts| MarkLock::new_pair(contexts, 0, 1))
            .unwrap();
        kernels
            .mark_action(|contexts| lock.new_mark(contexts))
            .unwrap();
        let marks = (lock.mark_type1(), lock.mark_type2());

        // Chain of alternating primary <-> other patches stored in reverse dependency order,
        // plus an unresolvable patch, a `keep: None` patch, and a forward wake in pass 1.
        let n = 500u32;
        let mut patches = Vec::new();
        for i in (0..n).rev() {
            let p_cur = FaceId::from_index(i + 1);
            let p_next = FaceId::from_index(i + 2);
            let q_cur = FaceId::from_index(i + 1);
            // p_cur depends on q_cur (reverse = false), q_cur depends on p_next (reverse = true)
            patches.push(TangentPatch {
                reverse: false,
                pf: p_cur,
                of: q_cur,
                keep: Some(true),
            });
            patches.push(TangentPatch {
                reverse: true,
                pf: p_next,
                of: q_cur,
                keep: Some(true),
            });
        }
        // Extra forward-wake pair: once p_1 resolves, q_extra (placed after it) wakes in the same pass.
        let q_extra = FaceId::from_index(n + 10);
        patches.push(TangentPatch {
            reverse: true,
            pf: FaceId::from_index(1),
            of: q_extra,
            keep: Some(false),
        });
        patches.push(TangentPatch {
            reverse: false,
            pf: FaceId::from_index(n + 20),
            of: FaceId::from_index(n + 20),
            keep: None,
        });
        patches.push(TangentPatch {
            reverse: true,
            pf: FaceId::from_index(n + 30),
            of: FaceId::from_index(n + 31),
            keep: Some(true),
        });

        let seed = FaceId::from_index(n + 1);
        let mut state = ManifoldState::default();
        let mut faces = Faces {
            keep: vec![seed],
            tangent_patches: patches,
            ..Faces::default()
        };
        resolve_tangent_patches(&kernels, &mut state, &mut faces, marks);

        // Seed is kept; each reverse=true patch with keep=true deletes q_i, which causes the
        // reverse=false patch with keep=true to keep p_i in strict descending order n..=1.
        let mut expected_keep = vec![seed];
        for i in (1..=n).rev() {
            expected_keep.push(FaceId::from_index(i));
        }
        let expected_other_delete: Vec<FaceId> = (1..=n).rev().map(FaceId::from_index).collect();
        assert_eq!(faces.keep, expected_keep);
        assert!(faces.delete.is_empty());
        assert_eq!(faces.other_delete, expected_other_delete);
        // p_1 is kept and keep=false -> q_extra is kept with partner p_1.
        assert_eq!(faces.other_keep, vec![q_extra]);
        assert_eq!(faces.kept_patches, vec![(q_extra, FaceId::from_index(1))]);
        assert!(faces.tangent_patches.is_empty());

        kernels
            .mark_action(|contexts| lock.release(contexts))
            .unwrap();
    }

    #[test]
    fn slice_keeps_a_coincident_pair_on_the_sheet_same_side_only() {
        // issue #528: against a sheet (void on both sides) a coincident pair is either
        // non-solid or on opposite sides, which the difference rule always keeps
        for (same_side, non_solid) in [(false, false), (false, true), (true, false)] {
            let difference = Some(!same_side || non_solid);
            assert_eq!(
                coincident_keep(BooleanOperation::Difference, same_side, non_solid, None),
                difference
            );
            // a primary face not bounding material keeps the difference rule
            assert_eq!(
                coincident_keep(BooleanOperation::Slice, same_side, non_solid, None),
                difference
            );
            for slice_same in [Some(false), Some(true)] {
                assert_eq!(
                    coincident_keep(BooleanOperation::Slice, same_side, non_solid, slice_same),
                    slice_same
                );
                for operation in [
                    BooleanOperation::Union,
                    BooleanOperation::Intersection,
                    BooleanOperation::Difference,
                    BooleanOperation::ExclusiveOr,
                    BooleanOperation::Merge,
                    BooleanOperation::PartialMerge,
                    BooleanOperation::ExtractSeparate,
                ] {
                    assert_eq!(
                        coincident_keep(operation, same_side, non_solid, slice_same),
                        coincident_keep(operation, same_side, non_solid, None)
                    );
                }
            }
        }
    }

    #[test]
    fn classification_attributes_share_reference_identity_and_preserve_existing_tags() {
        let mut attributes = AttributeStore::new();
        let a = ObjectKey(11);
        let b = ObjectKey(12);
        let original = attributes
            .insert(Attribute::long(ids::BOOLEAN_SAVE, 7, Behavior::Reference))
            .unwrap();
        attributes.add_attribute(a, original).unwrap();
        label(&mut attributes, &[a, b], ids::BOOLEAN_SAVE).unwrap();
        assert_eq!(
            attributes.find_attribute(a, ids::BOOLEAN_SAVE),
            Some(original)
        );
        let added = attributes.find_attribute(b, ids::BOOLEAN_SAVE).unwrap();
        label(
            &mut attributes,
            &[ObjectKey(13), ObjectKey(14)],
            ids::BOOLEAN_DELETE,
        )
        .unwrap();
        assert_ne!(added, original);
        assert_eq!(
            attributes.find_attribute(ObjectKey(13), ids::BOOLEAN_DELETE),
            attributes.find_attribute(ObjectKey(14), ids::BOOLEAN_DELETE)
        );
    }

    /// The cup and lid of WR-265 (#388): a cube 100 hollowed to an open cup (walls and
    /// floor 10) joined with a lid over its top 10 closes the cavity 80 x 80 x 80. For
    /// either operand order, whether each shell of the one solid region is mated to the
    /// infinite region (the outer shell).
    fn cup_and_lid_outer_shells() -> Vec<Vec<bool>> {
        use crate::boolean::api_brep::boolean;
        use crate::math::Point3;
        use crate::primitive::api_primitives::create_box;
        let mut out = Vec::new();
        for lid_first in [false, true] {
            let mut k = Kernel::default();
            let cube = create_box(&mut k, Point3::new(0.0, 0.0, 0.0), 100.0, 100.0, 100.0).unwrap();
            let hollow =
                create_box(&mut k, Point3::new(10.0, 10.0, 10.0), 80.0, 80.0, 100.0).unwrap();
            let lid = create_box(&mut k, Point3::new(0.0, 0.0, 90.0), 100.0, 100.0, 10.0).unwrap();
            let cup = boolean(&mut k, cube, hollow, BooleanOperation::Difference)
                .unwrap()
                .result;
            let (a, b) = if lid_first { (lid, cup) } else { (cup, lid) };
            let r = boolean(&mut k, a, b, BooleanOperation::Union)
                .unwrap()
                .result;
            let infinite = r.infinite_region().unwrap();
            let solids: Vec<RegionId> = bp::regions(&r, None)
                .unwrap()
                .into_iter()
                .filter(|&g| r.region(g).unwrap().is_void() == 0)
                .collect();
            assert_eq!(solids.len(), 1, "lid first: {lid_first}");
            let shells = r.region(solids[0]).unwrap().shells.clone();
            out.push(
                shells
                    .iter()
                    .map(|&shell| {
                        let mated = r.shell(shell).unwrap().mated_shells(&mut k, &r).unwrap();
                        mated
                            .iter()
                            .all(|&m| r.shell(m).unwrap().region == Some(infinite))
                    })
                    .collect(),
            );
        }
        out
    }

    /// WR-619's per-leak check on a cube [0, 1]^3: its region `solid` and every face's use
    /// on each side. A leak names `solid` and the face uses that bounded it.
    fn cube_leak_parts() -> (Kernel, Brep, RegionId, Vec<FaceuseId>, Vec<FaceuseId>) {
        use crate::math::Point3;
        use crate::primitive::api_primitives::create_box;
        let mut k = Kernel::default();
        let b = create_box(&mut k, Point3::new(0.0, 0.0, 0.0), 1.0, 1.0, 1.0).unwrap();
        let infinite = b.infinite_region().unwrap();
        let solid = bp::regions(&b, None)
            .unwrap()
            .into_iter()
            .find(|&r| r != infinite)
            .unwrap();
        let (mut inside, mut outside) = (Vec::new(), Vec::new());
        for f in bp::faces(&b, None).unwrap() {
            let (fu1, fu2) = face::faceuses(&b, f).unwrap();
            for fu in [fu1.unwrap(), fu2.unwrap()] {
                match eu::faceuse_region(&b, fu).unwrap() {
                    Some(r) if r == solid => inside.push(fu),
                    Some(r) if r == infinite => outside.push(fu),
                    other => panic!("face use {fu:?} in region {other:?}"),
                }
            }
        }
        assert_eq!((inside.len(), outside.len()), (6, 6));
        (k, b, solid, inside, outside)
    }

    /// A leak whose remaining face uses lie in the solid region stays solid; one with a use
    /// in the infinite region, or in a region flagged void, does not.
    #[test]
    fn wr_619_leak_with_a_use_left_follows_that_use() {
        let (_k, mut b, solid, inside, outside) = cube_leak_parts();
        let face = bp::faces(&b, None).unwrap()[0];
        let leak = |bounding: Vec<FaceuseId>| SolidLeak {
            face,
            region: solid,
            bounding,
        };
        assert!(leak_stays_solid(&b, &leak(inside.clone())).unwrap());
        let mut mixed = inside.clone();
        mixed.push(outside[0]);
        assert!(!leak_stays_solid(&b, &leak(mixed)).unwrap());
        assert!(!leak_stays_solid(&b, &leak(outside)).unwrap());
        b.region_mut(solid).unwrap().set_is_void(1);
        assert!(!leak_stays_solid(&b, &leak(inside)).unwrap());
    }

    /// A leak with none of its face uses left falls back to the whole-body test: it stays
    /// solid exactly when the body still has a solid region (the check before per-leak
    /// tracking), so this branch refuses nothing that test did not refuse.
    #[test]
    fn wr_619_leak_with_no_use_left_falls_back_to_a_solid_region() {
        let (_k, mut b, solid, _inside, _outside) = cube_leak_parts();
        let face = bp::faces(&b, None).unwrap()[0];
        let unlocated = SolidLeak {
            face,
            region: solid,
            bounding: Vec::new(),
        };
        assert!(has_solid_region(&b).unwrap());
        assert!(leak_stays_solid(&b, &unlocated).unwrap());
        b.region_mut(solid).unwrap().set_is_void(1);
        assert!(!has_solid_region(&b).unwrap());
        assert!(!leak_stays_solid(&b, &unlocated).unwrap());
    }

    /// WR-265: the outer shell comes first, as `SmBrep::AssertValid` test 12 wants
    /// (SMLib's step 6 left the cavity's shell first).
    #[test]
    fn issue_388_union_sealing_a_void_puts_the_outer_shell_first() {
        assert_eq!(
            cup_and_lid_outer_shells(),
            [vec![true, false], vec![true, false]]
        );
    }

    #[test]
    fn retain_not_deleted_preserves_order_for_small_and_large_deleted_slices() {
        let base: Vec<u32> = (0..30).collect();

        let mut empty_case = base.clone();
        retain_not_deleted(&mut empty_case, &[]);
        assert_eq!(empty_case, base);

        let small_del = [2, 5, 11, 29];
        let mut small_case = base.clone();
        retain_not_deleted(&mut small_case, &small_del);
        let expected_small: Vec<u32> = base
            .iter()
            .copied()
            .filter(|x| !small_del.contains(x))
            .collect();
        assert_eq!(small_case, expected_small);

        let large_del = [0, 3, 4, 7, 9, 12, 15, 18, 21, 24, 27, 29];
        let mut large_case = base.clone();
        retain_not_deleted(&mut large_case, &large_del);
        let expected_large: Vec<u32> = base
            .iter()
            .copied()
            .filter(|x| !large_del.contains(x))
            .collect();
        assert_eq!(large_case, expected_large);
    }

    /// #35699: a merge that fails after leaving out an edge definition keeps the left-out
    /// edge, caused by the imprint's error, at the root of its chain; the error keeps its
    /// operation, reason, status, class and words before it. Nothing left out, or a drop
    /// that is classed, leaves the error as it is.
    #[test]
    fn a_left_out_edge_roots_a_later_failure_and_changes_nothing_else() {
        use crate::error::topology::TopologyFailure;
        let dropped = SolidError::topology(
            "topology::proto_topology::p2::imprint_edge_definition",
            TopologyFailure::NoFinalVertexAtEnd,
        );
        let open = SolidError::boolean(OP, BooleanFailure::EdgeNotSplit);
        let sector = Failure::new(
            "boolean::merge::p2::make_faceuse",
            BooleanFailure::NoRadialEdgeUse,
        )
        .caused_by(SolidError::topology(
            "topology::edge",
            TopologyFailure::NoRadialSectorBetween,
        ))
        .into_error();
        for later in [open, sector] {
            let rooted = rooted_in_left_out_edge(later.clone(), Some(dropped.clone()));
            assert_ne!(rooted, later);
            assert_eq!(rooted.operation(), later.operation());
            assert_eq!(rooted.boolean_failure(), later.boolean_failure());
            assert_eq!(rooted.sm_status(), later.sm_status());
            assert_eq!(rooted.kind(), later.kind());
            assert_eq!(rooted.class(), later.class());
            assert_eq!(rooted.is_status_answer(), later.is_status_answer());
            assert_eq!(rooted.is_port_failure(), later.is_port_failure());
            assert_eq!(rooted.root_cause(), &dropped);
            let left_out = std::iter::successors(Some(&rooted), |e| e.cause())
                .find(|e| e.boolean_failure() == Some(&BooleanFailure::IntersectionEdgeLeftOut));
            assert_eq!(left_out.and_then(SolidError::cause), Some(&dropped));
            let text = rooted.to_string();
            assert!(text.starts_with(&later.to_string()), "{text}");
            assert!(
                text.contains("could not be placed on the faces it lies in"),
                "{text}"
            );
        }
        let later = SolidError::boolean(OP, BooleanFailure::EdgeNotSplit);
        assert_eq!(rooted_in_left_out_edge(later.clone(), None), later);
        let defect = SolidError::boolean_defect(OP, BooleanStage::Merge, "a link is gone");
        assert_eq!(rooted_in_left_out_edge(later.clone(), Some(defect)), later);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
