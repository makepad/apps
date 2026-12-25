

    #[test]
    fn face_tree_is_reused_until_the_face_changes() {
        use crate::query::face::p2::{face_cache_tree, face_surface_cache};
        use crate::topology::edgeuse::p1::{self as eu, UvTrimCurveArg};

        let mut k = Kernel::default();
        let mut brep =
            crate::primitive::api_primitives::create_cylinder(&mut k, Point3::ZERO, 3.0, 10.0)
                .unwrap();
        k.context.set_doing_boolean(true);
        let face = brep
            .faces()
            .ids()
            .find(|&face| {
                let surface = brep.face(face).unwrap().surface.as_ref().unwrap();
                !matches!(surface.kind(), SurfaceKind::Plane(_))
            })
            .unwrap();
        let solve_surface = (1, EntityRef::Face(face));
        let prepare = |brep: &mut Brep| {
            FaceCacheTarget {
                brep,
                face,
                surface: solve_surface,
                handles: Box::new(|entity| Ok((0, entity))),
                entities: Box::new(|(_, entity)| Ok(entity)),
            }
            .prepare_tree(&k)
            .unwrap()
        };
        let mut kept = face_surface_cache(&k, &mut brep, face).unwrap();
        face_cache_tree(&k, &mut brep, face, &mut kept.cache).unwrap();
        assert!(kept.cache.base().have_t_surface_cache);
        let initial = kept.cache.base().process_boundary_curves;
        // A state bit distinguishes the kept tree's copy from a fresh build.
        kept.cache.base_mut().process_boundary_curves = !initial;
        kept.release();

        let reused = prepare(&mut brep);
        assert!(matches!(reused, SolveTree::Kept(_)));
        let reused = reused.base();
        assert_eq!(reused.surface_handle(), Some(solve_surface));
        assert_eq!(reused.face().unwrap(), Some((0, EntityRef::Face(face))));
        assert_eq!(reused.process_boundary_curves, !initial);
        let tree = reused.tree().unwrap();
        let mut node_surfaces = tree.nodes().iter().filter_map(|node| match node.data {
            crate::geom::tree::NodeData::Surface(aux) => aux.surface,
            _ => None,
        });
        assert_eq!(node_surfaces.next(), Some(solve_surface));
        assert!(node_surfaces.all(|surface| surface == solve_surface));

        brep.set_editing_enabled(true);
        assert!(!prepare(&mut brep).base().have_t_surface_cache);
        brep.set_editing_enabled(false);

        let edgeuse = brep
            .edgeuses()
            .ids()
            .find(|&edgeuse| eu::face(&brep, edgeuse).unwrap() == Some(face))
            .unwrap();
        let trim = eu::uv_trim_curve(&brep, edgeuse)
            .unwrap()
            .0
            .unwrap()
            .clone_for_evaluation()
            .unwrap();
        eu::set_uv_trim_curve(
            &mut brep,
            edgeuse,
            UvTrimCurveArg::New(Box::new(trim)),
            0.0,
            true,
            None,
        )
        .unwrap();
        let rebuilt = prepare(&mut brep);
        assert!(matches!(rebuilt, SolveTree::Built(_)));
        let rebuilt = rebuilt.base();
        assert!(rebuilt.have_t_surface_cache && !rebuilt.face_was_modified);
        assert_eq!(rebuilt.process_boundary_curves, initial);
        // The solve's build became the kept tree, which the next solve reads.
        let kept = face_surface_cache(&k, &mut brep, face).unwrap();
        assert!(kept.cache.base().have_t_surface_cache);
        kept.release();
        assert!(matches!(prepare(&mut brep), SolveTree::Kept(_)));
    }

    #[test]
    fn trim_owner_is_found_through_the_edge_use_not_the_last_face() {
        let mut k = Kernel::default();
        let b = crate::primitive::api_primitives::create_box(&mut k, Point3::ZERO, 1.0, 1.0, 1.0)
            .unwrap();
        let other = b.clone_standing_for_self().unwrap();
        let faces: Vec<FaceId> = b.faces().ids().collect();
        let (first, last) = (faces[0], faces[faces.len() - 1]);
        // an edge use of `first`'s loop
        let eu = b
            .edgeuses()
            .ids()
            .find(|&e| {
                crate::topology::edgeuse::p1::loopuse(&b, e)
                    .ok()
                    .flatten()
                    .and_then(|lu| crate::topology::loopuse::faceuse(&b, lu).ok().flatten())
                    .and_then(|fu| {
                        crate::topology::edgeuse::p1::faceuse_face(&b, fu)
                            .ok()
                            .flatten()
                    })
                    == Some(first)
            })
            .unwrap();
        // both faces resolved before the request, the owner first; the same face index
        // of an identical copy is resolved too and must be refused by identity
        let candidates = [(1u8, &b, first), (2, &b, last), (3, &other, first)];
        let on_b = |x: &Brep| core::ptr::eq(x, core::ptr::from_ref(&b));
        assert_eq!(trim_owner_face(&candidates, on_b, eu), Some(1));
        let reversed = [(3u8, &other, first), (2, &b, last), (1, &b, first)];
        assert_eq!(trim_owner_face(&reversed, on_b, eu), Some(1));
        assert_eq!(
            trim_owner_face(
                &candidates,
                |x| core::ptr::eq(x, core::ptr::from_ref(&other)),
                eu
            ),
            Some(3)
        );
        assert_eq!(trim_owner_face(&candidates[1..2], on_b, eu), None);
    }
    use super::*;

    /// #15718: two merged vertices 3 apart that each grow to 1.6 fit beside each other's
    /// old tolerance (1.6 + 1e-6 < 3) but not beside each other's grown one (3.2 > 3):
    /// judged together, the first is refused with 3 - 1.6 = 1.4 as the tolerance that
    /// fits. Alone, either fits.
    #[test]
    fn growths_are_judged_against_each_other_s_grown_tolerance() {
        let g = |vertex: u8, far: u8| Growth {
            vertex,
            tolerance: 1.6,
            reach: vec![(Some(far), 3.0, 1e-6), (None, 5.0, 1e-6)],
        };
        let both = [g(1, 2), g(2, 1)];
        let Some((v, needed, fits)) = first_reaching(&both) else {
            panic!("the overlapping growths are refused");
        };
        assert_eq!((v, needed), (1, 1.6));
        assert!((fits.unwrap() - 1.4).abs() < 1e-12, "{fits:?}");
        assert!(first_reaching(&both[..1]).is_none());
        assert!(first_reaching(&both[1..]).is_none());
        let nan = [Growth {
            vertex: 1u8,
            tolerance: 1.0,
            reach: vec![(None, f64::NAN, 0.0)],
        }];
        assert_eq!(first_reaching(&nan), Some((1, 1.0, None)));
    }

    /// A vertex of a definition that is not exactly placed takes its cover only while its
    /// ball stays clear of its far vertices, each at its grown tolerance: of two vertices 3
    /// apart, the one that needs 0.5 fits beside the other's stored 1e-6 but is judged
    /// against the 2.6 the other asks for (0.5 + 2.6 > 3), and that one against its 0.5
    /// (2.6 + 0.5 > 3): neither is covered, whichever comes first. Beside a certified
    /// growth of the far vertex to 1 the 0.5 fits (1.5 < 3), and a cover alone fits. A
    /// NaN distance fits nothing.
    #[test]
    fn a_cover_is_taken_only_while_its_ball_stays_clear() {
        let g = |vertex: u8, far: u8, tolerance: f64| Growth {
            vertex,
            tolerance,
            reach: vec![(Some(far), 3.0, 1e-6), (None, 5.0, 1e-6)],
        };
        assert_eq!(
            covers_staying_clear::<u8>(&[], &[vec![g(1, 2, 0.5)], vec![g(2, 1, 2.6)]]),
            vec![]
        );
        assert_eq!(
            covers_staying_clear::<u8>(&[], &[vec![g(2, 1, 2.6)], vec![g(1, 2, 0.5)]]),
            vec![]
        );
        assert_eq!(
            covers_staying_clear(&[g(2, 1, 1.0)], &[vec![g(1, 2, 0.5)]]),
            vec![(1, 0.5)]
        );
        assert_eq!(
            covers_staying_clear(&[], &[vec![g(2, 1, 2.6)]]),
            vec![(2, 2.6)]
        );
        let nan = [vec![Growth {
            vertex: 1u8,
            tolerance: 1.0,
            reach: vec![(None, f64::NAN, 0.0)],
        }]];
        assert_eq!(covers_staying_clear(&[], &nan), vec![]);
    }

    /// #19045 review: a far vertex is taken at the raise an edge growth cascades to it: the 1.6 beside a far vertex 3 away with a stored 0.2 fits, but
    /// not once an edge of that vertex grows to 1.5 (1.6 + 1.5 > 3). And the two vertices
    /// of one definition are judged at the tolerance `relate` gives both, the larger: of
    /// covers of 1.6 and 0.8, the 0.8 one with its far vertex 2 away (stored 0.05), both
    /// are taken at 1.6 (1.65 < 2); with that far vertex 1.2 away the 0.8 alone would fit
    /// (0.85 < 1.2) but the shared 1.6 does not (1.65 > 1.2), and neither is taken. A NaN
    /// cover refuses its group: its finite mate's cover is not given to it.
    #[test]
    fn a_cover_is_judged_at_its_cascaded_far_vertices_and_its_shared_tolerance() {
        let g = |vertex: u8, far: u8, apart: f64, stored: f64, tolerance: f64| Growth {
            vertex,
            tolerance,
            reach: vec![(Some(far), apart, stored)],
        };
        assert_eq!(
            covers_staying_clear(&[], &[vec![g(1, 2, 3.0, 0.2, 1.6)]]),
            vec![(1, 1.6)]
        );
        let raise = Growth {
            vertex: 2u8,
            tolerance: 1.5,
            reach: Vec::new(),
        };
        assert_eq!(
            covers_staying_clear(&[raise], &[vec![g(1, 2, 3.0, 0.2, 1.6)]]),
            vec![]
        );
        let members = |apart: f64| {
            vec![
                (g(1, 3, 5.0, 0.05, 1.6), 0.01),
                (g(2, 4, apart, 0.05, 0.8), 0.01),
            ]
        };
        let fits = shared_cover(members(2.0)).unwrap();
        assert_eq!(
            fits.iter()
                .map(|g| (g.vertex, g.tolerance))
                .collect::<Vec<_>>(),
            vec![(1, 1.6), (2, 1.6)]
        );
        assert_eq!(covers_staying_clear(&[], &[fits]), vec![(1, 1.6), (2, 1.6)]);
        assert_eq!(
            covers_staying_clear(&[], &[shared_cover(members(1.2)).unwrap()]),
            vec![]
        );
        // a member whose stored tolerance is past the shared one is not raised
        assert_eq!(
            shared_cover(vec![(g(1, 2, 3.0, 0.0, 0.5), 0.7)]).map(|v| v.len()),
            Some(0)
        );
        // a NaN cover refuses its group, alone or beside a finite mate
        assert!(shared_cover(vec![(g(1, 2, 3.0, 0.0, f64::NAN), 0.0)]).is_none());
        assert!(shared_cover(vec![
            (g(1, 3, 5.0, 0.05, 1.6), 0.01),
            (g(2, 4, 5.0, 0.05, f64::NAN), 0.01),
        ])
        .is_none());
    }

    /// #19114 review: the raise an exact edge growth cascades to its far end B is judged
    /// like a growth of B and of every vertex B becomes one with, each against its own far
    /// vertices from its own point. B raised to 0.6 beside C 0.7 away (stored 0.2) is
    /// refused (0.8 > 0.7), and fits with C 1.0 away; B's mate B2, raised with it, is
    /// refused beside its own far vertex D 0.62 away (stored 0.05: 0.65 > 0.62) although B
    /// fits. A raise at or below a vertex's stored tolerance gives it no growth.
    #[test]
    fn a_cascaded_raise_is_judged_at_every_vertex_it_becomes_one_with() {
        const B: u8 = 2;
        const B2: u8 = 3;
        const C: u8 = 4;
        const D: u8 = 5;
        let reaches = |bc: f64, b2d: f64| {
            move |m: u8, _: &[u8]| -> Result<Option<(Reach<u8>, f64)>> {
                Ok(match m {
                    B => Some((vec![(Some(C), bc, 0.2)], 0.1)),
                    B2 => Some((vec![(Some(D), b2d, 0.05)], 0.1)),
                    _ => None,
                })
            }
        };
        let alone = BTreeMap::new();
        let raised = |bc: f64| raise_growths(&[(B, 0.6)], &alone, reaches(bc, 5.0)).unwrap();
        let refused = raised(0.7);
        assert_eq!(refused.len(), 1);
        assert_eq!(
            first_reaching(&refused).map(|(at, needed, _)| (at, needed)),
            Some((B, 0.6))
        );
        assert!(first_reaching(&raised(1.0)).is_none());

        let merged = BTreeMap::from([(B, vec![B, B2]), (B2, vec![B2, B])]);
        let both = raise_growths(&[(B, 0.6)], &merged, reaches(1.0, 0.62)).unwrap();
        assert_eq!(
            both.iter()
                .map(|g| (g.vertex, g.tolerance))
                .collect::<Vec<_>>(),
            vec![(B, 0.6), (B2, 0.6)]
        );
        assert_eq!(
            first_reaching(&both).map(|(at, needed, _)| (at, needed)),
            Some((B2, 0.6))
        );
        let clear = raise_growths(&[(B, 0.6)], &merged, reaches(1.0, 1.0)).unwrap();
        assert!(first_reaching(&clear).is_none());
        assert!(raise_growths(&[(B, 0.1)], &merged, reaches(0.7, 0.62))
            .unwrap()
            .is_empty());
    }

    /// WR-306 (#17888 review): the raise that makes each vertex of an absorbing pair cover
    /// the other is judged like the certified gaps' growths. The pair is the origin corner of
    /// a unit box (B-rep 1) and of a 0.5 box (B-rep 2); they become one vertex, so a raise of
    /// either is refused once its ball reaches the far end of an edge of either box: 0.4
    /// fits, 0.6 reaches the 0.5 box's corners (a tolerance below about 0.5 fits), whichever
    /// side grows, and a NaN raise is refused. A side at or below its stored tolerance does
    /// not grow.
    #[test]
    fn an_absorbed_pair_raise_may_not_reach_a_far_vertex_of_either() {
        let mut k = Kernel::default();
        let a = crate::primitive::api_primitives::create_box(&mut k, Point3::ZERO, 1.0, 1.0, 1.0)
            .unwrap();
        let b = crate::primitive::api_primitives::create_box(&mut k, Point3::ZERO, 0.5, 0.5, 0.5)
            .unwrap();
        let at_origin = |x: &Brep| {
            crate::topology::brep::p1::vertices(x, None)
                .unwrap()
                .into_iter()
                .find(|&v| x.vertex(v).unwrap().point == Point3::ZERO)
                .unwrap()
        };
        let (va, vb) = (at_origin(&a), at_origin(&b));
        let growths =
            |ra: f64, rb: f64| absorbed_pair_growths([(&a, va, ra), (&b, vb, rb)]).unwrap();

        let fits = growths(0.4, 0.0);
        assert_eq!(fits.len(), 1, "only the raised side grows");
        assert_eq!(fits[0].reach.len(), 6, "three edges of each box");
        assert!(first_reaching(&fits).is_none());

        for (ra, rb, side, v) in [(0.6, 0.0, 0, va), (0.0, 0.6, 1, vb)] {
            let Some((at, needed, Some(below))) = first_reaching(&growths(ra, rb)) else {
                panic!("a 0.6 ball reaches the 0.5 box's corners");
            };
            assert_eq!((at, needed), ((side, v), 0.6));
            assert!(below > 0.49 && below < 0.5, "{below}");
        }
        assert!(growths(0.0, 0.0).is_empty());
        let nan = growths(f64::NAN, 0.0);
        assert_eq!(first_reaching(&nan).map(|(at, _, _)| at), Some((0, va)));
    }
    use crate::geom::extent1d::Extent1d;
    use crate::geom::solution_array::{Solution, SolutionArray};
    use crate::math::Vec3;

    /// A handle: a kind and an index.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
    struct H(u8, u32);

    impl ClassObject for H {
        fn class_kind(&self) -> ClassObjectKind {
            match self.0 {
                0 => ClassObjectKind::Vertex,
                1 => ClassObjectKind::Edge,
                2 => ClassObjectKind::Face,
                _ => ClassObjectKind::Other,
            }
        }
    }

    impl SolutionObject for H {
        fn kind(&self) -> ObjectKind {
            match self.0 {
                0 => ObjectKind::Vertex,
                1 => ObjectKind::Edge,
                2 => ObjectKind::Face,
                _ => ObjectKind::Other,
            }
        }
    }

    const V0: H = H(0, 0);
    const V1: H = H(0, 1);
    const E0: H = H(1, 0);
    const E1: H = H(1, 1);
    const F0: H = H(2, 0);
    const F1: H = H(2, 1);

    struct Curves(Vec<Curve>);

    impl ClassGeometry<H> for Curves {
        fn curve(&self, o: H) -> Option<&Curve> {
            self.0.get(o.1 as usize)
        }
        fn surface(&self, _o: H) -> Option<&Surface> {
            None
        }
        fn volume(&self, _o: H) -> Option<&crate::surface::volume::Volume> {
            None
        }
        fn point(&self, _o: H) -> Option<Point3> {
            None
        }
    }

    #[test]
    fn intersection_edge_copies_each_faces_uv_with_its_parameterisation() {
        use crate::nurbs::b_spline_curve::BSplineCurve;
        use crate::nurbs::math::{CPoint, NOW, NOZ};

        let k = Kernel::default();
        let domain = Extent1d::from_min_max(-3.0, 7.0);
        let mut curves = Vec::new();
        // One curved 3D intersection and two different surface parameterisations.
        for (dim, y, z) in [(3, 2.0, 4.0), (2, 0.25, NOZ), (2, -2.0, NOZ)] {
            curves.push(Curve::from(
                BSplineCurve::from_data(
                    dim,
                    2,
                    5,
                    2,
                    &[
                        CPoint::new(0.0, y, z, NOW),
                        CPoint::new(0.5, y + 0.5, z, NOW),
                        CPoint::new(1.0, y, z, NOW),
                    ],
                    &[-3.0, -3.0, -3.0, 7.0, 7.0, 7.0],
                )
                .unwrap(),
            ));
        }
        let geometry = Curves(curves);
        // Two subintervals can consume independent copies of the same trace.
        for (face_uv, interval) in [
            (H(4, 1), Extent1d::from_min_max(-2.0, 1.0)),
            (H(4, 2), Extent1d::from_min_max(1.0, 6.0)),
        ] {
            let cc = new_curve_classification(&k, H(4, 0), &domain, Some(face_uv), 1e-6).unwrap();
            let (mut xyz, uv) = copy_intersection_edge_curves(&k, &geometry, &cc).unwrap();
            let mut uv = uv.unwrap();
            assert_eq!(xyz.natural_interval(), domain);
            assert_eq!(uv.natural_interval(), domain);
            for t in [interval.min(), interval.mid(), interval.max()] {
                assert_eq!(
                    xyz.evaluate_point(&k, t).unwrap(),
                    geometry.0[0].evaluate_point(&k, t).unwrap()
                );
                assert_eq!(
                    uv.evaluate_point(&k, t).unwrap(),
                    geometry
                        .curve(face_uv)
                        .unwrap()
                        .evaluate_point(&k, t)
                        .unwrap()
                );
            }
            let mut ivl = interval;
            xyz.trim(
                &k,
                &mut ivl,
                crate::nurbs::b_spline_curve_n_lib::TrimMode::Notify,
            )
            .unwrap();
            uv.trim(
                &k,
                &mut ivl,
                crate::nurbs::b_spline_curve_n_lib::TrimMode::Notify,
            )
            .unwrap();
            assert_eq!(geometry.0[0].natural_interval(), domain);
            assert_eq!(geometry.curve(face_uv).unwrap().natural_interval(), domain);
        }
    }

    #[test]
    fn intersection_edge_projects_only_when_current_uv_is_unavailable() {
        let k = Kernel::default();
        let curve = Curve::from(crate::curve::line::Line::from_points(
            Vec3::ZERO,
            Vec3::new(1.0, 1.0, 0.0),
            3,
        ));
        let domain = curve.natural_interval();
        let geometry = Curves(vec![curve]);
        let mut cc = new_curve_classification(&k, H(4, 0), &domain, None, 1e-6).unwrap();
        assert!(copy_intersection_edge_curves(&k, &geometry, &cc)
            .unwrap()
            .1
            .is_none());
        cc.set_uv_curve1(Some(H(4, 99)));
        assert!(matches!(
            copy_intersection_edge_curves(&k, &geometry, &cc),
            Err(SolidError::InvalidInput { .. })
        ));
        cc.set_uv_curve1(Some(H(4, 0)));
        cc.set_intersect_data(None, None, None, false, None);
        assert_eq!(cc.any_uv_curve1(), Some(H(4, 0)));
        assert_eq!(cc.uv_curve1(), None);
        assert!(copy_intersection_edge_curves(&k, &geometry, &cc)
            .unwrap()
            .1
            .is_none());
    }

    #[test]
    fn intersection_uv_copy_preserves_analytic_kind() {
        let k = Kernel::default();
        let xyz = Curve::from(crate::curve::line::Line::from_points(
            Vec3::ZERO,
            Vec3::new(1.0, 1.0, 0.0),
            3,
        ));
        let uv = Curve::from(crate::curve::line::Line::from_points(
            Vec3::new(2.0, 3.0, 0.0),
            Vec3::new(4.0, 5.0, 0.0),
            2,
        ));
        let domain = xyz.natural_interval();
        let geometry = Curves(vec![xyz, uv]);
        let cc = new_curve_classification(&k, H(4, 0), &domain, Some(H(4, 1)), 1e-6).unwrap();
        let (_, copy) = copy_intersection_edge_curves(&k, &geometry, &cc).unwrap();
        let copy = copy.unwrap();
        assert!(matches!(copy.kind(), CurveKind::Line(_)));
        for t in [domain.min(), domain.mid(), domain.max()] {
            assert_eq!(
                copy.evaluate_point(&k, t).unwrap(),
                geometry.0[1].evaluate_point(&k, t).unwrap()
            );
        }
    }

    #[test]
    fn mates_follow_the_maps() {
        let mut ti: TopologyIntersector<H> =
            TopologyIntersector::new(Some(H(9, 0)), Some(H(9, 1)), 1e-5, 0.1);
        assert!(ti.other_mate(Some(F0)).is_none());
        assert!(!ti.is_mated_pair(Some(F0), Some(F1)));
        // faces have no tolerance handling: no B-rep access needed
        let b_to_o = ti.b_to_o.as_mut().unwrap();
        b_to_o.insert(F0, Some(F1));
        ti.o_to_b.as_mut().unwrap().insert(Some(F1), F0);
        assert_eq!(ti.other_mate(Some(F0)), Some(F1));
        assert_eq!(ti.this_mate(Some(F1)), Some(F0));
        assert_eq!(ti.brep_mate(Some(F1)), Some(F0));
        assert!(ti.is_mated_pair(Some(F0), Some(F1)));
        assert!(!ti.is_mated_pair(None, Some(F1)));
        assert_eq!(
            ti.mapped_brep_objects(ClassObjectKind::Face).unwrap(),
            vec![F0]
        );
        assert!(ti
            .mapped_brep_objects(ClassObjectKind::Edge)
            .unwrap()
            .is_empty());
        ti.set_subset(&[F0]);
        ti.clear_relationships().unwrap();
        assert_eq!(ti.other_mate(Some(F0)), None);
        assert_eq!(ti.this_mate(Some(F1)), None);
        assert_eq!(ti.primary_brep(), Some(H(9, 0)));
        assert!(ti.subset().unwrap().contains(&F0));
    }

    #[test]
    fn context_only_intersector_has_no_maps() {
        let ti: TopologyIntersector<H> = TopologyIntersector::with_context();
        assert!(ti.other_mate(Some(F0)).is_none());
        assert!(ti.brep_mate(Some(F0)).is_none());
        assert!(matches!(
            ti.mapped_brep_objects(ClassObjectKind::Face),
            Err(SolidError::InvalidInput { .. })
        ));
        assert!(ti.skip_manifold_edges && ti.intersect_wire_edges && !ti.skip_ssi);
    }

    #[test]
    fn subset_is_a_set() {
        let mut ti: TopologyIntersector<H> = TopologyIntersector::with_context();
        assert!(ti.subset().is_none());
        ti.set_subset(&[E1, E0, E1]);
        let s = ti.subset().unwrap();
        assert_eq!(s.iter().copied().collect::<Vec<_>>(), vec![E0, E1]);
        ti.set_subset(&[]);
        assert!(ti.subset().is_none());
    }

    #[test]
    fn mid_point_fixup_resets_mismatched_edges() {
        let mut ti: TopologyIntersector<H> = TopologyIntersector::new(None, None, 1e-5, 0.1);
        ti.b_to_o.as_mut().unwrap().insert(E0, Some(E1));
        ti.o_to_b.as_mut().unwrap().insert(Some(E1), E0);
        let mut pc_b = PointClassification::new(1e-5);
        pc_b.set_class_object(PointClassType::Edge, Some(E0));
        let mut pc_o = PointClassification::new(1e-5);
        pc_o.set_class_object(PointClassType::Edge, Some(H(1, 7)));
        ti.fixup_mid_point_class_mates(3, &mut pc_b, &mut pc_o, None);
        assert_eq!(pc_b.point_class(), PointClassType::Unknown);
        assert_eq!(pc_o.point_class(), PointClassType::Unknown);

        // matching mates are left alone
        let mut pc_b = PointClassification::new(1e-5);
        pc_b.set_class_object(PointClassType::Edge, Some(E0));
        let mut pc_o = PointClassification::new(1e-5);
        pc_o.set_class_object(PointClassType::Edge, Some(E1));
        ti.fixup_mid_point_class_mates(3, &mut pc_b, &mut pc_o, None);
        assert_eq!(pc_b.point_class(), PointClassType::Edge);

        // vertices never reset
        let mut pc_b = PointClassification::new(1e-5);
        pc_b.set_class_object(PointClassType::Vertex, Some(V0));
        ti.b_to_o.as_mut().unwrap().insert(V0, Some(V1));
        let mut pc_o = PointClassification::new(1e-5);
        pc_o.set_class_object(PointClassType::Vertex, Some(H(0, 5)));
        ti.fixup_mid_point_class_mates(3, &mut pc_b, &mut pc_o, None);
        assert_eq!(pc_b.point_class(), PointClassType::Vertex);
        ti.fixup_end_point_class_mates(3, &mut pc_b, &mut pc_o, None);
        assert_eq!(pc_b.point_class(), PointClassType::Vertex);
    }

    #[test]
    fn lowest_dimension_solution() {
        let mut sols: SolutionArray<H> = SolutionArray::with_capacity(4);
        let mut s = Solution::default();
        s.objects[0] = Some(F0);
        sols.add(&s);
        s.objects[0] = Some(E0);
        sols.add(&s);
        s.objects[0] = Some(V0);
        sols.add(&s);
        s.objects[0] = Some(E1);
        sols.add(&s);
        assert_eq!(find_first_lowest_dimension_sol(&sols).unwrap(), 2);
        sols.remove_at(2, 1);
        assert_eq!(find_first_lowest_dimension_sol(&sols).unwrap(), 1);
        sols.remove_at(1, 2);
        // a single solution is used whatever it is
        assert_eq!(find_first_lowest_dimension_sol(&sols).unwrap(), 0);
        let empty: SolutionArray<H> = SolutionArray::with_capacity(0);
        assert_eq!(find_first_lowest_dimension_sol(&empty).unwrap(), 0);
        let _ = Extent1d::new();
        assert!(can_imprint(PointClassType::Region) && !can_imprint(PointClassType::Curve));
    }

    #[test]
    fn table_destroy_lists_curves() {
        let mut table: IntersectionTable<H> = IntersectionTable::default();
        table.brep_surfaces.push(Some(H(3, 0)));
        table.other_surfaces.push(None);
        table.results.push(IntersectionResults::default());
        table.brep_surfaces.push(Some(H(3, 0)));
        table.other_surfaces.push(Some(H(3, 1)));
        table.results.push(IntersectionResults {
            curves: Some(IntersectionCurves {
                curves_3d: vec![Some(H(4, 0)), Some(H(4, 1))],
                uv_curves1: vec![None, Some(H(4, 2))],
                uv_curves2: vec![Some(H(4, 3)), None],
                curve_types: vec![TsectCurveType::Crossing; 2],
                deviations: vec![0.0; 2],
            }),
        });
        let mut ti: TopologyIntersector<H> = TopologyIntersector::with_context();
        ti.set_intersection_table(Some(table));
        let deleted = ti.clear_existing_ssi();
        assert_eq!(deleted, vec![H(4, 0), H(4, 3), H(4, 1), H(4, 2)]);
        assert!(ti.intersection_table().is_none());
        assert!(ti.clear_existing_ssi().is_empty());
    }

    #[test]
    fn conflicts_leave_both_directions_unchanged() {
        let mut m = MateMap::default();
        m.record(1, 8).unwrap();
        m.record(1, 8).unwrap();
        assert!(m.record(1, 9).is_err());
        assert!(m.record(2, 8).is_err());
        assert_eq!(m.other(1), Some(8));
        assert_eq!(m.primary(8), Some(1));
        assert_eq!(m.other(2), None);
        assert_eq!(m.primary(9), None);
    }

    #[test]
    fn a_tolerance_update_below_zero_is_a_no_op_and_other_errors_stay() {
        use super::*;
        use crate::geom::tol::{update_object_tolerance, TopologyToUpdate};
        let mut k = Kernel::default();
        let mut b =
            crate::primitive::api_primitives::create_box(&mut k, Point3::ZERO, 1.0, 1.0, 1.0)
                .unwrap();
        let v = b.vertices().ids().next().unwrap();
        let e = b.edges().ids().next().unwrap();
        let f = b.faces().ids().next().unwrap();
        let before = (
            vertex::tolerance(&b, v).unwrap(),
            edge::tolerance(&b, e).unwrap(),
            crate::topology::face::p2::tolerance(&b, f).unwrap(),
        );
        // the gaps the four moved rows record (1e-15 and below) and exact zero, with and
        // without the gap pass
        for (gap, check_gaps) in [
            (0.0, false),
            (1.0e-15, true),
            (4.9e-15, false),
            (9.9e-13, true),
        ] {
            for topo in [
                TopologyToUpdate::Vertex(v),
                TopologyToUpdate::Edge(e),
                TopologyToUpdate::Face(f),
            ] {
                let r = update_object_tolerance(&k, &mut b, Some(topo), gap, 0.0, check_gaps);
                assert!(r.is_err(), "{gap} is refused as too small");
                assert_eq!(tolerance_updated(gap, r), Ok(()));
            }
        }
        let after = (
            vertex::tolerance(&b, v).unwrap(),
            edge::tolerance(&b, e).unwrap(),
            crate::topology::face::p2::tolerance(&b, f).unwrap(),
        );
        assert_eq!(after, before);
        assert_eq!(
            (
                b.faces().ids().count(),
                b.edges().ids().count(),
                b.vertices().ids().count()
            ),
            (6, 12, 8)
        );
        // the boundary: 1.001 * gap at SM_EFF_ZERO is a real update
        let r = update_object_tolerance(
            &k,
            &mut b,
            Some(TopologyToUpdate::Vertex(v)),
            1.0e-12,
            0.0,
            false,
        );
        assert!(r.is_ok(), "{r:?}");
        assert!(vertex::tolerance(&b, v).unwrap() >= 1.001e-12);
        // a NaN gap reads as the tolerance 0 and is refused; that refusal stays
        let r = update_object_tolerance(
            &k,
            &mut b,
            Some(TopologyToUpdate::Vertex(v)),
            f64::NAN,
            0.0,
            false,
        );
        assert!(tolerance_updated(f64::NAN, r).is_err());
        let other = SolidError::invalid_input("test", "another failure");
        assert_eq!(tolerance_updated(0.0, Err(other.clone())), Err(other));
    }

    #[test]
    fn a_constructed_tolerance_grows_only_to_the_bound_its_inputs_certify() {
        use crate::error::geom::GeomFailure;
        use crate::geom::tol::{update_object_tolerance_within, TopologyToUpdate};
        let mut k = Kernel::default();
        let mut b =
            crate::primitive::api_primitives::create_box(&mut k, Point3::ZERO, 1.0, 1.0, 1.0)
                .unwrap();
        let v = b.vertices().ids().next().unwrap();
        let tol = vertex::tolerance(&b, v).unwrap();

        // At the bound, gap == current + neighbour: the vertex grows to the bound exactly.
        let r = update_object_tolerance_within(
            &k,
            &mut b,
            Some(TopologyToUpdate::Vertex(v)),
            2.0 * tol,
            0.0,
            false,
            tol,
        );
        assert!(r.is_ok(), "{r:?}");
        assert_eq!(vertex::tolerance(&b, v).unwrap(), 2.0 * tol);

        // Within the bound, the 1.001 gap margin is capped at the bound.
        let r = update_object_tolerance_within(
            &k,
            &mut b,
            Some(TopologyToUpdate::Vertex(v)),
            3.0 * tol - tol * 1.0e-3,
            0.0,
            false,
            tol,
        );
        assert!(r.is_ok(), "{r:?}");
        assert_eq!(vertex::tolerance(&b, v).unwrap(), 3.0 * tol);

        // Past the bound, the update is refused by name and the vertex does not move.
        let r = update_object_tolerance_within(
            &k,
            &mut b,
            Some(TopologyToUpdate::Vertex(v)),
            4.5 * tol,
            0.0,
            false,
            tol,
        );
        let e = r.unwrap_err();
        assert!(
            matches!(
                e.geom_failure(),
                Some(GeomFailure::ToleranceGrowthPastBound { .. })
            ),
            "{e:?}"
        );
        assert_eq!(vertex::tolerance(&b, v).unwrap(), 3.0 * tol);

        // A NaN gap has no certificate and is refused too.
        let r = update_object_tolerance_within(
            &k,
            &mut b,
            Some(TopologyToUpdate::Vertex(v)),
            f64::NAN,
            1.0,
            false,
            1.0,
        );
        assert!(matches!(
            r.unwrap_err().geom_failure(),
            Some(GeomFailure::ToleranceGrowthPastBound { .. })
        ));

        // The coincident-face deletion passes the deleted face's tolerance as the
        // survivor's inherited floor (`this_tol`) and the smaller of the two pre-update
        // tolerances as the neighbour, so the bound is `sav_tol + old_tol`: a gap past
        // that sum is refused, and one at it is accepted with the survivor capped at it.
        let f = b.faces().ids().next().unwrap();
        let sav_tol = crate::topology::face::p2::tolerance(&b, f).unwrap();
        let del_tol = 4.0 * sav_tol;
        let neighbour = f64::min(sav_tol, del_tol);
        let r = update_object_tolerance_within(
            &k,
            &mut b,
            Some(TopologyToUpdate::Face(f)),
            6.0 * sav_tol,
            del_tol,
            false,
            neighbour,
        );
        assert!(matches!(
            r.unwrap_err().geom_failure(),
            Some(GeomFailure::ToleranceGrowthPastBound { .. })
        ));
        assert_eq!(
            crate::topology::face::p2::tolerance(&b, f).unwrap(),
            sav_tol
        );
        let r = update_object_tolerance_within(
            &k,
            &mut b,
            Some(TopologyToUpdate::Face(f)),
            5.0 * sav_tol,
            del_tol,
            false,
            neighbour,
        );
        assert!(r.is_ok(), "{r:?}");
        assert_eq!(
            crate::topology::face::p2::tolerance(&b, f).unwrap(),
            5.0 * sav_tol
        );

        // Imported data (an infinite bound) keeps the unbounded growth.
        let r = update_object_tolerance_within(
            &k,
            &mut b,
            Some(TopologyToUpdate::Vertex(v)),
            1.0e-3,
            0.0,
            false,
            f64::INFINITY,
        );
        assert!(r.is_ok(), "{r:?}");
        assert!(vertex::tolerance(&b, v).unwrap() >= 1.001e-3);
    }

    #[test]
    fn record_coincident_survivor_matches_linear_position_across_chains() {
        let steps = [
            (1u32, 2u32),
            (2, 3),
            (4, 3),
            (3, 5),
            (3, 6),
            (5, 7),
            (6, 7),
            (7, 8),
        ];
        let mut fast = Vec::new();
        let mut positions: BTreeMap<u32, BTreeSet<usize>> = BTreeMap::new();
        let mut reference = Vec::new();
        for (del, sav) in steps {
            record_coincident_survivor(&mut fast, &mut positions, del, sav);
            if let Some(pos) = reference.iter().position(|&f| f == del) {
                reference[pos] = sav;
            }
            reference.push(sav);
            assert_eq!(fast, reference);
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
