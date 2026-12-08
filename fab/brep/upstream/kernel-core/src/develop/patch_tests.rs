
    use super::*;
    use crate::develop::flat::certify_flat;
    use crate::develop::test_surfaces::*;
    use crate::kernel::Kernel;
    use crate::math::det;
    use crate::nurbs::math::gamma;
    use std::f64::consts::{FRAC_1_SQRT_2, SQRT_2};

    const TIGHT: f64 = 1e-9;
    const AL: f64 = 0.4;

    fn unit() -> [[f64; 2]; 2] {
        [[0.0, 1.0], [0.0, 1.0]]
    }

    fn point_box(u: f64, v: f64) -> [Ivl; 2] {
        [Ivl::from(u), Ivl::from(v)]
    }

    /// A cone's patch at (0.5, 0.5) is its closed form: `|S_u| = r q`, `|S_v| = 2 / cos AL` and
    /// `kappa = -cos AL / r`, with `r = 1 + tan AL` and `q = 4 (sqrt 2 - 1)`.
    #[test]
    fn a_cones_patch_at_a_point_is_its_closed_form() {
        let k = Kernel::default();
        let flat = certify_flat(&k, &right_cone(), unit()).unwrap();
        let r = 1.0 + det::tan(AL);
        let q = 4.0 * (SQRT_2 - 1.0);
        let c = det::cos(AL);
        let p = patch(&flat, 0.0, point_box(0.5, 0.5)).unwrap().unwrap();
        let g = gamma(64);
        assert!(p.stretch >= r * q * (1.0 - g) && p.stretch <= r * q * (1.0 + TIGHT));
        assert!(p.shrink >= 2.0 / c * (1.0 - TIGHT) && p.shrink <= 2.0 / c * (1.0 + g));
        assert!(p.bend >= c / r * (1.0 - g) && p.bend <= c / r * (1.0 + TIGHT));
        let rd = r + 0.25 * c;
        let p = patch(&flat, 0.25, point_box(0.5, 0.5)).unwrap().unwrap();
        assert!(p.stretch >= rd * q * (1.0 - g) && p.stretch <= rd * q * (1.0 + TIGHT));
        assert!(p.shrink >= 2.0 / c * (1.0 - TIGHT) && p.shrink <= 2.0 / c * (1.0 + g));
        assert!(p.bend >= c / rd * (1.0 - g) && p.bend <= c / rd * (1.0 + TIGHT));
    }

    /// A wider box is never tighter, and holds the closed forms' extremes over it.
    #[test]
    fn a_wider_box_is_never_tighter() {
        let k = Kernel::default();
        let flat = certify_flat(&k, &right_cone(), unit()).unwrap();
        let point = patch(&flat, 0.0, point_box(0.5, 0.5)).unwrap().unwrap();
        let wide = patch(&flat, 0.0, [Ivl::new(0.4, 0.6), Ivl::new(0.4, 0.6)])
            .unwrap()
            .unwrap();
        assert!(wide.stretch >= point.stretch);
        assert!(wide.shrink <= point.shrink);
        assert!(wide.bend >= point.bend);
        let q = 4.0 * (SQRT_2 - 1.0);
        let c = det::cos(AL);
        let g = gamma(64);
        assert!(wide.stretch >= (1.0 + 1.2 * det::tan(AL)) * q * (1.0 - g));
        assert!(wide.shrink <= 2.0 / c * (1.0 + g));
        assert!(wide.bend >= c / (1.0 + 0.8 * det::tan(AL)) * (1.0 - g));
    }

    /// A box across a knot line takes both cells, and the cone's curvature is the same on both.
    #[test]
    fn a_box_across_a_knot_line_takes_both_cells() {
        let k = Kernel::default();
        let flat = certify_flat(&k, &half_cone(), [[0.0, 2.0], [0.0, 1.0]]).unwrap();
        let p = patch(&flat, 0.0, [Ivl::new(0.9, 1.1), Ivl::from(0.5)])
            .unwrap()
            .unwrap();
        let r = 1.0 + det::tan(AL);
        assert!(p.bend >= det::cos(AL) / r * (1.0 - gamma(64)));
    }

    /// What is not proved is named: a focal depth, a singular point, a box off the cells.
    #[test]
    fn what_is_not_proved_is_named() {
        let k = Kernel::default();
        let flat = certify_flat(&k, &right_cone(), unit()).unwrap();
        assert_eq!(
            patch(&flat, -5.0, point_box(0.5, 0.5)).unwrap(),
            Err(Unproved::Focal)
        );
        assert_eq!(
            patch(&flat, 0.0, [Ivl::new(1.5, 1.6), Ivl::from(0.5)]).unwrap(),
            Err(Unproved::Off)
        );
        let cover = certify_flat(&k, &double_cone_cover(), [[-1.0, 1.0], [-1.0, 1.0]]).unwrap();
        assert_eq!(
            patch(&cover, 0.0, point_box(0.0, 0.0)).unwrap(),
            Err(Unproved::Singular)
        );
    }

    /// The neutral partials at (0.5, 0.5) at depth 0.25 follow Weingarten's equations.
    #[test]
    fn the_neutral_partials_follow_weingarten() {
        let k = Kernel::default();
        let flat = certify_flat(&k, &right_cone(), unit()).unwrap();
        let t = tangents(&flat, 0.25, [0.5, 0.5]).unwrap().unwrap();
        let r = 1.0 + det::tan(AL);
        let rd = r + 0.25 * det::cos(AL);
        let q = 4.0 * (SQRT_2 - 1.0);
        let c = det::cos(AL);
        let s = det::sin(AL);
        let g = gamma(64) * 8.0;
        let near = |x: f64, e: f64| (x - e).abs() <= g * e.abs().max(1.0);
        assert!(near(t.du.length(), rd * q));
        assert!(near(t.dv.length(), 2.0 / c));
        assert!(t.du.dot(t.dv).abs() <= g);
        let n = [c * FRAC_1_SQRT_2, c * FRAC_1_SQRT_2, -s];
        assert!(near(t.normal.x, n[0]) && near(t.normal.y, n[1]) && near(t.normal.z, n[2]));
    }

    /// A box reaching past the knots is not certified by its part inside them.
    #[test]
    fn a_box_past_the_knots_is_off() {
        let k = Kernel::default();
        let flat = certify_flat(&k, &right_cone(), unit()).unwrap();
        assert_eq!(
            patch(&flat, 0.0, [Ivl::new(0.9, 1.1), Ivl::from(0.5)]).unwrap(),
            Err(Unproved::Off)
        );
    }

    /// A box on a certified cell's closed boundary needs no cell it only touches there.
    #[test]
    fn a_box_on_a_certified_cells_boundary_is_proved() {
        let k = Kernel::default();
        let flat = certify_flat(&k, &half_cone(), [[1.0, 2.0], [0.0, 1.0]]).unwrap();
        assert!(patch(&flat, 0.0, point_box(1.0, 0.5)).unwrap().is_ok());
        let edge = patch(&flat, 0.0, [Ivl::new(1.0, 1.1), Ivl::from(0.5)]).unwrap();
        assert!(edge.is_ok(), "{edge:?}");
        assert_eq!(
            patch(&flat, 0.0, [Ivl::new(0.9, 1.1), Ivl::from(0.5)]).unwrap(),
            Err(Unproved::Off)
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
