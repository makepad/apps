
    use super::*;
    use crate::curve::curve::CurveKind;
    use crate::error::EntityRef;
    use crate::geom::tree::{
        AuxDataType, NodeGeomType, SplitDir, SurfaceAux, Tree, TreeNode, TreeOwner,
    };
    use crate::nurbs::b_spline_surface::BSplineSurface;
    use crate::nurbs::crv_basic::Curve as NlCurve;
    use crate::nurbs::math::{CPoint, NOW, NOZ};
    use crate::nurbs::srf_basic::Surface as NlSurface;
    use crate::query::face::p2::BrepCacheFace;
    use crate::surface::surface_cache::face_context::MappedCacheFace;

    fn plane() -> Surface {
        let net = (0..2)
            .map(|i| {
                (0..2)
                    .map(|j| CPoint::new(f64::from(i), f64::from(j), 0.0, NOW))
                    .collect()
            })
            .collect();
        let s = NlSurface::new(
            net,
            1,
            1,
            vec![0.0, 0.0, 1.0, 1.0],
            vec![0.0, 0.0, 1.0, 1.0],
        )
        .expect("surface");
        Surface::from(BSplineSurface::from_nurb(s, false))
    }

    fn line_2d(a: [f64; 2], b: [f64; 2]) -> BSplineCurve {
        let pw = vec![
            CPoint::new(a[0], a[1], NOZ, NOW),
            CPoint::new(b[0], b[1], NOZ, NOW),
        ];
        BSplineCurve::from_nurb(
            NlCurve::new(pw, 1, vec![0.0, 0.0, 1.0, 1.0]).expect("curve"),
            2,
            false,
        )
    }

    /// A cache over [0.2, 0.8]^2 whose tree is the root and two halves split in u.
    fn cache() -> TrimSrfCache<i64> {
        let mut c = TrimSrfCache::new(plane(), SurfaceCacheOptions::default());
        c.base_mut()
            .set_uv_domain(Extent2d::from_bounds(0.2, 0.2, 0.8, 0.8));
        let doms = [
            Extent2d::from_bounds(0.2, 0.2, 0.8, 0.8),
            Extent2d::from_bounds(0.2, 0.2, 0.5, 0.8),
            Extent2d::from_bounds(0.5, 0.2, 0.8, 0.8),
        ];
        let links = [
            (None, Some(1), Some(2)),
            (Some(0), None, None),
            (Some(0), None, None),
        ];
        let mut tree: Tree<i64> = Tree::new(Some(TreeOwner::SurfaceCache));
        let mut auxs = Vec::new();
        for (k, (d, (p, c1, c2))) in doms.iter().zip(links).enumerate() {
            auxs.push(BezierAux2d {
                uv_domain: *d,
                owning_tree_node: Some(NodeId(k)),
                ..BezierAux2d::default()
            });
            tree.add_node(TreeNode {
                parent: p.map(NodeId),
                child1: c1.map(NodeId),
                child2: c2.map(NodeId),
                aux_type: AuxDataType::AuxData,
                data: NodeData::Surface(SurfaceAux {
                    split_dir: SplitDir::U,
                    is_marked: false,
                    node_class: NodeClass::Unknown,
                    face: None,
                    surface: None,
                    slot: Some(k),
                }),
                geom_type: NodeGeomType::Default,
                ..TreeNode::new()
            });
        }
        tree.set_top_node(Some(NodeId(0)));
        *c.base_mut().auxs_mut() = auxs;
        c.base_mut().set_tree(Some(tree));
        c
    }

    #[test]
    fn constructor_state() {
        let c: TrimSrfCache<i64> = TrimSrfCache::new(plane(), SurfaceCacheOptions::default());
        assert!(c.base().point_test_enabled);
        assert!(!c.base().process_boundary_curves);
        assert_eq!(c.type_code(), TYPE);
        assert!(c.is_kind_of(TYPE) && c.is_kind_of(sc::TYPE));
        assert!(!c.is_kind_of(16002));
    }

    #[test]
    fn point_test_off() {
        let k = Kernel::default();
        let mut c: TrimSrfCache<i64> = TrimSrfCache::new(plane(), SurfaceCacheOptions::default());
        c.base_mut().point_test_enabled = false;
        assert_eq!(
            c.point_test(&k, Point2::new(5.0, 5.0), None).unwrap(),
            (true, None)
        );
        c.base_mut().point_test_enabled = true;
        // no face: no trim boundaries, every point is kept (#20179). Upstream returns
        // SM_ERR_NULL_POINTER here only before the tree is built; its build of a
        // faceless cache turns testing off, after which the same point is kept. The
        // answer no longer depends on whether the tree was built.
        assert_eq!(
            c.point_test(&k, Point2::new(5.0, 5.0), None).unwrap(),
            (true, None)
        );
        c.build_tree(&k).unwrap();
        assert_eq!(
            c.point_test(&k, Point2::new(5.0, 5.0), None).unwrap(),
            (true, None)
        );
    }

    #[test]
    fn implant_line_in_leaf() {
        let k = Kernel::default();
        let mut c = cache();
        let mut ext = Extent2d::new();
        let crv = line_2d([0.3, 0.3], [0.4, 0.7]);
        c.implant_edgeuse(
            &k,
            EdgeuseInput {
                edgeuse: 7,
                uv_trim_curve: Some(crv.clone_exact()),
                owner_zone_tol_3d: None,
            },
            false,
            &mut ext,
            Some(NodeId(1)),
        )
        .unwrap();
        assert_eq!(c.base().aux(NodeId(1)).unwrap().edgeuse_list, vec![7]);
        // the other leaf is not visited, the root is not a leaf
        c.implant_edgeuse(
            &k,
            EdgeuseInput {
                edgeuse: 8,
                uv_trim_curve: Some(crv),
                owner_zone_tol_3d: None,
            },
            false,
            &mut ext,
            Some(NodeId(2)),
        )
        .unwrap();
        assert!(c.base().aux(NodeId(2)).unwrap().edgeuse_list.is_empty());
        assert!(ext.min().x < 0.3 && ext.max().y > 0.7);
        // without trim curve
        assert!(c
            .implant_edgeuse(
                &k,
                EdgeuseInput {
                    edgeuse: 9,
                    uv_trim_curve: None,
                    owner_zone_tol_3d: None,
                },
                false,
                &mut ext,
                Some(NodeId(1)),
            )
            .is_err());
    }

    /// A trim curve whose box is not finite (one evaluated on an invalid surface) is
    /// refused before any split: its NaN minimum node size stopped no subdivision, and
    /// the leaves at a pole split forever.
    #[test]
    fn non_finite_trim_curve_is_refused_before_subdividing() {
        let k = Kernel::default();
        let mut c = cache();
        let mut ext = Extent2d::new();
        let crv = line_2d([f64::NAN, 0.3], [0.4, 0.7]);
        let refused = c.implant_edgeuse(
            &k,
            EdgeuseInput {
                edgeuse: 7,
                uv_trim_curve: Some(crv),
                owner_zone_tol_3d: None,
            },
            true,
            &mut ext,
            None,
        );
        assert!(
            matches!(
                refused,
                Err(SolidError::InvalidInput {
                    reason: "trim curve box is not finite",
                    ..
                })
            ),
            "{refused:?}"
        );
        assert_eq!(c.base().tree().map(|t| t.nodes().len()), Some(3));
        for node in 0..3 {
            assert!(c.base().aux(NodeId(node)).unwrap().edgeuse_list.is_empty());
        }
        assert!(ext.is_init());
    }

    fn arc_2d(a: [f64; 2], m: [f64; 2], b: [f64; 2]) -> BSplineCurve {
        let pw = vec![
            CPoint::new(a[0], a[1], NOZ, NOW),
            CPoint::new(m[0], m[1], NOZ, NOW),
            CPoint::new(b[0], b[1], NOZ, NOW),
        ];
        BSplineCurve::from_nurb(
            NlCurve::new(pw, 2, vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0]).expect("curve"),
            2,
            false,
        )
    }

    /// A curved edge use implanted with subdivision through the memo of the curve it
    /// comes from: the second build takes the first build's tessellation from the memo
    /// and builds the same tree as a build with the memo off; another off-axis tolerance
    /// (a cache over another domain) misses.
    #[test]
    fn a_memoised_trim_tessellation_builds_the_same_tree() {
        let source = Curve::from(arc_2d([0.25, 0.3], [0.5, 0.75], [0.75, 0.3]));
        let memo = TrimCurveMemo::of(&source);
        let implanted = |k: &Kernel, memo: Option<&TrimCurveMemo>| {
            let mut c = cache();
            let mut ext = Extent2d::new();
            let CurveKind::BSpline(curve) = source.kind() else {
                unreachable!()
            };
            c.implant_edgeuse_with_memo(
                k,
                EdgeuseInput {
                    edgeuse: 7,
                    uv_trim_curve: Some(curve.clone_exact()),
                    owner_zone_tol_3d: None,
                },
                true,
                &mut ext,
                None,
                memo,
            )
            .unwrap();
            c
        };
        let k = Kernel::default();
        let first = implanted(&k, Some(&memo));
        let stored = memo.0.trim_tessellation_for_tests().expect("stored");
        let second = implanted(&k, Some(&memo));
        assert!(Arc::ptr_eq(
            &stored,
            &memo.0.trim_tessellation_for_tests().expect("kept")
        ));
        let memo_off = Kernel {
            memoize_curve_caches: false,
            ..Kernel::default()
        };
        let fresh = implanted(&memo_off, None);
        assert!(first.base().tree().map_or(0, |t| t.nodes().len()) > 3);
        assert_eq!(format!("{first:?}"), format!("{fresh:?}"));
        assert_eq!(format!("{second:?}"), format!("{fresh:?}"));
        // the same curve tessellated for a cache over another domain is another build
        let mut other = cache();
        other
            .base_mut()
            .set_uv_domain(Extent2d::from_bounds(0.2, 0.2, 0.9, 0.9));
        let CurveKind::BSpline(curve) = source.kind() else {
            unreachable!()
        };
        other
            .implant_edgeuse_with_memo(
                &k,
                EdgeuseInput {
                    edgeuse: 7,
                    uv_trim_curve: Some(curve.clone_exact()),
                    owner_zone_tol_3d: None,
                },
                true,
                &mut Extent2d::new(),
                None,
                Some(&memo),
            )
            .unwrap();
        assert!(!Arc::ptr_eq(
            &stored,
            &memo.0.trim_tessellation_for_tests().expect("replaced")
        ));
    }

    #[test]
    fn invalid_node_returns_error_without_changing_boundary() {
        let k = Kernel::default();
        let mut c = cache();
        let crv = line_2d([0.3, 0.3], [0.4, 0.7]);
        let mut ext = Extent2d::new();
        assert!(c
            .implant_edgeuse(
                &k,
                EdgeuseInput {
                    edgeuse: 7,
                    uv_trim_curve: Some(crv),
                    owner_zone_tol_3d: None,
                },
                false,
                &mut ext,
                Some(NodeId(usize::MAX)),
            )
            .is_err());
        assert!(c.base().aux(NodeId(1)).unwrap().edgeuse_list.is_empty());
        assert!(ext.is_init());
    }

    #[test]
    fn implant_vertexuse_away_from_poles_marks_the_leaf() {
        let k = Kernel::default();
        let mut c = cache();
        let mut ext = Extent2d::new();
        let vu = VertexuseInput {
            vertexuse: 7,
            uv_point: Point2::new(0.4, 0.4),
            vertex_tolerance: 0.001,
        };
        // away from the domain sides no pole check (GetSingularities) is made
        c.implant_vertexuse(&k, vu, &mut ext).unwrap();
        assert_eq!(ext, Extent2d::from_bounds(0.399, 0.399, 0.401, 0.401));
        let leaf = c.base().aux(NodeId(1)).unwrap();
        assert_eq!(leaf.vertex_list.len(), 1);
        assert_eq!(leaf.vertex_list[0].vertexuse, Some(7));
        assert!(c.base().aux(NodeId(2)).unwrap().vertex_list.is_empty());
    }

    #[test]
    fn implant_poly_edge_marks_the_leaf() {
        let k = &Kernel::default();
        let mut c = cache();
        let surface = plane();
        let edge = PolyEdgeInput {
            poly_edge: 8,
            start: Point3::new(0.3, 0.3, 0.0),
            end: Point3::new(0.4, 0.7, 0.0),
            tolerance: 0.001,
            surface: &surface,
        };
        // (SmTol::MapTo2d is ported with surface.surface_p1)
        c.implant_poly_edge(k, edge, NodeId(1)).unwrap();
        let aux = c.base().aux(NodeId(1)).unwrap();
        assert_eq!((aux.poly_edge_list.len(), aux.vertex_list.len()), (1, 0));
    }

    #[test]
    fn subdivision_preserves_parent_polygons_and_reverses_child_list_order() {
        let k = Kernel::default();
        let mut c = cache();
        let surface = plane();
        for poly_edge in [7, 8] {
            c.implant_poly_edge(
                &k,
                PolyEdgeInput {
                    poly_edge,
                    start: Point3::new(0.21, 0.4, 0.0),
                    end: Point3::new(0.49, 0.4, 0.0),
                    tolerance: 0.001,
                    surface: &surface,
                },
                NodeId(1),
            )
            .unwrap();
        }
        // Map the retained geometry as well as the node lists, then drop the input
        // surface. Subdivision must still resolve every polygon's original surface.
        let mut c = c.map_handles(|h| Ok(h + 100)).unwrap();
        drop(surface);
        let (left, right) = c.subdivide_node(&k, NodeId(1), SurfParamType::U).unwrap();
        assert_eq!(c.base().aux(NodeId(1)).unwrap().poly_edge_list, [108, 107]);
        for child in [left, right] {
            assert_eq!(c.base().aux(child).unwrap().poly_edge_list, [107, 108]);
        }
        let (lower, upper) = c.subdivide_node(&k, left, SurfParamType::V).unwrap();
        assert_eq!(c.base().aux(lower).unwrap().poly_edge_list, [108, 107]);
        assert!(c.base().aux(upper).unwrap().poly_edge_list.is_empty());
    }

    #[test]
    fn reimplanting_an_edited_polygon_updates_the_retained_geometry() {
        let k = Kernel::default();
        let mut c = cache();
        let surface = plane();
        for (x, node) in [(0.22, NodeId(1)), (0.48, NodeId(2))] {
            c.implant_poly_edge(
                &k,
                PolyEdgeInput {
                    poly_edge: 8,
                    start: Point3::new(x, 0.3, 0.0),
                    end: Point3::new(x, 0.7, 0.0),
                    tolerance: 0.001,
                    surface: &surface,
                },
                node,
            )
            .unwrap();
        }
        let (left, right) = c.subdivide_node(&k, NodeId(1), SurfParamType::U).unwrap();
        assert!(c.base().aux(left).unwrap().poly_edge_list.is_empty());
        assert_eq!(c.base().aux(right).unwrap().poly_edge_list, [8]);
    }

    #[test]
    fn build_tree_without_face_restores_state() {
        let k = Kernel::default();
        let mut c: TrimSrfCache<i64> = TrimSrfCache::new(plane(), SurfaceCacheOptions::default());
        c.build_tree(&k).unwrap();
        assert_eq!(c.base().face_containment_done, FaceContainment::NotDone);
    }

    fn face_key(entity: EntityRef) -> ObjectRef {
        let EntityRef::Face(face) = entity else {
            panic!("test only maps faces");
        };
        ObjectRef {
            type_code: crate::topology::face::p2::TYPE,
            key: crate::geom::attribute::ObjectKey(10_000 + u64::from(face.index())),
        }
    }

    fn face_handle(entity: EntityRef) -> Result<i64> {
        let EntityRef::Face(face) = entity else {
            return Err(invalid(OP_BUILD, "test only maps faces"));
        };
        Ok(i64::from(face.index()) + 100)
    }

    fn bare_owned_face() -> (crate::topology::Brep, crate::topology::FaceId) {
        use crate::topology::{Brep, Face, ShellId};
        let mut brep = Brep::new();
        let surface = plane();
        let mut face = Face::new(ShellId::from_index(0));
        face.uv_domain = surface.natural_uv_domain_if_built();
        face.surface = Some(surface);
        face.tolerance = 2.5e-4;
        let face = brep.add_face_record(face).unwrap();
        brep.face_mut(face)
            .unwrap()
            .surface
            .as_mut()
            .unwrap()
            .set_owner(Some(face_key(EntityRef::Face(face))));
        brep.sync_face_surface_tolerance(face).unwrap();
        (brep, face)
    }

    #[derive(Debug)]
    struct Outside;

    impl FaceQueries<i64> for Outside {
        fn face_zone_tol_3d(&self, _face: i64) -> Result<f64> {
            Ok(2.5e-4)
        }

        fn face_has_loopuses(&self, _face: i64) -> Result<bool> {
            Ok(true)
        }

        fn face_point_classify(
            &self,
            _k: &Kernel,
            _face: i64,
            _uv: Point2,
            _tol: f64,
        ) -> Result<(i32, Option<i64>)> {
            Ok((POINT_CLASS_UNKNOWN, None))
        }

        fn face_point_classify_fast_drop(
            &self,
            k: &Kernel,
            face: i64,
            uv: Point2,
            src_tol: f64,
        ) -> Result<(i32, Option<i64>)> {
            self.face_point_classify(k, face, uv, src_tol)
        }
    }

    #[test]
    fn bound_trim_preserves_dispatch_mapping_and_face_tolerance() {
        let k = Kernel::default();
        let (mut brep, face) = bare_owned_face();
        brep.set_editing_enabled(true);
        let surface = brep
            .face(face)
            .unwrap()
            .surface
            .as_ref()
            .unwrap()
            .clone_for_evaluation()
            .unwrap();
        let mut cache = TrimSrfCache::new(surface, SurfaceCacheOptions::default());
        cache
            .bind_face(
                face_key(EntityRef::Face(face)),
                face_handle(EntityRef::Face(face)).unwrap(),
                2.5e-4,
            )
            .unwrap();
        let entity_of = |handle| {
            if handle == face_handle(EntityRef::Face(face))? {
                Ok(EntityRef::Face(face))
            } else {
                Err(invalid(OP_BUILD, "unknown test handle"))
            }
        };
        cache
            .build_tree_with_face(
                &k,
                &mut MappedCacheFace::new(
                    BrepCacheFace {
                        b: &mut brep,
                        f: face,
                    },
                    &face_handle,
                    &entity_of,
                )
                .unwrap(),
            )
            .unwrap();
        assert!(brep.editing_enabled());
        assert_eq!(cache.base().face().unwrap(), Some(100));
        assert_eq!(cache.base().surface().owner_zone_tol_3d(), Some(2.5e-4));

        let mut base = cache.into_base();
        base.point_test_enabled = true;
        let uv = Point2::new(0.5, 0.5);
        assert!(base.uv_domain().contains_point(uv, 0.0));
        assert!(base.point_test(uv).unwrap_err().is_unported());
        assert!(base
            .point_test_with(&k, uv, None, None)
            .unwrap_err()
            .is_unported());
        assert_eq!(
            base.point_test_with(&k, uv, None, Some(&Outside)).unwrap(),
            (false, None)
        );

        let mapped = base.map_handles(|handle| Ok(handle + 1_000)).unwrap();
        assert!(mapped.is_trimmed());
        assert_eq!(mapped.face().unwrap(), Some(1_100));
        assert_eq!(mapped.surface().owner(), base.surface().owner());
        assert_eq!(mapped.surface().owner_zone_tol_3d(), Some(2.5e-4));
        assert!(base
            .map_handles::<i64>(|_| Err(invalid(OP_BUILD, "unmappable")))
            .is_err());

        base.face_was_modified = true;
        assert_eq!(
            base.point_test_with(&k, uv, None, None).unwrap(),
            (true, None)
        );
        base.face_was_modified = false;
        base.point_test_enabled = false;
        assert_eq!(
            base.point_test_with(&k, uv, None, None).unwrap(),
            (true, None)
        );
    }

    #[test]
    fn mapped_face_checks_both_directions_and_delegates_domain_queries() {
        let (mut brep, face) = bare_owned_face();
        let other_face = crate::topology::FaceId::from_index(99);
        let wrong_entity = |_| Ok(EntityRef::Face(other_face));
        assert!(MappedCacheFace::new(
            BrepCacheFace {
                b: &mut brep,
                f: face
            },
            &face_handle,
            &wrong_entity,
        )
        .is_err());

        let entity_of = |_| Ok(EntityRef::Face(face));
        let mapped = MappedCacheFace::new(
            BrepCacheFace {
                b: &mut brep,
                f: face,
            },
            &face_handle,
            &entity_of,
        )
        .unwrap();
        assert_eq!(mapped.face(), 100);
        assert_eq!(
            mapped.natural_uv_domain().unwrap(),
            Some(plane().natural_uv_domain_if_built())
        );
        assert_eq!(mapped.zone_tol_3d(&Kernel::default(), 100).unwrap(), 2.5e-4);
        // Even if the reverse mapping accepts this alias, the forward mapping
        // must name the same handle. No object key or index is decoded here.
        assert!(mapped.zone_tol_3d(&Kernel::default(), 101).is_err());
    }

    #[test]
    fn base_fallback_keeps_untrimmed_dispatch() {
        let surface = plane();
        let domain = surface.natural_uv_domain_if_built();
        let mut base: SurfaceCache<i64> =
            SurfaceCache::new(surface, domain, SurfaceCacheOptions::default());
        base.point_test_enabled = true;
        let cache = TrimSrfCache::from_base(base);
        assert!(!cache.base().is_trimmed());
        assert_eq!(
            cache
                .point_test(&Kernel::default(), Point2::new(0.5, 0.5), None)
                .unwrap(),
            (true, None)
        );
        assert_eq!(
            cache
                .point_test(&Kernel::default(), Point2::new(2.0, 2.0), None)
                .unwrap(),
            (false, None)
        );
        assert!(!cache.into_base().is_trimmed());
    }

    #[test]
    fn face_build_restores_guards_when_real_topology_is_incomplete() {
        let k = Kernel::default();
        let (mut brep, face) = bare_owned_face();
        let surface = brep
            .face(face)
            .unwrap()
            .surface
            .as_ref()
            .unwrap()
            .clone_for_evaluation()
            .unwrap();
        let mut cache = TrimSrfCache::new(surface, SurfaceCacheOptions::default());
        cache
            .bind_face(
                face_key(EntityRef::Face(face)),
                EntityRef::Face(face),
                2.5e-4,
            )
            .unwrap();
        assert!(cache
            .build_tree_with_face(
                &k,
                &mut BrepCacheFace {
                    b: &mut brep,
                    f: face
                },
            )
            .is_err());
        assert!(!brep.editing_enabled());
        assert!(cache.base().point_test_enabled);
        assert_eq!(cache.base().face_containment_done, FaceContainment::NotDone);
        assert!(!cache.base().have_t_surface_cache);
        assert!(cache.edgeuse_curves.is_empty());
        assert!(cache.base().patches().iter().all(|p| p.bezier.is_none()));
        assert!(cache.base_mut().subdivision_surfaces_mut().is_empty());
    }

    #[test]
    fn binding_rejects_a_different_owner_key_before_mutating_state() {
        let (brep, face) = bare_owned_face();
        let surface = brep
            .face(face)
            .unwrap()
            .surface
            .as_ref()
            .unwrap()
            .clone_for_evaluation()
            .unwrap();
        let mut cache = TrimSrfCache::new(surface, SurfaceCacheOptions::default());
        let mut wrong_key = face_key(EntityRef::Face(face));
        wrong_key.key.0 += 1;
        assert!(matches!(
            cache.bind_face(wrong_key, EntityRef::Face(face), 2.5e-4),
            Err(SolidError::InvalidInput { .. })
        ));
        assert!(!brep.editing_enabled());
        assert!(cache.base().tree().is_none());
        assert_eq!(cache.base().face_containment_done, FaceContainment::NotDone);
    }

    #[test]
    fn standalone_trimmed_cache_can_build_lazily_through_its_base() {
        let k = Kernel::default();
        let cache: TrimSrfCache<i64> = TrimSrfCache::new(plane(), SurfaceCacheOptions::default());
        let mut base = cache.into_base();
        assert!(base.tree().is_none());
        base.get_tree(&k).unwrap();
        assert!(base.is_trimmed());
        assert!(base.process_boundary_curves);
        // no build writes the point-test bit (#20179); a cache with no face keeps
        // every point, in and out of its domain
        assert!(base.point_test_enabled);
        assert!(base.point_test(Point2::new(0.5, 0.5)).unwrap());
        assert!(base.point_test(Point2::new(2.0, 2.0)).unwrap());
        assert!(!base.have_t_surface_cache);
        assert_eq!(base.face_containment_done, FaceContainment::NotDone);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
