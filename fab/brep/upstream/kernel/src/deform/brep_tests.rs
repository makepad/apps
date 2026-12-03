
    use super::*;
    use crate::deform::surface_map::{
        is_valid_direction, MapMode, ProjectionMode, SurfaceToSurfaceMap, SurfaceToSurfaceOptions,
    };
    use crate::geom::extent2d::Extent2d;
    use crate::kernel::KernelOptions;
    use crate::mass::integrator::properties::brep_volume_default;
    use crate::nurbs::math::CPoint;
    use crate::nurbs::srf_basic::Surface as NurbSurface;
    use crate::primitive::api_primitives::{create_box, create_cylinder};
    use crate::surface::plane::Plane;
    use crate::surface::surface::p2::{Surface, SurfaceKind};
    use crate::topology::brep::sheet::sheet_on;

    fn xy_plane() -> Surface {
        let dom = Extent2d::from_bounds(-100.0, -100.0, 100.0, 100.0);
        Surface::new(SurfaceKind::Plane(Plane::new(
            Point3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            crate::math::Vec2::new(1.0, 1.0),
            &dom,
        )))
    }

    fn flat_sheet_surface(width: f64, depth: f64) -> Surface {
        let mut grid = Vec::new();
        for iu in 0..=1_i32 {
            let x = f64::from(iu) * width;
            let mut row = Vec::new();
            for iv in 0..=1_i32 {
                let y = f64::from(iv) * depth;
                row.push(CPoint::from_point(Vec3::new(x, y, 0.0)));
            }
            grid.push(row);
        }
        let nurb = NurbSurface::new(
            grid,
            1,
            1,
            vec![0.0, 0.0, 1.0, 1.0],
            vec![0.0, 0.0, 1.0, 1.0],
        )
        .unwrap();
        Surface::new(SurfaceKind::BSpline(BSplineSurface::from_nurb(nurb, false)))
    }

    fn dome_surface(width: f64, depth: f64, height: f64) -> Surface {
        let mut grid = Vec::new();
        for iu in 0..=2_i32 {
            let u = f64::from(iu) / 2.0;
            let x = u * width;
            let mut row = Vec::new();
            for iv in 0..=2_i32 {
                let v = f64::from(iv) / 2.0;
                let y = v * depth;
                // Quadratic Bezier basis at (0.5, 0.5) has weight 0.25 on the center pole,
                // so placing the center pole at 4*height gives surface peak = height.
                let z = if iu == 1 && iv == 1 {
                    4.0 * height
                } else {
                    0.0
                };
                row.push(CPoint::from_point(Vec3::new(x, y, z)));
            }
            grid.push(row);
        }
        let nurb = NurbSurface::new(
            grid,
            2,
            2,
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        )
        .unwrap();
        Surface::new(SurfaceKind::BSpline(BSplineSurface::from_nurb(nurb, false)))
    }

    #[test]
    fn identity_surface_map_preserves_box_volume() {
        let mut k = Kernel::new(&KernelOptions::default());
        let mut bx = create_box(&mut k, Point3::new(0.0, 0.0, 0.0), 10.0, 10.0, 4.0).unwrap();
        let orig_vol = brep_volume_default(&k, &mut bx, 1e-6).unwrap();

        let base = xy_plane();
        let control = xy_plane();
        let dom = Extent2d::from_bounds(0.0, 0.0, 10.0, 10.0);
        let map = SurfaceToSurfaceMap::new(
            &base,
            dom,
            &control,
            dom,
            SurfaceToSurfaceOptions::default(),
        )
        .unwrap();

        let mut deformed = deform_brep(&mut k, &bx, &map, &DeformOptions::default()).unwrap();
        let new_vol = brep_volume_default(&k, &mut deformed, 1e-6).unwrap();
        assert!(
            (new_vol - orig_vol).abs() < 1e-2,
            "expected {orig_vol}, got {new_vol}"
        );
    }

    #[test]
    fn dome_control_surface_shapes_box_and_sheet() {
        let mut k = Kernel::new(&KernelOptions::default());
        let bx = create_box(&mut k, Point3::new(0.0, 0.0, 0.0), 10.0, 10.0, 2.0).unwrap();

        let base = xy_plane();
        let base_dom = Extent2d::from_bounds(0.0, 0.0, 10.0, 10.0);
        let control = dome_surface(10.0, 10.0, 3.0);
        let ctrl_dom = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);

        let map = SurfaceToSurfaceMap::new(
            &base,
            base_dom,
            &control,
            ctrl_dom,
            SurfaceToSurfaceOptions {
                projection: ProjectionMode::Normal,
                map_mode: MapMode::NormalToNormal,
                scale: 1.0,
                ..SurfaceToSurfaceOptions::default()
            },
        )
        .unwrap();

        // Center of bottom face (5, 5, 0) should rise to z = 3.0.
        let p_mid = map.map_point(&k, Point3::new(5.0, 5.0, 0.0)).unwrap();
        assert!(
            (p_mid.z - 3.0).abs() < 1e-4,
            "expected z=3.0, got {}",
            p_mid.z
        );

        let mut deformed = deform_brep(&mut k, &bx, &map, &DeformOptions::default()).unwrap();
        let chk =
            validation::check_brep(&mut k, &mut deformed, validation::CheckLevel::Level0).unwrap();
        assert!(
            chk.assert_valid == Some(true),
            "deformed box failed check_brep: pointers={:?} assert_valid={:?} pointer_reports={:?} reports={:?}",
            chk.pointers,
            chk.assert_valid,
            chk.pointer_reports.reports(),
            chk.reports.reports()
        );
        let failure =
            crate::topology::brep::valid_and_outward_failure(&mut k, &mut deformed).unwrap();
        assert!(
            failure.is_none(),
            "deformed box failed valid_and_outward_failure: {failure:?}"
        );
        let vol = brep_volume_default(&k, &mut deformed, 1e-5).unwrap();
        // Convex dome offset outward by h=2 along normals expands volume by Steiner's formula (> 200).
        assert!(
            vol > 220.0 && vol < 360.0,
            "unexpected NormalToNormal deformed volume {vol}"
        );

        // Under Translate mode, vertical shearing preserves exact volume (Cavalieri's principle: 200.0).
        let translate_map = SurfaceToSurfaceMap::new(
            &base,
            base_dom,
            &control,
            ctrl_dom,
            SurfaceToSurfaceOptions {
                projection: ProjectionMode::Normal,
                map_mode: MapMode::Translate,
                scale: 1.0,
                ..SurfaceToSurfaceOptions::default()
            },
        )
        .unwrap();
        let mut sheared =
            deform_brep(&mut k, &bx, &translate_map, &DeformOptions::default()).unwrap();
        let sheared_vol = brep_volume_default(&k, &mut sheared, 1e-5).unwrap();
        assert!(
            (sheared_vol - 200.0).abs() < 1.0,
            "expected Cavalieri volume 200.0, got {sheared_vol}"
        );

        // Sheet body deformation: bounded flat sheet over [0,10]^2 deformed onto the dome.
        let flat = flat_sheet_surface(10.0, 10.0);
        let (sheet, _f) = sheet_on(&mut k, flat, 1e-6).unwrap();
        let deformed_sheet = deform_brep(&mut k, &sheet, &map, &DeformOptions::default()).unwrap();
        let faces = brep_faces(&deformed_sheet, None).unwrap();
        assert_eq!(faces.len(), 1);
        let face_srf = deformed_sheet
            .face(faces[0])
            .unwrap()
            .surface
            .as_ref()
            .unwrap();
        let center_pt = face_srf.evaluate_point(&k, Point2::new(0.5, 0.5)).unwrap();
        assert!(
            (center_pt.z - 3.0).abs() < 1e-2,
            "expected deformed sheet center z ≈ 3.0, got {}",
            center_pt.z
        );
    }

    #[test]
    fn cell_interior_bump_vanishing_on_initial_grid_lines_is_captured() {
        let mut k = Kernel::new(&KernelOptions::default());
        let flat = flat_sheet_surface(10.0, 10.0);
        let (sheet, _f) = sheet_on(&mut k, flat, 1e-6).unwrap();

        // Build a smooth cubic B-spline control surface on [0, 1]^2 with a localized bump
        // strictly inside the first cell [0, 0.25] x [0, 0.25], vanishing identically on
        // every initial 5x5 grid line u, v ∈ {0.0, 0.25, 0.5, 0.75, 1.0}.
        // With clamped cubic knot vector [0,0,0,0, 0.25, 0.25, 0.25, 1,1,1,1] (Wait: C^0 at
        // 0.25 gives support [0, 0.25]; even smoother: C^2 clamped cubic with knots
        // [0,0,0,0, 0.0625, 0.125, 0.1875, 0.25, 0.5, 0.75, 1,1,1,1] -> single B-spline
        // basis function B_{1,3} is C^2 smooth and strictly supported on [0, 0.25]!).
        let knots = vec![
            0.0, 0.0, 0.0, 0.0, 0.0625, 0.125, 0.1875, 0.25, 0.5, 0.75, 1.0, 1.0, 1.0, 1.0,
        ];
        // Greville abscissae for exact linear x(u), y(v) parameterization.
        let n_cp = knots.len() - 4; // 10 control points
        let greville: Vec<f64> = (0..n_cp)
            .map(|i| (knots[i + 1] + knots[i + 2] + knots[i + 3]) / 3.0)
            .collect();
        // Basis function index 3 has support [knots[3], knots[7]] = [0.0, 0.25]!
        // It is C^2 smooth everywhere, vanishes identically at u = 0 and u >= 0.25,
        // and peaks inside (0, 0.25) near u = 0.125!
        let mut grid = Vec::new();
        for iu in 0..n_cp {
            let mut row = Vec::new();
            for iv in 0..n_cp {
                let z = if iu == 3 && iv == 3 { 4.0 } else { 0.0 };
                row.push(CPoint::from_point(Vec3::new(
                    greville[iu] * 10.0,
                    greville[iv] * 10.0,
                    z,
                )));
            }
            grid.push(row);
        }
        let nurb = NurbSurface::new(grid, 3, 3, knots.clone(), knots).unwrap();
        let control = Surface::new(SurfaceKind::BSpline(BSplineSurface::from_nurb(nurb, false)));
        let base = xy_plane();
        let base_dom = Extent2d::from_bounds(0.0, 0.0, 10.0, 10.0);
        let ctrl_dom = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);

        let map = SurfaceToSurfaceMap::new(
            &base,
            base_dom,
            &control,
            ctrl_dom,
            SurfaceToSurfaceOptions {
                projection: ProjectionMode::Normal,
                map_mode: MapMode::Translate,
                scale: 1.0,
                ..SurfaceToSurfaceOptions::default()
            },
        )
        .unwrap();

        // Confirm the bump is strictly nonzero inside the first cell at (1.25, 1.25)
        // while vanishing on the initial 5x5 grid lines.
        let expected_peak = map.map_point(&k, Point3::new(1.25, 1.25, 0.0)).unwrap();
        assert!(
            expected_peak.z > 0.5,
            "bump should be substantial: {}",
            expected_peak.z
        );
        assert!(
            map.map_point(&k, Point3::new(2.5, 2.5, 0.0))
                .unwrap()
                .z
                .abs()
                < 1e-12
        );

        let tol = 1e-2;
        let deformed = deform_brep(
            &mut k,
            &sheet,
            &map,
            &DeformOptions {
                tolerance: tol,
                faces: None,
            },
        )
        .unwrap();
        let faces = brep_faces(&deformed, None).unwrap();
        let face_srf = deformed.face(faces[0]).unwrap().surface.as_ref().unwrap();
        let got_peak = face_srf
            .evaluate_point(&k, Point2::new(0.125, 0.125))
            .unwrap();
        assert!(
            (got_peak.z - expected_peak.z).abs() <= tol,
            "interior bump missed: got z={}, expected z={}",
            got_peak.z,
            expected_peak.z
        );
    }

    #[test]
    fn zero_scale_and_identity_preserve_exact_cylinder_analytics() {
        let mut k = Kernel::new(&KernelOptions::default());
        let cyl = create_cylinder(&mut k, Point3::new(5.0, 5.0, 0.0), 3.0, 4.0).unwrap();
        let (mut base_sheet, base_f) =
            sheet_on(&mut k, flat_sheet_surface(10.0, 10.0), 1e-6).unwrap();
        let (mut dome_sheet, dome_f) =
            sheet_on(&mut k, dome_surface(10.0, 10.0, 3.0), 1e-6).unwrap();

        // Zero scale on a non-trivial dome still preserves exact cylinder/circle analytics.
        let zero_out = deform_brep_by_surface(
            &mut k,
            &cyl,
            &mut base_sheet,
            base_f,
            &mut dome_sheet,
            dome_f,
            SurfaceToSurfaceOptions {
                scale: 0.0,
                ..SurfaceToSurfaceOptions::default()
            },
            &DeformOptions::default(),
        )
        .unwrap();
        let has_exact_cone = brep_faces(&zero_out, None).unwrap().into_iter().any(|f| {
            matches!(
                zero_out.face(f).unwrap().surface.as_ref().unwrap().kind(),
                SurfaceKind::Cone(_)
            )
        });
        assert!(
            has_exact_cone,
            "zero scale must preserve exact analytic cylinder face"
        );

        // Identity map (base == control) at scale = 1.0 also preserves exact cylinder analytics.
        let (mut base_sheet_2, base_f_2) =
            sheet_on(&mut k, flat_sheet_surface(10.0, 10.0), 1e-6).unwrap();
        let id_out = deform_brep_by_surface(
            &mut k,
            &cyl,
            &mut base_sheet,
            base_f,
            &mut base_sheet_2,
            base_f_2,
            SurfaceToSurfaceOptions::default(),
            &DeformOptions::default(),
        )
        .unwrap();
        let has_exact_cone_id = brep_faces(&id_out, None).unwrap().into_iter().any(|f| {
            matches!(
                id_out.face(f).unwrap().surface.as_ref().unwrap().kind(),
                SurfaceKind::Cone(_)
            )
        });
        assert!(
            has_exact_cone_id,
            "identity map must preserve exact analytic cylinder face"
        );
    }

    #[test]
    fn directional_projection_rejects_misses_and_accepts_tiny_scale_directions() {
        let k = Kernel::new(&KernelOptions::default());
        assert!(is_valid_direction(Vec3::new(0.0, 0.0, 1e-13)));
        assert!(is_valid_direction(Vec3::new(0.0, 0.0, 1e200)));
        assert!(!is_valid_direction(Vec3::new(0.0, 0.0, 0.0)));
        assert!(!is_valid_direction(Vec3::new(f64::NAN, 0.0, 1.0)));

        let base = xy_plane();
        let dom = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let map = SurfaceToSurfaceMap::new(
            &base,
            dom,
            &base,
            dom,
            SurfaceToSurfaceOptions {
                projection: ProjectionMode::Direction(Vec3::new(0.0, 0.0, 1e-13)),
                map_mode: MapMode::Translate,
                scale: 1.0,
                tolerance: 1e-4,
                ..SurfaceToSurfaceOptions::default()
            },
        )
        .unwrap();
        // Interior hit succeeds.
        let hit = map.map_point(&k, Point3::new(0.5, 0.5, 1.0)).unwrap();
        assert!((hit - Point3::new(0.5, 0.5, 1.0)).length() < 1e-9);
        // Ray through (2, 0.5, 1) along +Z misses [0, 1]^2 and must be rejected.
        assert!(map.map_point(&k, Point3::new(2.0, 0.5, 1.0)).is_err());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
