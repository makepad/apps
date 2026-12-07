
    use super::*;
    use crate::nurbs::math::{NOW, NOZ};

    fn line2d() -> Curve {
        Curve::new(
            vec![
                CPoint::new(1.0, 0.0, NOZ, NOW),
                CPoint::new(2.0, 1.0, NOZ, NOW),
            ],
            1,
            vec![0.0, 0.0, 1.0, 1.0],
        )
        .unwrap()
    }

    #[test]
    fn corner_net_layout() {
        let s = corner_pts(
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(10.0, 0.0, 0.0),
            Vec3::new(0.0, 12.0, 0.0),
            Vec3::new(10.0, 12.0, 0.0),
        )
        .unwrap();
        assert_eq!(s.cpt(1, 0).unwrap(), CPoint::new(10.0, 0.0, 0.0, NOW));
        assert_eq!(s.cpt(0, 1).unwrap(), CPoint::new(0.0, 12.0, 0.0, NOW));
        assert_eq!(s.u_knots(), &[0.0, 0.0, 1.0, 1.0]);
    }

    #[test]
    fn extrude_makes_curve_3d() {
        let mut c = line2d();
        let s = extrude_crv(&mut c, Vec3::new(0.0, 0.0, 2.0), 3.0, Direction::V).unwrap();
        assert!(c.is_3d());
        assert_eq!(s.cpt(1, 1).unwrap(), CPoint::new(2.0, 1.0, 3.0, NOW));
        assert_eq!(s.degrees(), (1, 1));
        let mut c = line2d();
        assert!(extrude_crv(&mut c, Vec3::new(0.0, 0.0, 0.0), 1.0, Direction::U).is_err());
        let mut c = line2d();
        assert!(extrude_crv(&mut c, Vec3::new(0.0, 0.0, 1.0), 1.0, Direction::UV).is_err());
        assert!(!c.is_3d());
    }

    #[test]
    fn cylinder_and_cone() {
        let mut cc = CylCone {
            center: Vec3::new(0.0, 0.0, 0.0),
            x: Vec3::new(1.0, 0.0, 0.0),
            y: Vec3::new(0.0, 1.0, 0.0),
            rb: 1.0,
            rt: 1.0,
            start: 0.0,
            end: 360.0,
            h: 1.0,
        };
        let s = cyl_cone(&cc, ConicType::Quintic, Direction::U).unwrap();
        assert_eq!((s.n(), s.m()), (5, 1));
        cc.rt = 0.0;
        let s = cyl_cone(&cc, ConicType::Quadratic, Direction::V).unwrap();
        let top = s.cpt(1, 0).unwrap();
        assert_eq!((top.x, top.y), (0.0, 0.0));
        assert_eq!(top.z, top.w);
        cc.rb = 0.0;
        assert!(cyl_cone(&cc, ConicType::Quadratic, Direction::U).is_err());
    }

    #[test]
    fn ruled_and_revolved() {
        let mut a = line2d();
        let mut b = line2d();
        let s = ruled_srf(&mut a, &mut b, Direction::U).unwrap();
        assert_eq!(s.cpt(1, 1).unwrap().z, 0.0);

        let mut c = line2d();
        let s = revolved_srf(
            &mut c,
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            90.0,
            ConicType::Quadratic,
        )
        .unwrap();
        assert!(c.is_rational() && c.is_3d());
        assert_eq!((s.n(), s.m(), s.p(), s.q()), (2, 1, 2, 1));

        let mut on_axis = Curve::new(
            vec![
                CPoint::new(0.0, 0.0, 0.0, NOW),
                CPoint::new(0.0, 1.0, 0.0, NOW),
            ],
            1,
            vec![0.0, 0.0, 1.0, 1.0],
        )
        .unwrap();
        let e = revolved_srf(
            &mut on_axis,
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            90.0,
            ConicType::Quadratic,
        );
        assert!(matches!(
            e,
            Err(ref e) if matches!(e.nurbs_failure(), Some(NurbsFailure::CallFailed))
        ));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
