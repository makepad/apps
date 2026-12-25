
    #![allow(clippy::disallowed_methods)]

    use super::*;
    use crate::math::Vec3;
    use crate::nurbs::math::CPoint;

    const BEZ1: [f64; 4] = [0.0, 0.0, 1.0, 1.0];

    /// A flat sheet whose parameter runs out along x, back over itself and on again (the cubic with control
    /// points at x = 0, 3, -2, 1), swept along y: its normal is turned over where it runs back, at any
    /// size. The same with its points in order is not.
    #[test]
    fn a_sheet_that_runs_back_over_itself_is_turned_over() {
        for k in [1.0, 100.0] {
            for (xs, over) in [([0.0, 3.0, -2.0, 1.0], true), ([0.0, 0.2, 0.7, 1.0], false)] {
                let net = xs
                    .iter()
                    .map(|x| {
                        [0.0, 1.0]
                            .map(|y| CPoint::from_point(Vec3::new(x * k, y * k, 0.0)))
                            .to_vec()
                    })
                    .collect();
                let knots = vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0];
                let s = Surface::new(net, 3, 1, knots, BEZ1.to_vec()).unwrap();
                let found = turned_over(&s, [[0.0, 1.0], [0.0, 1.0]], [17, 3]).unwrap();
                assert_eq!(found.is_some(), over, "size {k}, {xs:?}: {found:?}");
            }
        }
    }

    /// A strip of two quadratic spans across, tangent at the knot u = 1/2: control heights 0, 0, 0, 1, so
    /// the first span is flat (its three control points are) and the second is not, its second
    /// derivative at the knot included. Read over the flat span alone the strip has no bend, its last
    /// stations on the knot read from the span that ends there; over the curved one it has.
    #[test]
    fn a_part_that_ends_on_a_knot_is_read_from_inside_it() {
        let net = [[0.0, 0.0], [0.25, 0.0], [0.75, 0.0], [1.0, 1.0]]
            .iter()
            .map(|&[x, z]| {
                [0.0, 1.0]
                    .map(|y| CPoint::from_point(Vec3::new(x, y, z)))
                    .to_vec()
            })
            .collect();
        let knots = vec![0.0, 0.0, 0.0, 0.5, 1.0, 1.0, 1.0];
        let s = Surface::new(net, 2, 1, knots, BEZ1.to_vec()).unwrap();
        let over = |u: [f64; 2]| least_radius(&s, [u, [0.0, 1.0]], [5, 3]).unwrap();
        assert_eq!(over([0.0, 0.5]), None, "the flat span");
        assert!(over([0.5, 1.0]).is_some_and(|r| r > 0.0), "the curved span");
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
