
    use std::f64::consts::PI;

    use super::*;
    use crate::boolean::api_brep::{
        boolean, boolean_difference, boolean_intersection, boolean_union,
    };
    use crate::geom::a_object::BooleanOperation;
    use crate::geom::axis2_placement::Axis2Placement;
    use crate::primitive::api_primitives as api;
    use crate::primitive::api_primitives::create_cylinder;
    use crate::topology::brep::mirror::transform_matrix;
    use crate::topology::brep::p2::is_manifold_solid;
    use crate::topology::brep::validation::{check_brep, CheckLevel};

    #[test]
    fn skew_cylinders_overlapping_within_intersection_tolerance_boolean_cleanly() {
        let mut k = Kernel::default();
        let r = 5000.0;
        let h = 25_000.0;
        let overlap = 1.5e-5;
        let (c, s) = (det::cos(0.6131), det::sin(0.6131));

        // Rotate seam off the crossing line (0.6131 rad about each cylinder's axis).
        let rot_z = [
            [c, s, 0.0, 0.0],
            [-s, c, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ];
        // Map +Z -> +Y while rotating the seam by 0.6131 rad about +Y.
        let rot_y = [
            [c, 0.0, -s, 0.0],
            [-s, 0.0, -c, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [2.0 * r - overlap, -0.5 * h, 0.5 * h, 1.0],
        ];

        for (op, expected_faces) in [
            (BooleanOperation::Union, 6),
            (BooleanOperation::Difference, 4),
            (BooleanOperation::Intersection, 2),
        ] {
            let mut a = create_cylinder(&mut k, Point3::ZERO, r, h).unwrap();
            transform_matrix(&mut k, &mut a, &rot_z, true).unwrap();
            let mut b = create_cylinder(&mut k, Point3::ZERO, r, h).unwrap();
            transform_matrix(&mut k, &mut b, &rot_y, true).unwrap();
            assert!(is_manifold_solid(&a).unwrap());
            assert!(is_manifold_solid(&b).unwrap());

            let mut res = boolean(&mut k, a, b, op).unwrap().result;
            assert!(
                is_manifold_solid(&res).unwrap(),
                "{op:?} result is not a manifold solid"
            );
            assert_eq!(bp1::faces(&res, None).unwrap().len(), expected_faces);
            assert!(check_brep(&mut k, &mut res, CheckLevel::Level2)
                .unwrap()
                .is_valid());
        }
    }

    #[test]
    fn wall_strip_holes_at_2e_5_overlap_succeed_far_from_origin() {
        let make_cyl = |k: &mut Kernel, base: Point3, rad: f64, ht: f64, rot: f64| {
            let mut c = create_cylinder(k, Point3::new(0.0, 0.0, 0.0), rad, ht).unwrap();
            let (c_ang, s_ang) = (det::cos(rot), det::sin(rot));
            let place = Axis2Placement::new(
                base,
                Vec3::new(c_ang, s_ang, 0.0),
                Vec3::new(-s_ang, c_ang, 0.0),
            );
            crate::topology::brep::p5::transform(k, &mut c, &place, None, false).unwrap();
            c
        };

        // 1. lin10k_seam0 (c+b)+s — previously failed with 4x Bad Gap (1.9999999e-5) + non-manifold
        for rot in [0.0, 0.6131] {
            for corner in [
                Point3::new(0.0, 0.0, 0.0),
                Point3::new(10_000.0, -20_000.0, 5_000.0),
                Point3::new(100_000.0, -200_000.0, 50_000.0),
            ] {
                let mut k = Kernel::default();
                let mut body = api::create_box(&mut k, corner, 120.0, 40.0, 10.0).unwrap();
                let base0 = Vec3::new(44.00004, 20.0, 0.0);
                let step = Vec3::new(7.99998, 0.0, 0.0);
                for i in 0u32..5 {
                    let pos = if i == 1 {
                        corner + base0 + step
                    } else {
                        corner + base0 + f64::from(i) * step
                    };
                    let h = make_cyl(&mut k, pos, 4.0, 10.0, rot);
                    body = boolean_difference(&mut k, body, h).unwrap();
                    let check = check_brep(&mut k, &mut body, CheckLevel::Level2).unwrap();
                    assert!(
                        check.is_valid(),
                        "lin rot={rot} corner={corner:?} i={i}: {:?}",
                        check.lines()
                    );
                    assert!(
                        crate::topology::brep::is_outward_touching_solids(&mut k, &mut body)
                            .unwrap(),
                        "lin rot={rot} corner={corner:?} i={i}: not manifold"
                    );
                }
            }
        }

        // 2. circ 0, 1k, 100k with both seam=0 and seam=0.6131 (all 6 holes)
        for rot in [0.0, 0.6131] {
            for center in [
                Point3::new(0.0, 0.0, 0.0),
                Point3::new(1_000.0, -2_000.0, 500.0),
                Point3::new(100_000.0, -200_000.0, 50_000.0),
            ] {
                let mut k = Kernel::default();
                let mut body = make_cyl(&mut k, center, 0.4, 0.1, rot);
                for i in 0u32..6 {
                    let ang = f64::from(i) * PI / 3.0;
                    let p = Point3::new(
                        center.x + 0.09998 * det::cos(ang),
                        center.y + 0.09998 * det::sin(ang),
                        center.z,
                    );
                    let hole = make_cyl(&mut k, p, 0.05, 0.1, rot);
                    body = boolean_difference(&mut k, body, hole).unwrap();
                    let check = check_brep(&mut k, &mut body, CheckLevel::Level2).unwrap();
                    assert!(
                        check.is_valid(),
                        "circ rot={rot} center={center:?} i={i}: {:?}",
                        check.lines()
                    );
                    assert!(
                        crate::topology::brep::is_outward_touching_solids(&mut k, &mut body)
                            .unwrap(),
                        "circ rot={rot} center={center:?} i={i}: not manifold"
                    );
                }
            }
        }

        // 3. Direct cylinder-cylinder union, difference, intersection at 2e-5 and 3e-5 overlap
        for delta in [2.0e-5, 3.0e-5] {
            for rot in [0.0, 0.6131] {
                let base = Point3::new(100_000.0, -200_000.0, 50_000.0);
                let step = Vec3::new(8.0 - delta, 0.0, 0.0);
                for op in ["union", "diff", "inter"] {
                    let mut k = Kernel::default();
                    let a = make_cyl(&mut k, base, 4.0, 10.0, rot);
                    let b = make_cyl(&mut k, base + step, 4.0, 10.0, rot);
                    let mut out = match op {
                        "union" => boolean_union(&mut k, a, b),
                        "diff" => boolean_difference(&mut k, a, b),
                        _ => boolean_intersection(&mut k, a, b),
                    }
                    .unwrap();
                    let check = check_brep(&mut k, &mut out, CheckLevel::Level2).unwrap();
                    assert!(
                        check.is_valid(),
                        "direct {op} delta={delta:e} rot={rot}: {:?}",
                        check.lines()
                    );
                    assert!(
                        crate::topology::brep::is_outward_touching_solids(&mut k, &mut out)
                            .unwrap(),
                        "direct {op} delta={delta:e} rot={rot}: not manifold"
                    );
                }
            }
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
