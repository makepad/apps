
    use super::*;

    fn sample() -> Parabola {
        Parabola::new(
            Point3::new(1.0, 2.0, 3.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Extent1d::from_min_max(-2.0, 3.0),
            0.5,
            3,
        )
    }

    #[test]
    fn evaluate_matches_nurb() {
        let p = sample();
        for t in [-2.0, -1.0, 0.0, 0.5, 2.0, 3.0] {
            let a = p.evaluate_step(t, 0).unwrap()[0];
            let b = p.base().evaluate_point(t).unwrap();
            assert!(a.distance(b) < 1e-12, "{t}: {a:?} {b:?}");
        }
        assert_eq!(p.base().form(), BSplineCurveForm::ParabolicArc);
        let err = p.evaluate_step(0.0, 4).unwrap_err();
        assert_eq!(
            err.curve_failure(),
            Some(&CurveFailure::TooManyDerivatives { asked: 4, most: 3 })
        );
        assert_eq!(
            crate::error::upstream_status(&err),
            Some(crate::error::SM_ERR)
        );
        let d = p.evaluate_step(1.0, 3).unwrap();
        assert_eq!(d.len(), 4);
        assert_eq!(d[2], Vec3::new(1.0, 0.0, 0.0));
    }

    #[test]
    fn inversion() {
        let p = sample();
        let pt = p.evaluate_step(1.5, 0).unwrap()[0];
        let (t, loc) = p.step_inversion(pt, true);
        assert!((t - 1.5).abs() < 1e-15);
        assert_eq!(loc, Some(CurveLocationType::Interior));
        let (_, loc) = p.step_inversion(pt + Vec3::new(0.0, 0.0, 1.0), true);
        assert_eq!(loc, Some(CurveLocationType::Exterior));
        let (_, loc) = p.step_inversion(p.evaluate_step(3.0, 0).unwrap()[0] * 2.0, true);
        assert_eq!(loc, Some(CurveLocationType::Exterior));
    }

    #[test]
    fn reverse_keeps_shape() {
        let mut p = sample();
        let before = p.evaluate_step(1.0, 0).unwrap()[0];
        let ivl = p
            .reverse_parameterization(&Extent1d::from_min_max(-2.0, 3.0), None)
            .unwrap();
        assert_eq!((ivl.min(), ivl.max()), (-3.0, 2.0));
        let after = p.evaluate_step(-1.0, 0).unwrap()[0];
        assert!(before.distance(after) < 1e-15);
        assert!(p.base().gw_nurb().is_some());
    }

    #[test]
    fn owner_back_edges() {
        use crate::geom::attribute::ObjectKey;
        let mut p = sample();
        let owner = ObjectRef {
            type_code: CYLINDER_TYPE,
            key: ObjectKey(1),
        };
        assert!(matches!(
            p.make_nurb(Some(owner)),
            Err(SolidError::Unported { .. })
        ));
        assert!(p.base().gw_nurb().is_some());
    }

    #[test]
    fn types_and_eq() {
        let p = sample();
        assert!(p.is_kind_of(Parabola::TYPE));
        assert!(p.is_kind_of(BSplineCurve::TYPE));
        assert!(!p.is_kind_of(14024));
        assert!(p.approx_eq(&p.copy()));
        assert!(p.is_bounded());
        let c = Parabola::create_canonical(&Axis2Placement::default(), 1.0);
        assert!(!c.is_bounded());
        assert!(!p.approx_eq(&c));
    }

    #[test]
    fn transform_rejects_nonuniform() {
        let mut p = sample();
        let r = p.transform(&Axis2Placement::default(), Some(Vec3::new(1.0, 2.0, 1.0)));
        let err = r.unwrap_err();
        assert_eq!(
            err.curve_failure(),
            Some(&CurveFailure::NonUniformScale {
                scale: Vec3::new(1.0, 2.0, 1.0)
            })
        );
        assert_eq!(
            crate::error::upstream_status(&err),
            Some(crate::error::SM_ERR)
        );
        p.transform(&Axis2Placement::default(), Some(Vec3::new(2.0, 2.0, 2.0)))
            .unwrap();
        assert_eq!(p.focal_dist(), 1.0);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
