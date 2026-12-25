
    use super::*;
    use crate::nurbs::b_spline_surface::BSplineSurface;
    use crate::nurbs::math::{CPoint, NOW};
    use crate::nurbs::srf_basic::Surface as Net;

    /// A bilinear (degree 1 × 1) patch through four corners: the first pair the row u = 0 (v
    /// running from the first corner to the second), the second pair the row u = 1.
    fn bilinear(c: [[f64; 3]; 4]) -> Surface {
        let p = |q: [f64; 3]| CPoint::new(q[0], q[1], q[2], NOW);
        let rows = vec![vec![p(c[0]), p(c[1])], vec![p(c[2]), p(c[3])]];
        let n = Net::new(
            rows,
            1,
            1,
            vec![0.0, 0.0, 1.0, 1.0],
            vec![0.0, 0.0, 1.0, 1.0],
        )
        .unwrap();
        Surface::from(BSplineSurface::from_gw_nurb(&n))
    }

    /// A wall on y = 0 (x −10…30.9, z −10…10) stands on the rim y = 0 of a floor (z = 0, x and
    /// y 0…100), its side x = 30.9 meeting that rim edge at (30.9, 0, 0): the edge lies on the
    /// wall for x 0…30.9 and runs on past it. The side counts (the edge lies on the wall on its
    /// side of the junction), and no other side meets the floor. The junction is not where the
    /// edge's 64 runs part it: the nearest of their ends, x = 31.25, is past it, so a run from a
    /// sample beside it would cross the junction either way.
    #[test]
    fn a_side_meets_a_rim_edge_lying_on_the_tool_up_to_where_it_crosses() {
        let mut k = Kernel::default();
        let floor = bilinear([
            [0.0, 0.0, 0.0],
            [0.0, 100.0, 0.0],
            [100.0, 0.0, 0.0],
            [100.0, 100.0, 0.0],
        ]);
        let wall = bilinear([
            [-10.0, 0.0, -10.0],
            [-10.0, 0.0, 10.0],
            [30.9, 0.0, -10.0],
            [30.9, 0.0, 10.0],
        ]);
        let (mut b, f) = sheet_on(&mut k, floor, 1e-6).unwrap();
        let sides = sides_meeting(
            &mut k,
            &wall,
            &mut Target {
                brep: &mut b,
                faces: &[f],
                solid: false,
            },
            1e-6,
        )
        .unwrap();
        assert_eq!(sides, vec![BoxSide::UMax]);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
