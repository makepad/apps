
    use super::*;

    fn plane(u: [f64; 3], v: [f64; 3]) -> Surface {
        Surface::Plane {
            origin: [1.0, 2.0, 3.0],
            u_axis: u,
            v_axis: v,
        }
    }

    fn cylinder(x: [f64; 3], y: [f64; 3]) -> Surface {
        Surface::Cylinder {
            frame: Frame {
                origin: [0.0; 3],
                x_axis: x,
                y_axis: y,
            },
            radius: 2.0,
        }
    }

    /// A plane holding the direction and a cylinder about it are run along; a plane square to
    /// it, a slanted plane and a cylinder across it are not; a sphere never is; a direction of
    /// no length has no answer.
    #[test]
    fn a_sweep_runs_along_planes_holding_it_and_cylinders_about_it() {
        let z = [0.0, 0.0, 2.5];
        assert_eq!(
            runs_along(&plane([1.0, 0.0, 0.0], [0.0, 0.0, 1.0]), z),
            Some(true)
        );
        assert_eq!(
            runs_along(&plane([1.0, 0.0, 0.0], [0.0, 1.0, 0.0]), z),
            Some(false)
        );
        assert_eq!(
            runs_along(&plane([1.0, 0.0, 1.0], [0.0, 1.0, 0.0]), z),
            Some(false)
        );
        let through = Surface::PlaneThrough {
            origin: [0.0; 3],
            u_point: [0.0, 3.0, 0.0],
            v_point: [0.0, 0.0, 4.0],
        };
        assert_eq!(runs_along(&through, z), Some(true));
        assert_eq!(
            runs_along(&cylinder([1.0, 0.0, 0.0], [0.0, 1.0, 0.0]), z),
            Some(true)
        );
        assert_eq!(
            runs_along(&cylinder([1.0, 0.0, 0.0], [0.0, 0.0, 1.0]), z),
            Some(false)
        );
        let sphere = Surface::Sphere {
            frame: Frame {
                origin: [0.0; 3],
                x_axis: [1.0, 0.0, 0.0],
                y_axis: [0.0, 1.0, 0.0],
            },
            radius: 1.0,
        };
        assert_eq!(runs_along(&sphere, z), Some(false));
        assert_eq!(
            runs_along(&plane([1.0, 0.0, 0.0], [0.0, 0.0, 1.0]), [0.0; 3]),
            None
        );
        assert_eq!(
            runs_along(
                &plane([1.0, 0.0, 0.0], [0.0, 0.0, 1.0]),
                [f64::NAN, 0.0, 1.0]
            ),
            None
        );
        // a plane whose axes are parallel has no normal: not run along
        assert_eq!(
            runs_along(&plane([1.0, 0.0, 0.0], [2.0, 0.0, 0.0]), z),
            Some(false)
        );
    }

    /// The tolerance is on the angle: a plane tilted by a tenth of it from the direction is run
    /// along, one tilted by ten times it is not.
    #[test]
    fn the_angle_tolerance_decides_a_nearly_held_direction() {
        let wall = plane([1.0, 0.0, 0.0], [0.0, 0.0, 1.0]);
        assert_eq!(
            runs_along(&wall, [0.0, 0.1 * ANGLE_TOLERANCE, 1.0]),
            Some(true)
        );
        assert_eq!(
            runs_along(&wall, [0.0, 10.0 * ANGLE_TOLERANCE, 1.0]),
            Some(false)
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
