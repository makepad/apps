
    use super::*;
    use crate::kernel::Kernel;

    const R: f64 = 8000.0;
    const BORE: f64 = 5000.0;

    /// #32233's round (rail at x = 52000 on z = 0, axis at z = 8000) and hole, whose rim
    /// reaches `g` past the rail, its seam towards `seam` from its axis.
    fn creases_of(g: f64, seam: Vec3, tol: f64) -> Option<Vec<Curve>> {
        creases_moved(g, seam, tol, Vec3::new(0.0, 0.0, 0.0))
    }

    /// [`creases_of`] with the whole pair moved by `by`.
    fn creases_moved(g: f64, seam: Vec3, tol: f64, by: Vec3) -> Option<Vec<Curve>> {
        let round = Implicit::Cone {
            origin: Vec3::new(52000.0, 0.0, R) + by,
            axis: Vec3::new(0.0, 1.0, 0.0),
            radius: R,
            tan_angle: 0.0,
        };
        let bore = Point3::new(47000.0 + g, 12500.0, 0.0) + by;
        let wall = ContinuedWall::Cone {
            origin: bore,
            axis: Vec3::new(0.0, 0.0, 1.0),
            radius: BORE,
            tan_angle: 0.0,
            material_inside: false,
        };
        // inside its two rails and its two end arcs
        let edges = [
            Point3::new(52000.0, 12500.0, 0.0),
            Point3::new(60000.0, 12500.0, R),
            Point3::new(57656.854249492, 0.0, 2343.145750508),
            Point3::new(57656.854249492, 25000.0, 2343.145750508),
        ]
        .map(|p| p + by);
        shallow_bore_creases(&round, &edges, &wall, bore + seam * BORE, tol, 1e-8).unwrap()
    }

    /// The creases run from one crossing of the rim with the rail to the other, at
    /// `sqrt(g (2 r - g))` either side of the hole's axis, without a gap, on both cylinders.
    #[test]
    fn a_shallow_crease_runs_from_rail_to_rail_on_both_cylinders() {
        let k = Kernel::default();
        for g in [0.0001, 0.001, 0.01, 0.1] {
            for (seam, count) in [(1.0, 2), (-1.0, 1)] {
                let curves = creases_of(g, Vec3::new(seam, 0.0, 0.0), 4e-5).unwrap();
                assert_eq!(curves.len(), count);
                let half = (g * (2.0 * BORE - g)).sqrt();
                let mut at = Point3::new(52000.0, 12500.0 - half, 0.0);
                for curve in &curves {
                    let ivl = curve.natural_interval();
                    assert!(curve.evaluate_point(&k, ivl.min()).unwrap().distance(at) < 1e-7);
                    at = curve.evaluate_point(&k, ivl.max()).unwrap();
                    for i in 0..=16 {
                        let p = curve
                            .evaluate_point(&k, ivl.evaluate(f64::from(i) / 16.0))
                            .unwrap();
                        let (dx, dy) = (p.x - 47000.0 - g, p.y - 12500.0);
                        assert!(((dx * dx + dy * dy).sqrt() - BORE).abs() < 1e-9, "{p:?}");
                        let (dx, dz) = (p.x - 52000.0, p.z - R);
                        assert!(((dx * dx + dz * dz).sqrt() - R).abs() < 1e-9, "{p:?}");
                    }
                }
                assert!(at.distance(Point3::new(52000.0, 12500.0 + half, 0.0)) < 1e-7);
            }
        }
    }

    /// The same pair with the hole's axis near the origin and `2^30` from it along each axis.
    /// Near, the coordinates and radii sum to under `5e4`, whose rounding bound
    /// (`256 u` of it, `u = 2^-53`) is under `2e-9`, within the fit of `1e-8`. Far, they sum
    /// to over `6e9`, the bound is over `1e-4` and even one unit in the last place of a
    /// coordinate, `2^-22`, exceeds the fit.
    #[test]
    fn a_pair_far_from_the_origin_is_left_to_the_general_intersection() {
        let seam = Vec3::new(1.0, 0.0, 0.0);
        let near = Vec3::new(-47000.0, -12500.0, 0.0);
        assert_eq!(creases_moved(0.01, seam, 4e-5, near).unwrap().len(), 2);
        let far = Vec3::new(1_073_741_824.0, 1_073_741_824.0, 1_073_741_824.0);
        assert!(creases_moved(0.01, seam, 4e-5, far).is_none());
    }

    /// Deeper than the tolerance (`1^2 / 16000 = 6.25e-5`), within it of the rail, or short of
    /// the rail: the general intersection's.
    #[test]
    fn other_reaches_are_left_to_the_general_intersection() {
        for g in [1.0, 1e-5, -1.0] {
            assert!(creases_of(g, Vec3::new(1.0, 0.0, 0.0), 4e-5).is_none());
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
