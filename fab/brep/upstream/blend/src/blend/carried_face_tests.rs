
    use super::*;
    use crate::curve::curve::Curve;
    use crate::primitive::api_curves::create_line_segment;
    use crate::query::api_queries::edge_closest_point;
    use crate::sweep::api_brep::create_taper_extrude;

    /// The prism of the polygon `pts` (in xy, counter-clockwise) from z = 0 to `h`.
    fn prism(k: &mut Kernel, pts: &[(f64, f64)], h: f64) -> Brep {
        let n = pts.len();
        let curves: Vec<Curve> = (0..n)
            .map(|i| {
                let (a, b) = (pts[i], pts[(i + 1) % n]);
                Curve::from(
                    create_line_segment(Vec3::new(a.0, a.1, 0.0), Vec3::new(b.0, b.1, 0.0))
                        .unwrap(),
                )
            })
            .collect();
        let refs: Vec<Option<&Curve>> = curves.iter().map(Some).collect();
        create_taper_extrude(k, &refs, h, 0.0, 3, false).unwrap()
    }

    /// The edge of `b` through `p`.
    fn edge_at(k: &Kernel, b: &Brep, p: Point3) -> EdgeId {
        b.edge_list()
            .iter()
            .copied()
            .find(|&e| edge_closest_point(k, b, e, p).unwrap().closest.distance < 1e-9)
            .unwrap()
    }

    /// An L of legs 40 and width 20, 10 high: its inner upright edge at (20, 20) is concave,
    /// between the planes y = 20 (facing +y) and x = 20 (facing +x), and ends on the flat top
    /// and bottom. Both faces can be carried on: the slab's frame starts at the edge's start,
    /// runs the edge's 10 along it, and `along` × `across` is the face's outward normal. The
    /// body's diagonal is √(40² + 40² + 10²) = √3300, so a radius 6 reaches 4 (√3300 + 6).
    #[test]
    fn an_inner_edge_of_an_l_carries_both_its_faces_on() {
        let mut k = Kernel::default();
        let l = [
            (0.0, 0.0),
            (40.0, 0.0),
            (40.0, 20.0),
            (20.0, 20.0),
            (20.0, 40.0),
            (0.0, 40.0),
        ];
        let mut b = prism(&mut k, &l, 10.0);
        let e = edge_at(&k, &b, Point3::new(20.0, 20.0, 5.0));
        let found = carried_faces(&k, &mut b, e, 6.0).unwrap();
        assert_eq!(found.len(), 2);
        let reach = 4.0 * (3300.0_f64.sqrt() + 6.0);
        let mut normals = Vec::new();
        for c in &found {
            assert!((c.along.length() - 1.0).abs() < 1e-12 && c.along.z.abs() > 1.0 - 1e-12);
            assert!((c.origin - Point3::new(20.0, 20.0, c.origin.z)).length() < 1e-9);
            assert!(c.across.dot(c.along).abs() < 1e-12);
            // the box the kernel measures may be padded: no less than the exact reach, and close
            assert!(
                c.reach >= reach - 1e-9 && c.reach < reach * 1.01,
                "{} vs {reach}",
                c.reach
            );
            assert_eq!(
                c.outline,
                [
                    [0.0, -c.reach],
                    [10.0, -c.reach],
                    [10.0, c.reach],
                    [0.0, c.reach]
                ]
            );
            assert_eq!(c.depth, [-c.reach, 0.0]);
            // the material in the face's plane stands toward the other face's inside: in
            // y = 20 at x < 20, in x = 20 at y < 20
            let n = c.along.cross(c.across);
            let toward = c.across * c.other_side;
            assert!(
                (toward - Vec3::new(-n.y, -n.x, 0.0)).length() < 1e-9,
                "{toward:?} for {n:?}"
            );
            normals.push(n);
        }
        let is = |n: Vec3, x: f64, y: f64| (n - Vec3::new(x, y, 0.0)).length() < 1e-9;
        assert!(
            normals.iter().any(|&n| is(n, 1.0, 0.0)) && normals.iter().any(|&n| is(n, 0.0, 1.0)),
            "{normals:?}"
        );
    }

    /// The slab's outline between square ends is the rectangle of the edge's length and the
    /// reach to either side. Between ends that lean alike (0.5 along for each unit across)
    /// it is a parallelogram as wide. Where only the end leans, by 0.25, the traces close on
    /// the side across is negative and cross 10 / 0.25 = 40 from the edge's line: a blend
    /// that touches the face 6 from the edge has its slab reach (6 + 40) / 2 = 23 there,
    /// where the end's trace has come back 0.25 x 23 = 5.75, and the full reach on the other
    /// side. Leaning the other way the short side is the other one. A blend that touches the
    /// face as far off as the traces cross, or further, has no slab. An argument that is not
    /// finite is refused, not carried into the outline.
    #[test]
    fn the_slabs_outline_follows_its_ends_traces() {
        let reach = 500.0;
        assert_eq!(
            slab_outline(10.0, 0.0, 0.0, 6.0, reach).unwrap(),
            Some([[0.0, -reach], [10.0, -reach], [10.0, reach], [0.0, reach]])
        );
        assert_eq!(
            slab_outline(10.0, 0.5, 0.5, 6.0, reach).unwrap(),
            Some([
                [-250.0, -reach],
                [-240.0, -reach],
                [260.0, reach],
                [250.0, reach]
            ])
        );
        assert_eq!(
            slab_outline(10.0, 0.0, 0.25, 6.0, reach).unwrap(),
            Some([[0.0, -23.0], [4.25, -23.0], [135.0, reach], [0.0, reach]])
        );
        assert_eq!(
            slab_outline(10.0, 0.0, -0.25, 6.0, reach).unwrap(),
            Some([[0.0, -reach], [135.0, -reach], [4.25, 23.0], [0.0, 23.0]])
        );
        // the start leaning toward the end closes the same side as the end leaning back
        assert_eq!(
            slab_outline(10.0, 0.25, 0.0, 6.0, reach).unwrap(),
            Some([[-125.0, -reach], [10.0, -reach], [10.0, 23.0], [5.75, 23.0]])
        );
        // a reach short of the half-way point is the reach
        assert_eq!(
            slab_outline(10.0, 0.0, 0.25, 6.0, 20.0).unwrap(),
            Some([[0.0, -20.0], [5.0, -20.0], [15.0, 20.0], [0.0, 20.0]])
        );
        assert!(slab_outline(10.0, 0.0, 0.25, 39.0, reach)
            .unwrap()
            .is_some());
        assert_eq!(slab_outline(10.0, 0.0, 0.25, 40.0, reach).unwrap(), None);
        assert_eq!(slab_outline(10.0, 0.0, -0.25, 41.0, reach).unwrap(), None);
        for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            for at in 0..5 {
                let mut args = [10.0, 0.0, 0.25, 6.0, reach];
                args[at] = bad;
                let [length, start, end, need, reach] = args;
                assert!(
                    matches!(
                        slab_outline(length, start, end, need, reach),
                        Err(SolidError::InvalidInput { .. })
                    ),
                    "{args:?}"
                );
            }
        }
    }

    /// Past the edge's line, on the other face's side of it, the region lies between the
    /// slab's two ends out to the room asked for: a rectangle between square ends, on the
    /// side the other face is. Where the end leans by 0.25 its far corner follows the trace
    /// (10 + 0.25 x 8 = 12 at 8 across, 10 - 0.25 x 8 = 8 on the other side), and the region
    /// stops where the slab does (23 from the line on the side its traces close on). A room
    /// that is not finite and positive is refused.
    #[test]
    fn the_region_past_the_edge_lies_between_the_slabs_ends() {
        let reach = 500.0;
        let square = slab_outline(10.0, 0.0, 0.0, 6.0, reach).unwrap().unwrap();
        assert_eq!(
            past_edge_outline(10.0, [0.0, 0.0], &square, 1.0, 8.0).unwrap(),
            [[0.0, 0.0], [10.0, 0.0], [10.0, 8.0], [0.0, 8.0]]
        );
        assert_eq!(
            past_edge_outline(10.0, [0.0, 0.0], &square, -1.0, 8.0).unwrap(),
            [[0.0, -8.0], [10.0, -8.0], [10.0, 0.0], [0.0, 0.0]]
        );
        let leaning = slab_outline(10.0, 0.0, 0.25, 6.0, reach).unwrap().unwrap();
        assert_eq!(
            past_edge_outline(10.0, [0.0, 0.25], &leaning, 1.0, 8.0).unwrap(),
            [[0.0, 0.0], [10.0, 0.0], [12.0, 8.0], [0.0, 8.0]]
        );
        assert_eq!(
            past_edge_outline(10.0, [0.0, 0.25], &leaning, -1.0, 8.0).unwrap(),
            [[0.0, -8.0], [8.0, -8.0], [10.0, 0.0], [0.0, 0.0]]
        );
        assert_eq!(
            past_edge_outline(10.0, [0.0, 0.25], &leaning, -1.0, 30.0).unwrap(),
            [[0.0, -23.0], [4.25, -23.0], [10.0, 0.0], [0.0, 0.0]]
        );
        for room in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            assert!(
                matches!(
                    past_edge_outline(10.0, [0.0, 0.25], &leaning, 1.0, room),
                    Err(SolidError::InvalidInput { .. })
                ),
                "{room}"
            );
        }
        assert!(matches!(
            past_edge_outline(f64::NAN, [0.0, 0.25], &leaning, 1.0, 8.0),
            Err(SolidError::InvalidInput { .. })
        ));
    }

    /// A convex edge of the same L has nothing to carry on, and neither has a concave edge
    /// of an L with tapered sides (the edge leans, so its flat top and bottom are not square
    /// to it). A radius that is not finite and positive is refused.
    #[test]
    fn convex_edges_and_unsquare_ends_carry_nothing() {
        let mut k = Kernel::default();
        let l = [
            (0.0, 0.0),
            (40.0, 0.0),
            (40.0, 20.0),
            (20.0, 20.0),
            (20.0, 40.0),
            (0.0, 40.0),
        ];
        let mut b = prism(&mut k, &l, 10.0);
        let convex = edge_at(&k, &b, Point3::new(40.0, 0.0, 5.0));
        assert!(carried_faces(&k, &mut b, convex, 6.0).unwrap().is_empty());
        let rim = edge_at(&k, &b, Point3::new(30.0, 20.0, 10.0));
        assert!(carried_faces(&k, &mut b, rim, 6.0).unwrap().is_empty());
        let inner = edge_at(&k, &b, Point3::new(20.0, 20.0, 5.0));
        assert!(carried_faces(&k, &mut b, inner, 0.0).is_err());
        assert!(carried_faces(&k, &mut b, inner, f64::NAN).is_err());
        // tapered sides: the inner edge leans, so the top and bottom are not square to it
        let curves: Vec<Curve> = (0..l.len())
            .map(|i| {
                let (a, z) = (l[i], l[(i + 1) % l.len()]);
                Curve::from(
                    create_line_segment(Vec3::new(a.0, a.1, 0.0), Vec3::new(z.0, z.1, 0.0))
                        .unwrap(),
                )
            })
            .collect();
        let refs: Vec<Option<&Curve>> = curves.iter().map(Some).collect();
        let mut tapered = create_taper_extrude(&mut k, &refs, 10.0, 0.1, 3, false).unwrap();
        let edges = tapered.edge_list().to_vec();
        let mut leaning = Vec::new();
        for e in edges {
            if is_concave_edge(&k, &mut tapered, e).unwrap_or(false) {
                leaning.push(e);
            }
        }
        assert!(!leaning.is_empty());
        for e in leaning {
            assert!(carried_faces(&k, &mut tapered, e, 6.0).unwrap().is_empty());
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
