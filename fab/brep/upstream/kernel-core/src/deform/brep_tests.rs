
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

    /// The dome lift `Φ(x, y, z) = (x, y, z + h(x, y))`, `h` the dome over [0, 10]² (peak 3):
    /// the xy plane as base (projected onto along its normal), the dome as control, Translate.
    fn dome_lift_map<'a>(base: &'a Surface, dome: &'a Surface) -> SurfaceToSurfaceMap<'a> {
        SurfaceToSurfaceMap::new(
            base,
            Extent2d::from_bounds(0.0, 0.0, 10.0, 10.0),
            dome,
            Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0),
            SurfaceToSurfaceOptions {
                projection: ProjectionMode::Normal,
                map_mode: MapMode::Translate,
                scale: 1.0,
                ..SurfaceToSurfaceOptions::default()
            },
        )
        .unwrap()
    }

    

    

    fn assert_encloses(what: &str, (lo, hi): (f64, f64), want: f64) {
        assert!(
            lo <= want + 1e-9 && hi >= want - 1e-9 && hi - lo < 1e-6,
            "{what} = ({lo}, {hi}), want {want}"
        );
    }

    /// With `h = 48 u(1-u) v(1-v)`, `u = x/10`, `v = y/10`, at (4, 3): `h_x = 0.2016`,
    /// `h_y = 0.4608`, `h_xx = -0.2016`, `h_xy = 0.0384`, `h_yy = -0.2304`. The lift's
    /// second-order enclosure holds `J = I + e_z ⊗ ∇h` and `H_z = ∇²h`. A curved base (either
    /// projection: along a direction its root can jump between grid seeds inside one box) and
    /// `NormalToNormal` give none.
    #[test]
    fn second_jet_encloses_the_dome_lift_derivatives() {
        let k = Kernel::new(&KernelOptions::default());
        let base = xy_plane();
        let dome = dome_surface(10.0, 10.0, 3.0);
        let lift = dome_lift_map(&base, &dome);
        let p = [(4.0, 4.0), (3.0, 3.0), (0.5, 0.5)];
        let grad = [0.2016, 0.4608, 0.0];
        let hess_z = [[-0.2016, 0.0384, 0.0], [0.0384, -0.2304, 0.0], [0.0; 3]];

        let (jac, hess) = lift.enclose_second_jet(&k, p).unwrap().unwrap();
        for (r, (jrow, hrow)) in jac.iter().zip(hess.iter()).enumerate() {
            for (c, &j) in jrow.iter().enumerate() {
                let eye = if r == c { 1.0 } else { 0.0 };
                let want = if r == 2 { eye + grad[c] } else { eye };
                assert_encloses(&format!("J[{r}][{c}]"), j, want);
            }
            for (a, row) in hrow.iter().enumerate() {
                for (b, &h) in row.iter().enumerate() {
                    let want = if r == 2 { hess_z[a][b] } else { 0.0 };
                    assert_encloses(&format!("H[{r}][{a}][{b}]"), h, want);
                }
            }
        }

        let flat = flat_sheet_surface(10.0, 10.0);
        let unit = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        for (projection, map_mode) in [
            (ProjectionMode::Normal, MapMode::Translate),
            (
                ProjectionMode::Direction(Vec3::new(0.0, 0.0, 1.0)),
                MapMode::Translate,
            ),
            (
                ProjectionMode::Direction(Vec3::new(0.0, 0.0, 1.0)),
                MapMode::NormalToNormal,
            ),
        ] {
            let map = SurfaceToSurfaceMap::new(
                &dome,
                unit,
                &flat,
                unit,
                SurfaceToSurfaceOptions {
                    projection,
                    map_mode,
                    ..SurfaceToSurfaceOptions::default()
                },
            )
            .unwrap();
            assert!(map.enclose_second_jet(&k, p).unwrap().is_none());
        }
    }

    /// A degree-1 curve with a kink at t = 0.5: its second derivative is zero on both sides,
    /// so over a span across the kink the Taylor remainder would miss the slope jump. That
    /// span gives no second-order jet; a span ending on the kink does.
    #[test]
    fn curve_second_jet_refuses_a_span_across_a_slope_jump() {
        let pts = [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0)]
            .map(|(x, y)| CPoint::from_point(Vec3::new(x, y, 0.0)))
            .to_vec();
        let nurb = NurbCurve::new(pts, 1, vec![0.0, 0.0, 0.5, 1.0, 1.0]).unwrap();
        let kinked = Curve::new(CurveKind::BSpline(BSplineCurve::from_nurb(nurb, 3, false)));
        assert!(curve_jet2_ivl(&kinked, Ivl::new(0.25, 0.75))
            .unwrap()
            .is_none());
        assert!(curve_jet2_ivl(&kinked, Ivl::new(0.0, 0.5))
            .unwrap()
            .is_some());
    }

    /// Along Z onto the xy plane with control `C(u, v) = (u, v, u)`: `Φ(x, y, z) = (x, y,
    /// z + x)`. Next to a seed of the grid search (4/9, 4/9) the iterative projection
    /// stopped on the seed within its tolerance; the planar base now uses the exact affine
    /// projection, the one the enclosures hold.
    #[test]
    fn plane_base_map_point_is_the_enclosed_affine_projection() {
        let k = Kernel::new(&KernelOptions::default());
        let base = xy_plane();
        let grid = (0..=1_i32)
            .map(|iu| {
                let u = f64::from(iu);
                (0..=1_i32)
                    .map(|iv| CPoint::from_point(Vec3::new(u, f64::from(iv), u)))
                    .collect()
            })
            .collect();
        let knots = vec![0.0, 0.0, 1.0, 1.0];
        let nurb = NurbSurface::new(grid, 1, 1, knots.clone(), knots).unwrap();
        let control = Surface::new(SurfaceKind::BSpline(BSplineSurface::from_nurb(nurb, false)));
        let unit = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let map = SurfaceToSurfaceMap::new(
            &base,
            unit,
            &control,
            unit,
            SurfaceToSurfaceOptions {
                projection: ProjectionMode::Direction(Vec3::new(0.0, 0.0, 1.0)),
                map_mode: MapMode::Translate,
                scale: 1.0,
                tolerance: 0.01,
                ..SurfaceToSurfaceOptions::default()
            },
        )
        .unwrap();
        let (x, y) = (4.0 / 9.0 + 1e-6, 4.0 / 9.0);
        let q = map.map_point(&k, Point3::new(x, y, 0.5)).unwrap();
        let want = 0.5 + x;
        assert!(
            (q.x - x).abs() < 1e-12 && (q.y - y).abs() < 1e-12 && (q.z - want).abs() < 1e-12,
            "{q:?}, want z {want}"
        );
        let phi = map
            .enclose_box(&k, [(x, x), (y, y), (0.5, 0.5)])
            .unwrap()
            .unwrap();
        assert!(phi[2].0 <= q.z && q.z <= phi[2].1, "{phi:?} vs {}", q.z);
    }

    /// A 2 × 2 × 1 box lifted onto the dome certifies within 1e-4 mm and keeps its
    /// volume (points move along Z only). With the first-order bound alone it ran out of its
    /// sample budget (`dome_lift_timings_first_and_second_order`).
    #[test]
    fn dome_lift_certifies_within_a_tenth_of_a_micron() {
        let mut k = Kernel::new(&KernelOptions::default());
        let base = xy_plane();
        let dome = dome_surface(10.0, 10.0, 3.0);
        let map = dome_lift_map(&base, &dome);
        let bx = create_box(&mut k, Point3::new(4.0, 4.0, 0.0), 2.0, 2.0, 1.0).unwrap();
        let options = DeformOptions {
            tolerance: 1e-4,
            faces: None,
        };
        let mut lifted = deform_brep(&mut k, &bx, &map, &options).unwrap();
        let vol = brep_volume_default(&k, &mut lifted, 1e-9).unwrap();
        assert!((vol - 4.0).abs() < 1e-3, "volume {vol}");
    }

    

    /// Projected along a direction onto a plane, a box well inside the domain is enclosed (its
    /// point and first-order enclosures), and a box lifted along that direction deforms: inside
    /// the domain the clamp adds no slack. It used to add `round_up(0.0)`, which sent every box
    /// to the miss check, so no box over a plane could be enclosed.
    #[test]
    fn directional_projection_encloses_a_box_inside_the_domain() {
        let mut k = Kernel::new(&KernelOptions::default());
        let base = xy_plane();
        let dom = Extent2d::from_bounds(0.0, 0.0, 10.0, 10.0);
        let map = SurfaceToSurfaceMap::new(
            &base,
            dom,
            &base,
            dom,
            SurfaceToSurfaceOptions {
                projection: ProjectionMode::Direction(Vec3::new(0.0, 0.0, 1.0)),
                map_mode: MapMode::Translate,
                scale: 1.0,
                tolerance: 1e-4,
                ..SurfaceToSurfaceOptions::default()
            },
        )
        .unwrap();
        let cell = [(2.0, 3.0), (2.0, 3.0), (0.0, 1.0)];
        assert!(
            map.enclose_box(&k, cell).unwrap().is_some(),
            "box enclosure"
        );
        assert!(
            map.enclose_jet(&k, cell).unwrap().is_some(),
            "jet enclosure"
        );

        let bx = create_box(&mut k, Point3::new(2.0, 2.0, 0.0), 6.0, 6.0, 1.0).unwrap();
        let options = DeformOptions {
            tolerance: 1e-4,
            faces: None,
        };
        let mut out = deform_brep(&mut k, &bx, &map, &options).unwrap();
        let vol = brep_volume_default(&k, &mut out, 1e-9).unwrap();
        assert!((vol - 36.0).abs() < 1e-6, "volume {vol}");
    }

    #[test]
    fn oblique_direction_normal_to_normal_on_one_plane_is_not_the_identity() {
        let mut k = Kernel::new(&KernelOptions::default());
        let options = SurfaceToSurfaceOptions {
            projection: ProjectionMode::Direction(Vec3::new(1.0, 0.0, 1.0)),
            map_mode: MapMode::NormalToNormal,
            scale: 1.0,
            tolerance: 1e-4,
            ..SurfaceToSurfaceOptions::default()
        };
        // Along d = (1, 0, 1)/√2 onto z = 0 and back up the normal: (x, y, z) goes to
        // (x - z, y, ±√2 z), a shear that scales volumes by √2.
        let base = xy_plane();
        let dom = Extent2d::from_bounds(0.0, 0.0, 10.0, 10.0);
        let map = SurfaceToSurfaceMap::new(&base, dom, &base, dom, options).unwrap();
        let q = map.map_point(&k, Point3::new(5.0, 5.0, 1.0)).unwrap();
        let root2 = std::f64::consts::SQRT_2;
        let close = |a: f64, b: f64| (a - b).abs() < 1e-9;
        assert!(
            close(q.x, 4.0) && close(q.y, 5.0) && close(q.z.abs(), root2),
            "{q:?}"
        );

        // Through `deform_brep_by_surface` the box is sheared, not returned as it is.
        let (mut base_sheet, base_f) = sheet_on(&mut k, xy_plane(), 1e-6).unwrap();
        let (mut control_sheet, control_f) = sheet_on(&mut k, xy_plane(), 1e-6).unwrap();
        let bx = create_box(&mut k, Point3::new(4.0, 4.0, 0.0), 2.0, 2.0, 1.0).unwrap();
        let deform = DeformOptions {
            tolerance: 1e-4,
            faces: None,
        };
        let mut out = deform_brep_by_surface(
            &mut k,
            &bx,
            &mut base_sheet,
            base_f,
            &mut control_sheet,
            control_f,
            options,
            &deform,
        )
        .unwrap();
        let vol = brep_volume_default(&k, &mut out, 1e-9).unwrap();
        assert!((vol - 4.0 * root2).abs() < 1e-6, "volume {vol}");
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
