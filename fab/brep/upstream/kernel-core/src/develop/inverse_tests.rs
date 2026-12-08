
    use super::*;
    use crate::develop::chart::Chart;
    use crate::develop::flat::certify_flat;
    use crate::develop::test_surfaces::*;
    use crate::develop::walk::walk_face;
    use crate::eval::{Curve2, Frame, Surface};
    use crate::kernel::Kernel;
    use crate::math::{det, Vec2};
    use crate::nurbs::math::gamma;
    use std::f64::consts::PI;

    const TARGET: f64 = 1e-6;
    const AL: f64 = 0.4;

    fn unit() -> [[f64; 2]; 2] {
        [[0.0, 1.0], [0.0, 1.0]]
    }

    fn line(a: [f64; 2], b: [f64; 2]) -> Curve2 {
        Curve2::Spline {
            knots: vec![0.0, 0.0, 1.0, 1.0],
            points: vec![a, b],
        }
    }

    fn theta(u: f64) -> f64 {
        det::atan2(
            2.0 * u * (1.0 - u) * std::f64::consts::FRAC_1_SQRT_2 + u * u,
            (1.0 - u) * (1.0 - u) + 2.0 * u * (1.0 - u) * std::f64::consts::FRAC_1_SQRT_2,
        )
    }

    fn std_frame() -> Frame {
        Frame {
            origin: [0.0, 0.0, 0.0],
            x_axis: [1.0, 0.0, 0.0],
            y_axis: [0.0, 1.0, 0.0],
        }
    }

    /// The anchor of the walk of the rectangle (0.1, 0.9) x (0.2, 0.8) at `depth`: the parameter
    /// point (0.1, 0.2), heading +x along the parallel.
    fn anchor_at(k: &Kernel, flat: &Flat, depth: f64) -> Stand {
        let lp = vec![
            line([0.1, 0.2], [0.9, 0.2]),
            line([0.9, 0.2], [0.9, 0.8]),
            line([0.9, 0.8], [0.1, 0.8]),
            line([0.1, 0.8], [0.1, 0.2]),
        ];
        walk_face(k, flat, depth, &[lp], &Pose::at(Vec2::ZERO, 0.0), TARGET)
            .unwrap()
            .anchor
    }

    /// The closed-form flat point of the parameter point (u, v) at `depth`, in the anchor's flat
    /// frame: the chart's point, moved to the anchor and turned to its heading.
    fn flat_of(depth: f64, u: f64, v: f64) -> Point2 {
        let surface = Surface::Cone {
            frame: std_frame(),
            radius_at_origin: 1.0,
            half_angle: AL,
        };
        let c = Chart::of(&surface, depth).unwrap();
        let a = c.point([theta(0.1), 0.4]).unwrap();
        let q = c.point([theta(u), 2.0 * v]).unwrap();
        let h_a = -theta(0.1) * det::sin(AL) - PI / 2.0;
        let (dx, dy) = (q.x - a.x, q.y - a.y);
        let (s, co) = (det::sin(-h_a), det::cos(-h_a));
        Vec2::new(co * dx - s * dy, s * dx + co * dy)
    }

    /// A flat point folds back to its parameters, within the proved bound and reach.
    #[test]
    fn a_flat_point_folds_back_to_its_parameters() {
        let k = Kernel::default();
        let flat = certify_flat(&k, &right_cone(), unit()).unwrap();
        for depth in [0.0, 0.25] {
            let anchor = anchor_at(&k, &flat, depth);
            let p = flat_of(depth, 0.6, 0.7);
            let pre = preimage(&k, &flat, depth, &anchor, p, [0.2, 0.3], TARGET).unwrap();
            assert!(pre.bound <= TARGET);
            assert!(pre.reach > 0.0);
            let d = ((pre.uv[0] - 0.6) * (pre.uv[0] - 0.6) + (pre.uv[1] - 0.7) * (pre.uv[1] - 0.7))
                .sqrt();
            assert!(d <= pre.reach + gamma(64) * 8.0);
        }
    }

    /// The anchor folds back to itself, from a guess a rounding away from it.
    #[test]
    fn the_anchor_folds_back_to_itself() {
        let k = Kernel::default();
        let flat = certify_flat(&k, &right_cone(), unit()).unwrap();
        let anchor = anchor_at(&k, &flat, 0.0);
        let p = Vec2::ZERO;
        for near in [[0.1, 0.2], [f64::from_bits(0.1f64.to_bits() + 2), 0.2]] {
            let pre = preimage(&k, &flat, 0.0, &anchor, p, near, TARGET).unwrap();
            let d = ((pre.uv[0] - 0.1) * (pre.uv[0] - 0.1) + (pre.uv[1] - 0.2) * (pre.uv[1] - 0.2))
                .sqrt();
            assert!(d <= pre.reach + gamma(64));
            assert!(pre.bound <= TARGET);
        }
    }

    /// A point off the development has no certified inverse within the target.
    #[test]
    fn a_point_off_the_development_has_no_certified_inverse() {
        let k = Kernel::default();
        let flat = certify_flat(&k, &right_cone(), unit()).unwrap();
        let anchor = anchor_at(&k, &flat, 0.0);
        let err = preimage(
            &k,
            &flat,
            0.0,
            &anchor,
            Vec2::new(100.0, 0.0),
            [0.5, 0.5],
            TARGET,
        )
        .unwrap_err();
        match err.develop_failure() {
            Some(DevelopFailure::NoCertifiedInverse { bound, target }) => {
                assert!(bound > target);
                assert_eq!(*target, TARGET);
            }
            other => panic!("expected NoCertifiedInverse, got {other:?}"),
        }
    }

    /// Non-finite numbers and a target not positive are refused.
    #[test]
    fn bad_numbers_are_refused() {
        let k = Kernel::default();
        let flat = certify_flat(&k, &right_cone(), unit()).unwrap();
        let anchor = anchor_at(&k, &flat, 0.0);
        let kind = |r: Result<Preimage>| r.unwrap_err().develop_failure().copied();
        let nan = Vec2::new(f64::NAN, 0.0);
        assert!(matches!(
            kind(preimage(&k, &flat, 0.0, &anchor, nan, [0.5, 0.5], TARGET)),
            Some(DevelopFailure::NotFinite)
        ));
        assert!(matches!(
            kind(preimage(
                &k,
                &flat,
                0.0,
                &anchor,
                Vec2::ZERO,
                [f64::NAN, 0.5],
                TARGET
            )),
            Some(DevelopFailure::NotFinite)
        ));
        assert!(matches!(
            kind(preimage(
                &k,
                &flat,
                0.0,
                &anchor,
                Vec2::ZERO,
                [0.5, 0.5],
                0.0
            )),
            Some(DevelopFailure::NotFinite)
        ));
    }

    /// A flat point 5e-7 past the image of the edge u = 1 is refused: its verification box leaves
    /// the knots, so no preimage is proved on the face.
    #[test]
    fn a_flat_point_just_past_the_image_is_refused() {
        let k = Kernel::default();
        let flat = certify_flat(&k, &right_cone(), unit()).unwrap();
        let anchor = anchor_at(&k, &flat, 0.0);
        let on = flat_of(0.0, 1.0, 0.5);
        let d = flat_of(0.0, 1.0 + 1e-3, 0.5) - on;
        let past = on + d * (5e-7 / d.length());
        let err = preimage(&k, &flat, 0.0, &anchor, past, [1.0, 0.5], TARGET).unwrap_err();
        assert!(matches!(
            err.develop_failure(),
            Some(DevelopFailure::NoCertifiedInverse { .. })
        ));
    }

    /// A reach past the verification box's half width is refused with the reach and the half width
    /// in their own fields: the double cone's far box reaches 0.31 against a half width of 0.14.
    #[test]
    fn a_reach_past_its_box_is_refused_with_reach_and_half_width() {
        let k = Kernel::default();
        let flat = certify_flat(&k, &double_cone_cover(), [[-1.0, 1.0], [-1.0, 1.0]]).unwrap();
        let err = verify(&flat, 0.0, [0.5, 0.5], 0.1, TARGET).unwrap_err();
        match err.develop_failure() {
            Some(DevelopFailure::NoCertifiedReach { reach, delta }) => assert!(reach > delta),
            other => panic!("expected NoCertifiedReach, got {other:?}"),
        }
    }

    /// A refusal of a box or a step names the parameter point it was taken at.
    #[test]
    fn a_refusal_names_its_parameter_point() {
        let e = refuse(Unproved::Singular, [0.25, 0.75]);
        assert_eq!(
            e.develop_failure(),
            Some(&DevelopFailure::Singular { t: [0.25, 0.75] })
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
