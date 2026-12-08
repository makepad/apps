
    use super::*;
    use crate::surface::plane::Plane;

    fn plane() -> Surface {
        Surface::from(Plane::new(
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec2::new(1.0, 1.0),
            &Extent2d::from_bounds(0.0, 0.0, 10.0, 10.0),
        ))
    }

    #[test]
    fn constructor_tolerances() {
        let k = &Kernel::default();
        let s = plane();
        let d = Extent2d::from_bounds(0.0, 0.0, 10.0, 10.0);
        let t = SurfaceTracer::new(k, &s, &d).unwrap();
        let diag = (200.0_f64).sqrt();
        assert!((t.approx_tol_3d() - diag / 1000.0).abs() < 1e-15);
        assert!((t.ang_tol_rad() - 20.0 * PI / 180.0).abs() < 1e-15);
        assert!(t.curve_points.is_empty() && t.start_points.is_empty());
        assert_eq!(t.compute_step_size(0.0), 0.1);
        assert_eq!(t.compute_step_size(0.25), 0.25);
    }

    #[test]
    fn start_points_are_unique() {
        let k = &Kernel::default();
        let s = plane();
        let d = Extent2d::from_bounds(0.0, 0.0, 10.0, 10.0);
        let mut t = SurfaceTracer::new(k, &s, &d).unwrap();
        let mut p = TracePoint::new();
        p.point_type = TracePointType::Normal;
        p.curve_uv[0] = Vec2::new(1.0, 2.0);
        let a = t.new_point(p);
        let b = t.new_point(p);
        t.add_start_point(a).unwrap();
        t.add_start_point(b).unwrap();
        assert_eq!(t.start_points, vec![a]);

        // singular points with opposite tangents are different
        let mut q = p;
        q.point_type = TracePointType::Singularity;
        q.curve_3d[1] = Vec3::new(1.0, 0.0, 0.0);
        let c = t.new_point(q);
        q.curve_3d[1] = Vec3::new(-1.0, 0.0, 0.0);
        let e = t.new_point(q);
        t.add_start_point(c).unwrap();
        t.add_start_point(e).unwrap();
        assert_eq!(t.start_points, vec![a, c, e]);
    }

    #[test]
    fn reverse_reparameterises() {
        let k = &Kernel::default();
        let s = plane();
        let d = Extent2d::from_bounds(0.0, 0.0, 10.0, 10.0);
        let mut t = SurfaceTracer::new(k, &s, &d).unwrap();
        // a caller reversing an empty tracer: its own input, not a kernel defect
        let e = t.reverse_curve_direction().unwrap_err();
        assert_eq!(
            e.intersect_failure(),
            Some(&IntersectFailure::NoCurveToReverse)
        );
        assert_eq!(e.kind(), crate::error::ErrorKind::InvalidInput);
        assert!(!e.is_defect());
        assert_eq!(e.upstream_status(), Some(1006));
        for (i, param) in [0.0, 1.0, 3.0].into_iter().enumerate() {
            let mut p = TracePoint::new();
            p.curve_parameter = param;
            p.curve_uv[1] = Vec2::new(1.0, 0.0);
            p.user_long = i as u64;
            let id = t.new_point(p);
            t.add_point_to_curve(id);
        }
        t.reverse_curve_direction().unwrap();
        let params: Vec<f64> = t
            .curve_points
            .iter()
            .map(|&id| t.point(id).unwrap().curve_parameter)
            .collect();
        assert_eq!(params, vec![0.0, 2.0, 3.0]);
        let first = t.point(t.curve_points[0]).unwrap();
        assert_eq!(first.user_long, 2);
        assert_eq!(first.curve_uv[1], Vec2::new(-1.0, 0.0));
    }

    #[test]
    fn flush_single_tangent_point_is_degenerate() {
        let k = &Kernel::default();
        let s = plane();
        let d = Extent2d::from_bounds(0.0, 0.0, 10.0, 10.0);
        let mut t = SurfaceTracer::new(k, &s, &d).unwrap();
        let mut p = TracePoint::new();
        p.point_type = TracePointType::TangentPoint;
        p.curve_3d[0] = Vec3::new(1.0, 2.0, 0.0);
        p.curve_uv[0] = Vec2::new(1.0, 2.0);
        p.surf_drop_dist = 0.5;
        p.surf_norm_line_dist = 0.25;
        let id = t.new_point(p);
        t.add_point_to_curve(id);
        let mut out = TraceOutput::default();
        flush_curve(k, &mut t, &mut out, None).unwrap();
        assert!(t.curve_points.is_empty());
        assert_eq!(out.curves_3d.len(), 1);
        assert_eq!(out.uv_curves.len(), 1);
        assert_eq!(out.max_drop_dists, vec![0.5]);
        assert_eq!(out.deviations, vec![0.25]);
    }

    #[test]
    fn flush_two_close_points_makes_nothing() {
        let k = &Kernel::default();
        let s = plane();
        let d = Extent2d::from_bounds(0.0, 0.0, 10.0, 10.0);
        let mut t = SurfaceTracer::new(k, &s, &d).unwrap();
        for x in [0.0, 1e-6] {
            let mut p = TracePoint::new();
            p.curve_3d[0] = Vec3::new(x, 0.0, 0.0);
            let id = t.new_point(p);
            t.add_point_to_curve(id);
        }
        let mut out = TraceOutput::default();
        flush_curve(k, &mut t, &mut out, None).unwrap();
        assert!(out.curves_3d.is_empty() && out.max_drop_dists.is_empty());
    }

    #[test]
    fn base_hooks_fail() {
        let s = plane();
        let d = Extent2d::from_bounds(0.0, 0.0, 10.0, 10.0);
        let k = Kernel::default();
        let mut t = SurfaceTracer::new(&k, &s, &d).unwrap();
        let mut p = TracePoint::new();
        assert!(t
            .compute_point_values(&k, Vec2::ZERO, &mut p, None, None)
            .is_err());
        let mut uv = Vec2::ZERO;
        assert!(!t.does_point_lie_on_curve(&k, &mut uv, true).unwrap());
        assert!(!t.test_iso_curve(&k, SurfParamType::U, 0.0).unwrap());
        // (the cache builds: its continuities are surface::surface::p6)
        assert!(tracer_surface_cache::<()>(&k, &t).is_ok());
    }

    #[test]
    fn test_point_on_boundary_removes_start_points() {
        let s = plane();
        let d = Extent2d::from_bounds(0.0, 0.0, 10.0, 10.0);
        let k = Kernel::default();
        let mut t = SurfaceTracer::new(&k, &s, &d).unwrap();
        let mut p = TracePoint::new();
        p.curve_uv[0] = Vec2::new(10.0, 5.0);
        let a = t.new_point(p);
        t.add_start_point(a).unwrap();
        let mut q = p;
        assert!(t.test_point(&k, &mut q).unwrap());
        assert!(t.start_points.is_empty());
        q.curve_uv[0] = Vec2::new(5.0, 5.0);
        assert!(!t.test_point(&k, &mut q).unwrap());
        q.point_type = TracePointType::TangentPoint;
        assert!(t.test_point(&k, &mut q).unwrap());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
