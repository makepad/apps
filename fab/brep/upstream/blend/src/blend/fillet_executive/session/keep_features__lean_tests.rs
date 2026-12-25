
    use super::*;
    use crate::kernel::KernelOptions;
    use crate::math::det;
    use crate::primitive::api_curves::create_line_segment;
    use crate::sweep::api_brep::create_taper_extrude;

    /// The square [-10, 10]² extruded `h` up z, its walls drafted in by `deg`.
    fn drafted_block(k: &mut Kernel, h: f64, deg: f64) -> Brep {
        let pts = [(-10.0, -10.0), (10.0, -10.0), (10.0, 10.0), (-10.0, 10.0)];
        let curves: Vec<Curve> = (0..4)
            .map(|i| {
                let (a, b) = (pts[i], pts[(i + 1) % 4]);
                Curve::from(
                    create_line_segment(Vec3::new(a.0, a.1, 0.0), Vec3::new(b.0, b.1, 0.0))
                        .unwrap(),
                )
            })
            .collect();
        let refs: Vec<Option<&Curve>> = curves.iter().map(Some).collect();
        create_taper_extrude(k, &refs, h, deg, 3, false).unwrap()
    }

    #[test]
    fn a_tall_wall_leaning_a_third_of_a_degree_is_not_upright_and_a_short_one_within_tolerance_is()
    {
        let mut k = Kernel::new(&KernelOptions::default());
        let tol = 1.0e-5;
        // A wall 1000 tall drafted 0.3 degrees: its normal is off square to z by sin 0.3 degrees,
        // so carried 1000 down it stands 1000 sin 0.3 deg = 5.236 off its own continuation.
        let s = det::sin(0.3_f64.to_radians());
        let tall = drafted_block(&mut k, 1000.0, 0.3);
        let faces: Vec<FaceId> = tall.faces().ids().collect();
        let mut seen = 0;
        for f in faces {
            let off = lean(&k, &tall, f, Vec3::Z).unwrap();
            if off > 0.5 {
                continue; // a cap
            }
            seen += 1;
            assert!((off - s).abs() < 1e-9, "{off} against {s}");
            // the fork's half-degree test took it as upright; over its height it is not
            assert!(off <= det::sin(0.5_f64.to_radians()));
            assert!(!leans_within(off, 1000.0, tol));
        }
        assert_eq!(seen, 4);
        // Its geometry is where the draft puts it: the top square's corner at
        // 10 - 1000 tan 0.3 deg = 4.764 (nothing snapped it upright).
        let corner = 10.0 - 1000.0 * det::tan(0.3_f64.to_radians());
        assert!(tall.vertex_list().iter().any(|&v| {
            let p = tall.vertex(v).unwrap().point;
            (p - Point3::new(corner, corner, 1000.0)).length() < 1e-6
        }));
        // A wall 1 tall leaning by under the tolerance over its height (9e-6 at the top): still
        // upright.
        let lateral = 0.9 * tol;
        let short = drafted_block(&mut k, 1.0, det::atan(lateral).to_degrees());
        for f in short.faces().ids() {
            let off = lean(&k, &short, f, Vec3::Z).unwrap();
            if off > 0.5 {
                continue;
            }
            assert!(leans_within(off, 1.0, tol), "{off}");
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
