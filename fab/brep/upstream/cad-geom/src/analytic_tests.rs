
    use super::*;

    /// At (3, 4, 0) from a cylinder of radius 2 about z: 5 - 2, along (0.6, 0.8, 0). At (6, 0, 8)
    /// from a sphere of radius 5: 10 - 5, along (0.6, 0, 0.8). At (6, 0, 0) from a torus of radii 4
    /// and 1: 6 - 4 - 1, along x. At (5, 0, 0) from a cone about z with tan(half) = 3/4: 5 cos =
    /// 4, along (cos, 0, -sin).
    #[test]
    fn distances_and_normals_of_the_analytic_surfaces() {
        let z = [0.0, 0.0, 1.0];
        let o = [0.0; 3];
        let cases = [
            (
                Analytic::Cylinder {
                    axis: z,
                    point: o,
                    radius: 2.0,
                },
                [3.0, 4.0, 0.0],
                3.0,
                [0.6, 0.8, 0.0],
            ),
            (
                Analytic::Sphere {
                    center: o,
                    radius: 5.0,
                },
                [6.0, 0.0, 8.0],
                5.0,
                [0.6, 0.0, 0.8],
            ),
            (
                Analytic::Torus {
                    axis: z,
                    center: o,
                    major: 4.0,
                    minor: 1.0,
                },
                [6.0, 0.0, 0.0],
                1.0,
                [1.0, 0.0, 0.0],
            ),
            (
                Analytic::Cone {
                    axis: z,
                    apex: o,
                    half_angle: det::atan2(3.0, 4.0),
                },
                [5.0, 0.0, 0.0],
                4.0,
                [0.8, 0.0, -0.6],
            ),
        ];
        for (s, q, off, normal) in cases {
            assert!((s.signed_distance(q) - off).abs() < 1e-12, "{s:?}");
            let n = s.unit_normal(q);
            assert!(norm(sub(n, normal)) < 1e-12, "{s:?}: {n:?}");
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
