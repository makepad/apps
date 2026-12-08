
    use super::*;
    use crate::error::SM_ERR;
    use crate::geom::assert_array::labels::FACE_TYPE;
    use crate::geom::attribute::ObjectKey;
    use crate::geom::extent1d::Extent1d;
    use crate::geom::geom_utility::p2::ContinuityType;
    use crate::geom::object::ObjectRef;
    use crate::geom::transform::Transform;
    use crate::intersect::point_class::ClassObjectKind;
    use crate::nurbs::math::CPoint;
    use crate::nurbs::spiral::allocate_nurb_volume;
    use crate::surface::b_spline_volume::BSplineVolume;
    use crate::surface::volume::{DirectionDiscontinuities, VolumeKind};

    #[derive(Debug, Clone, Copy, PartialEq)]
    enum H {
        Curve,
        Surface,
        Volume,
    }
    impl ClassObject for H {
        fn class_kind(&self) -> ClassObjectKind {
            match self {
                Self::Curve => ClassObjectKind::Curve,
                Self::Surface => ClassObjectKind::Surface,
                Self::Volume => ClassObjectKind::Volume,
            }
        }
    }
    struct G(Curve);
    impl ClassGeometry<H> for G {
        fn curve(&self, o: H) -> Option<&Curve> {
            (o == H::Curve).then_some(&self.0)
        }
        fn surface(&self, _: H) -> Option<&Surface> {
            None
        }
        fn volume(&self, _: H) -> Option<&Volume> {
            None
        }
        fn point(&self, _: H) -> Option<Point3> {
            None
        }
    }
    fn classification(dim: u64) -> (Kernel, G, CurveClassification<H>) {
        let k = Kernel::default();
        let g = G(Line::create_line_segment(
            dim,
            Vec3::new(0.2, 0.2, 0.),
            Vec3::new(0.8, 0.8, 0.),
            None,
        )
        .unwrap()
        .into());
        let mut cc = CurveClassification::new(&k);
        cc.set_curve(Some(H::Curve), false);
        cc.set_size(&k, 1).unwrap();
        cc.at_mut(0)
            .unwrap()
            .set_interval(&Extent1d::from_min_max(0., 1.));
        cc.set_src_zone_tol_3d(1e-7);
        (k, g, cc)
    }
    #[test]
    fn no_discontinuities_preserves_state_but_still_rejects_uv_curve() {
        let (k, g, mut cc) = classification(3);
        cc.at_mut(0)
            .unwrap()
            .mid
            .set_class_object(PointClassType::Nothing, None);
        let before = cc.intervals().to_vec();
        let volume =
            Volume::with_maps(VolumeKind::Transform(Transform::default()), None, None).unwrap();
        cc.intersect_volume_discontinuities(&k, &g, &volume, H::Volume, true)
            .unwrap();
        assert_eq!(before, cc.intervals());
        let (k, g, mut cc) = classification(2);
        assert!(cc
            .intersect_volume_discontinuities(&k, &g, &volume, H::Volume, true)
            .is_err());
    }
    #[test]
    fn natural_boundary_evaluation_detaches_owner_without_mutating_input() {
        let (k, g, mut cc) = classification(3);
        let mut surface = Surface::from(Plane::new(
            Vec3::ZERO,
            Vec3::X,
            Vec3::Y,
            Vec2::new(1., 1.),
            &Extent2d::from_bounds(0., 0., 1., 1.),
        ));
        let owner = ObjectRef {
            type_code: FACE_TYPE,
            key: ObjectKey(42),
        };
        *surface.owner_mut() = Some(owner);
        cc.intersect_natural_bounds(&k, &g, &surface, H::Surface)
            .unwrap();
        assert_eq!(cc.at(0).unwrap().mid.point_class(), PointClassType::Surface);
        assert_eq!(*surface.owner_mut(), Some(owner));
    }
    #[test]
    fn empty_discontinuity_classification_returns_error() {
        let (k, g, mut cc) = classification(2);
        cc.set_size(&k, 0).unwrap();
        let mut plane = Plane::new(
            Vec3::ZERO,
            Vec3::X,
            Vec3::Y,
            Vec2::new(1., 1.),
            &Extent2d::from_bounds(0., 0., 1., 1.),
        );
        plane.make_nurb().unwrap();
        assert!(cc
            .intersect_uv_discontinuities(&k, &g, &plane.into(), H::Surface)
            .is_err());
    }

    fn wr156_dir(unaligned: bool, params: &[f64]) -> DirectionDiscontinuities {
        let mut conts = vec![ContinuityType::Discontinuous; params.len()];
        if conts.len() > 2 {
            for c in &mut conts[1..params.len() - 1] {
                *c = ContinuityType::C0;
            }
        }
        DirectionDiscontinuities {
            unaligned,
            min_cont: if params.len() > 2 {
                ContinuityType::C0
            } else {
                ContinuityType::CInfinity
            },
            params: params.to_vec(),
            conts,
        }
    }

    fn wr156_c0_v_unit_cube() -> BSplineVolume {
        let mut nurb = allocate_nurb_volume([1, 2, 1], [1, 1, 1], [3, 4, 3]).unwrap();
        nurb.knots_mut(0).copy_from_slice(&[0.0, 0.0, 1.0, 1.0]);
        nurb.knots_mut(1)
            .copy_from_slice(&[0.0, 0.0, 0.5, 1.0, 1.0]);
        nurb.knots_mut(2).copy_from_slice(&[0.0, 0.0, 1.0, 1.0]);
        for (i, x) in [(0, 0.0), (1, 1.0)] {
            for (j, y) in [(0, 0.0), (1, 0.5), (2, 1.0)] {
                for (w, z) in [(0, 0.0), (1, 1.0)] {
                    *nurb.cpt_mut(i, j, w).unwrap() = CPoint::new(x, y, z, 1.0);
                }
            }
        }
        BSplineVolume::new(nurb)
    }

    fn wr156_line() -> Curve {
        Line::create_line_segment(
            3,
            Point3::new(0.5, -0.5, 0.25),
            Point3::new(0.5, 1.5, 0.75),
            None,
        )
        .unwrap()
        .into()
    }

    fn assert_split_intervals(cc: &CurveClassification<FreeHandle>, expected: &[(f64, f64)]) {
        assert_eq!(cc.intervals().len(), expected.len());
        for (ivl, &(lo, hi)) in cc.intervals().iter().zip(expected) {
            assert!((ivl.interval.min() - lo).abs() < 1e-12);
            assert!((ivl.interval.max() - hi).abs() < 1e-12);
        }
    }

    #[test]
    fn wr156_v_and_w_unaligned_reports_are_rejected() {
        let k_fix = Kernel::default();

        let volume = Volume::oriented(
            VolumeKind::BSpline(wr156_c0_v_unit_cube()),
            Some(Transform::default()),
        );
        let curve = wr156_line();
        let geometry = FreeGeometry {
            curve: &curve,
            target: FreeTarget::Volume(&volume),
        };
        let ivl = Extent1d::from_min_max(0.0, 1.0);

        let v_only = Discontinuities3d {
            has_discontinuities: true,
            min_continuity: ContinuityType::C0,
            u: wr156_dir(false, &[0.0, 1.0]),
            v: wr156_dir(true, &[0.0, 0.5, 1.0]),
            w: wr156_dir(false, &[0.0, 1.0]),
        };
        let w_only = Discontinuities3d {
            has_discontinuities: true,
            min_continuity: ContinuityType::C0,
            u: wr156_dir(false, &[0.0, 1.0]),
            v: wr156_dir(false, &[0.0, 1.0]),
            w: wr156_dir(true, &[0.0, 0.5, 1.0]),
        };
        let vw_both = Discontinuities3d {
            has_discontinuities: true,
            min_continuity: ContinuityType::C0,
            u: wr156_dir(false, &[0.0, 1.0]),
            v: wr156_dir(true, &[0.0, 0.5, 1.0]),
            w: wr156_dir(true, &[0.0, 0.55, 1.0]),
        };

        for in_param_space in [true, false] {
            for report in [&v_only, &w_only, &vw_both] {
                let mut cc_fix =
                    CurveClassification::with_curve_interval(&k_fix, FreeHandle::Curve, ivl, 1e-7);
                let before = cc_fix.intervals().to_vec();
                let err = cc_fix
                    .intersect_volume_discontinuity_report(
                        &k_fix,
                        &geometry,
                        &curve,
                        &volume,
                        report,
                        FreeHandle::Target,
                        in_param_space,
                    )
                    .unwrap_err();
                assert_eq!(err.sm_status(), Some(SM_ERR));
                assert_eq!(cc_fix.intervals(), before);
            }
        }
    }

    #[test]
    fn wr156_u_unaligned_compounded_and_aligned_volumes() {
        let k_def = Kernel::default();

        let curve = wr156_line();
        let ivl = Extent1d::from_min_max(0.0, 1.0);
        let aligned = Volume::new(VolumeKind::BSpline(wr156_c0_v_unit_cube()));
        let geometry = FreeGeometry {
            curve: &curve,
            target: FreeTarget::Volume(&aligned),
        };

        let u_only = Discontinuities3d {
            has_discontinuities: true,
            min_continuity: ContinuityType::C0,
            u: wr156_dir(true, &[0.0, 0.5, 1.0]),
            v: wr156_dir(false, &[0.0, 1.0]),
            w: wr156_dir(false, &[0.0, 1.0]),
        };
        {
            let k = &k_def;
            let mut cc = CurveClassification::with_curve_interval(k, FreeHandle::Curve, ivl, 1e-7);
            let before = cc.intervals().to_vec();
            let err = cc
                .intersect_volume_discontinuity_report(
                    k,
                    &geometry,
                    &curve,
                    &aligned,
                    &u_only,
                    FreeHandle::Target,
                    true,
                )
                .unwrap_err();
            assert_eq!(err.sm_status(), Some(SM_ERR));
            assert_eq!(cc.intervals(), before);
        }

        let compounded = Volume::with_maps(
            VolumeKind::Transform(Transform::default()),
            None,
            Some(Volume::new(VolumeKind::BSpline(wr156_c0_v_unit_cube()))),
        )
        .unwrap();
        let mut disconts = Discontinuities3d::new();
        assert!(compounded
            .has_discontinuities(&k_def, Some(&mut disconts), false)
            .unwrap());
        assert!(disconts.u.unaligned && disconts.v.unaligned && disconts.w.unaligned);
        let compounded_geom = FreeGeometry {
            curve: &curve,
            target: FreeTarget::Volume(&compounded),
        };
        {
            let k = &k_def;
            let mut cc = CurveClassification::with_curve_interval(k, FreeHandle::Curve, ivl, 1e-7);
            let before = cc.intervals().to_vec();
            let err = cc
                .intersect_volume_discontinuities(
                    k,
                    &compounded_geom,
                    &compounded,
                    FreeHandle::Target,
                    true,
                )
                .unwrap_err();
            assert_eq!(err.sm_status(), Some(SM_ERR));
            assert_eq!(cc.intervals(), before);
            let err = volume_discontinuity_intervals(k, &curve, ivl, 1e-7, &compounded, true)
                .unwrap_err();
            assert_eq!(err.sm_status(), Some(SM_ERR));
        }

        let mut aligned_disconts = Discontinuities3d::new();
        assert!(aligned
            .has_discontinuities(&k_def, Some(&mut aligned_disconts), false)
            .unwrap());
        assert!(
            !aligned_disconts.u.unaligned
                && !aligned_disconts.v.unaligned
                && !aligned_disconts.w.unaligned
        );

        let mut cc_def =
            CurveClassification::with_curve_interval(&k_def, FreeHandle::Curve, ivl, 1e-7);
        cc_def
            .intersect_volume_discontinuities(&k_def, &geometry, &aligned, FreeHandle::Target, true)
            .unwrap();
        assert_split_intervals(
            &cc_def,
            &[(0.0, 0.25), (0.25, 0.5), (0.5, 0.75), (0.75, 1.0)],
        );

        let ivls_def =
            volume_discontinuity_intervals(&k_def, &curve, ivl, 1e-7, &aligned, true).unwrap();
        assert_eq!(ivls_def.len(), 4);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
