
    use super::*;
    use crate::intersect::point_class::ClassObjectKind;
    use crate::surface::volume::Volume;

    #[derive(Debug, Clone, Copy, PartialEq)]
    enum H {
        Curve,
        Surface,
        Temporary(usize, ClassObjectKind),
    }
    impl ClassObject for H {
        fn class_kind(&self) -> ClassObjectKind {
            match self {
                Self::Curve => ClassObjectKind::Curve,
                Self::Surface => ClassObjectKind::Surface,
                Self::Temporary(_, kind) => *kind,
            }
        }
        fn temporary(index: usize, kind: ClassObjectKind) -> Option<Self> {
            Some(Self::Temporary(index, kind))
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

    fn classify(from: Vec3, to: Vec3) -> CurveClassification<H> {
        let k = Kernel::default();
        let g = G(Line::create_line_segment(3, from, to, None).unwrap().into());
        let mut cc = CurveClassification::new(&k);
        cc.set_curve(Some(H::Curve), false);
        cc.set_size(&k, 1).unwrap();
        cc.at_mut(0)
            .unwrap()
            .set_interval(&Extent1d::from_min_max(0., 1.));
        cc.set_src_zone_tol_3d(1e-7);
        let plane = Surface::from(Plane::new(
            Vec3::ZERO,
            Vec3::X,
            Vec3::Y,
            Vec2::new(1., 1.),
            &Extent2d::from_bounds(0., 0., 1., 1.),
        ));
        plane
            .curve_on_classify(&k, H::Surface, &g, &mut cc)
            .unwrap();
        cc
    }

    #[test]
    fn inside_curve_ends_take_the_mid_classification() {
        let cc = classify(Vec3::new(0.2, 0.2, 0.), Vec3::new(0.8, 0.8, 0.));
        assert_eq!(cc.size(), 1);
        assert_eq!(cc.surface1(), Some(H::Surface));
        let ivl = cc.at(0).unwrap();
        assert_eq!(ivl.mid.point_class(), PointClassType::Surface);
        assert_eq!(ivl.start.point_class(), PointClassType::Surface);
        assert_eq!(ivl.end.point_class(), PointClassType::Surface);
        assert_eq!(ivl.start.object(), Some(H::Surface));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
