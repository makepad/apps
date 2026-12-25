
    use super::{at_wires, refine_column, warp_station, Plain, WARP_SPANS};
    use crate::math::{Point3, Vec3};

    /// The circle of radius 10 round the origin in the XY plane: four rational quadratic arcs
    /// with double knots, tangent where they meet only because the points there line up.
    fn circle() -> Plain {
        let h = std::f64::consts::FRAC_1_SQRT_2;
        let p = |x: f64, y: f64| Point3::new(x, y, 0.0);
        Plain {
            degree: 2,
            knots: vec![0.0, 0.0, 0.0, 1.0, 1.0, 2.0, 2.0, 3.0, 3.0, 4.0, 4.0, 4.0],
            points: vec![
                p(10.0, 0.0),
                p(10.0, 10.0),
                p(0.0, 10.0),
                p(-10.0, 10.0),
                p(-10.0, 0.0),
                p(-10.0, -10.0),
                p(0.0, -10.0),
                p(10.0, -10.0),
                p(10.0, 0.0),
            ],
            weights: Some(vec![1.0, h, 1.0, h, 1.0, h, 1.0, h, 1.0]),
        }
    }

    /// Four rails that no affine move fits (one pulls its point out, the others hold theirs)
    /// warp the circle onto them, and it stays tangent at its four joints (#12188: a crease
    /// there made the loft's offset leave a gap, and Shell refuse it).
    #[test]
    fn a_warped_circle_stays_tangent_where_its_arcs_meet() {
        let station = refine_column(&[circle()], WARP_SPANS).unwrap();
        let gs = [0.0, 0.25, 0.5, 0.75];
        let at = at_wires(&station, &gs).unwrap();
        let targets = [at[0], at[1] + Vec3::new(0.0, 3.0, 0.0), at[2], at[3]];
        let pairs: Vec<(Point3, Point3)> = at.iter().copied().zip(targets).collect();
        let warped = warp_station(&station, &gs, &pairs, Vec3::Z, 20.0, false).unwrap();
        for (got, want) in at_wires(&warped, &gs).unwrap().iter().zip(targets) {
            assert!(got.distance(want) < 1e-9, "{got:?} against {want:?}");
        }
        let c = &warped[0];
        let mut joints = 0;
        for (j, k) in c
            .knots
            .iter()
            .enumerate()
            .skip(c.degree + 1)
            .take(c.points.len() - c.degree - 1)
        {
            if c.knots.iter().filter(|x| *x == k).count() != c.degree || c.knots[j - 1] == *k {
                continue;
            }
            let (l, m, r) = (c.points[j - 2], c.points[j - 1], c.points[j]);
            let (u, v) = (m - l, r - m);
            let sine = u.cross(v).length() / (u.length() * v.length());
            assert!(
                sine < 1e-9 && u.dot(v) > 0.0,
                "joint at knot {k}: sine {sine}"
            );
            joints += 1;
        }
        assert_eq!(
            joints, 3,
            "the joints inside the curve (its start and end are one point)"
        );
        let (n, first, second, last) = (
            c.points.len(),
            c.points[0],
            c.points[1],
            c.points[c.points.len() - 2],
        );
        let sine = (first - last).cross(second - first).length()
            / ((first - last).length() * (second - first).length());
        assert!(
            sine < 1e-9 && n > 3,
            "the joint where the circle closes: sine {sine}"
        );
    }

    /// A station whose guided points are already on their rails stays where it is, whichever way
    /// the station's normal leans: here the circle in the XY plane with a normal 30° off Z, as a
    /// loft's direction leans at a section drawn in a 3D sketch. Moving every rail's point by one
    /// step moves the whole station by that step.
    #[test]
    fn a_station_on_its_rails_stays_there_whichever_way_its_normal_leans() {
        let station = refine_column(&[circle()], WARP_SPANS).unwrap();
        let gs = [0.0, 0.2, 0.5, 0.7];
        let at = at_wires(&station, &gs).unwrap();
        let normal = Vec3::new(0.0, 0.5, 0.75f64.sqrt());
        for step in [Vec3::ZERO, Vec3::new(1.0, -2.0, 3.0)] {
            let pairs: Vec<(Point3, Point3)> = at.iter().map(|p| (*p, *p + step)).collect();
            let warped = warp_station(&station, &gs, &pairs, normal, 20.0, false).unwrap();
            for (got, from) in warped[0].points.iter().zip(&station[0].points) {
                assert!(got.distance(*from + step) < 1e-12, "{got:?} from {from:?}");
            }
        }
    }

    /// The straight line from (0, 0, 0) to (10, 0, 0) with `weights` (`None` a polynomial line).
    fn line(weights: Option<Vec<f64>>) -> Plain {
        Plain {
            degree: 1,
            knots: vec![0.0, 0.0, 1.0, 1.0],
            points: vec![Point3::new(0.0, 0.0, 0.0), Point3::new(10.0, 0.0, 0.0)],
            weights,
        }
    }

    /// A straight leader raises the column, and a follower line whose weights are 1 + 1e-10
    /// (within the pairing's tolerance, not within 1e-12) is raised with it: the column refines
    /// to curves of the same degree, control count and knots, so they still pair.
    #[test]
    fn a_follower_line_within_the_pairing_tolerance_is_raised_with_its_leader() {
        let column = [line(None), line(Some(vec![1.0 + 1e-10, 1.0 + 1e-10]))];
        let refined = refine_column(&column, 8).unwrap();
        let (a, b) = (&refined[0], &refined[1]);
        assert_eq!(a.degree, b.degree);
        assert_eq!(a.points.len(), b.points.len());
        assert_eq!(a.knots.len(), b.knots.len());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
