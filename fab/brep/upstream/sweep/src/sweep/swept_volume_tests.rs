
    use super::*;

    fn close(a: V, b: V) -> bool {
        norm(sub(a, b)) <= 1e-12 * (1.0 + norm(a))
    }

    #[test]
    fn a_turn_moves_a_point_round_its_axis() {
        let m = Motion::Turn {
            point: [1.0, 0.0, 0.0],
            axis: [0.0, 0.0, 2.0],
            angle: core::f64::consts::FRAC_PI_2,
        }
        .checked()
        .unwrap();
        assert!(close(m.at([2.0, 0.0, 3.0], 1.0), [1.0, 1.0, 3.0]));
    }

    #[test]
    fn whole_turns_and_still_motions_are_refused() {
        let turn = |angle| Motion::Turn {
            point: [0.0; 3],
            axis: [0.0, 0.0, 1.0],
            angle,
        };
        assert_eq!(turn(7.0).checked(), Err(Refusal::WholeTurn));
        assert_eq!(turn(0.0).checked(), Err(Refusal::Motion));
        assert_eq!(
            Motion::Slide { by: [0.0; 3] }.checked(),
            Err(Refusal::Motion)
        );
    }

    #[test]
    fn a_cylinder_slid_along_its_axis_moves_along_itself() {
        let frame = Frame {
            origin: [0.0; 3],
            x_axis: [1.0, 0.0, 0.0],
            y_axis: [0.0, 1.0, 0.0],
        };
        let s = Surface::Cylinder { frame, radius: 2.0 };
        let m = Motion::Slide {
            by: [0.0, 0.0, 5.0],
        };
        let reach = Reach {
            points: &[[0.0; 3]],
            bulge: 2.0,
        };
        assert_eq!(characteristic(&s, &m, reach), Ok(Characteristic::Along));
    }

    #[test]
    fn a_skew_turn_of_a_cylinder_is_refused() {
        let frame = Frame {
            origin: [0.0, 3.0, 0.0],
            x_axis: [1.0, 0.0, 0.0],
            y_axis: [0.0, 1.0, 0.0],
        };
        let s = Surface::Cylinder { frame, radius: 1.0 };
        let m = Motion::Turn {
            point: [0.0; 3],
            axis: [1.0, 0.0, 0.0],
            angle: 1.0,
        };
        let reach = Reach {
            points: &[[0.0; 3]],
            bulge: 2.0,
        };
        assert_eq!(characteristic(&s, &m, reach), Err(Refusal::SkewAxes));
    }

    /// The arc's net lies on the path: its middle evaluates onto the circle.
    #[test]
    fn a_path_runs_round_the_circle() {
        let m = Motion::Turn {
            point: [0.0; 3],
            axis: [0.0, 0.0, 1.0],
            angle: 3.0,
        };
        let Ok(Curve::RationalSpline { knots, homogeneous }) =
            path(&m, [2.0, 0.0, 1.0], 1e-9, 1e-9)
        else {
            panic!("no arc")
        };
        assert_eq!(knots.first(), Some(&0.0));
        assert_eq!(knots.last(), Some(&1.0));
        let last = homogeneous.last().unwrap();
        assert!(close(
            [last[0], last[1], last[2]],
            turn([0.0; 3], [0.0, 0.0, 1.0], 3.0, [2.0, 0.0, 1.0])
        ));
    }

    /// A screw's path ends where the motion puts the point, and its middle keeps the point's
    /// distance from the axis.
    #[test]
    fn a_screw_path_ends_where_the_motion_does() {
        let m = Motion::Screw {
            point: [0.0; 3],
            axis: [0.0, 0.0, 1.0],
            angle: 9.0,
            rise: 5.0,
        }
        .checked()
        .unwrap();
        let p = [3.0, 1.0, 2.0];
        let Ok(Curve::RationalSpline { homogeneous, .. }) = path(&m, p, 1e-9, 1e-7) else {
            panic!("no path")
        };
        let last = homogeneous.last().unwrap();
        assert!(close([last[0], last[1], last[2]], m.at(p, 1.0)));
        assert!(homogeneous.len() > 13, "{} points", homogeneous.len());
    }

    /// A plane along the axis screwed: its characteristic plane is the turn's, moved off the
    /// axis by the lead; a cone off the screw's axis is refused.
    #[test]
    fn a_screw_cuts_a_plane_and_refuses_an_offset_cone() {
        let m = Motion::Screw {
            point: [0.0; 3],
            axis: [0.0, 0.0, 1.0],
            angle: 1.0,
            rise: 2.0,
        };
        let reach = Reach {
            points: &[[0.0; 3]],
            bulge: 1.0,
        };
        // the plane x + z = 0: n · v = (n × a) · x + 2 n · a = 0, n × a = (0, -1, 0)/√2
        let plane = Surface::Plane {
            origin: [0.0; 3],
            u_axis: [0.0, 1.0, 0.0],
            v_axis: [1.0, 0.0, -1.0],
        };
        let Ok(Characteristic::Cut(tools)) = characteristic(&plane, &m, reach) else {
            panic!("no cut")
        };
        let Some((Surface::Plane { origin, .. }, _)) = tools.first() else {
            panic!("no plane")
        };
        // -y · √2/2 ... : y = 2 (n · a) / |n × a| · ... the tool passes through y = ±2
        assert!((origin[1].abs() - 2.0).abs() < 1e-12, "{origin:?}");
        let cone = Surface::Cone {
            frame: Frame {
                origin: [5.0, 0.0, 0.0],
                x_axis: [1.0, 0.0, 0.0],
                y_axis: [0.0, 1.0, 0.0],
            },
            radius_at_origin: 1.0,
            half_angle: 0.3,
        };
        assert_eq!(characteristic(&cone, &m, reach), Err(Refusal::ScrewOffAxis));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
