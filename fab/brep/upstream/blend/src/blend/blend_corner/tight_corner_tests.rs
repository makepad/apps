
    use super::*;
    use crate::nurbs::b_spline_surface_n_lib::p2::EvaluateFlags;
    use crate::surface::surf_of_revolution::SurfOfRevolution;
    use core::f64::consts::PI;

    fn make_spec_angle(theta_0: f64, r: f64, big_r: f64) -> TightCornerSpec {
        // Bisector along (-1, -1, 0) / sqrt(2) -> rotate by +/- theta_0/2 around +z.
        let half = 0.5 * theta_0;
        let n0 = Vec3::new(-det::cos(half), -det::sin(half), 0.0);
        let n1 = Vec3::new(-det::cos(half), det::sin(half), 0.0);
        TightCornerSpec::new(
            Point3::new(28.0, 8.0, 10.0),
            Vec3::new(0.0, 0.0, 1.0),
            [n0, n1],
            r,
            big_r,
        )
        .unwrap()
    }

    /// #12127: the chamfer's corner, the chord surface of the round's patch, on the #17346
    /// corner (`O_r` = (28, 8, 10), r = 2, R = 5, P = (25, 5, 10)). Its `v = 0` edge is the arc on
    /// Cr at depth R, its `v = 1` edge the apex P, every `u` section the straight segment between
    /// them (an exact cone, apex P), its seams are `chord_seam_curve` pointwise, and along each
    /// seam `dS/du` runs along the arc's tangent there, the wall's direction, and the tangent
    /// plane's normal `dS/du x dS/dv` is the flanking chamfer plane's, `(n_i + n_F) / sqrt(2)`
    /// (G1). Tolerances are 1e-12 at coordinates near 28: the surface is a rational quotient.
    #[test]
    fn chord_patch_is_the_cone_from_the_arc_to_the_apex_and_g1_to_its_flanks() {
        let k = Kernel::default();
        let n_f = Vec3::new(0.0, 0.0, 1.0);
        let walls = [Vec3::new(0.0, -1.0, 0.0), Vec3::new(-1.0, 0.0, 0.0)];
        let spec =
            TightCornerSpec::new(Point3::new(28.0, 8.0, 10.0), n_f, walls, 2.0, 5.0).unwrap();
        let p_apex = Point3::new(25.0, 5.0, 10.0);
        assert!(spec.base_apex().unwrap().distance(p_apex) < 1e-12);
        let patch = Surface::from(spec.chord_patch_for_rails(false).unwrap());
        for iu in 0..=20 {
            let u = f64::from(iu) / 20.0;
            let top = patch.evaluate_point(&k, Point2::new(u, 0.0)).unwrap();
            assert!((top.z - 15.0).abs() < 1e-12);
            let radial = Vec3::new(top.x - 28.0, top.y - 8.0, 0.0);
            assert!((radial.length() - 2.0).abs() < 1e-12, "u {u}");
            let apex = patch.evaluate_point(&k, Point2::new(u, 1.0)).unwrap();
            assert!(apex.distance(p_apex) < 1e-12, "u {u}");
            for iv in 1..10 {
                let v = f64::from(iv) / 10.0;
                let p = patch.evaluate_point(&k, Point2::new(u, v)).unwrap();
                let on_line = top + (p_apex - top) * v;
                assert!(p.distance(on_line) < 1e-12, "u {u} v {v}");
            }
        }
        let rulings = [Vec3::new(-1.0, 0.0, 0.0), Vec3::new(0.0, -1.0, 0.0)];
        for ((side, ruling), n_i) in rulings.into_iter().enumerate().zip(walls) {
            let u_const = f64::from(u8::try_from(side).unwrap());
            let seam = Curve::from(spec.chord_seam_curve(side, true).unwrap());
            let n_flank = (n_i + n_f).unitize().unwrap();
            for iv in 0..=20 {
                let v = f64::from(iv) / 20.0;
                let eval = patch
                    .evaluate(&k, Point2::new(u_const, v), 1, 1, EvaluateFlags::default())
                    .unwrap();
                let q = seam.evaluate_point(&k, v).unwrap();
                assert!(eval[0][0].distance(q) < 1e-12, "side {side} v {v}");
                // at the apex (v = 1) the cone's u-derivative vanishes
                if iv < 20 {
                    let du = eval[1][0].unitize().unwrap();
                    assert!(du.cross(ruling).length() < 1e-12, "side {side} v {v}");
                    let normal = eval[1][0].cross(eval[0][1]).unitize().unwrap();
                    assert!(normal.cross(n_flank).length() < 1e-12, "side {side} v {v}");
                }
            }
        }
    }

    #[test]
    fn right_angle_17346_points_and_exact_continuity() {
        let k = Kernel::default();
        // #17346 corner at virtual (30, 10, 10): O_r = (28, 8, 10), r = 2, R = 5.
        let spec = TightCornerSpec::new(
            Point3::new(28.0, 8.0, 10.0),
            Vec3::new(0.0, 0.0, 1.0),
            [Vec3::new(0.0, -1.0, 0.0), Vec3::new(-1.0, 0.0, 0.0)],
            2.0,
            5.0,
        )
        .unwrap();

        assert!(
            spec.sharp_corner()
                .unwrap()
                .distance(Point3::new(30.0, 10.0, 10.0))
                < 1e-13
        );
        assert!(
            spec.base_apex()
                .unwrap()
                .distance(Point3::new(25.0, 5.0, 10.0))
                < 1e-13
        );
        let [v0, v1] = spec.wall_contacts();
        assert!(v0.distance(Point3::new(28.0, 10.0, 10.0)) < 1e-13);
        assert!(v1.distance(Point3::new(30.0, 8.0, 10.0)) < 1e-13);
        let [u0, u1] = spec.wall_rail_ends();
        assert!(u0.distance(Point3::new(28.0, 10.0, 15.0)) < 1e-13);
        assert!(u1.distance(Point3::new(30.0, 8.0, 15.0)) < 1e-13);

        let patch = Surface::from(spec.patch().unwrap());

        // 1. Top arc (v = 0) lies on cylinder Cr at z = 15 and meets Cr with exact G1.
        for iu in 0..=20 {
            let u = f64::from(iu) / 20.0;
            let eval = patch
                .evaluate(&k, Point2::new(u, 0.0), 1, 1, EvaluateFlags::default())
                .unwrap();
            let p = eval[0][0];
            assert!((p.z - 15.0).abs() < 1e-13);
            let radial = Vec3::new(p.x - 28.0, p.y - 8.0, 0.0);
            assert!((radial.length() - 2.0).abs() < 1e-13);
            let dv = eval[0][1].unitize().unwrap();
            assert!((dv.dot(Vec3::new(0.0, 0.0, -1.0)) - 1.0).abs() < 1e-13);
        }

        // 2. Both side seams (u = 0, u = 1) lie on flanking R-cylinders and match seam_curve
        //    identically with exact G1 (du strictly along cylinder ruling!).
        let cyl_axes = [
            (Point3::new(28.0, 5.0, 15.0), Vec3::new(-1.0, 0.0, 0.0)),
            (Point3::new(25.0, 8.0, 15.0), Vec3::new(0.0, -1.0, 0.0)),
        ];
        for (side, (u_const, (c_orig, c_dir))) in [(0.0, cyl_axes[0]), (1.0, cyl_axes[1])]
            .into_iter()
            .enumerate()
        {
            let seam = Curve::from(spec.seam_curve(side, true).unwrap());
            for iv in 0..=20 {
                let v = f64::from(iv) / 20.0;
                let eval = patch
                    .evaluate(&k, Point2::new(u_const, v), 1, 1, EvaluateFlags::default())
                    .unwrap();
                let p = eval[0][0];
                let q = seam.evaluate_point(&k, v).unwrap();
                assert!(p.distance(q) < 1e-13, "side {side} v={v}: p={p:?} q={q:?}");

                // Distance to flanking R-cylinder axis is identically R = 5.
                let off = p - c_orig;
                let perp = off - c_dir * off.dot(c_dir);
                assert!((perp.length() - 5.0).abs() < 1e-13);

                // Exact G1: for v < 1, du is parallel to cylinder ruling c_dir.
                if iv < 20 {
                    let du = eval[1][0].unitize().unwrap();
                    assert!(du.cross(c_dir).length() < 1e-13);
                }
            }
        }

        // 3. Pole v = 1 collapses to floor apex P and dv is purely horizontal (G1 to floor F).
        let p_apex = spec.base_apex().unwrap();
        for iu in 0..=10 {
            let u = f64::from(iu) / 10.0;
            let eval = patch
                .evaluate(&k, Point2::new(u, 1.0), 1, 1, EvaluateFlags::default())
                .unwrap();
            assert!(eval[0][0].distance(p_apex) < 1e-13);
            let dv = eval[0][1].unitize().unwrap();
            assert!(dv.z.abs() < 1e-13);
        }
    }

    #[test]
    fn general_wedge_angles_regular_non_folding_and_g1() {
        let k = Kernel::default();
        for &(deg, r, big_r) in &[
            (30.0, 2.0, 6.0),
            (60.0, 1.5, 5.0),
            (90.0, 2.0, 5.0),
            (120.0, 3.0, 7.0),
            (165.0, 1.0, 4.0),
        ] {
            let spec = make_spec_angle(deg * PI / 180.0, r, big_r);
            let patch = Surface::from(spec.patch().unwrap());
            let [v0, v1] = spec.wall_contacts();
            let [t0, t1] = spec.flanking_wall_tangents().unwrap();
            let p_apex = spec.base_apex().unwrap();

            // Check floor apex distance to both walls is R.
            assert!(((p_apex - v0).dot(spec.wall_normals[0]) - big_r).abs() < 1e-12);
            assert!(((p_apex - v1).dot(spec.wall_normals[1]) - big_r).abs() < 1e-12);

            // Check interior normals are non-zero and consistent (never fold).
            let mut ref_sign = None;
            for iu in 1..10 {
                let u = f64::from(iu) / 10.0;
                for iv in 1..10 {
                    let v = f64::from(iv) / 10.0;
                    let eval = patch
                        .evaluate(&k, Point2::new(u, v), 1, 1, EvaluateFlags::default())
                        .unwrap();
                    let n = eval[1][0].cross(eval[0][1]);
                    assert!(
                        n.length() > 1e-8,
                        "degenerate normal at deg={deg}, u={u}, v={v}"
                    );
                    let s = n.dot(spec.base_normal).signum();
                    assert_ne!(s, 0.0);
                    if let Some(rs) = ref_sign {
                        assert_eq!(s, rs, "normal flipped at deg={deg}, u={u}, v={v}");
                    } else {
                        ref_sign = Some(s);
                    }
                }
            }

            // Check exact G1 along both side seams.
            for (u_const, t_wall) in [(0.0, t0), (1.0, t1)] {
                for iv in 0..10 {
                    let v = f64::from(iv) / 10.0;
                    let eval = patch
                        .evaluate(&k, Point2::new(u_const, v), 1, 1, EvaluateFlags::default())
                        .unwrap();
                    let du = eval[1][0].unitize().unwrap();
                    assert!(du.cross(t_wall).length() < 1e-12);
                }
            }
        }
    }

    #[test]
    fn equal_radius_limit_is_exact_sphere() {
        let k = Kernel::default();
        let spec = make_spec_angle(0.5 * PI, 3.0, 3.0);
        let centre = spec.axis_origin + spec.base_normal * 3.0;
        assert!(spec.base_apex().unwrap().distance(spec.axis_origin) < 1e-13);

        let patch = Surface::from(spec.patch().unwrap());
        for iu in 0..=10 {
            let u = f64::from(iu) / 10.0;
            for iv in 0..=10 {
                let v = f64::from(iv) / 10.0;
                let p = patch.evaluate_point(&k, Point2::new(u, v)).unwrap();
                assert!((p.distance(centre) - 3.0).abs() < 1e-13);
            }
        }
    }

    #[test]
    fn cylinder_seam_uv_lift_is_exact_on_surf_of_revolution() {
        let k = Kernel::default();
        let spec = TightCornerSpec::new(
            Point3::new(28.0, 8.0, 10.0),
            Vec3::new(0.0, 0.0, 1.0),
            [Vec3::new(0.0, -1.0, 0.0), Vec3::new(-1.0, 0.0, 0.0)],
            2.0,
            5.0,
        )
        .unwrap();

        // Build the exact flanking R=5 cylinder along wall y=10 (x in [12, 28]) just as
        // cylinder_fillet_geom_parts_of does: SurfOfRevolution with swap_uv.
        let gen = BSplineCurve::create_line_segment(
            3,
            Point3::new(12.0, 10.0, 15.0),
            Point3::new(28.0, 10.0, 15.0),
        )
        .unwrap();
        let mut rev = SurfOfRevolution::create_canonical(
            &k,
            Curve::from(gen),
            Point3::new(12.0, 5.0, 15.0),
            Vec3::new(-1.0, 0.0, 0.0),
            false,
        )
        .unwrap();
        let mut dom = rev.step_uv_domain();
        dom.max.x = 90.0;
        rev.adjust_step_uv_domain(&k, &dom).unwrap();
        let mut cyl = Surface::from(rev);
        cyl.swap_uv(&k).unwrap();

        for from_wall_to_floor in [true, false] {
            let seam_3d = Curve::from(spec.seam_curve(0, from_wall_to_floor).unwrap());
            let uv = TightCornerSpec::cylinder_seam_uv_curve(&k, &cyl, &seam_3d, 1e-6)
                .unwrap()
                .expect("exact rational cubic UV lift should succeed on cylinder");
            for i in 0..=40 {
                let s = f64::from(i) / 40.0;
                let p_uv = uv.evaluate_point(s).unwrap();
                let on_cyl = cyl.evaluate_point(&k, Point2::new(p_uv.x, p_uv.y)).unwrap();
                let on_3d = seam_3d.evaluate_point(&k, s).unwrap();
                assert!(
                    on_cyl.distance(on_3d) < 1e-12,
                    "s={s}: dist={}",
                    on_cyl.distance(on_3d)
                );
            }
        }
    }

    #[test]
    fn closed_form_volume_matches_numerical_integration_and_issue_17346() {
        let k = Kernel::default();
        // Verify #17346 exact total volume: 14204.941040741446 mm^3.
        let spec = make_spec_angle(0.5 * PI, 2.0, 5.0);
        let two_corners = 2.0 * spec.corner_volume_delta().unwrap();
        let straight = 20.0 * (1.0 - 0.25 * PI) * 25.0;
        let base_with_r2 = 14000.0 + 2.0 * 10.0 * (1.0 - 0.25 * PI) * 4.0;
        let total = base_with_r2 + straight + two_corners;
        assert!((total - 14_204.941_040_741_446).abs() < 1e-11);

        // Verify patch_volume_delta by midpoint surface quadrature of int z dA over patch
        // for 60 deg, 90 deg, and 120 deg!
        for &(deg, r, big_r) in &[(60.0, 2.0, 5.0), (90.0, 2.0, 5.0), (120.0, 3.0, 7.0)] {
            let s = make_spec_angle(deg * PI / 180.0, r, big_r);
            let patch = Surface::from(s.patch().unwrap());
            let z0 = s.axis_origin.z;
            let n = 80_usize;
            let h = 1.0 / (n as f64);
            let mut vol = 0.0;
            for iu in 0..n {
                let u = (iu as f64 + 0.5) * h;
                for iv in 0..n {
                    let v = (iv as f64 + 0.5) * h;
                    let eval = patch
                        .evaluate(&k, Point2::new(u, v), 1, 1, EvaluateFlags::default())
                        .unwrap();
                    let p = eval[0][0];
                    let da_z = eval[1][0].cross(eval[0][1]).z.abs();
                    vol += (p.z - z0) * da_z * h * h;
                }
            }
            let exact = s.patch_volume_delta().unwrap();
            assert!(
                (vol - exact).abs() < 1e-3 * exact,
                "deg={deg}: num={vol} exact={exact}"
            );
        }
    }

    #[test]
    fn hostile_inputs_refused_cleanly() {
        let o = Point3::new(0.0, 0.0, 0.0);
        let nf = Vec3::new(0.0, 0.0, 1.0);
        let n0 = Vec3::new(0.0, -1.0, 0.0);
        let n1 = Vec3::new(-1.0, 0.0, 0.0);

        assert!(TightCornerSpec::new(o, nf, [n0, n1], 0.0, 5.0).is_err());
        assert!(TightCornerSpec::new(o, nf, [n0, n1], -1.0, 5.0).is_err());
        assert!(TightCornerSpec::new(o, nf, [n0, n1], 5.0, 2.0).is_err());
        assert!(TightCornerSpec::new(o, nf, [n0, n1], f64::NAN, 5.0).is_err());
        assert!(TightCornerSpec::new(o, nf, [n0, n0], 2.0, 5.0).is_err()); // parallel walls
        assert!(TightCornerSpec::new(o, nf, [n0, -n0], 2.0, 5.0).is_err()); // anti-parallel
        assert!(TightCornerSpec::new(o, nf, [Vec3::new(0.0, -1.0, 0.2), n1], 2.0, 5.0).is_err());
    }

    

    #[test]
    fn convex_outer_box_corner_dual_is_exact_g1() {
        let k = Kernel::default();
        // Outer convex corner of [0, 40] x [0, 20] x [0, 20] at (40, 20, 20), vertical r = 2,
        // top perimeter R = 5: ball-side normals point inward into material!
        let spec = TightCornerSpec::new(
            Point3::new(38.0, 18.0, 20.0),
            Vec3::new(0.0, 0.0, -1.0),
            [Vec3::new(0.0, -1.0, 0.0), Vec3::new(-1.0, 0.0, 0.0)],
            2.0,
            5.0,
        )
        .unwrap();

        assert!(
            spec.sharp_corner()
                .unwrap()
                .distance(Point3::new(40.0, 20.0, 20.0))
                < 1e-13
        );
        assert!(
            spec.base_apex()
                .unwrap()
                .distance(Point3::new(35.0, 15.0, 20.0))
                < 1e-13
        );
        let [u0, u1] = spec.wall_rail_ends();
        assert!(u0.distance(Point3::new(38.0, 20.0, 15.0)) < 1e-13);
        assert!(u1.distance(Point3::new(40.0, 18.0, 15.0)) < 1e-13);

        let patch = Surface::from(spec.patch().unwrap());
        // v = 0 arc sits on cylinder at z = 15 with dv pointing along +z (-base_normal).
        for iu in 0..=10 {
            let u = f64::from(iu) / 10.0;
            let eval = patch
                .evaluate(&k, Point2::new(u, 0.0), 1, 1, EvaluateFlags::default())
                .unwrap();
            assert!((eval[0][0].z - 15.0).abs() < 1e-13);
            let dv = eval[0][1].unitize().unwrap();
            assert!((dv.dot(Vec3::new(0.0, 0.0, 1.0)) - 1.0).abs() < 1e-13);
        }
        // v = 1 pole collapses to (35, 15, 20) tangent to top plane z = 20.
        for iu in 0..=10 {
            let u = f64::from(iu) / 10.0;
            let eval = patch
                .evaluate(&k, Point2::new(u, 1.0), 1, 1, EvaluateFlags::default())
                .unwrap();
            assert!(eval[0][0].distance(Point3::new(35.0, 15.0, 20.0)) < 1e-13);
            assert!(eval[0][1].unitize().unwrap().z.abs() < 1e-13);
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
