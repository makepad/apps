
    use super::*;
    use crate::math::det;

    fn box_planes(size: [f64; 3]) -> Vec<Plane> {
        let axes = [
            Point3::new(1.0, 0.0, 0.0),
            Point3::new(0.0, 1.0, 0.0),
            Point3::new(0.0, 0.0, 1.0),
        ];
        let mut out = Vec::new();
        for (n, s) in axes.into_iter().zip(size) {
            out.push(Plane { n, d: s });
            out.push(Plane {
                n: n * -1.0,
                d: 0.0,
            });
        }
        out
    }

    /// Upright bars on uneven triangles: the capsule at the radius of the section's inscribed
    /// circle, `2 A / P`, over the height less the two half balls, a hair either side of it too.
    /// (The line through the two farthest points leaned by the tolerance there, a side passed
    /// for an end and cut the capsule short.)
    #[test]
    fn a_bar_with_an_uneven_section_is_a_capsule_over_its_whole_height() {
        let bars: [([[f64; 2]; 3], f64); 2] = [
            (
                [
                    [17.3, 17.682_271_132_81],
                    [-24.79, -3.54],
                    [4.576_481_369_662, -8.985],
                ],
                76.0,
            ),
            (
                [
                    [0.299, 12.181],
                    [-22.25, -4.925],
                    [11.171, -13.261_242_902_722],
                ],
                316.8,
            ),
        ];
        for (corners, height) in bars {
            let mut planes = vec![
                Plane {
                    n: Point3::new(0.0, 0.0, 1.0),
                    d: height,
                },
                Plane {
                    n: Point3::new(0.0, 0.0, -1.0),
                    d: 0.0,
                },
            ];
            let (mut twice_area, mut perimeter) = (0.0, 0.0);
            for i in 0..3 {
                let ([ax, ay], [bx, by]) = (corners[i], corners[(i + 1) % 3]);
                let length = det::hypot(bx - ax, by - ay);
                twice_area += ax * by - bx * ay;
                perimeter += length;
                let n = Point3::new((by - ay) / length, (ax - bx) / length, 0.0);
                planes.push(Plane {
                    n,
                    d: n.x * ax + n.y * ay,
                });
            }
            let limit = twice_area / perimeter;
            for off in [0.0, 1e-9, -1e-9, 1e-7, -1e-7, 1e-6, -1e-6] {
                match filled(&planes, limit + off, 1e-5) {
                    Some(Filled::Capsule { ends, radius }) => {
                        let axis = ends[1] - ends[0];
                        assert!((radius - limit).abs() < 1e-10, "{off}: {radius} {limit}");
                        assert!(
                            (axis.length() - (height - 2.0 * limit)).abs() < 1e-9,
                            "{off}: {ends:?}"
                        );
                        assert!(det::hypot(axis.x, axis.y) < 1e-9, "{off}: {ends:?}");
                    }
                    other => panic!("{height} high, {off} off its limit: {other:?}"),
                }
            }
        }
    }

    #[test]
    fn a_cube_at_half_its_side_is_a_ball_and_a_bar_a_capsule() {
        let tol = 1e-5;
        for r in [3.0, 3.0 * (1.0 + 1e-9), 3.0 * (1.0 - 1e-9)] {
            match filled(&box_planes([6.0, 6.0, 6.0]), r, tol) {
                Some(Filled::Ball { centre, radius }) => {
                    assert!((centre - Point3::new(3.0, 3.0, 3.0)).length() < 1e-8);
                    assert!((radius - 3.0).abs() < 1e-8, "{radius}");
                }
                other => panic!("cube at {r}: {other:?}"),
            }
            match filled(&box_planes([6.0, 6.0, 40.0]), r, tol) {
                Some(Filled::Capsule { ends, radius }) => {
                    let l = (ends[1] - ends[0]).length();
                    assert!((l - 34.0).abs() < 1e-8, "{ends:?}");
                    assert!((radius - 3.0).abs() < 1e-8, "{radius}");
                }
                other => panic!("bar at {r}: {other:?}"),
            }
        }
        // a plate's offset is a polygon (the sessions' full round), a block's a solid, and past
        // the limit there is none
        assert_eq!(filled(&box_planes([40.0, 30.0, 6.0]), 3.0, tol), None);
        assert_eq!(filled(&box_planes([40.0, 30.0, 20.0]), 3.0, tol), None);
        assert_eq!(filled(&box_planes([6.0, 6.0, 6.0]), 3.01, tol), None);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
