
    use super::*;

    fn v(x: f64, y: f64, z: f64) -> Vec3 {
        Vec3::new(x, y, z)
    }

    #[test]
    fn normalize_zero_is_geo_error() {
        let e = normalize(Vec3::ZERO).unwrap_err();
        assert!(matches!(e.nurbs_failure(), Some(NurbsFailure::Geometry)));
        let (u, m) = normalize(v(3.0, 0.0, 4.0)).unwrap();
        assert_eq!(m, 5.0);
        assert_eq!(u, v(0.2 * 3.0, 0.0, 0.2 * 4.0));
    }

    #[test]
    fn angles() {
        assert_eq!(vectors_angle(Vec3::X, Vec3::Y).unwrap(), 90.0);
        assert_eq!(vectors_cos_angle(Vec3::X, -Vec3::X).unwrap(), -1.0);
        assert!(vectors_angle(Vec3::ZERO, Vec3::Y).is_err());
    }

    #[test]
    fn line_line() {
        let l1 = LineSeg::new(v(0.0, 0.0, 0.0), v(2.0, 0.0, 0.0), true);
        let l2 = LineSeg::new(v(1.0, -1.0, 0.0), v(0.0, 2.0, 0.0), true);
        let hit = isect_line_line(l1, l2).unwrap().unwrap();
        assert_eq!(hit.p, v(1.0, 0.0, 0.0));
        assert_eq!((hit.t1, hit.t2), (0.5, 0.5));
        // Parallel.
        let l3 = LineSeg::new(v(0.0, 1.0, 0.0), v(1.0, 0.0, 0.0), false);
        assert!(isect_line_line(l1, l3).unwrap().is_none());
        // Bounded miss.
        let l4 = LineSeg::new(v(5.0, -1.0, 0.0), v(0.0, 2.0, 0.0), true);
        assert!(isect_line_line(l1, l4).unwrap().is_none());
    }

    #[test]
    fn line_plane_and_projections() {
        let pln = Plane::new(v(0.0, 0.0, 2.0), v(0.0, 0.0, 5.0));
        let l = LineSeg::new(Vec3::ZERO, v(0.0, 0.0, 1.0), true);
        assert_eq!(
            isect_line_plane(l, pln).unwrap(),
            LinePlaneIsect::OutOfBounds { t: 2.0 }
        );
        let l = LineSeg {
            bounded: false,
            ..l
        };
        assert_eq!(
            isect_line_plane(l, pln).unwrap(),
            LinePlaneIsect::Hit {
                p: v(0.0, 0.0, 2.0),
                t: 2.0
            }
        );
        let side = LineSeg::new(Vec3::ZERO, Vec3::X, false);
        assert_eq!(
            isect_line_plane(side, pln).unwrap(),
            LinePlaneIsect::Parallel
        );
        assert_eq!(
            project_pt_plane(pln, v(1.0, 2.0, 7.0)).unwrap(),
            v(1.0, 2.0, 2.0)
        );
        assert_eq!(
            dist_pt_inf_line(LineSeg::new(Vec3::ZERO, Vec3::X, true), v(9.0, 3.0, 4.0)).unwrap(),
            5.0
        );
    }

    #[test]
    fn segment_distances() {
        let a = Vec3::ZERO;
        let b = v(4.0, 0.0, 0.0);
        assert_eq!(dist_pt_line_seg(v(2.0, 3.0, 0.0), a, b).unwrap(), 3.0);
        assert_eq!(dist_pt_line_seg(v(-3.0, 4.0, 0.0), a, b).unwrap(), 5.0);
        assert_eq!(dist_pt_line_seg(v(7.0, 4.0, 0.0), a, b).unwrap(), 5.0);
        assert_eq!(dist_perp_pt_line_seg(v(7.0, 4.0, 0.0), a, b).unwrap(), None);
        assert_eq!(
            dist_perp_pt_line_seg(v(1.0, 4.0, 0.0), a, b).unwrap(),
            Some(4.0)
        );
        // Degenerate segment: distance to its midpoint.
        assert_eq!(dist_pt_line_seg(v(0.0, 2.0, 0.0), a, a).unwrap(), 2.0);
        assert!(dist_pt_line_seg(v(f64::NAN, 0.0, 0.0), a, b)
            .unwrap()
            .is_nan());
        assert_eq!(dist_polygon(&[a, b, v(4.0, 3.0, 0.0)]), 7.0);
        assert_eq!(dist_polygon(&[]), 0.0);
    }

    #[test]
    fn boxes() {
        let pts = [v(1.0, 5.0, -1.0), v(-2.0, 0.0, 3.0), v(0.0, 7.0, 0.0)];
        let b = polygon_bbox(&pts).unwrap();
        assert_eq!(b, MinMaxBox::new(-2.0, 1.0, 0.0, 7.0, -1.0, 3.0));
        assert!(polygon_bbox(&[]).is_err());
        let n = net_bbox(&[pts.to_vec(), vec![v(9.0, 9.0, 9.0); 3]]).unwrap();
        assert_eq!(n.xr, 9.0);
        assert_eq!(MinMaxBox::new(0.0, 3.0, 0.0, 4.0, 0.0, 0.0).diagonal(), 5.0);
    }

    #[test]
    fn rotation_quarter_turn() {
        let m = rotation_matrix_about_axis(Vec3::ZERO, v(0.0, 0.0, 2.0), 90.0).unwrap();
        assert!((m.get(0, 1).unwrap() + 1.0).abs() < 1e-15);
        assert!((m.get(1, 0).unwrap() - 1.0).abs() < 1e-15);
        assert_eq!(m.get(3, 3).unwrap(), 1.0);
        assert!(rotation_matrix_about_axis(Vec3::ZERO, Vec3::ZERO, 1.0).is_err());
    }

    #[test]
    fn transform_identity_frames() {
        let o = v(1.0, 2.0, 3.0);
        let f = Frame::new(o, Vec3::X, Vec3::Y, Vec3::Z);
        let m = transform_matrix_from_axes(f, f).unwrap();
        for i in 0..4 {
            for j in 0..4 {
                let e = if i == j { 1.0 } else { 0.0 };
                assert_eq!(m.get(i, j).unwrap(), e);
            }
        }
    }

    #[test]
    fn reflect_and_colinear() {
        let pln = Plane::new(Vec3::ZERO, v(1.0, 0.0, 0.0));
        let q = cpt_reflect(CPoint::new(2.0, 4.0, NOZ, 2.0), pln).unwrap();
        assert_eq!(q, CPoint::new(-2.0, 4.0, NOZ, 2.0));
        let a = CPoint::from_point(Vec3::ZERO);
        let b = CPoint::from_point(v(1.0, 1.0, 1.0));
        let c = CPoint::from_point(v(2.0, 2.0, 2.0));
        assert!(cpts_are_colinear(a, b, c, ColinearDim::Three));
        assert!(cpts_are_colinear(a, b, c, ColinearDim::Four));
        let d = CPoint::from_point(v(2.0, 2.0, 2.5));
        assert!(!cpts_are_colinear(a, b, d, ColinearDim::Three));
        assert!(!cpts_are_colinear(a, a, d, ColinearDim::Four));
    }

    #[test]
    fn implicit_plane() {
        let r = plane_pt_normal_to_implicit(v(0.0, 0.0, 3.0), v(0.0, 0.0, -2.0)).unwrap();
        assert_eq!(r, [0.0, 0.0, -1.0, 3.0]);
        assert_eq!(
            dist_signed_pt_plane(r[0], r[1], r[2], r[3], v(5.0, 5.0, 1.0)),
            2.0
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
