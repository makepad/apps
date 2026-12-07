
    use super::*;
    use crate::curve::curve::p2::Curve;
    use crate::curve::line::Line;
    use crate::intersect::point_class::ClassObjectKind;
    use crate::surface::surface::Surface;
    use crate::surface::volume::Volume;

    #[derive(Debug, Clone, Copy, PartialEq)]
    struct H(usize, ClassObjectKind);

    impl ClassObject for H {
        fn class_kind(&self) -> ClassObjectKind {
            self.1
        }
    }

    struct G(Vec<Curve>);

    impl ClassGeometry<H> for G {
        fn curve(&self, o: H) -> Option<&Curve> {
            self.0.get(o.0)
        }
        fn surface(&self, _o: H) -> Option<&Surface> {
            None
        }
        fn volume(&self, _o: H) -> Option<&Volume> {
            None
        }
        fn point(&self, _o: H) -> Option<Point3> {
            None
        }
    }

    fn line() -> G {
        let c = Line::from_points(Point3::new(0.0, 0.0, 0.0), Point3::new(1.0, 0.0, 0.0), 3);
        G(vec![Curve::from(c)])
    }

    fn cc(k: &Kernel, bounds: &[f64]) -> CurveClassification<H> {
        let mut c = CurveClassification::new(k);
        c.set_curve(Some(H(0, ClassObjectKind::Curve)), false);
        c.set_size(k, bounds.len() - 1).ok();
        for (i, w) in bounds.windows(2).enumerate() {
            c.at_mut(i)
                .unwrap()
                .set_interval(&Extent1d::from_min_max(w[0], w[1]));
        }
        c.interval = Extent1d::from_min_max(bounds[0], *bounds.last().unwrap());
        c
    }

    #[test]
    fn insert_reset_assign() {
        let k = Kernel::default();
        let mut c = cc(&k, &[0.0, 0.5, 1.0]);
        let ivl = CurveInterval::with_interval(&k, &Extent1d::from_min_max(0.2, 0.3), None);
        assert!(c.insert_at(&k, 0, ivl).is_err());
        c.insert_at(&k, 1, ivl).unwrap();
        assert_eq!(c.size(), 3);
        assert_eq!(c.at(1).unwrap().min(), 0.2);
        assert_eq!(c.at(2).unwrap().min(), 0.5);
        c.insert_at(&k, 5, ivl).unwrap();
        assert_eq!(c.size(), 6);

        let mut d = CurveClassification::new(&k);
        d.assign_from(&k, &line(), &c).unwrap();
        assert_eq!(d, c);

        c.reset(&k, &ResetOptions::default()).unwrap();
        assert_eq!(c.size(), 1);
        assert_eq!(c.at(0).unwrap().start.src_zone_tol_3d(), ZONE_TOL_3D);
        let opts = ResetOptions {
            uv_curve: Some(H(0, ClassObjectKind::Curve)),
            zone_tol_3d: 0.0,
            ..ResetOptions::default()
        };
        assert!(c.reset(&k, &opts).is_err());
        let opts = ResetOptions {
            interval: Some(Extent1d::from_min_max(0.0, 2.0)),
            ..opts
        };
        c.reset(&k, &opts).unwrap();
        assert_eq!(c.curve(), None);
        assert_eq!(c.src_zone_tol_3d(), UNINIT_TOL);
        assert_eq!(c.interval().max(), 2.0);
    }

    #[test]
    fn assign_owned_curve_without_copy() {
        use crate::curve::hermite_curve::HermiteCurve;
        let k = Kernel::default();
        let mut g = line();
        let h = HermiteCurve::new(
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(1.0, 1.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            3,
        );
        g.0.push(Curve::from(h));
        let line_h = H(0, ClassObjectKind::Curve);
        let herm_h = H(1, ClassObjectKind::Curve);
        let mut src = CurveClassification::new(&k);
        src.set_curve(Some(herm_h), true);
        // SmHermiteCurve::Copy fails: a non-owned curve stays, an owned one is freed
        let mut d = CurveClassification::new(&k);
        d.set_curve(Some(line_h), false);
        d.assign_from(&k, &g, &src).unwrap();
        assert_eq!(d.curve(), Some(line_h));
        assert!(d.is_curve_owned());
        let mut d = CurveClassification::new(&k);
        d.set_curve(Some(line_h), true);
        d.assign_from(&k, &g, &src).unwrap();
        assert_eq!(d.curve(), None);
        // a line copies
        src.set_curve(Some(line_h), true);
        d.assign_from(&k, &g, &src).unwrap();
        assert_eq!(d.curve(), Some(line_h));
    }

    #[test]
    fn connect_and_edit() {
        let k = Kernel::default();
        let g = line();
        let mut c = cc(&k, &[0.0, 0.25, 0.5, 1.0]);
        let e = c
            .connect_intervals(3, IntervalPosition::Start, true)
            .unwrap_err();
        assert_eq!(
            e.intersect_failure(),
            Some(&IntersectFailure::IntervalIndexPastEnd { index: 3, size: 3 })
        );
        assert_eq!(e.sm_status(), Some(SM_ERR));
        c.connect_intervals(1, IntervalPosition::End, true).unwrap();
        assert_eq!(c.size(), 2);
        assert_eq!(c.at(1).unwrap().min(), 0.25);
        c.connect_intervals(0, IntervalPosition::Start, true)
            .unwrap();
        assert_eq!(c.interval().min(), 0.25);

        let mut c = cc(&k, &[0.0, 0.25, 0.5, 1.0]);
        let e = c.edit_interval_min(&k, &g, 1, 0.6, true).unwrap_err();
        assert_eq!(
            e.intersect_failure(),
            Some(&IntersectFailure::ParameterOutsideRange {
                param: 0.6,
                min: 0.0,
                max: 0.5,
            })
        );
        assert_eq!(e.sm_status(), Some(SM_ERR));
        c.edit_interval_min(&k, &g, 1, 0.1, true).unwrap();
        assert_eq!(c.at(0).unwrap().max(), 0.1);
        c.edit_interval_max(&k, &g, 1, 1.0, true).unwrap();
        assert_eq!(c.size(), 2);
        // the moved start of the first interval collapses it onto the second
        let mut c = cc(&k, &[0.0, 0.25, 0.5, 1.0]);
        c.edit_interval_min(&k, &g, 2, 0.25, true).unwrap();
        assert_eq!(c.size(), 2);
    }

    #[test]
    fn queries() {
        let k = Kernel::default();
        let g = line();
        let c = cc(&k, &[0.0, 0.5, 1.0]);
        let (p, t) = c.classify_crv_loc_by_index(&k, &g, 2).unwrap();
        assert_eq!((p.x, t), (1.0, 1.0));
        assert!(c.classify_crv_loc_by_index(&k, &g, 3).is_err());
        assert!(!c
            .has_dead_topology_point_object(&g, Some(&Brep::new()))
            .unwrap());
        assert!(c
            .interval_min_uv(&k, &g, 0, Point2::new(0.0, 0.0))
            .is_err_and(|e| !e.is_unported()));
        let s: Solution<H> = Solution::new();
        let r = refine_cci_to_surfaces(&c, &s, None, Point3::new(1.0, 2.0, 3.0), 6).unwrap();
        assert_eq!(r.recursion_count, 7);
        assert_eq!(r.sss_point.y, 2.0);
    }

    impl ClassGeometryMut<H> for G {
        fn curve_mut(&mut self, o: H) -> Option<&mut Curve> {
            self.0.get_mut(o.0)
        }
        fn topology_entity_mut(&mut self, _o: H) -> Option<(&mut Brep, EntityRef)> {
            None
        }
    }

    /// `sm_ApplyPointSolution` edits the classification curve object in place
    /// (`sm_SetXSectCurveThroughPoint((SmCurve *)pSrcCurve3d, ..)`), so the curve keeps
    /// its owner (an edge's curve stays the edge's) and its recorded edge tolerance.
    /// The port edits a copy; writing the copy back with `*slot = copy` made the
    /// stored curve another object without owner.
    #[test]
    fn apply_point_solution_keeps_the_class_curve_owner() {
        use crate::geom::attribute::ObjectKey;
        use crate::geom::object::ObjectRef;
        use crate::surface::plane::Plane;
        let k = Kernel::default();
        let mut g = line();
        let owner = ObjectRef {
            type_code: crate::topology::edge::TYPE,
            key: ObjectKey(7),
        };
        let _ = g.0[0].set_owner(Some(owner), None);
        g.0[0].set_owner_zone_tol_3d(Some(1e-3));
        let c = cc(&k, &[0.0, 1.0]);
        let plane = Surface::from(Plane::from_normal(Vec3::ZERO, Vec3::new(0.0, 0.0, 1.0)));
        let side = Surface::from(Plane::from_normal(Vec3::ZERO, Vec3::new(0.0, 1.0, 0.0)));
        let uv = Point2::new(0.5, 0.0);
        let mut sol = Solution::<H>::new();
        sol.start.parameters[0] = 0.5;
        sol.start.parameters[1] = 0.5;
        let mut out = RefineCci {
            sss_point_flag: false,
            sss_point: Point3::new(0.5, 0.0, 0.0),
            deviation: 0.0,
            recursion_count: 0,
        };
        tail_apply(
            &k,
            &mut g,
            &c,
            true,
            None,
            None,
            [(&plane, uv), (&side, uv), (&plane, uv), (&side, uv)],
            &mut sol,
            &mut out,
        )
        .unwrap();
        assert_eq!(g.0[0].owner(), Some(owner));
        assert_eq!(g.0[0].owner_zone_tol_3d(), Some(1e-3));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
