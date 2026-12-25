
    use super::*;

    /// The plane x = 0, and a strip 2 wide that leans 45 degrees between two such planes, moved
    /// down its normal: its top corner slides up the plane from z 2 to z 3 and no more of it comes
    /// there. Reaching over the plane, ending on it along an edge, or with nothing to tell from,
    /// it may pass.
    #[test]
    fn a_corner_that_slides_along_a_plane_does_not_pass_it() {
        let plane = Plane {
            origin: Vec3::ZERO,
            x: Vec3::Y,
            y: Vec3::Z,
        };
        let v = Vec3::new;
        let from = [
            v(0.0, 0.0, 2.0),
            v(9.0, 0.0, 2.0),
            v(7.0, 2.0, 0.0),
            v(2.0, 2.0, 0.0),
        ];
        let to = [
            v(0.0, 0.0, 3.0),
            v(9.0, 0.0, 3.0),
            v(6.0, 3.0, 0.0),
            v(3.0, 3.0, 0.0),
        ];
        let tol = 1e-6;
        assert!(!swept_through(&plane, &from, &to, tol));
        assert!(!swept_through(&plane.flipped(false), &from, &to, tol));
        // the corner counted once for each edge that ends there
        let twice: Vec<Vec3> = to.iter().chain(&to).copied().collect();
        assert!(!swept_through(&plane, &from, &twice, tol));
        // clear of the plane
        assert!(!swept_through(&plane.offset(-1.0), &from, &to, tol));
        // the plane x = 1 cuts it
        assert!(swept_through(&plane.offset(1.0), &from, &to, tol));
        // an edge of it, or all of it, ends on the plane
        let edge = [v(0.0, 0.0, 3.0), v(0.0, 3.0, 0.0), v(6.0, 3.0, 0.0)];
        assert!(swept_through(&plane, &from, &edge, tol));
        assert!(swept_through(
            &plane,
            &from,
            &[v(0.0, 1.0, 1.0), v(0.0, 2.0, 1.0), v(0.0, 1.0, 5.0)],
            tol
        ));
        assert!(swept_through(&plane, &[], &to, tol) && swept_through(&plane, &from, &[], tol));
        assert!(swept_through(&plane, &from, &[v(f64::NAN, 0.0, 0.0)], tol));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
