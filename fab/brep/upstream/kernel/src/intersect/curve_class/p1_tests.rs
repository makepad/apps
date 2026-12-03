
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

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
