
    use super::*;

    /// #21940: the point of the seam arc farthest from the plane, for a sphere of radius 1
    /// about the origin and the plane y = 0. Turned 0.1 about x, the seam from the rim's vertex
    /// (1, 0, 0) to the pole (0, -sin 0.1, cos 0.1) rises all the way: the pole is the farthest.
    /// An arc from (1, 0, 0) to (-cos 0.1, -sin 0.1, 0), as a seam running over the sphere's
    /// top, passes (0, -1, 0), the farthest, inside the arc, at distance 1.
    #[test]
    fn the_seam_s_farthest_point_from_the_plane_is_in_closed_form() {
        use crate::math::{Point3, Vec3};
        let (c, n, o) = (
            Point3::new(0.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Point3::new(0.0, 0.0, 0.0),
        );
        let a = 0.1_f64;
        let pole = Point3::new(0.0, -det::sin(a), det::cos(a));
        let p = seam_point_farthest_from_plane(c, 1.0, Point3::new(1.0, 0.0, 0.0), pole, o, n)
            .expect("the arc is defined");
        assert!(p.distance(pole) < 1e-12, "{p:?}");
        // a seam over the top: from (1, 0, 0) through (0, -1, 0)... to a pole near (-1, 0, 0)
        let far = Point3::new(-det::cos(a), -det::sin(a), 0.0);
        let p = seam_point_farthest_from_plane(c, 1.0, Point3::new(1.0, 0.0, 0.0), far, o, n)
            .expect("the arc is defined");
        assert!((n.dot(p - o).abs() - 1.0).abs() < 1e-12, "{p:?}");
        assert!(p.distance(Point3::new(0.0, -1.0, 0.0)) < 1e-12, "{p:?}");
    }
    use crate::blend::fillet_standard_solver::p1::ConstantDistanceFs;

    #[test]
    fn cliff_join_requires_equal_chord_lengths() -> Result<()> {
        let target = Brep::default();
        let ids = [Some(FilletSolverId(0)), Some(FilletSolverId(1))];
        let chord = |distance| {
            Some(SolverObject::ConstantDistance(Box::new(
                ConstantDistanceFs {
                    solver: FilletSolver::new(1e-7, 1e-6, 1e-6),
                    distance,
                },
            )))
        };
        let equal = [chord(1.0), chord(1.0)];
        assert_eq!(
            unequal_blends(&target, &equal, &ids, [None; 2], true)?,
            None
        );
        let unequal = [chord(1.0), chord(2.0)];
        assert_eq!(
            unequal_blends(&target, &unequal, &ids, [None; 2], true)?,
            Some((1, 1.0, FitKind::Chord))
        );
        assert_eq!(
            unequal_blends(&target, &unequal, &ids, [None; 2], false)?,
            None
        );
        Ok(())
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
