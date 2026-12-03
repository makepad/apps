
    use super::*;

    const TOL: f64 = 1e-6;

    fn line(a: [f64; 3], b: [f64; 3]) -> PathPlanePiece {
        let d = unit(Vec3::from(b) - Vec3::from(a)).map(Vec3::to_array);
        let dirs: Vec<[f64; 3]> = d.into_iter().flat_map(|d| [d, d]).collect();
        PathPlanePiece {
            directions: dirs.clone(),
            arc_axis: None,
            fit: PieceFit::Directions(dirs),
        }
    }

    fn span(points: &[[f64; 3]]) -> PathPlanePiece {
        let first = points.first().copied().unwrap_or_default();
        let last = points.last().copied().unwrap_or_default();
        let d = unit(Vec3::from(last) - Vec3::from(first)).map(Vec3::to_array);
        PathPlanePiece {
            directions: d.into_iter().collect(),
            arc_axis: None,
            fit: PieceFit::ControlPoints {
                start: first,
                points: Some(points.to_vec()),
            },
        }
    }

    #[test]
    fn an_l_of_two_lines_lies_in_their_plane() {
        let n = path_plane_normal(
            &[
                line([0.0, 0.0, 5.0], [10.0, 0.0, 5.0]),
                line([10.0, 0.0, 5.0], [10.0, 8.0, 5.0]),
            ],
            TOL,
        );
        let n = n.expect("the L is planar");
        assert!(n[2].abs() > 1.0 - 1e-12, "{n:?}");
    }

    #[test]
    fn a_line_leaving_the_plane_of_the_first_turn_is_refused() {
        let path = [
            line([0.0, 0.0, 0.0], [10.0, 0.0, 0.0]),
            line([10.0, 0.0, 0.0], [10.0, 8.0, 0.0]),
            line([10.0, 8.0, 0.0], [10.0, 8.0, 6.0]),
        ];
        assert_eq!(path_plane_normal(&path, TOL), None);
    }

    #[test]
    fn the_first_arcs_axis_is_the_normal() {
        let arc = PathPlanePiece {
            directions: vec![[1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
            arc_axis: Some([0.0, 0.0, -3.0]),
            fit: PieceFit::Axis([0.0, 0.0, -3.0]),
        };
        let n = path_plane_normal(&[arc], TOL).expect("an arc is planar");
        assert!((n[2] + 1.0).abs() < 1e-12, "{n:?}");
    }

    #[test]
    fn a_straight_path_gets_a_plane_through_its_line() {
        let n = path_plane_normal(&[line([0.0, 0.0, 0.0], [0.0, 0.0, 10.0])], TOL)
            .expect("a line lies in a plane");
        assert!(n[2].abs() < 1e-12, "{n:?}");
    }

    #[test]
    fn a_span_bulging_off_the_plane_between_its_samples_is_refused_by_its_control_points() {
        // The span's ends and its chord lie in z = 0, a control point does not.
        let path = [
            line([0.0, 0.0, 0.0], [10.0, 0.0, 0.0]),
            span(&[[10.0, 0.0, 0.0], [12.0, 4.0, 3.0], [10.0, 8.0, 0.0]]),
        ];
        assert_eq!(path_plane_normal(&path, TOL), None);
        let flat = [
            line([0.0, 0.0, 0.0], [10.0, 0.0, 0.0]),
            span(&[[10.0, 0.0, 0.0], [12.0, 4.0, 0.0], [10.0, 8.0, 0.0]]),
        ];
        assert!(path_plane_normal(&flat, TOL).is_some());
    }

    #[test]
    fn degenerate_and_hostile_pieces_give_none() {
        assert_eq!(path_plane_normal(&[], TOL), None);
        assert_eq!(
            path_plane_normal(&[line([1.0, 1.0, 1.0], [1.0, 1.0, 1.0])], TOL),
            None
        );
        let unprojected = PathPlanePiece {
            directions: vec![[1.0, 0.0, 0.0]],
            arc_axis: None,
            fit: PieceFit::ControlPoints {
                start: [0.0; 3],
                points: None,
            },
        };
        assert_eq!(path_plane_normal(&[unprojected], TOL), None);
        let nan = PathPlanePiece {
            directions: vec![[f64::NAN; 3]],
            arc_axis: Some([f64::NAN; 3]),
            fit: PieceFit::Axis([f64::NAN; 3]),
        };
        assert_eq!(path_plane_normal(&[nan], TOL), None);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
