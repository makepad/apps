
    use super::*;
    use crate::nurbs::spiral::allocate_nurb_volume;

    /// A 2x3x2 control mesh, degrees (1, 2, 1), clamped knots.
    fn sample() -> NurbVolume {
        let mut v = allocate_nurb_volume([1, 2, 1], [1, 2, 1], [3, 5, 3]).unwrap();
        v.knots_mut(0).copy_from_slice(&[0., 0., 1., 1.]);
        v.knots_mut(1).copy_from_slice(&[0., 0., 0., 2., 2., 2.]);
        v.knots_mut(2).copy_from_slice(&[-1., -1., 3., 3.]);
        for i in 0..=1 {
            for j in 0..=2 {
                for k in 0..=1 {
                    *v.cpt_mut(i, j, k).unwrap() =
                        CPoint::new(i as f64, j as f64 * 0.5, k as f64 + 0.25 * j as f64, 1.0);
                }
            }
        }
        v
    }

    #[test]
    fn accessors() {
        let b = BSplineVolume::new(sample());
        assert_eq!(b.degree(VolumeParam::U), 1);
        assert_eq!(b.degree(VolumeParam::V), 2);
        assert_eq!(b.degree(VolumeParam::W), 1);
        assert_eq!(b.degree(VolumeParam::All), 2);
        assert_eq!(b.degree(VolumeParam::XIn), 2);
        let d = b.natural_param_domain();
        assert_eq!(d.u_min(), 0.0);
        assert_eq!(d.v_max(), 2.0);
        assert_eq!(d.w_min(), -1.0);
        let (k, m) = b.knots(VolumeParam::V, None).unwrap();
        assert_eq!(k, vec![0., 2.]);
        assert_eq!(m, vec![3, 3]);
        let (k, _) = b.knots(VolumeParam::None, None).unwrap();
        assert_eq!(k, vec![-1., 3.]);
        assert!(b.is_bounded_simple());
        assert!(!b.approx_eq(&b.copy()));
    }

    #[test]
    fn failing_upstream_paths() {
        let mut b = BSplineVolume::new(sample());
        assert!(b
            .evaluate_simple(Vec3::new(0., 0., 0.), 0, &EvalOptions::default())
            .is_err());
        assert!(b
            .evaluate_iso_parametric_curve_simple(VolumeParams::Uv, 0., 0., 1e-3, None)
            .is_err());
        assert!(BSplineVolume::read_from_db(1).is_err());
        let before = b.clone();
        let a = Axis2Placement::default();
        assert!(b.transform_simple(None, None, &a, None).is_err());
        assert_eq!(b, before);
    }

    #[test]
    fn guess_and_boxes() {
        let b = BSplineVolume::new(sample());
        let g = b
            .inv_evaluate_guess_point_simple(Vec3::new(1., 1., 1.5))
            .unwrap();
        // closest control point (1, 2, 1): u knots 0+1 / 2, v 0+2+2 / 3, w -1+3 / 2...
        assert_eq!(g.len(), 1);
        let mut e = Extent3d::new();
        let mut pb = PseudoBox::new();
        b.evaluate_bounding_box_simple(
            &b.natural_param_domain(),
            None,
            Some(&mut e),
            Some(&mut pb),
        )
        .unwrap();
        assert_eq!(e.u_max(), 1.0);
        assert_eq!(e.w_max(), 1.5);
        let outside = Extent3d::from_points(Vec3::new(-1., 0., 0.), Vec3::new(0., 0., 0.));
        assert!(b
            .evaluate_bounding_box_simple(&outside, None, Some(&mut e), None)
            .is_err());
        assert!(b
            .evaluate_bounding_box_simple(&outside, None, None, None)
            .is_ok());
    }

    #[test]
    fn copy_fixes_knots() {
        let mut v = sample();
        v.knots_mut(0).copy_from_slice(&[0., 1e-13, 1., 1.]);
        let b = BSplineVolume::new(v);
        assert_eq!(b.nurb().knots(0)[1], 0.0);
        let c = b.copy();
        assert_eq!(c, b);
        assert_eq!(VolumeParam::from_code(3), Some(VolumeParam::U));
        assert_eq!(VolumeParam::from_code(9), None);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
