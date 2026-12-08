
    use super::*;

    /// A vertex of the plane `z = 0` at unit scale: its point is its UV point.
    fn v(x: f64, y: f64, r: f64) -> Vertex {
        Vertex {
            p: Point3::new(x, y, 0.0),
            uv: Point2::new(x, y),
            r: Point2::new(r, 0.0),
        }
    }

    /// The plane `z = 0` with unit axes and scale, its origin at `(x0, 0, 0)`.
    fn z_plane(x0: f64, dom: &Extent2d) -> Plane {
        Plane::new(
            Point3::new(x0, 0.0, 0.0),
            Vec3::X,
            Vec3::Y,
            crate::geom::vector2d::Vec2::new(1.0, 1.0),
            dom,
        )
    }

    /// #18903: the unit box with its corner `(0, 0)` cut off by `(d, 0)` and
    /// `(0, d)`, on a plane at `x = 1e12`, each cut known to `2e-2` along its side.
    /// The cuts merge (one point to their bounds, within `SM_EFF_ZERO m`). Keeping
    /// either moved the other's side to a chord (`(d, 0)` to `(0, 1)`); in every
    /// rotation of the ring they merge into the corner `(0, 0)` (exact, its plane
    /// point), and the ring is the box's four corners. The corner is `d` from the
    /// cut polygon, the in-plane bound `close_ring` returns for it.
    #[test]
    fn slab_ring_merges_cuts_on_two_sides_into_their_corner() {
        let d = det::powi(2f64, -10);
        let dom = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let plane = z_plane(1e12, &dom);
        let at = |x: f64, y: f64, rx: f64, ry: f64| {
            Vertex::on_plane(&plane, Point2::new(x, y), Point2::new(rx, ry))
        };
        let (cx, cy) = (at(d, 0.0, 2e-2, 0.0), at(0.0, d, 0.0, 2e-2));
        assert!(merges(&cx, &cy));
        let box_corners = [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)];
        let ring = [
            cx,
            at(1.0, 0.0, 0.0, 0.0),
            at(1.0, 1.0, 0.0, 0.0),
            at(0.0, 1.0, 0.0, 0.0),
            cy,
        ];
        for turn in 0..ring.len() {
            let mut rotated = ring.to_vec();
            rotated.rotate_left(turn);
            let (closed, off) = close_ring(&plane, &dom, rotated);
            assert_eq!(closed.len(), 4, "rotation {turn}");
            // the corner is `d` from either cut (the plane points `(1e12 + d, 0, 0)`
            // and `(1e12, d, 0)` are exact, `d` a multiple of the ulp of `1e12`), the
            // distance's and the sum's rounding counted
            let most = d * (1.0 + gamma(5)) * (1.0 + gamma(1));
            assert!(off >= d && off <= most, "rotation {turn}: off {off:e}");
            for &(x, y) in &box_corners {
                let c = closed.iter().find(|v| v.uv == Point2::new(x, y));
                let c = c.unwrap_or_else(|| panic!("rotation {turn}: no corner ({x}, {y})"));
                assert_eq!(c.r, Point2::new(0.0, 0.0), "rotation {turn}");
                assert_eq!(c.p, plane.evaluate_point_fast(c.uv), "rotation {turn}");
            }
        }
    }

    /// Review r2 of #18771, M1: `merges` is not transitive. With `A`, `B`, `C` in
    /// order (`m = 1000`, so the cap `SM_EFF_ZERO m` is `1e-9`), `A` and `B` are
    /// `4e-10` apart beyond their bounds (`0`, `3e-10`), `B` and `C` merge into the
    /// better known `C` (`1.5e-10`), and `A` and `C` (`1e-10` apart) merge too. A
    /// single pass left `A`, `C` neighbours, whose segment is no edge: the slab was
    /// open. Merged until no neighbours merge, every rotation of the ring closes to
    /// the triangle `A`, `D`, `E` with every side an edge.
    #[test]
    fn slab_ring_merges_non_transitive_chains_until_closed() {
        let a = v(1000.0, 0.0, 0.0);
        let b = v(1000.0 + 4e-10, 0.0, 3e-10);
        let c = v(1000.0 + 1e-10, 0.0, 1.5e-10);
        let (d, e) = (v(1000.0, 10.0, 0.0), v(990.0, 5.0, 0.0));
        assert!(!merges(&a, &b) && merges(&b, &c) && merges(&a, &c));
        // (a domain none of the vertices is on a side of)
        let dom = Extent2d::from_bounds(-1e7, -1e7, 1e7, 1e7);
        let plane = z_plane(0.0, &dom);
        let ring = [a, b, c, d, e];
        for turn in 0..ring.len() {
            let mut rotated = ring.to_vec();
            rotated.rotate_left(turn);
            let (closed, off) = close_ring(&plane, &dom, rotated);
            assert_eq!(closed.len(), 3, "rotation {turn}");
            // (no vertex is on a side of the domain: no corner, no in-plane offset)
            assert_eq!(off, 0.0, "rotation {turn}");
            assert!(closed.iter().any(|x| x.uv == a.uv), "rotation {turn}");
            for (&p, &q) in closed.iter().zip(closed.iter().cycle().skip(1)) {
                let edge = segment(p, q).unwrap();
                assert!(matches!(edge, Edge::Line(_)), "rotation {turn}: open");
            }
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
