
    use super::*;

    fn hidden_peak() -> Nurbs {
        let mut pw = Vec::new();
        for x in [0.0, 2.0, 0.0] {
            for y in [0.0, 2.0, 0.0] {
                pw.extend([x, y, 0.0, 1.0]);
            }
        }
        Nurbs {
            p: 2,
            q: 2,
            nu: 3,
            nv: 3,
            u: vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            v: vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            pw,
        }
    }

    fn unit_domain() -> Extent2d {
        {
            let mut domain = Extent2d::new();
            domain
                .set_min_max(crate::math::Vec2::ZERO, crate::math::Vec2::new(1.0, 1.0))
                .unwrap();
            domain
        }
    }

    #[test]
    fn homogeneous_hidden_peak_bound_is_sharp_without_retention_slack() {
        let net = hidden_peak();
        let upper = 1.4142135623731238;
        assert!(maximum_is_bounded(
            &Kernel::default(),
            &net,
            &unit_domain(),
            Vec3::ZERO,
            Vec3::Z,
            upper
        )
        .unwrap());
        assert!(!maximum_is_bounded(
            &Kernel::default(),
            &net,
            &unit_domain(),
            Vec3::ZERO,
            Vec3::Z,
            1.4
        )
        .unwrap());
    }

    #[test]
    fn subdomain_blossom_matches_quadratic_bernstein_controls() {
        let net = hidden_peak();
        let controls = patch(&net, [0.0, 0.5], [0.0, 0.5], 2, 2).unwrap();
        for (i, value) in controls.iter().enumerate() {
            let expected_x = [0.0, 1.0, 1.0][i / 3];
            let expected_y = [0.0, 1.0, 1.0][i % 3];
            assert!(value[0].lo <= expected_x && expected_x <= value[0].hi);
            assert!(value[1].lo <= expected_y && expected_y <= value[1].hi);
            assert_eq!(value[3], Ivl::from(1.0));
        }
    }

    #[test]
    fn blossom_extracts_both_non_bezier_knot_spans() {
        let mut pw = Vec::new();
        for x in [0.0, 2.0, 4.0, 8.0] {
            for _ in 0..2 {
                pw.extend([x, 0.0, 0.0, 1.0]);
            }
        }
        let net = Nurbs {
            p: 2,
            q: 1,
            nu: 4,
            nv: 2,
            u: vec![0.0, 0.0, 0.0, 0.5, 1.0, 1.0, 1.0],
            v: vec![0.0, 0.0, 1.0, 1.0],
            pw,
        };
        for (domain, span, expected) in [
            ([0.0, 0.5], 2, [0.0, 2.0, 3.0]),
            ([0.5, 1.0], 3, [3.0, 4.0, 8.0]),
        ] {
            let controls = patch(&net, domain, [0.0, 1.0], span, 1).unwrap();
            for (i, control) in controls.iter().enumerate() {
                assert!(control[0].lo <= expected[i / 2] && expected[i / 2] <= control[0].hi);
                assert_eq!(control[3], Ivl::from(1.0));
            }
        }
    }

    #[test]
    fn rational_weights_and_nonunit_normal_preserve_the_bound() {
        // S=(2u,2v,0)/(1+u). Squared distance is at most 4:
        // 4(1+u)^2 - 4u^2 - 4v^2 = 4(1+2u-v^2) >= 0.
        for homogeneous_scale in [1.0, 3.0] {
            let mut pw = Vec::new();
            for u in [0.0, 1.0] {
                for v in [0.0, 1.0] {
                    pw.extend([2.0 * u, 2.0 * v, 0.0, 1.0 + u].map(|x| x * homogeneous_scale));
                }
            }
            let net = Nurbs {
                p: 1,
                q: 1,
                nu: 2,
                nv: 2,
                u: vec![0.0, 0.0, 1.0, 1.0],
                v: vec![0.0, 0.0, 1.0, 1.0],
                pw,
            };
            assert!(maximum_is_bounded(
                &Kernel::default(),
                &net,
                &unit_domain(),
                Vec3::ZERO,
                Vec3::Z * 2.0,
                8.0 + 1e-12
            )
            .unwrap());
            assert!(!maximum_is_bounded(
                &Kernel::default(),
                &net,
                &unit_domain(),
                Vec3::ZERO,
                Vec3::Z * 2.0,
                7.99
            )
            .unwrap());
        }
    }

    #[test]
    fn right_valued_upper_jump_is_not_certified_by_left_patch() {
        let mut pw = Vec::new();
        for x in [0.0, 1.0, 100.0, 100.0] {
            for _ in 0..2 {
                pw.extend([x, 0.0, 0.0, 1.0]);
            }
        }
        let net = Nurbs {
            p: 1,
            q: 1,
            nu: 4,
            nv: 2,
            u: vec![0.0, 0.0, 0.5, 0.5, 1.0, 1.0],
            v: vec![0.0, 0.0, 1.0, 1.0],
            pw,
        };
        let mut domain = unit_domain();
        domain.set_u_max(0.5).unwrap();
        assert!(
            !maximum_is_bounded(&Kernel::default(), &net, &domain, Vec3::ZERO, Vec3::Z, 2.0)
                .unwrap()
        );
    }

    #[test]
    fn rational_sphere_and_trim_band_close_at_point_rounding_bounds() {
        use crate::blend::fillet_section::station::as_b_spline;
        use crate::surface::sphere::{Sphere, SphereOptions};
        use crate::surface::surface::Surface;
        for (latitude, upper) in [(-60.0, 0.8605551275464095), (15.0, 0.8435180406909434)] {
            let k = Kernel::default();
            let mut sphere = Sphere::new(
                &k,
                Vec3::new(0.0, 0.0, -1.0),
                Vec3::X,
                Vec3::Y,
                Extent2d::from_bounds(0.0, latitude, 360.0, 60.0),
                0.5,
                SphereOptions::default(),
            )
            .unwrap();
            sphere.make_nurb(&k).unwrap();
            let surface = Surface::from(sphere);
            let bs = as_b_spline(&k, &surface).unwrap().unwrap();
            let net = Nurbs::of(&bs).unwrap();
            assert!(
                maximum_is_bounded(
                    &k,
                    &net,
                    &unit_domain(),
                    Vec3::new(0.2, 0.3, 2.0),
                    Vec3::Z,
                    upper
                )
                .unwrap(),
                "latitude={latitude}, upper={upper:.17}"
            );
        }
    }

    #[test]
    fn supported_degree_boundary_is_explicit() {
        for degree in [8, 9] {
            let mut pw = Vec::new();
            for i in 0..=degree {
                for j in 0..=degree {
                    pw.extend([i as f64 / degree as f64, j as f64 / degree as f64, 0.0, 1.0]);
                }
            }
            let mut knots = vec![0.0; degree + 1];
            knots.extend(vec![1.0; degree + 1]);
            let net = Nurbs {
                p: degree,
                q: degree,
                nu: degree + 1,
                nv: degree + 1,
                u: knots.clone(),
                v: knots,
                pw,
            };
            // Both valid nets lie inside [0,1]^2 by their convex hull, so 2 is
            // a generous true bound. Degree9 refuses solely at the documented
            // construction boundary, never by a geometric or retention test.
            assert_eq!(
                maximum_is_bounded(
                    &Kernel::default(),
                    &net,
                    &unit_domain(),
                    Vec3::ZERO,
                    Vec3::Z,
                    2.0
                )
                .unwrap(),
                degree == 8
            );
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
