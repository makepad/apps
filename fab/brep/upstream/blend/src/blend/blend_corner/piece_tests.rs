
    use super::*;

    /// The unit square's boundary as four sides in the plane z = 0 (its own parameter plane).
    fn square(plane: FacePlane, from: [f64; 2], size: f64) -> CornerPiece {
        let corners = [
            [from[0], from[1]],
            [from[0] + size, from[1]],
            [from[0] + size, from[1] + size],
            [from[0], from[1] + size],
        ];
        let mut piece = CornerPiece::new(plane);
        for i in 0..4 {
            let (a, b) = (corners[i], corners[(i + 1) % 4]);
            assert!(piece.push(
                vec![[a[0], a[1], 0.0, 1.0], [b[0], b[1], 0.0, 1.0]],
                0.0,
                false
            ));
        }
        piece
    }

    fn plane() -> FacePlane {
        let face = Face::plane(Vec3::ZERO, Vec3::new(0.0, 0.0, 1.0));
        FacePlane::new(&face, Vec3::ZERO, Vec3::new(1.0, 0.0, 0.0)).unwrap()
    }

    /// A small circle's quarter arcs about `(cx, cy)` as another edge.
    fn circle(cx: f64, cy: f64, r: f64) -> OtherEdge {
        let w = 0.5f64.sqrt();
        let mut pieces = Vec::new();
        for q in 0..4 {
            let a = f64::from(q) * 0.5 * std::f64::consts::PI;
            let (c0, s0) = (det::cos(a), det::sin(a));
            let (c1, s1) = (
                det::cos(a + 0.5 * std::f64::consts::PI),
                det::sin(a + 0.5 * std::f64::consts::PI),
            );
            pieces.push(vec![
                [cx + r * c0, cy + r * s0, 0.0, 1.0],
                [(cx + r * (c0 + c1)) * w, (cy + r * (s0 + s1)) * w, 0.0, w],
                [cx + r * c1, cy + r * s1, 0.0, 1.0],
            ]);
        }
        OtherEdge {
            pieces,
            gap: 1e-7,
            points: vec![Vec3::new(cx + r, cy, 0.0)],
        }
    }

    #[test]
    fn a_loop_inside_is_blocked_outside_clear_and_across_undecided() {
        let k = Kernel::default();
        let piece = square(plane(), [0.0, 0.0], 1.0);
        assert_eq!(
            piece.decide(&k, &[circle(0.5, 0.5, 0.1)]).unwrap(),
            Decision::Blocked
        );
        assert_eq!(
            piece.decide(&k, &[circle(1.5, 0.5, 0.1)]).unwrap(),
            Decision::Clear
        );
        // just inside and just outside, by a hundredth of the radius
        assert_eq!(
            piece.decide(&k, &[circle(0.5, 0.899, 0.1)]).unwrap(),
            Decision::Blocked
        );
        assert_eq!(
            piece.decide(&k, &[circle(0.5, 1.101, 0.1)]).unwrap(),
            Decision::Clear
        );
        // across the boundary: not clear of it
        assert_eq!(
            piece.decide(&k, &[circle(0.5, 1.0, 0.1)]).unwrap(),
            Decision::Undecided
        );
        // within the gap of it, outside: not shown clear
        let mut near = circle(0.5, 1.1 + 5e-8, 0.1);
        near.gap = 1e-7;
        assert_eq!(piece.decide(&k, &[near]).unwrap(), Decision::Undecided);
    }

    #[test]
    fn a_reversed_boundary_still_holds_its_loop_and_a_nan_side_is_not_taken() {
        let k = Kernel::default();
        let mut piece = square(plane(), [0.0, 0.0], 1.0);
        piece.sides.reverse();
        for s in &mut piece.sides {
            s.space.reverse();
            s.plane.reverse();
        }
        assert_eq!(
            piece.decide(&k, &[circle(0.5, 0.5, 0.1)]).unwrap(),
            Decision::Blocked
        );
        let mut bad = CornerPiece::new(plane());
        assert!(!bad.push(
            vec![[0.0, 0.0, 0.0, 1.0], [f64::NAN, 0.0, 0.0, 1.0]],
            0.0,
            false
        ));
        assert_eq!(
            bad.decide(&k, &[circle(0.5, 0.5, 0.1)]).unwrap(),
            Decision::Undecided
        );
    }

    /// A blended edge with a large tolerance (1e-4) can end its restricted curve off the
    /// next side's start; an edge of a small tolerance (1e-7) crossing through that gap
    /// clears every side but the closing piece, and lies partly inside: not decided.
    #[test]
    fn an_edge_through_a_gap_between_sides_is_undecided() {
        let k = Kernel::default();
        let mut piece = CornerPiece::new(plane());
        let corners = [[0.0, 0.0], [1.0, 0.0], [1.0, 1e-4], [1.0, 1.0], [0.0, 1.0]];
        // the sides run (0,0)-(1,0), then (1,1e-4)-(1,1) (the gap at (1,0) left open), ...
        for (a, b) in [(0, 1), (2, 3), (3, 4), (4, 0)] {
            let (p, q) = (corners[a], corners[b]);
            assert!(piece.push(
                vec![[p[0], p[1], 0.0, 1.0], [q[0], q[1], 0.0, 1.0]],
                0.0,
                false
            ));
        }
        let through = OtherEdge {
            pieces: vec![vec![[0.99, 5e-5, 0.0, 1.0], [1.01, 5e-5, 0.0, 1.0]]],
            gap: 1e-7,
            points: vec![Vec3::new(0.99, 5e-5, 0.0)],
        };
        assert_eq!(piece.decide(&k, &[through]).unwrap(), Decision::Undecided);
        // well inside, clear of the gap: still blocked
        let inside = OtherEdge {
            pieces: vec![vec![[0.4, 0.5, 0.0, 1.0], [0.6, 0.5, 0.0, 1.0]]],
            gap: 1e-7,
            points: vec![Vec3::new(0.4, 0.5, 0.0)],
        };
        assert_eq!(piece.decide(&k, &[inside]).unwrap(), Decision::Blocked);
    }

    #[test]
    fn restricting_a_span_keeps_its_points_between_the_parameters() {
        // a quadratic on [2, 4]: x = t on the knot parameter
        let spans = vec![(
            [2.0, 4.0],
            vec![
                [2.0, 0.0, 0.0, 1.0],
                [3.0, 1.0, 0.0, 1.0],
                [4.0, 0.0, 0.0, 1.0],
            ],
        )];
        let parts = restrict(&spans, 3.5, 2.5);
        assert_eq!(parts.len(), 1);
        let p = &parts[0].0;
        assert!((p[0][0] / p[0][3] - 3.5).abs() < 1e-15);
        assert!((p[2][0] / p[2][3] - 2.5).abs() < 1e-15);
        assert!(restrict(&spans, 4.5, 5.0).is_empty());
    }

    #[test]
    fn a_section_of_a_cylinder_is_on_it() {
        let cyl = Face {
            kind: FaceKind::Cylinder,
            axis: Vec3::new(0.0, 0.0, 1.0),
            radius: 10.0,
            side: 1.0,
            ..Face::default()
        };
        // a plane tilted to the axis through two points of the cylinder
        let e = Vec3::new(10.0, 0.0, 0.0);
        let t = 0.4f64;
        let n = Vec3::new(0.3, -0.2, 1.0).unitize().unwrap();
        // the point of the section at angle t: solve n . (x - e) = 0 for its height
        let x = Vec3::new(10.0 * det::cos(t), 10.0 * det::sin(t), 0.0);
        let s = Vec3::new(x.x, x.y, -(n.x * (x.x - e.x) + n.y * (x.y - e.y)) / n.z);
        let (net, _) = section_trace(&cyl, n, e, s, 1e-6).unwrap();
        assert_eq!(net.len(), 3);
        for i in 0..=16 {
            let u = f64::from(i) / 16.0;
            let b = [(1.0 - u) * (1.0 - u), 2.0 * u * (1.0 - u), u * u];
            let mut h = [0.0; 4];
            for (c, &bi) in net.iter().zip(&b) {
                for (hc, cc) in h.iter_mut().zip(c) {
                    *hc += bi * cc;
                }
            }
            let p = Vec3::new(h[0] / h[3], h[1] / h[3], h[2] / h[3]);
            assert!((det::hypot(p.x, p.y) - 10.0).abs() < 1e-12, "{i}");
            assert!((p - e).dot(n).abs() < 1e-12, "{i}");
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
