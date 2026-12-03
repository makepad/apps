
    use super::*;

    /// A box with its first edge's curve taken away, the edge and its start vertex.
    fn box_with_curveless_edge() -> (Brep, EdgeId, VertexId) {
        let mut k = Kernel::default();
        let mut b = crate::primitive::api_primitives::create_box(&mut k, Vec3::ZERO, 1.0, 1.0, 1.0)
            .unwrap();
        let e = b.edges().ids().next().unwrap();
        let v = edge::start_vertex(&b, e).unwrap().unwrap();
        b.edge_mut(e).unwrap().curve = None;
        (b, e, v)
    }

    /// An edge without a curve has no tangent at its vertex: the caller's input,
    /// `EdgeWithoutCurve`, with the null-pointer status the bare status had.
    #[test]
    fn an_edge_without_a_curve_is_edge_without_curve() {
        let (b, e, v) = box_with_curveless_edge();
        let err = tangent_at_vertex(&Kernel::default(), &b, e, v).unwrap_err();
        assert_eq!(err.blend_failure(), Some(&BlendFailure::EdgeWithoutCurve));
        assert_eq!(err.kind(), crate::error::ErrorKind::InvalidInput);
        assert_eq!(
            crate::error::upstream_status(&err),
            Some(SM_ERR_NULL_POINTER)
        );
    }

    #[test]
    fn fmt_g_is_printf_g() {
        assert_eq!(fmt_g(1.0), "1");
        assert_eq!(fmt_g(1.5), "1.5");
        assert_eq!(fmt_g(2.25), "2.25");
        assert_eq!(fmt_g(0.1), "0.1");
        assert_eq!(fmt_g(123_456.0), "123456");
        assert_eq!(fmt_g(1_234_567.0), "1.23457e+06");
        assert_eq!(fmt_g(0.000_012_5), "1.25e-05");
        assert_eq!(fmt_g(0.333_333_333), "0.333333");
    }

    #[test]
    fn meridian_angle_is_atan2_in_the_frame() {
        let x = Vec3::new(1.0, 0.0, 0.0);
        let z = Vec3::new(0.0, 0.0, 1.0);
        assert!((meridian_angle_deg(Vec3::new(0.0, 5.0, 1.0), x, z) - 90.0).abs() < 1e-12);
        assert!((meridian_angle_deg(Vec3::new(-1.0, 0.0, 0.0), x, z) - 180.0).abs() < 1e-12);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
