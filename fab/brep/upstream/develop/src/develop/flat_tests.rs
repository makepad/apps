
    use super::*;
    use crate::develop::test_surfaces::{
        elliptic_cylinder, far_bumped_cone, folded_plane, half_cone, moved_cone, oblique_cone,
        partly_folded_plane, right_cone, roof, saddle, sphere_octant, tangent_developable,
    };

    fn refusal(r: Result<Flat>) -> Option<DevelopFailure> {
        r.err().and_then(|e| e.develop_failure().copied())
    }

    #[test]
    fn developable_splines_are_certified_flat() {
        let k = Kernel::default();
        let unit = [[0.0, 1.0], [0.0, 1.0]];
        for surface in [right_cone(), oblique_cone(), elliptic_cylinder()] {
            let flat = certify_flat(&k, &surface, unit).unwrap();
            assert_eq!(flat.cells(), &[[2, 1]]);
        }
        let flat = certify_flat(&k, &tangent_developable(0.5, 1.5), unit).unwrap();
        assert_eq!(flat.cells(), &[[3, 1]]);
    }

    #[test]
    fn a_cone_moved_far_is_still_flat() {
        let k = Kernel::default();
        let unit = [[0.0, 1.0], [0.0, 1.0]];
        let flat = certify_flat(&k, &moved_cone(), unit);
        assert!(flat.is_ok(), "{:?}", flat.err());
    }

    #[test]
    fn a_half_cone_is_flat_across_its_quarter_line() {
        let k = Kernel::default();
        let flat = certify_flat(&k, &half_cone(), [[0.0, 2.0], [0.0, 1.0]]).unwrap();
        assert_eq!(flat.cells(), &[[2, 1], [4, 1]]);
        let flat = certify_flat(&k, &half_cone(), [[0.0, 1.0], [0.0, 1.0]]).unwrap();
        assert_eq!(flat.cells(), &[[2, 1]]);
        let flat = certify_flat(&k, &half_cone(), [[1.0, 1.0], [0.0, 1.0]]).unwrap();
        assert_eq!(flat.cells(), &[[2, 1], [4, 1]]);
    }

    #[test]
    fn a_sphere_patch_is_refused_naming_its_coefficient() {
        let k = Kernel::default();
        let unit = [[0.0, 1.0], [0.0, 1.0]];
        match refusal(certify_flat(&k, &sphere_octant(), unit)) {
            Some(DevelopFailure::CurvatureNotZero {
                cell, value, bound, ..
            }) => {
                assert_eq!(cell, [2, 2]);
                assert!(value.abs() > bound, "value {value}, bound {bound}");
            }
            other => panic!("expected CurvatureNotZero, got {other:?}"),
        }
    }

    #[test]
    fn a_saddle_is_refused_with_its_curvature() {
        let k = Kernel::default();
        let unit = [[0.0, 1.0], [0.0, 1.0]];
        match refusal(certify_flat(&k, &saddle(), unit)) {
            Some(DevelopFailure::CurvatureNotZero {
                cell,
                coefficient,
                value,
                bound,
            }) => {
                assert_eq!(cell, [1, 1]);
                assert_eq!(coefficient, [0, 0]);
                assert!((value + 1.0 / 256.0).abs() <= 1e-12, "value {value}");
                assert!(bound <= 1e-12, "bound {bound}");
            }
            other => panic!("expected CurvatureNotZero, got {other:?}"),
        }
    }

    #[test]
    fn a_bumped_developable_is_refused() {
        let k = Kernel::default();
        let unit = [[0.0, 1.0], [0.0, 1.0]];
        let mut surface = tangent_developable(0.5, 1.5);
        if let Surface::Spline { points, .. } = &mut surface {
            points[1][1][2] += 1e-6;
        }
        assert!(matches!(
            refusal(certify_flat(&k, &surface, unit)),
            Some(DevelopFailure::CurvatureNotZero { .. })
        ));
    }

    #[test]
    fn a_crease_is_refused_naming_its_knot() {
        let k = Kernel::default();
        assert_eq!(
            refusal(certify_flat(&k, &roof(), [[0.0, 2.0], [0.0, 1.0]])),
            Some(DevelopFailure::Crease {
                direction: 0,
                knot: 1.0
            })
        );
        assert!(certify_flat(&k, &roof(), [[0.0, 1.0], [0.0, 1.0]]).is_ok());
    }

    #[test]
    fn a_fold_is_refused_as_a_crease() {
        // Both pieces lie on z = 0, so their normals are parallel along u = 1, but they point
        // opposite ways: the surface folds back on itself there, a crease, not a plane.
        let k = Kernel::default();
        assert_eq!(
            refusal(certify_flat(&k, &folded_plane(), [[0.0, 2.0], [0.0, 1.0]])),
            Some(DevelopFailure::Crease {
                direction: 0,
                knot: 1.0
            })
        );
        assert!(certify_flat(&k, &folded_plane(), [[0.0, 1.0], [0.0, 1.0]]).is_ok());
    }

    #[test]
    fn a_fold_along_part_of_a_knot_line_is_refused_as_a_crease() {
        // The normals agree at the line's middle (v = 1/2) and oppose below v = 1/4: the sign is
        // decided over the whole line, not at one point of it.
        let k = Kernel::default();
        assert_eq!(
            refusal(certify_flat(
                &k,
                &partly_folded_plane(),
                [[0.0, 2.0], [0.0, 1.0]]
            )),
            Some(DevelopFailure::Crease {
                direction: 0,
                knot: 1.0
            })
        );
    }

    #[test]
    fn the_sign_on_a_line_is_proved_or_refused_at_the_level_cap() {
        // On t in [-1, 1]: 2 + t is proved positive at once; 1 + t is 0 at its end, refused
        // without halving; t^2 + 1e-18 is positive but never proved so by 6 halvings (its
        // middle piece's coefficients straddle 0), so it reaches the cap and is refused: a crease,
        // never an accept.
        let line = |c: Vec<f64>| Poly {
            ds: 0,
            dt: c.len() - 1,
            c: c.into_iter().map(Ivl::from).collect(),
        };
        assert!(positive_on_line(&line(vec![2.0, 1.0]), 0));
        assert!(!positive_on_line(&line(vec![1.0, 1.0]), 0));
        assert!(!positive_on_line(&line(vec![1e-18, 0.0, 1.0]), 0));
    }

    #[test]
    fn a_domain_past_the_knots_is_refused_not_extended() {
        // The surface is its net over its knots only; past them it is no face's.
        let k = Kernel::default();
        assert_eq!(
            refusal(certify_flat(&k, &half_cone(), [[0.0, 3.0], [0.0, 1.0]])),
            Some(DevelopFailure::OffSurface { t: [0.0, 3.0] })
        );
        assert_eq!(
            refusal(certify_flat(&k, &half_cone(), [[0.0, 1.0], [-0.5, 1.0]])),
            Some(DevelopFailure::OffSurface { t: [-0.5, 1.0] })
        );
    }

    #[test]
    fn a_bumped_cone_far_from_the_origin_is_refused() {
        // At 1e5 from the origin the widening is about gamma(7) 1e5 = 8e-11 per coordinate; a
        // bump of 1e-6 is past it, so the cone is not taken as flat.
        let k = Kernel::default();
        assert!(matches!(
            refusal(certify_flat(
                &k,
                &far_bumped_cone(),
                [[0.0, 1.0], [0.0, 1.0]]
            )),
            Some(DevelopFailure::CurvatureNotZero { .. })
        ));
    }

    #[test]
    fn what_is_not_a_spline_is_refused() {
        let k = Kernel::default();
        let unit = [[0.0, 1.0], [0.0, 1.0]];
        let cylinder = Surface::Cylinder {
            frame: crate::eval::geometry::Frame {
                origin: [0.0; 3],
                x_axis: [1.0, 0.0, 0.0],
                y_axis: [0.0, 1.0, 0.0],
            },
            radius: 1.0,
        };
        assert_eq!(
            refusal(certify_flat(&k, &cylinder, unit)),
            Some(DevelopFailure::NotSpline)
        );
        let Surface::RationalSpline {
            u_knots,
            v_knots,
            mut homogeneous,
        } = right_cone()
        else {
            panic!("right_cone is a rational spline");
        };
        if let Some(h) = homogeneous.get_mut(0).and_then(|row| row.get_mut(0)) {
            h[3] = -1.0;
        }
        assert_eq!(
            refusal(certify_flat(
                &k,
                &Surface::RationalSpline {
                    u_knots: u_knots.clone(),
                    v_knots: v_knots.clone(),
                    homogeneous,
                },
                unit
            )),
            Some(DevelopFailure::NotSpline)
        );
        let mut surface = right_cone();
        if let Surface::RationalSpline { homogeneous, .. } = &mut surface {
            homogeneous[1][0][0] = f64::NAN;
        }
        assert_eq!(
            refusal(certify_flat(&k, &surface, unit)),
            Some(DevelopFailure::NotSpline)
        );
        assert_eq!(
            refusal(certify_flat(
                &k,
                &right_cone(),
                [[0.0, f64::NAN], [0.0, 1.0]]
            )),
            Some(DevelopFailure::NotFinite)
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
