
    use super::*;

    /// Something the kernel built that is not there is a defect keeping the null pointer
    /// status of the `NER` it replaces.
    #[test]
    fn a_missing_kernel_link_is_a_defect_with_the_null_pointer_status() {
        let e = missing_defect(OP_CC, EVAL_1ST);
        assert!(e.is_defect());
        assert_eq!(e.sm_status(), Some(SM_ERR_NULL_POINTER));
        assert_eq!(crate::error::upstream_status(&e), Some(SM_ERR_NULL_POINTER));
        assert_eq!(
            e.intersect_failure(),
            Some(&IntersectFailure::Defect { why: EVAL_1ST })
        );
    }

    #[derive(Debug, Clone, Copy, PartialEq)]
    struct H(usize, ClassObjectKind);

    impl ClassObject for H {
        fn class_kind(&self) -> ClassObjectKind {
            self.1
        }
    }

    fn touch(dir: CrvDirOnFaceType, to: usize) -> TouchData<H> {
        TouchData {
            connected_to: Some(H(to, ClassObjectKind::Loop)),
            loop_dir: dir,
            loop_index: 0,
            param: 0.0,
            pt_classify_index: 0,
            pt_classify: None,
        }
    }

    #[test]
    fn winding_count() {
        use CrvDirOnFaceType as D;
        let l = [
            touch(D::In, 0),
            touch(D::Out, 0),
            touch(D::Out, 1),
            touch(D::In, 1),
            touch(D::In, 0),
            touch(D::Out, 0),
        ];
        assert_eq!(get_winding_count(&l).ok(), Some((1, OrientType::Opposite)));
        assert!(get_winding_count(&l[..3]).is_err());
        assert_eq!(
            get_connected_touches(Some(H(1, ClassObjectKind::Loop)), &l).len(),
            2
        );
    }

    #[test]
    fn set_size_and_remove() {
        let k = Kernel::default();
        let mut c: CurveClassification<H> = CurveClassification::new(&k);
        assert_eq!(c.interval().min(), 0.0);
        assert!(c.remove_at(0).is_err());
        c.set_size(&k, 3).ok();
        assert_eq!(c.size(), 3);
        // default constructed: system zone tolerance
        assert_eq!(
            c.at(0).map(|i| i.start.src_zone_tol_3d()).ok(),
            Some(1.0e-5)
        );
        c.remove_at(7).ok();
        assert_eq!(c.size(), 2);
        c.set_size(&k, 4).ok();
        // reset: uninit tolerance
        assert_eq!(
            c.at(3).map(|i| i.start.src_zone_tol_3d()).ok(),
            Some(UNINIT_TOL)
        );
        assert!(c.sub_interval(4).is_err());
        assert!(c.set_size(&k, MAX_INTERVALS + 1).is_err());
        c.set_size(&k, 0).ok();
        c.set_size(&k, 1).ok();
        assert_eq!(
            c.at(0).map(|i| i.start.src_zone_tol_3d()).ok(),
            Some(1.0e-5)
        );
    }

    #[test]
    fn squeeze_end_and_references() {
        let k = Kernel::default();
        let mut c: CurveClassification<H> = CurveClassification::new(&k);
        c.set_size(&k, 2).ok();
        let v = H(5, ClassObjectKind::Vertex);
        if let Ok(i) = c.at_mut(0) {
            i.start.set_class_object(PointClassType::Face, None);
            i.end.set_class_object(PointClassType::Vertex, Some(v));
        }
        assert_eq!(
            c.find_best_squeeze_end(0).ok(),
            Some(IntervalPosition::Start)
        );
        assert_eq!(
            c.at(0).map(|i| i.start.point_class()).ok(),
            Some(PointClassType::Vertex)
        );
        assert!(c.is_referenced(Some(v)));
        assert!(!c.is_referenced(None));
        assert_eq!(object_dimension(Some(v)), 0);
        assert_eq!(object_dimension::<H>(None), 4);
    }

    #[test]
    fn a_target_omission_must_exclude_the_whole_acceptance_band() {
        assert!(check_target_omission(1.25, 1.0, 0.125).is_ok());
        for lower in [0.0, 1.0, 1.125, f64::NAN, f64::INFINITY] {
            let error = check_target_omission(lower, 1.0, 0.125).unwrap_err();
            assert!(error.is_defect(), "{lower}: {error}");
        }
        assert!(check_target_omission(1.25, -1.0, 0.125).is_ok());
    }

    /// All four homogeneous weights are -1. Dividing coordinates by the same
    /// nonzero weight gives S(u,v)=(u,v,0) exactly, but the positive-weight hull
    /// certificate deliberately does not support this representation. It cannot
    /// authorize discarding the real foot at (1/4,1/4,0), distance 2 away.
    #[test]
    fn an_uncertified_target_drop_keeps_a_real_surface_gap() {
        use crate::nurbs::b_spline_surface::BSplineSurface;
        use crate::nurbs::math::CPoint;
        let k = Kernel::default();
        let pw = vec![
            vec![
                CPoint::new(0.0, 0.0, 0.0, -1.0),
                CPoint::new(0.0, -1.0, 0.0, -1.0),
            ],
            vec![
                CPoint::new(-1.0, 0.0, 0.0, -1.0),
                CPoint::new(-1.0, -1.0, 0.0, -1.0),
            ],
        ];
        let surface = Surface::from(
            BSplineSurface::from_data(
                1,
                1,
                1,
                1,
                3,
                3,
                &pw,
                &[0.0, 0.0, 1.0, 1.0],
                &[0.0, 0.0, 1.0, 1.0],
            )
            .unwrap(),
        );
        let point = Point3::new(0.25, 0.25, 2.0);
        let solution: Solution<()> = Solution::new();
        let gaps =
            get_cci_surface_gaps(&k, point, point, &solution, &[&surface], &[None], 0).unwrap();
        assert!(gaps.success);
        assert_eq!(gaps.uv_points.len(), 1);
        let actual = surface.evaluate_point(&k, gaps.uv_points[0]).unwrap();
        assert!(actual.distance(Point3::new(0.25, 0.25, 0.0)) < 1e-10);
        assert!((gaps.curve_surface_gap - actual.distance(point)).abs() < 1e-12);
        assert!((gaps.curve_surface_gap - 2.0).abs() < 1e-10);
        // A retained point supplies its distance; its mere existence is not a hit.
        assert!(gaps.curve_surface_gap > 1.0);
    }

    #[test]
    fn get_cci_surface_gaps_accepts_face_owned_surface() {
        use crate::geom::assert_array::labels::FACE_TYPE;
        use crate::geom::attribute::ObjectKey;
        use crate::geom::extent2d::Extent2d;
        use crate::geom::object::ObjectRef;
        use crate::surface::plane::Plane;

        let mut surface = Surface::from(Plane::new(
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec2::new(1.0, 1.0),
            &Extent2d::from_bounds(-10.0, -10.0, 10.0, 10.0),
        ));
        surface.set_owner(Some(ObjectRef {
            type_code: FACE_TYPE,
            key: ObjectKey(1),
        }));
        surface.set_owner_zone_tol_3d(Some(1e-5));

        let point = Point3::new(2.0, 3.0, 0.5);
        let solution: Solution<()> = Solution::new();
        for doing_boolean in [false, true] {
            let mut k = Kernel::default();
            k.context.set_doing_boolean(doing_boolean);
            let gaps = get_cci_surface_gaps(&k, point, point, &solution, &[&surface], &[None], 0)
                .expect("face-owned untrimmed gap drop must not require SmFace");
            assert!(gaps.success);
            assert_eq!(gaps.uv_points.len(), 1);
            assert!((gaps.uv_points[0].x - 2.0).abs() < 1e-12);
            assert!((gaps.uv_points[0].y - 3.0).abs() < 1e-12);
            assert!((gaps.curve_surface_gap - 0.5).abs() < 1e-12);
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
