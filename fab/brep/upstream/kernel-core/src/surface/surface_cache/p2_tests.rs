
    use super::*;
    use crate::geom::tree::Tree;
    use crate::nurbs::b_spline_surface::BSplineSurface;
    use crate::nurbs::math::{CPoint, NOW};
    use crate::surface::surface_cache::p1::{BezierPatch, SurfaceCacheOptions};

    fn bilinear(z: f64) -> NurbSurface {
        let net = vec![
            vec![
                CPoint::new(0.0, 0.0, 0.0, NOW),
                CPoint::new(0.0, 1.0, 0.0, NOW),
            ],
            vec![
                CPoint::new(1.0, 0.0, 0.0, NOW),
                CPoint::new(1.0, 1.0, z, NOW),
            ],
        ];
        NurbSurface::new(
            net,
            1,
            1,
            vec![0.0, 0.0, 1.0, 1.0],
            vec![0.0, 0.0, 1.0, 1.0],
        )
        .expect("surface")
    }

    fn biquad() -> NurbSurface {
        let net = (0..4)
            .map(|i| {
                (0..3)
                    .map(|j| CPoint::new(f64::from(i), f64::from(j), f64::from(i * j) * 0.3, NOW))
                    .collect()
            })
            .collect();
        NurbSurface::new(
            net,
            2,
            2,
            vec![0.0, 0.0, 0.0, 0.5, 1.0, 1.0, 1.0],
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        )
        .expect("surface")
    }

    #[test]
    fn bezier_block_counts_spans() {
        let b = create_bezier_patch_block(&biquad()).expect("block");
        assert_eq!((b.num_u_spans, b.num_v_spans), (2, 1));
        assert_eq!(b.beziers.len(), 2);
        assert_eq!(b.beziers[0].degrees(), (2, 2));
    }

    #[test]
    fn approximate_block_limits_splits() {
        let mut k = vec![0.0, 0.1, 0.2, 0.3, 0.4, 0.5, 0.6, 1.0];
        limit_splits(&mut k);
        assert_eq!(k.len(), 6);
        assert_eq!(k[0], 0.0);
        assert_eq!(k[5], 1.0);
        assert_eq!(k[1], 0.0 + (1.0 / 5.0) * 1.0);
        let mut short = vec![0.0, 1.0];
        limit_splits(&mut short);
        assert_eq!(short, vec![0.0, 1.0]);
    }

    #[test]
    fn add_curves_evicts_oldest() {
        let s = Surface::from(BSplineSurface::from_nurb(bilinear(0.0), false));
        let d = s.natural_uv_domain_if_built();
        let mut c: SurfaceCache<i64> = SurfaceCache::new(s, d, SurfaceCacheOptions::default());
        for i in 0..7 {
            let key = AltCacheKey {
                long: Some(i),
                ..AltCacheKey::default()
            };
            c.add_curves_to_cache(AltSrfCacheType::Silhouette, 0.1, 0.2, &key, None, None)
                .expect("add");
        }
        assert_eq!(c.alt_caches().len(), MAX_ALT_CACHES);
        let newest = AltCacheKey {
            long: Some(6),
            ..AltCacheKey::default()
        };
        assert!(c.alt_caches()[0].match_cache(AltSrfCacheType::Silhouette, 0.1, 0.2, &newest));
    }

    fn patch_cache(z: f64, opts: SurfaceCacheOptions) -> SurfaceCache<i64> {
        let s = Surface::from(BSplineSurface::from_nurb(bilinear(z), false));
        let d = s.natural_uv_domain_if_built();
        let mut c = SurfaceCache::new(s, d, opts);
        c.set_surface_handle(Some(-7));
        let mut tree: Tree<i64> = Tree::new(None);
        tree.add_node(TreeNode {
            aux_type: AuxDataType::BezierSurface,
            data: NodeData::Surface(SurfaceAux {
                split_dir: SplitDir::U,
                is_marked: false,
                node_class: NodeClass::Unknown,
                face: None,
                surface: Some(-7),
                slot: Some(0),
            }),
            ..TreeNode::new()
        });
        let mut pb = PseudoBox::new();
        pb.set_intervals(
            crate::geom::extent1d::Extent1d::from_raw(0.0, 1.0),
            crate::geom::extent1d::Extent1d::from_raw(0.0, 1.0),
            crate::geom::extent1d::Extent1d::from_raw(0.0, z),
        );
        c.patches_mut().push(BezierPatch {
            aux: BezierAux2d {
                uv_domain: d,
                ..BezierAux2d::default()
            },
            bezier: Some(bilinear(z)),
            pseudo_box: pb,
            ..BezierPatch::default()
        });
        c.set_tree(Some(tree));
        c
    }

    #[test]
    fn flat_patch_passes_chord_height() {
        let k = Kernel::default();
        let opts = SurfaceCacheOptions {
            chord_height_tolerance: 0.01,
            ..SurfaceCacheOptions::default()
        };
        let mut c = patch_cache(0.0, opts);
        let t = c.test_against_tolerances(&k, NodeId(0)).expect("test");
        assert!(!t.needs_subdivision);
        assert!(c.aux(NodeId(0)).expect("aux").chord_height_satisfied);
    }

    #[test]
    fn twisted_patch_needs_subdivision() {
        let k = Kernel::default();
        let opts = SurfaceCacheOptions {
            chord_height_tolerance: 0.01,
            ..SurfaceCacheOptions::default()
        };
        let mut c = patch_cache(1.0, opts);
        let t = c.test_against_tolerances(&k, NodeId(0)).expect("test");
        assert!(t.needs_subdivision);
    }

    #[test]
    fn block_subdivision_without_surface_is_null_pointer() {
        let mut c = patch_cache(0.0, SurfaceCacheOptions::default());
        if let Some(t) = c.tree_mut() {
            if let NodeData::Surface(a) = &mut t.node_mut(NodeId(0)).expect("node").data {
                a.surface = None;
            }
        }
        let e = c
            .subdivide_by_block(&Kernel::default(), NodeId(0))
            .expect_err("null");
        assert_eq!(e.upstream_status(), Some(1006));
        // the node is the caller's: a refusal of its input, not a kernel defect
        assert_eq!(e.kind(), crate::error::ErrorKind::InvalidInput);
        assert!(!e.is_defect());
    }

    #[test]
    fn nth_bounding_plane_rejects_large_index() {
        let k = Kernel::default();
        let s = Surface::from(BSplineSurface::from_nurb(bilinear(0.0), false));
        let mut bp = PatchBoundaryBoundingPlanes::new(s.natural_uv_domain_if_built());
        let r = bp.nth_bounding_plane(&k, &s, 4);
        assert!(r.is_err() || !r.expect("ok").plane_exists);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
