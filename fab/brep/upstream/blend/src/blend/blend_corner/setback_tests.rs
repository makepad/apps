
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

    /// An edge without a curve has no direction away from its vertex: the body's edge
    /// without a curve, named, with the null-pointer status the bare status had.
    #[test]
    fn an_edge_without_a_curve_is_named() {
        let (b, e, v) = box_with_curveless_edge();
        let err = away_from(&Kernel::default(), &b, e, v).unwrap_err();
        assert_eq!(err.blend_failure(), Some(&BlendFailure::EdgeWithoutCurve));
        assert_eq!(err.entity(), Some(EntityRef::Edge(e)));
        assert_eq!(err.operation(), OP_CLASSIFY);
        assert_eq!(
            crate::error::upstream_status(&err),
            Some(crate::error::SM_ERR_NULL_POINTER)
        );
    }
    use crate::blend::blend_setback::FaceKind;

    /// The rail of a ball of radius `r` rolling between `face` and the plane through `q` with
    /// unit normal `m` (its centre `c` at `r` from both, `sign` as in [`rail_direction`]),
    /// stepped `h` along the centre's curve (Newton on the two offsets, in the plane of their
    /// normals): the rail's point there.
    fn rail_point(face: &Face, c: Point3, m: Vec3, q: Point3, r: f64, sign: f64, h: f64) -> Point3 {
        let (_, n) = face.distance(c);
        let mut x = c + n.cross(m).unitize().unwrap() * h;
        for _ in 0..50 {
            let (df, nf) = face.distance(x);
            let dg = (x - q).dot(m);
            let (f1, f2) = (df + sign * r, dg + sign * r);
            // x += a nf + b m with nf . (a nf + b m) = -f1, m . (a nf + b m) = -f2
            let c12 = nf.dot(m);
            let det = 1.0 - c12 * c12;
            let a = (-f1 + c12 * f2) / det;
            let b = (-f2 + c12 * f1) / det;
            x += nf * a + m * b;
        }
        let (_, n) = face.distance(x);
        x + n * (sign * r)
    }

    /// `rail_direction` against the rail's direction by central differences, where the round
    /// runs obliquely to the face's principal directions (the other face a tilted plane), so
    /// that `normal_turn` turns it: a convex cylinder, a cone, a sphere, and a concave corner
    /// beside a bore (`sign` -1, the material outside the cylinder).
    #[test]
    fn a_rails_direction_in_closed_form_is_its_derivative() {
        let r = 1.5;
        let tilt = Vec3::new(0.3, 0.6, 0.74).unitize().unwrap();
        let quadric = |kind, slope: f64, side: f64| Face {
            point: Point3::ZERO,
            normal: Vec3::X,
            kind,
            axis: Vec3::Z,
            radius: 10.0,
            slope,
            side,
        };
        for (name, face, sign) in [
            ("cylinder", quadric(FaceKind::Cylinder, 0.0, 1.0), 1.0),
            ("cone", quadric(FaceKind::Cone, -0.4, 1.0), 1.0),
            ("sphere", quadric(FaceKind::Sphere, 0.0, 1.0), 1.0),
            ("bore", quadric(FaceKind::Cylinder, 0.0, -1.0), -1.0),
        ] {
            // a point of the face off its axis, its ball's centre, and the plane the ball
            // touches with normal `tilt`
            let p0 = Point3::new(6.0, 7.0, 2.0);
            let (d, n) = face.distance(p0);
            let p = p0 - n * d;
            let (_, n) = face.distance(p);
            let c = p - n * (sign * r);
            let q = c + tilt * (sign * r);
            let ours = rail_direction(&face, p, &Face::plane(q, tilt), q, r, sign).unwrap();
            let h = 1e-5;
            let fd = rail_point(&face, c, tilt, q, r, sign, h)
                - rail_point(&face, c, tilt, q, r, sign, -h);
            let fd = fd.unitize().unwrap();
            let turned = ours.cross(fd).length();
            // the centre's own direction differs from the rail's wherever the face is curved
            // across it: the test would not see a turn left out
            let centre_off = n.cross(tilt).unitize().unwrap().cross(fd).length();
            assert!(
                turned <= 1e-8,
                "{name}: closed form off the derivative by {turned}"
            );
            if face.kind != FaceKind::Sphere {
                assert!(
                    centre_off > 1e-3,
                    "{name}: the turn is not exercised ({centre_off})"
                );
            }
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
