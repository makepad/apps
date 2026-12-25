
    use super::rail_end_levels;
    use crate::det::DetMath;
    use cad_values::Vec3;

    /// A guide rail beside a path (#34925): on a straight path a rail stopping short of the end
    /// is refused (the two end planes are one), while a moved copy of a bending path, ending
    /// between the plane square to the path's end and the one square to its start, levels off;
    /// not when the path left is far longer than the rail's shortfall, nor on a NaN.
    #[test]
    fn rail_end_levels_between_the_end_planes() {
        let (x, z) = (Vec3::new(1.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 1.0));
        let (o, end) = (Vec3::new(0.0, 0.0, 0.0), Vec3::new(10.0, 0.0, 0.0));
        let straight = (end, x, x);
        assert_eq!(
            rail_end_levels(Vec3::new(9.5, 5.0, 0.0), o, x, straight, 1.0, 1.0),
            Some(false)
        );
        assert_eq!(
            rail_end_levels(Vec3::new(10.0, 5.0, 0.0), o, x, straight, 1.0, 1.0),
            Some(true)
        );
        // A path bending from +z to +x, ending at `end`: a rail end 2 behind it along z lies
        // between the plane x = 10 and the plane z = 0; one at (9, 0, -2) is short of both.
        let bent = (end, x, z);
        let last = Vec3::new(10.0, 0.0, -2.0);
        let p = Vec3::new(9.0, 0.0, -3.0);
        assert_eq!(rail_end_levels(last, p, x, bent, 1.0, 1.0), Some(true));
        assert_eq!(
            rail_end_levels(Vec3::new(9.0, 0.0, -2.0), p, x, bent, 1.0, 1.0),
            Some(false)
        );
        assert_eq!(rail_end_levels(last, p, x, bent, 30.0, 1.0), Some(false));
        assert_eq!(
            rail_end_levels(last, Vec3::new(11.0, 0.0, -3.0), x, bent, 1.0, 1.0),
            Some(false)
        );
        assert_eq!(
            rail_end_levels(last, p, x, bent, f64::NAN, 1.0),
            Some(false)
        );
        assert_eq!(rail_end_levels(last, p, x, (end, o, z), 1.0, 1.0), None);
        // A path that starts leaning toward its bend: a copy moved 10 along -x from a path that
        // turns from `lean` to 23 deg off +z ends 10 sin(lean) short of the start's plane, and
        // still levels off. One leaning most of the way there is nearly straight, and refused.
        let heading = |deg: f64| {
            let (sin, cos) = deg.to_radians().det_sin_cos();
            Vec3::new(sin, 0.0, cos)
        };
        for (lean, levels) in [(1e-6, true), (0.001, true), (3.0, true), (15.0, false)] {
            let ends = (end, heading(23.0), heading(lean));
            let p = Vec3::new(9.0, 0.0, -3.0);
            assert_eq!(
                rail_end_levels(o, p, z, ends, 1.0, 1.0),
                Some(levels),
                "{lean}"
            );
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
