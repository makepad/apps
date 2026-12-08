
    use super::*;
    use crate::nurbs::b_spline_curve::p1::NurbCircleParam;

    fn line(a: Point3, b: Point3) -> BSplineCurve {
        BSplineCurve::create_line_segment(3, a, b).expect("line")
    }

    /// A plane through `origin` spanned by `x` and `y`, domain `[0,1]^2`.
    fn plane(origin: Point3, x: Vec3, y: Vec3) -> Surface {
        Surface::from(crate::surface::plane::Plane::new(
            origin,
            x,
            y,
            Vec2::new(1.0, 1.0),
            &Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0),
        ))
    }

    fn rail(k: &Kernel, d: f64, base: Surface, id: u32) -> OffsetSurface {
        OffsetSurface::new(k, d, base, SurfaceId::Free(id), 0).expect("offset")
    }

    fn tsect(p1: Point3, p2: Point3) -> TsectPnt {
        let mut t = TsectPnt::new();
        *t.srf_pos_mut(SrfIndex::First) = p1;
        *t.srf_pos_mut(SrfIndex::Second) = p2;
        t
    }

    fn assisted_parallel_planes() -> ConstantRadiusAssistedFs {
        let k = Kernel::default();
        let x = Vec3::new(1.0, 0.0, 0.0);
        let y = Vec3::new(0.0, 1.0, 0.0);
        ConstantRadiusAssistedFs::from_parts(
            1e-6,
            0.5,
            0.03,
            [1.0, 2.0],
            [
                Some(rail(&k, 7.0, plane(Vec3::new(0.0, 0.0, 0.0), x, y), 11)),
                Some(rail(&k, 9.0, plane(Vec3::new(0.0, 0.0, 1.0), x, y), 29)),
            ],
            [1.0, -1.0],
            [None, None],
        )
    }

    #[test]
    fn assisted_virtuals_use_ported_constant_radius_methods() {
        let mut fs = assisted_parallel_planes();
        let mut distance = -17.0;
        let ops: &mut dyn FilletSolverOps = &mut fs;
        assert!(ops.uses_constant_offset_equations());
        assert_eq!(ops.jacobian_size().expect("size"), 4);
        assert!(!ops.offset_radii_can_change().expect("fixed radii"));
        assert_eq!(
            ops.type_code().expect("type"),
            CONSTANT_RADIUS_ASSISTED_FS_TYPE
        );
        ops.setup_offset_values(&TsectPnt::new(), Some(&mut distance))
            .expect("offsets");
        assert_eq!(distance, 1.0);
        ops.setup_offset_values(&TsectPnt::new(), None)
            .expect("optional distance");
        assert!(!ops.is_kind_of(0).expect("unrelated type"));
        assert!(ops
            .is_kind_of(CONSTANT_RADIUS_ASSISTED_FS_TYPE)
            .expect("assisted type"));
        assert_eq!(fs.surface(0).expect("first rail").offset_distance(), 1.0);
        assert_eq!(fs.surface(1).expect("second rail").offset_distance(), -2.0);
    }

    #[test]
    fn custom_constraints_do_not_inherit_affine_offset_equations() {
        let tower = EiffelTowerFs::new(assisted_parallel_planes(), 0.5);
        let secant = SecantConstantRadiusFs::new(assisted_parallel_planes(), 0.5);
        assert!(!tower.uses_constant_offset_equations());
        assert!(!secant.uses_constant_offset_equations());
    }

    #[test]
    fn assisted_virtual_jacobian_writes_rail_offsets_values_and_matrix() {
        let k = Kernel::default();
        for rail_index in [0, 1] {
            let mut fs = assisted_parallel_planes();
            let x = [99.0, 99.0, 0.25, 0.75, 0.5, 0.125];
            let mut load = JacobianLoad {
                rail_index,
                surface1: None,
                surf1_offset: 71,
                surface2: None,
                surf2_offset: 83,
                x: &x,
            };
            let (mut ne, mut np) = (1, 2);
            let mut f = [17.0; 5];
            let mut matrix = Matrix::new(4, 6);
            let ops: &mut dyn FilletSolverOps = &mut fs;
            assert!(!ops
                .load_jacobian(&k, &mut ne, &mut np, &mut load, &mut f, Some(&mut matrix))
                .expect("jacobian"));
            assert_eq!((ne, np), (4, 6));
            assert_eq!(
                [load.surf1_offset, load.surf2_offset],
                if rail_index == 0 { [2, 4] } else { [4, 2] }
            );
            assert_eq!(f, [17.0, -0.25, 0.625, 2.0, 17.0]);
            for (row, expected) in [
                [1.0, 0.0, -1.0, 0.0],
                [0.0, 1.0, 0.0, -1.0],
                [0.0, 0.0, 0.0, 0.0],
            ]
            .iter()
            .enumerate()
            {
                for (column, value) in expected.iter().enumerate() {
                    assert_eq!(matrix.at(row + 1, column + 2).expect("entry"), *value);
                }
            }
        }
    }

    #[test]
    fn assisted_virtual_jacobian_preserves_offsets_after_later_error() {
        let k = Kernel::default();
        let mut fs = assisted_parallel_planes();
        let mut load = JacobianLoad {
            rail_index: 1,
            surface1: None,
            surf1_offset: 71,
            surface2: None,
            surf2_offset: 83,
            x: &[0.25, 0.75],
        };
        let (mut ne, mut np) = (0, 0);
        let mut f = [17.0; 3];
        let ops: &mut dyn FilletSolverOps = &mut fs;
        assert!(matches!(
            ops.load_jacobian(&k, &mut ne, &mut np, &mut load, &mut f, None),
            Err(SolidError::InvalidInput { .. })
        ));
        assert_eq!((ne, np), (0, 4));
        assert_eq!([load.surf1_offset, load.surf2_offset], [2, 0]);
        assert_eq!(f, [17.0; 3]);
    }

    #[test]
    fn cross_section_point_curve_when_rails_meet() {
        let k = &Kernel::default();
        let p = Point3::new(1.0, 2.0, 3.0);
        let c = cross_section(k, p, p, p, p, 1e-6).expect("point curve");
        let q = c.evaluate_point(0.5).expect("eval");
        assert!(q.distance(p) < 1e-12);
    }

    #[test]
    fn cross_section_tower_arcs_end_on_rails() {
        let k = &Kernel::default();
        // R1 = 2 swept 60 degrees, then R2 = 1 swept 30 more degrees
        let h = 3.0f64.sqrt() / 2.0;
        let s1 = Point3::new(0.0, 0.0, 0.0);
        let p1 = Point3::new(0.0, 0.0, 2.0);
        let p2 = Point3::new(0.0, h, 1.5);
        let s2 = Point3::new(0.0, h + 1.0, 1.5);
        let c = cross_section(k, p1, p2, s1, s2, 1e-6).expect("tower");
        let ivl = c.natural_interval();
        let a = c.evaluate_point(ivl.min()).expect("eval");
        let b = c.evaluate_point(ivl.max()).expect("eval");
        assert!(a.distance(s1) < 1e-9, "{a:?}");
        assert!(b.distance(s2) < 1e-6, "{b:?}");
    }

    #[test]
    fn create_surface_rejects_mismatched_points() {
        let k = Kernel::default();
        let mut r1 = line(Point3::new(0.0, 1.0, 0.0), Point3::new(5.0, 1.0, 0.0));
        let mut r2 = line(Point3::new(0.0, 0.0, 1.0), Point3::new(5.0, 0.0, 1.0));
        let pts = [tsect(
            Point3::new(0.0, 1.0, 1.0),
            Point3::new(0.0, 1.0, 1.0),
        )];
        let r = EiffelTowerCrossSectionFsg::new().create_surface(&k, 1e-6, &mut r1, &mut r2, &pts);
        assert!(r.is_err());
    }

    #[test]
    fn create_surface_ruled_for_parallel_lines() {
        let k = Kernel::default();
        let mut r1 = line(Point3::new(0.0, 1.0, 0.0), Point3::new(5.0, 1.0, 0.0));
        let mut r2 = line(Point3::new(0.0, 0.0, 1.0), Point3::new(5.0, 0.0, 1.0));
        let pts = [
            tsect(Point3::new(0.0, 1.0, 1.0), Point3::new(0.0, 1.0, 1.0)),
            tsect(Point3::new(5.0, 1.0, 1.0), Point3::new(5.0, 1.0, 1.0)),
        ];
        let s = EiffelTowerCrossSectionFsg::new()
            .create_surface(&k, 1e-6, &mut r1, &mut r2, &pts)
            .expect("surface");
        let d = s.natural_uv_domain();
        assert_eq!((d.min().x, d.max().x), (0.0, 1.0));
        assert_eq!((d.min().y, d.max().y), (0.0, 1.0));
    }

    #[test]
    fn rail_surfaces_take_base_singularities_then_evaluate() {
        let k = Kernel::default();
        let o = Vec3::new(0.0, 0.0, 0.0);
        let (x, y, z) = (
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(0.0, 0.0, 1.0),
        );
        // upstream's default lSingularities asks the base: a plane has none
        let rail0 = OffsetSurface::new(
            &k,
            2.0,
            plane(o, x, y),
            SurfaceId::Free(0),
            offset_surface::SS_UNKNOWN,
        )
        .unwrap();
        assert_eq!(
            rail0.surface.singularities(),
            crate::geom::extent2d::SS_NONE
        );
        let base = ConstantRadiusAssistedFs::from_parts(
            1e-6,
            0.5,
            0.03,
            [2.0, 1.0],
            [
                Some(rail(&k, 2.0, plane(o, x, y), 0)),
                Some(rail(&k, 1.0, plane(o, y, z), 1)),
            ],
            [1.0, 1.0],
            [None, None],
        );
        let mut fs = EiffelTowerFs::new(base, 0.3);
        let (mut ne, mut np) = (0, 0);
        let xs = [0.5, 0.5, 0.5, 0.5];
        let mut f = [0.0; 3];
        let mut load = JacobianLoad {
            rail_index: 0,
            surface1: None,
            surf1_offset: 0,
            surface2: None,
            surf2_offset: 0,
            x: &xs,
        };
        let r = fs.load_jacobian(&k, &mut ne, &mut np, &mut load, &mut f, None);
        assert!(r.is_ok(), "{r:?}");
        assert_eq!(np, 4);
        assert!(f.iter().all(|v| v.is_finite()));
        // left at the fillet offsets
        assert_eq!(fs.base.surface(0).expect("rail 0").offset_distance(), 2.0);
        assert_eq!(fs.base.surface(1).expect("rail 1").offset_distance(), 1.0);
        let _ = NurbCircleParam::Quadratic;
    }

    #[test]
    fn load_initial_values_without_surf2_calcs_is_a_no_op() {
        let k = Kernel::default();
        let o = Vec3::new(0.0, 0.0, 0.0);
        let off = rail(
            &k,
            1.0,
            plane(o, Vec3::new(1.0, 0.0, 0.0), Vec3::new(0.0, 1.0, 0.0)),
            0,
        );
        let base = ConstantRadiusAssistedFs::from_parts(
            1e-6,
            0.5,
            0.03,
            [1.0, 1.0],
            [Some(off.clone()), None],
            [1.0, -1.0],
            [None, None],
        );
        let mut fs = SecantConstantRadiusFs::new(base, 0.2);
        let mut ivl = ExtentNd::new(4);
        let mut per = vec![false, true];
        let mut g = vec![0.25, 0.75];
        let mut surface1 = off;
        let r = fs
            .load_initial_values(
                &k,
                None,
                false,
                0,
                &mut surface1,
                0,
                &mut ivl,
                &mut per,
                &mut g,
            )
            .expect("no-op");
        assert_eq!(r, None);
        assert_eq!(per, vec![false, true]);
        assert_eq!(g, vec![0.25, 0.75]);
    }

    #[test]
    fn surface_offset_shares_matching_surfaces() {
        let x = [0.0; 8];
        let load = JacobianLoad {
            rail_index: 1,
            surface1: Some(SurfaceId::Free(7)),
            surf1_offset: 4,
            surface2: Some(SurfaceId::Free(3)),
            surf2_offset: 6,
            x: &x,
        };
        let mut np = 2;
        // rail 0 matches rpSurface2 for lRailIndex 1
        let off = surface_offset(&mut np, &load, 0, SurfaceId::Free(3), OP).expect("off");
        assert_eq!((off, np), (6, 2));
        // rail 1 matches rpSurface1 for lRailIndex 1
        let off = surface_offset(&mut np, &load, 1, SurfaceId::Free(7), OP).expect("off");
        assert_eq!((off, np), (4, 2));
        // no match: next two parameters
        let off = surface_offset(&mut np, &load, 1, SurfaceId::Free(9), OP).expect("off");
        assert_eq!((off, np), (2, 4));
    }

    /// Two global-solve feet on opposite ends of a periodic surface's seam represent one 3D foot
    /// and collapse cleanly; genuinely distinct 3D feet stay rejected (`None`).
    #[test]
    fn unique_surface_foot_collapses_periodic_seam_feet_only() {
        let mut k = Kernel::default();
        let cyl = crate::primitive::api_primitives::create_cylinder(
            &mut k,
            Point3::new(0.0, 0.0, 0.0),
            5.0,
            10.0,
        )
        .unwrap();
        let surf = cyl
            .faces()
            .ids()
            .filter_map(|f| crate::topology::face::p2::surface(&cyl, f).ok().flatten())
            .find(|s| matches!(s.kind(), SurfaceKind::Cone(_)))
            .unwrap()
            .clone_for_evaluation()
            .unwrap();
        let dom = surf.natural_uv_domain_with_nurb(&k).unwrap();
        let mid_v = 0.5 * (dom.min().y + dom.max().y);
        let seam_feet = [
            Point2::new(dom.min().x, mid_v),
            Point2::new(dom.max().x, mid_v),
        ];
        // Same 3D seam point on a u-periodic cylinder collapses to the first foot.
        assert_eq!(
            unique_surface_foot(&k, &surf, [1, 0], &dom, &seam_feet).unwrap(),
            Some(seam_feet[0])
        );
        // Non-periodic flag refuses multiple solutions even if 3D points match.
        assert_eq!(
            unique_surface_foot(&k, &surf, [0, 0], &dom, &seam_feet).unwrap(),
            None
        );
        // Distinct 3D points on opposite sides of the cylinder are never collapsed.
        let mid_u = 0.5 * (dom.min().x + dom.max().x);
        let distinct = [Point2::new(dom.min().x, mid_v), Point2::new(mid_u, mid_v)];
        assert_eq!(
            unique_surface_foot(&k, &surf, [1, 0], &dom, &distinct).unwrap(),
            None
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
